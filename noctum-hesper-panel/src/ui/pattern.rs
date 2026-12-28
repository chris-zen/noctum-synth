//! A copy of the pattern that the screen shows, small enough to hand over.

use noctum_core::sequencer::{
    MAX_PITCH_OFFSET, MAX_ROWS, MAX_STEPS, ParamTarget, Pattern, PatternBank, PatternPosition,
    RowKind,
};
use noctum_hesper::instrument::ModDestination;

/// The gate row and the first parameter rows, as many as fit on the screen.
pub const LANES: usize = 5;
/// The notes that are shown of one step.
pub const STEP_NOTES: usize = 6;
/// The highest value of a step.
pub const MAX_STEP_VALUE: u8 = 100;

/// What the screen shows of the patterns of a layer.
#[derive(Clone, Debug)]
pub struct PatternCopy {
    pub(crate) selected: u8,
    /// Patterns there are.
    pub(crate) count: u8,
    /// Whether it has note rows. The screen shows them instead of the lanes.
    pub(crate) has_notes: bool,
    /// The steps of the longest row shown.
    pub(crate) length: u8,
    notes: [StepNotes; MAX_STEPS],
    pub(crate) lanes: [LaneCopy; LANES],
}

impl PatternCopy {
    pub const fn new() -> Self {
        Self {
            selected: 0,
            count: 1,
            has_notes: false,
            length: 1,
            notes: [StepNotes {
                notes: [0; STEP_NOTES],
                count: 0,
            }; MAX_STEPS],
            lanes: [LaneCopy {
                row: None,
                length: 0,
                steps: [None; MAX_STEPS],
            }; LANES],
        }
    }

    /// Copies the selected pattern, or nothing if there are no patterns.
    pub fn copy(&mut self, bank: Option<&PatternBank>) {
        *self = Self::new();
        let Some(bank) = bank else { return };
        self.selected = bank.selected_index();
        self.count = bank.patterns().len() as u8;
        let pattern = bank.selected();
        self.has_notes = has_notes(pattern);
        if self.has_notes {
            self.copy_notes(pattern);
        } else {
            self.copy_lanes(pattern);
        }
    }

    /// The notes of `step`.
    pub(crate) fn notes(&self, step: usize) -> &[u8] {
        self.notes
            .get(step)
            .map_or(&[], |step| &step.notes[..usize::from(step.count)])
    }

    fn copy_notes(&mut self, pattern: &Pattern) {
        for row in &pattern.rows {
            let RowKind::Note { note, .. } = row.settings.kind else {
                continue;
            };
            self.length = self.length.max(row.settings.step_count);
            if row.settings.muted {
                continue;
            }
            let steps = row.note_steps().iter().take(row.settings.step_count.into());
            for (step, notes) in steps.zip(&mut self.notes) {
                if step.on {
                    let pitch = step.pitch.clamp(-MAX_PITCH_OFFSET, MAX_PITCH_OFFSET);
                    notes.push(note.saturating_add_signed(pitch));
                }
            }
        }
    }

    fn copy_lanes(&mut self, pattern: &Pattern) {
        for (lane, row) in self.lanes.iter_mut().zip(shown_rows(pattern)) {
            let settings = &pattern.rows[row].settings;
            lane.length = settings.step_count;
            self.length = self.length.max(settings.step_count);
            let on = match settings.kind {
                RowKind::Param(param) => {
                    lane.row = Some(LaneRow::Param(destination_of(param.target)));
                    for (copy, step) in lane.steps.iter_mut().zip(pattern.rows[row].param_steps()) {
                        *copy = step.on.then(|| {
                            let value = step.value.share().abs() * f32::from(MAX_STEP_VALUE);
                            (value + 0.5) as u8
                        });
                    }
                    continue;
                }
                _ => pattern.rows[row].note_steps(),
            };
            lane.row = Some(LaneRow::Gate);
            for (copy, step) in lane.steps.iter_mut().zip(on) {
                *copy = step.on.then_some(MAX_STEP_VALUE);
            }
        }
    }
}

impl Default for PatternCopy {
    fn default() -> Self {
        Self::new()
    }
}

/// The notes of one step, from the first row on.
#[derive(Clone, Copy, Debug)]
struct StepNotes {
    notes: [u8; STEP_NOTES],
    count: u8,
}

impl StepNotes {
    fn push(&mut self, note: u8) {
        if let Some(slot) = self.notes.get_mut(usize::from(self.count)) {
            *slot = note;
            self.count += 1;
        }
    }
}

/// One row that is shown as bars.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LaneCopy {
    pub(crate) row: Option<LaneRow>,
    pub(crate) length: u8,
    /// 0 to [`MAX_STEP_VALUE`] where a step is on.
    pub(crate) steps: [Option<u8>; MAX_STEPS],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LaneRow {
    Gate,
    /// What the row moves, if anything.
    Param(Option<ModDestination>),
}

/// What the sequencer of the edit layer is doing.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Playback {
    pub running: bool,
    /// The step that plays of each lane, from 0, or of the first note row alone.
    pub steps: [Option<u8>; LANES],
}

impl Playback {
    /// What `position` says about the rows on the screen.
    pub fn new(
        running: bool,
        bank: Option<&PatternBank>,
        position: Option<PatternPosition>,
    ) -> Self {
        let mut steps = [None; LANES];
        if let (Some(bank), Some(position)) = (bank, position)
            // Until the loop ends, the pattern on the screen may be another one.
            && position.pattern == bank.selected_index()
        {
            let pattern = bank.selected();
            if has_notes(pattern) {
                let mut rows = pattern.rows.iter();
                let first = rows.position(|row| is_note(&row.settings.kind));
                steps[0] = first.and_then(|row| position.steps[row]);
            } else {
                for (step, row) in steps.iter_mut().zip(shown_rows(pattern)) {
                    *step = position.steps[row];
                }
            }
        }
        Self { running, steps }
    }
}

fn has_notes(pattern: &Pattern) -> bool {
    pattern.rows.iter().any(|row| is_note(&row.settings.kind))
}

fn is_note(kind: &RowKind) -> bool {
    matches!(kind, RowKind::Note { .. })
}

/// The rows that become lanes: the gate row, then the parameter rows, without
/// those that set the glide of another one.
fn shown_rows(pattern: &Pattern) -> impl Iterator<Item = usize> + '_ {
    let params = pattern
        .rows
        .iter()
        .take(MAX_ROWS)
        .enumerate()
        .filter(|(_, row)| {
            let param = row.settings.param();
            param.is_some_and(|param| !matches!(param.target, ParamTarget::GlideTime { .. }))
        })
        .map(|(row, _)| row);
    pattern.gate_row().into_iter().chain(params)
}

fn destination_of(target: ParamTarget) -> Option<ModDestination> {
    match target {
        ParamTarget::Destination(index) => ModDestination::try_from(index).ok(),
        ParamTarget::Off | ParamTarget::GlideTime { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use noctum_core::sequencer::{
        NoteStep, ParamSettings, ParamStep, ParamTarget, Pattern, PatternBank, PatternEdit,
        PatternPosition, Percent, RowKind, RowSettings,
    };
    use noctum_hesper::instrument::ModDestination;

    use crate::ui::pattern::{LaneRow, PatternCopy, Playback};

    #[test]
    fn note_rows_are_copied_as_the_notes_of_each_step() {
        let mut pattern = Pattern::default();
        for (row, note) in [60, 64].into_iter().enumerate() {
            insert(&mut pattern, row, RowSettings::for_note(note));
            pattern.rows[row].note_steps_mut()[2] = NoteStep {
                on: true,
                pitch: 3,
                ..NoteStep::default()
            };
        }
        let bank = PatternBank::from_patterns([Pattern::default(), pattern], 1);
        let mut copy = PatternCopy::new();
        copy.copy(Some(&bank));
        assert_eq!((copy.selected, copy.count), (1, 2));
        assert!(copy.has_notes);
        assert_eq!(copy.notes(2), [63, 67]);
        assert!(copy.notes(1).is_empty());

        let mut position = PatternPosition {
            pattern: 1,
            ..PatternPosition::default()
        };
        position.steps[0] = Some(2);
        assert_eq!(steps(&bank, position)[0], Some(2));
        // The pattern that plays until the loop ends is not on the screen.
        position.pattern = 0;
        assert_eq!(steps(&bank, position), [None; 5]);

        copy.copy(None);
        assert!(!copy.has_notes);
    }

    #[test]
    fn a_gated_pattern_is_copied_without_its_glide_rows() {
        let param = |target| {
            RowSettings::for_param(ParamSettings {
                target,
                ..ParamSettings::default()
            })
        };
        let cutoff = ModDestination::FilterCutoff;
        let mut pattern = Pattern::default();
        insert(&mut pattern, 0, param(ParamTarget::GlideTime { row: 1 }));
        insert(
            &mut pattern,
            1,
            param(ParamTarget::Destination(cutoff.into())),
        );
        let gate = RowSettings {
            kind: RowKind::Gate,
            ..RowSettings::default()
        };
        insert(&mut pattern, 2, gate);
        pattern.rows[1].param_steps_mut()[1] = ParamStep {
            on: true,
            value: Percent::from_percent(50.0),
            ..ParamStep::default()
        };
        pattern.rows[2].note_steps_mut()[0].on = true;
        let bank = PatternBank::from(pattern);
        let mut copy = PatternCopy::new();
        copy.copy(Some(&bank));
        assert_eq!(copy.lanes[0].row, Some(LaneRow::Gate));
        assert_eq!(copy.lanes[0].steps[..2], [Some(100), None]);
        assert_eq!(copy.lanes[1].row, Some(LaneRow::Param(Some(cutoff))));
        assert_eq!(copy.lanes[1].steps[..2], [None, Some(50)]);
        assert_eq!(copy.lanes[2].row, None);

        let mut position = PatternPosition::default();
        position.steps[..3].copy_from_slice(&[Some(7), Some(1), Some(4)]);
        assert_eq!(steps(&bank, position)[..3], [Some(4), Some(1), None]);
    }

    fn insert(pattern: &mut Pattern, row: usize, settings: RowSettings) {
        pattern.apply(PatternEdit::InsertRow {
            row: row as u8,
            settings,
        });
    }

    fn steps(bank: &PatternBank, position: PatternPosition) -> [Option<u8>; 5] {
        Playback::new(true, Some(bank), Some(position)).steps
    }
}
