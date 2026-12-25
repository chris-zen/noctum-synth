//! Recording played keys into a pattern.
//!
//! The [`PatternPlayer`](super::PatternPlayer) knows where a key falls, but the
//! pattern is edited elsewhere. So the instrument passes on a [`KeyEvent`] for
//! each key, and a [`PatternRecorder`] next to the editor turns them into the
//! same small edits that a hand would make. Nothing else writes to the pattern,
//! so the copies on both sides stay equal and every note can be undone.

use crate::sequencer::{
    BankEdit, MAX_ROWS, MAX_STEPS, NoteStep, Pattern, PatternBank, PatternEdit, RowKind,
    RowSettings, StepLength, StepOffset,
    pattern::{MAX_PITCH_OFFSET, PatternRow},
    player::RowMask,
};

/// Keys that count at the same time.
const MAX_KEYS: usize = 16;

/// Which row a recorded note goes to.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RecordMode {
    /// Every pitch has a row, as drums or a piano roll do. A new pitch gets a
    /// new row.
    #[default]
    RowPerNote,
    /// One row plays all as a melody. The last key counts.
    Mono,
    /// The rows are voices, and the notes of a chord fill them from the first.
    Chord,
}

/// A step of a row, and how far a key was from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StepPlace {
    pub step: u8,
    pub offset: StepOffset,
}

/// Where a key falls in a pattern that plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyPlace {
    pub pattern: u8,
    /// Position of the player, to measure how long the key is held.
    pub tick: u64,
    /// The nearest step of each row.
    pub rows: [StepPlace; MAX_ROWS],
    /// The nearest step of the row that a pattern without rows gets.
    pub first_row: StepPlace,
}

/// A key that was pressed or released while a pattern records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEvent {
    Press {
        note: u8,
        /// 1 to 127.
        velocity: u8,
        /// `None` while the pattern is stopped.
        place: Option<KeyPlace>,
    },
    Release {
        note: u8,
        tick: u64,
    },
}

/// The row and step that a stopped pattern records next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RecordCursor {
    pub row: u8,
    pub step: u8,
}

/// Turns keys into edits of the selected pattern, or of the one that plays.
///
/// Stopped, the keys held together fill the step at the cursor once they are all
/// released, and the cursor moves on. While the pattern plays, a note goes to
/// the step nearest to its key when that is released, with the time it was held.
#[derive(Debug, Default)]
pub struct PatternRecorder {
    /// Notes take the place of the ones before. Stopped, they replace what is in
    /// a step. While playing, the first note clears what the pattern had.
    pub replace: bool,
    /// Notes go exactly on the steps.
    pub on_grid: bool,
    held: heapless::Vec<HeldKey, MAX_KEYS>,
    chord: heapless::Vec<(u8, u8), MAX_KEYS>,
    /// `replace` has cleared the pattern since the recording started.
    cleared: bool,
    /// The row that took the last note.
    last_row: Option<u8>,
    /// What a tie lengthens, and where the cursor was left for it.
    last: heapless::Vec<WrittenNote, MAX_KEYS>,
    left_at: RecordCursor,
    lost_note: bool,
}

/// A note that is in a pattern, unless that was edited since.
#[derive(Debug, Clone, Copy)]
struct WrittenNote {
    pattern: u8,
    at: RecordCursor,
    note: u8,
}

impl WrittenNote {
    fn find(&self, bank: &PatternBank) -> Option<NoteStep> {
        let row = bank.get(self.pattern)?.rows.get(usize::from(self.at.row))?;
        let step = row.note_steps().get(usize::from(self.at.step))?;
        let is_it =
            matches!(row.settings.kind, RowKind::Note { note, .. } if step.note(note) == self.note);
        (step.on && is_it).then_some(*step)
    }
}

#[derive(Debug, Clone, Copy)]
struct HeldKey {
    note: u8,
    velocity: u8,
    /// `None` for a part of a chord into a stopped pattern.
    live: Option<LiveNote>,
}

/// A note of a pattern that plays, whose key is still held.
#[derive(Debug, Clone, Copy)]
struct LiveNote {
    pattern: u8,
    row: u8,
    place: StepPlace,
    tick: u64,
    slide: bool,
}

impl PatternRecorder {
    /// Gets ready for another recording.
    pub fn start(&mut self) {
        *self = Self {
            replace: self.replace,
            on_grid: self.on_grid,
            ..Self::default()
        };
    }

    /// Whether a note found no row since the last call.
    pub fn take_lost_note(&mut self) -> bool {
        core::mem::take(&mut self.lost_note)
    }

    /// Applies what a key records to `bank`, and passes the edits on.
    pub fn handle_key(
        &mut self,
        key: KeyEvent,
        bank: &mut PatternBank,
        cursor: &mut RecordCursor,
        send: impl FnMut(BankEdit),
    ) {
        if let KeyEvent::Press { note, .. } = key {
            // Its release got lost.
            self.held.retain(|key| key.note != note);
        }
        let mut target = Target { bank, send };
        match key {
            KeyEvent::Press {
                note,
                velocity,
                place: Some(place),
            } => self.press_live(note, velocity, &place, cursor.row, &mut target),
            KeyEvent::Press { note, velocity, .. } => {
                let key = HeldKey {
                    note,
                    velocity,
                    live: None,
                };
                if self.held.push(key).is_err() || self.chord.push((note, velocity)).is_err() {
                    self.lost_note = true;
                }
            }
            KeyEvent::Release { note, tick } => {
                let Some(index) = self.held.iter().position(|key| key.note == note) else {
                    return;
                };
                let key = self.held.remove(index);
                match key.live {
                    Some(live) => target.write_live(&key, &live, tick, self.on_grid),
                    None => self.finish_chord(cursor, &mut target),
                }
            }
        }
    }

    /// Leaves the step at the cursor empty and goes on.
    pub fn rest(
        &mut self,
        bank: &mut PatternBank,
        cursor: &mut RecordCursor,
        send: impl FnMut(BankEdit),
    ) {
        let mut target = Target { bank, send };
        if self.replace {
            target.clear_step(*cursor);
        }
        self.last.clear();
        self.move_on(target.pattern(), cursor);
    }

    /// Has the notes recorded last sound for another step.
    pub fn tie(
        &mut self,
        bank: &mut PatternBank,
        cursor: &mut RecordCursor,
        send: impl FnMut(BankEdit),
    ) {
        if self.last.is_empty() || self.left_at != *cursor {
            self.rest(bank, cursor, send);
            return;
        }
        let mut target = Target { bank, send };
        if self.replace {
            target.clear_step(*cursor);
        }
        let step_ticks = ticks_of(target.pattern(), usize::from(cursor.row));
        let selected = target.bank.selected_index();
        for last in self.last.iter().filter(|last| last.pattern == selected) {
            let Some(value) = last.find(target.bank) else {
                continue;
            };
            let RecordCursor { row, step } = last.at;
            let more = step_ticks as f32 / ticks_of(target.pattern(), usize::from(row)) as f32;
            let value = NoteStep {
                length: StepLength::from_steps(value.length.steps() + more),
                ..value
            };
            target.edit(PatternEdit::SetNoteStep { row, step, value });
        }
        self.move_on(target.pattern(), cursor);
    }

    fn move_on(&mut self, pattern: &Pattern, cursor: &mut RecordCursor) {
        let row = pattern.rows.get(usize::from(cursor.row));
        let steps = row.map_or_else(
            || first_row(pattern).step_count,
            |row| row.settings.step_count,
        );
        cursor.step = (cursor.step + 1) % steps;
        self.left_at = *cursor;
    }

    /// Writes the chord once all of its keys are released.
    fn finish_chord(
        &mut self,
        cursor: &mut RecordCursor,
        target: &mut Target<impl FnMut(BankEdit)>,
    ) {
        if self.held.iter().any(|key| key.live.is_none()) {
            return;
        }
        let mut chord = core::mem::take(&mut self.chord);
        if target.pattern().record == RecordMode::Mono {
            let last = chord.len().saturating_sub(1);
            chord.rotate_left(last);
            chord.truncate(1);
        } else {
            chord.sort_unstable();
        }
        if self.replace {
            target.clear_step(*cursor);
        }
        self.last.clear();
        let pattern = target.bank.selected_index();
        let mut taken = 0;
        for (note, velocity) in chord {
            let at = At::Cursor(*cursor);
            let Some((row, place)) = self.find_row(note, pattern, &at, cursor.row, taken, target)
            else {
                continue;
            };
            taken |= 1 << row;
            let value = NoteStep {
                on: true,
                velocity,
                pitch: target.offset_to(pattern, row, note),
                ..NoteStep::default()
            };
            let step = place.step;
            target.edit_in(pattern, PatternEdit::SetNoteStep { row, step, value });
            let _ = self.last.push(WrittenNote {
                pattern,
                at: RecordCursor { row, step },
                note,
            });
        }
        self.move_on(target.pattern(), cursor);
    }

    fn press_live(
        &mut self,
        note: u8,
        velocity: u8,
        place: &KeyPlace,
        cursor_row: u8,
        target: &mut Target<impl FnMut(BankEdit)>,
    ) {
        let pattern = place.pattern;
        let Some(mode) = target.bank.get(pattern).map(|pattern| pattern.record) else {
            return;
        };
        let mono = mode == RecordMode::Mono;
        if self.replace && !core::mem::replace(&mut self.cleared, true) {
            target.clear_all(pattern, mono.then_some(cursor_row));
        }
        // A key pressed before the last one is released slides on.
        let before = self.held.iter().position(|key| key.live.is_some());
        let before = before.filter(|_| mono).map(|index| self.held.remove(index));
        let slide = before.is_some();
        if let Some(key) = before
            && let Some(live) = key.live
        {
            target.write_live_until_next(&key, &live, place.tick, self.on_grid);
        }
        let taken = self.held.iter().filter_map(|key| key.live);
        let taken = taken.fold(0, |rows, live| rows | 1 << live.row);
        let at = At::Playing(place);
        let Some((row, place_in_row)) =
            self.find_row(note, pattern, &at, cursor_row, taken, target)
        else {
            return;
        };
        let live = LiveNote {
            pattern,
            row,
            place: place_in_row,
            tick: place.tick,
            slide,
        };
        let key = HeldKey {
            note,
            velocity,
            live: Some(live),
        };
        self.lost_note |= self.held.push(key).is_err();
    }

    /// The row for `note` and its step there. It may make the row, or give an
    /// empty one its note. `taken` are rows that other keys use now.
    fn find_row(
        &mut self,
        note: u8,
        index: u8,
        at: &At<'_>,
        cursor_row: u8,
        taken: RowMask,
        target: &mut Target<impl FnMut(BankEdit)>,
    ) -> Option<(u8, StepPlace)> {
        let pattern = target.bank.get(index)?;
        let is_free = |row: usize| {
            let step = at.place_in(pattern, row).step;
            taken & 1 << row == 0
                && is_in_reach(&pattern.rows[row], note)
                && is_silent(&pattern.rows[row], step)
        };
        let rows = 0..pattern.rows.len();
        let mut note_rows = rows.filter(|&row| base_note(&pattern.rows[row]).is_some());
        let found = match pattern.record {
            RecordMode::RowPerNote => {
                let own = note_rows
                    .clone()
                    .find(|&row| base_note(&pattern.rows[row]) == Some(note));
                own.or_else(|| note_rows.find(|&row| pattern.rows.is_full() && is_free(row)))
            }
            RecordMode::Mono => {
                let row = note_rows
                    .clone()
                    .find(|&row| row == usize::from(cursor_row))
                    .or_else(|| note_rows.next());
                if let Some(row) = row {
                    let steps = pattern.rows[row].note_steps();
                    let mut settings = pattern.rows[row].settings;
                    if let RowKind::Note { note: base, .. } = &mut settings.kind
                        && *base != note
                        && steps.iter().all(|step| !step.on)
                    {
                        *base = note;
                        let row = row as u8;
                        target.edit_in(index, PatternEdit::SetRow { row, settings });
                    } else if !is_in_reach(&pattern.rows[row], note) {
                        self.lost_note = true;
                        return None;
                    }
                }
                row
            }
            RecordMode::Chord => note_rows.find(|&row| is_free(row)),
        };
        let pattern = target.bank.get(index)?;
        if let Some(row) = found {
            self.last_row = Some(row as u8);
            return Some((row as u8, at.place_in(pattern, row)));
        }
        if pattern.rows.is_full() {
            self.lost_note = true;
            return None;
        }
        let model = self.last_row.map(usize::from);
        let model = model.filter(|&row| {
            pattern
                .rows
                .get(row)
                .is_some_and(|row| base_note(row).is_some())
        });
        let model = model.or_else(|| {
            pattern
                .rows
                .iter()
                .rposition(|row| base_note(row).is_some())
        });
        let mut settings =
            model.map_or_else(|| first_row(pattern), |row| pattern.rows[row].settings);
        if let RowKind::Note { note: base, .. } = &mut settings.kind {
            *base = note;
        }
        settings.muted = false;
        let place = model.map_or_else(|| at.place_in_first_row(), |row| at.place_in(pattern, row));
        let row = pattern.rows.len() as u8;
        target.edit_in(index, PatternEdit::InsertRow { row, settings });
        self.last_row = Some(row);
        Some((row, place))
    }
}

/// Where a note goes.
enum At<'a> {
    Playing(&'a KeyPlace),
    Cursor(RecordCursor),
}

impl At<'_> {
    fn place_in(&self, pattern: &Pattern, row: usize) -> StepPlace {
        match self {
            Self::Playing(place) => place.rows[row],
            Self::Cursor(cursor) => {
                // The step that starts at the same time.
                let ticks = u64::from(cursor.step) * ticks_of(pattern, usize::from(cursor.row));
                let step = ticks / ticks_of(pattern, row);
                let last = pattern.rows[row].settings.step_count - 1;
                StepPlace {
                    step: step.min(u64::from(last)) as u8,
                    offset: StepOffset::NONE,
                }
            }
        }
    }

    fn place_in_first_row(&self) -> StepPlace {
        match self {
            Self::Playing(place) => place.first_row,
            Self::Cursor(cursor) => StepPlace {
                step: cursor.step,
                offset: StepOffset::NONE,
            },
        }
    }
}

/// The patterns to change, and who else has to know.
struct Target<'a, F> {
    bank: &'a mut PatternBank,
    send: F,
}

impl<F: FnMut(BankEdit)> Target<'_, F> {
    fn pattern(&self) -> &Pattern {
        self.bank.selected()
    }

    fn edit(&mut self, edit: PatternEdit) {
        self.edit_in(self.bank.selected_index(), edit);
    }

    fn edit_in(&mut self, pattern: u8, edit: PatternEdit) {
        let edit = BankEdit::Pattern { pattern, edit };
        if self.bank.apply(edit) {
            (self.send)(edit);
        }
    }

    /// Semitones from the row's note to `note`.
    fn offset_to(&self, pattern: u8, row: u8, note: u8) -> i8 {
        let row = self
            .bank
            .get(pattern)
            .and_then(|pattern| pattern.rows.get(usize::from(row)));
        let base = row.and_then(base_note).unwrap_or(note);
        note as i8 - base as i8
    }

    /// Clears the notes that start at the cursor, in the rows that the mode
    /// records into.
    fn clear_step(&mut self, cursor: RecordCursor) {
        let pattern = self.pattern();
        let mono = pattern.record == RecordMode::Mono;
        let steps: heapless::Vec<_, MAX_ROWS> = (0..pattern.rows.len())
            .filter(|&row| !mono || row == usize::from(cursor.row))
            .map(|row| (row, At::Cursor(cursor).place_in(pattern, row).step))
            .collect();
        for (row, step) in steps {
            self.clear(self.bank.selected_index(), row, usize::from(step));
        }
    }

    /// Clears the notes of the pattern, or of one of its rows.
    fn clear_all(&mut self, pattern: u8, only: Option<u8>) {
        let rows = self
            .bank
            .get(pattern)
            .map_or(0, |pattern| pattern.rows.len());
        for row in (0..rows).filter(|&row| only.is_none_or(|only| usize::from(only) == row)) {
            for step in 0..MAX_STEPS {
                self.clear(pattern, row, step);
            }
        }
    }

    fn clear(&mut self, pattern: u8, row: usize, step: usize) {
        let steps = self
            .bank
            .get(pattern)
            .and_then(|pattern| pattern.rows.get(row))
            .map_or(&[][..], PatternRow::note_steps);
        if steps.get(step).is_some_and(|step| step.on) {
            self.edit_in(
                pattern,
                PatternEdit::SetNoteStep {
                    row: row as u8,
                    step: step as u8,
                    value: NoteStep::default(),
                },
            );
        }
    }

    /// Writes a note whose key was released at `tick`.
    fn write_live(&mut self, key: &HeldKey, live: &LiveNote, tick: u64, on_grid: bool) {
        // After a new start the time that the key was held is not known.
        let steps = tick
            .checked_sub(live.tick)
            .map(|held| self.steps(live, held));
        self.write(key, live, steps.unwrap_or(1.0), on_grid);
    }

    /// Writes a note that lasts until the step of the next one, at `tick`.
    fn write_live_until_next(&mut self, key: &HeldKey, live: &LiveNote, tick: u64, on_grid: bool) {
        let steps = self.steps(live, tick.saturating_sub(live.tick));
        // The two steps are never further apart, wherever the keys fell.
        self.write(key, live, libm::ceilf(steps).max(1.0), on_grid);
    }

    fn steps(&self, live: &LiveNote, ticks: u64) -> f32 {
        let pattern = self.bank.get(live.pattern);
        pattern.map_or(1.0, |pattern| {
            ticks as f32 / ticks_of(pattern, usize::from(live.row)) as f32
        })
    }

    fn write(&mut self, key: &HeldKey, live: &LiveNote, steps: f32, on_grid: bool) {
        let value = NoteStep {
            on: true,
            slide: live.slide,
            velocity: key.velocity,
            pitch: self.offset_to(live.pattern, live.row, key.note),
            length: StepLength::from_steps(steps),
            offset: if on_grid {
                StepOffset::NONE
            } else {
                live.place.offset
            },
            ..NoteStep::default()
        };
        self.edit_in(
            live.pattern,
            PatternEdit::RecordNoteStep {
                row: live.row,
                step: live.place.step,
                value,
            },
        );
    }
}

fn base_note(row: &PatternRow) -> Option<u8> {
    match row.settings.kind {
        RowKind::Note { note, .. } => Some(note),
        RowKind::Gate | RowKind::Param(_) => None,
    }
}

fn is_in_reach(row: &PatternRow, note: u8) -> bool {
    base_note(row).is_some_and(|base| base.abs_diff(note) <= MAX_PITCH_OFFSET.unsigned_abs())
}

/// Whether no note of the row starts at `step` or lasts until it.
fn is_silent(row: &PatternRow, step: u8) -> bool {
    let step = usize::from(step);
    let steps = &row.note_steps()[..=step];
    let last = steps.iter().rposition(|step| step.on);
    last.is_none_or(|last| {
        let distance = step - last;
        distance > 0 && steps[last].length.steps() <= distance as f32
    })
}

/// Length of a step of a row, or of the first row of a pattern.
fn ticks_of(pattern: &Pattern, row: usize) -> u64 {
    let row = pattern.rows.get(row);
    let rate = row.map_or_else(|| first_row(pattern).rate, |row| row.settings.rate);
    rate.ticks()
}

/// The row that a note makes in a pattern without note rows: sixteenth notes for
/// the whole loop.
pub(super) fn first_row(pattern: &Pattern) -> RowSettings {
    RowSettings {
        step_count: pattern.repeat.length.min(MAX_STEPS as u16) as u8,
        ..RowSettings::default()
    }
}
#[cfg(test)]
mod tests {
    extern crate std;

    use std::{vec, vec::Vec};

    use crate::sequencer::{
        Direction, NoteValue, ParamSettings, PatternPlayer, Rate, RateFeel, RunMode, Swing,
        Transpose, player::RowMask,
    };

    use super::*;

    /// At 120 bpm a sixteenth note lasts 1000 frames.
    const SAMPLE_RATE: f32 = 8_000.0;
    const STEP: usize = 1_000;

    #[test]
    fn a_new_pitch_gets_a_row_with_the_settings_of_the_last_one() {
        let mut settings = RowSettings::for_note(36);
        settings.rate = Rate::new(NoteValue::Eighth, RateFeel::Straight);
        settings.step_count = 6;
        settings.muted = true;
        let mut take = Take::stopped(&[settings, RowSettings::for_param(ParamSettings::default())]);
        take.chord(&[36, 48]);
        let rows = &take.bank.selected().rows;
        assert_eq!(rows.len(), 3);
        let expected = RowSettings {
            kind: RowKind::note(48),
            muted: false,
            ..settings
        };
        assert_eq!(rows[2].settings, expected);
        assert_eq!(take.notes(0), [(0, 36)]);
        assert_eq!(take.notes(2), [(0, 48)]);
    }

    #[test]
    fn the_first_row_of_a_pattern_is_as_long_as_its_loop() {
        let mut take = Take::stopped(&[]);
        take.bank.selected_mut().repeat.length = 12;
        take.chord(&[50]);
        let settings = take.bank.selected().rows[0].settings;
        assert_eq!(settings.step_count, 12);
        assert_eq!(settings.rate, Rate::default());
        assert_eq!(settings.kind, RowKind::note(50));
    }

    #[test]
    fn a_stopped_pattern_fills_a_step_per_chord_with_rests_and_ties() {
        let mut take = Take::stopped(&[]);
        take.chord(&[60]);
        take.rest();
        take.chord(&[62]);
        take.tie();
        take.tie();
        take.chord(&[60]);
        assert_eq!(take.notes(0), [(0, 60), (5, 60)]);
        assert_eq!(take.notes(1), [(2, 62)]);
        let length = take.bank.selected().rows[1].note_steps()[2].length;
        assert_eq!(length.steps(), 3.0);
        assert_eq!(take.cursor.step, 6);
    }

    #[test]
    fn a_tie_after_the_cursor_moved_is_a_rest() {
        let mut take = Take::stopped(&[]);
        take.chord(&[60]);
        take.cursor.step = 5;
        take.tie();
        let step = take.bank.selected().rows[0].note_steps()[0];
        assert_eq!(step.length, StepLength::ONE);
        assert_eq!(take.cursor.step, 6);
    }

    #[test]
    fn a_tie_in_another_pattern_is_a_rest() {
        let mut take = Take::stopped(&[RowSettings::for_note(60)]);
        assert!(take.bank.apply(BankEdit::Duplicate { pattern: 0 }));
        take.chord(&[60]);
        let steps = |take: &Take, pattern: usize| {
            let row = &take.bank.patterns()[pattern].rows[0];
            row.note_steps()[0]
        };
        let before = steps(&take, 0);
        let other = PatternEdit::SetNoteStep {
            row: 0,
            step: 0,
            value: NoteStep { pitch: 3, ..before },
        };
        let edit = |edit| BankEdit::Pattern { pattern: 1, edit };
        assert!(take.bank.apply(edit(other)));
        let written = steps(&take, 1);
        let select = BankEdit::Select {
            pattern: 1,
            now: true,
        };
        assert!(take.bank.apply(select));
        take.tie();
        assert_eq!((steps(&take, 0), steps(&take, 1)), (before, written));
        assert_eq!(take.cursor.step, 2);

        // The other pattern now has the place of the one that was recorded.
        take.cursor.step = 1;
        take.recorder.left_at = take.cursor;
        assert!(take.bank.apply(BankEdit::Remove { pattern: 0 }));
        take.tie();
        assert_eq!(steps(&take, 0), written);
    }

    #[test]
    fn overlapping_keys_are_one_chord_and_the_cursor_goes_round() {
        let mut take = Take::stopped(&[RowSettings {
            step_count: 2,
            ..RowSettings::for_note(60)
        }]);
        take.press(60);
        take.press(64);
        take.release(60);
        assert_eq!(take.cursor.step, 0);
        take.press(67);
        take.release(64);
        take.release(67);
        assert_eq!(take.cursor.step, 1);
        assert_eq!(take.bank.selected().rows.len(), 3);
        take.chord(&[60]);
        assert_eq!(take.cursor.step, 0);
    }

    #[test]
    fn a_chord_takes_the_step_of_each_row_that_starts_with_the_cursor() {
        let slow = RowSettings {
            rate: Rate::new(NoteValue::Eighth, RateFeel::Straight),
            ..RowSettings::for_note(62)
        };
        let mut take = Take::stopped(&[RowSettings::for_note(60), slow]);
        take.cursor.step = 6;
        take.chord(&[60, 62]);
        assert_eq!(take.notes(0), [(6, 60)]);
        assert_eq!(take.notes(1), [(3, 62)]);
    }

    #[test]
    fn mono_plays_one_row_and_gives_an_empty_one_its_note() {
        let mut take = Take::stopped(&[RowSettings::for_note(60), RowSettings::for_note(70)]);
        take.bank.selected_mut().record = RecordMode::Mono;
        take.cursor.row = 1;
        take.chord(&[40]);
        take.chord(&[50, 43]);
        assert_eq!(take.notes(1), [(0, 40), (1, 43)]);
        assert_eq!(
            take.bank.selected().rows[1].settings.kind,
            RowKind::note(40)
        );
        assert_eq!(take.notes(0), []);
        take.chord(&[120]);
        assert!(take.recorder.take_lost_note());
        assert!(!take.recorder.take_lost_note());
        assert_eq!(take.cursor.step, 3);
    }

    #[test]
    fn a_chord_fills_the_rows_from_the_first() {
        let mut take = Take::stopped(&[]);
        take.bank.selected_mut().record = RecordMode::Chord;
        take.chord(&[67, 60, 64]);
        take.chord(&[59, 65]);
        take.tie();
        take.cursor.step = 2;
        take.chord(&[72]);
        assert_eq!(take.notes(0), [(0, 60), (1, 59)]);
        assert_eq!(take.notes(1), [(0, 64), (1, 65)]);
        // The first two rows still sound.
        assert_eq!(take.notes(2), [(0, 67), (2, 72)]);
    }

    #[test]
    fn a_full_pattern_puts_a_new_pitch_into_a_free_row() {
        let rows: Vec<_> = (0..MAX_ROWS as u8).map(RowSettings::for_note).collect();
        let mut take = Take::stopped(&rows);
        take.chord(&[0, 40]);
        assert_eq!(take.notes(0), [(0, 0)]);
        assert_eq!(take.notes(1), [(0, 40)]);
        take.chord(&[127]);
        assert!(take.recorder.take_lost_note());
        assert_eq!(take.bank.selected().rows.len(), MAX_ROWS);
    }

    #[test]
    fn replace_empties_each_step_that_it_fills() {
        for (replace, expected) in [(false, vec![(0, 60), (1, 60)]), (true, vec![])] {
            let mut take = Take::stopped(&[]);
            take.chord(&[60]);
            take.chord(&[60]);
            take.recorder.replace = replace;
            take.cursor.step = 0;
            take.chord(&[62]);
            take.rest();
            assert_eq!(take.notes(0), expected);
            assert_eq!(take.notes(1), [(0, 62)]);
        }
    }

    #[test]
    fn a_played_note_goes_to_the_nearest_step_with_its_offset_and_length() {
        let mut take = Take::playing(&[RowSettings::for_note(60)]);
        take.play(2 * STEP + STEP / 4);
        take.key(60, STEP / 2);
        take.play(STEP);
        take.key(60, 2 * STEP);
        let steps = take.bank.selected().rows[0].note_steps();
        assert_eq!(take.notes(0), [(2, 60), (4, 60)]);
        assert_close(steps[2].offset.percent(), 25.0);
        assert_close(steps[2].length.steps() * 100.0, 50.0);
        assert_close(steps[4].offset.percent(), -25.0);
        assert_close(steps[4].length.steps() * 100.0, 200.0);
        assert_eq!(steps[4].velocity, 100);
    }

    #[test]
    fn notes_can_go_on_the_grid() {
        let mut take = Take::playing(&[RowSettings::for_note(60)]);
        take.recorder.on_grid = true;
        take.play(STEP / 4);
        take.key(60, STEP / 2);
        let step = take.bank.selected().rows[0].note_steps()[0];
        assert!(step.on);
        assert_eq!(step.offset, StepOffset::NONE);
    }

    #[test]
    fn a_recorded_note_plays_again_only_in_the_next_pass() {
        let mut take = Take::playing(&[RowSettings {
            step_count: 4,
            ..RowSettings::for_note(60)
        }]);
        take.play(2 * STEP - STEP / 4);
        // Released before its step and, the second time, after it.
        assert!(take.key(60, STEP / 8).is_empty());
        assert!(take.play(2 * STEP).is_empty());
        let events = take.play(4 * STEP);
        assert_eq!(events.len(), 1);
        assert!(
            events[0].abs_diff(4 * STEP - STEP / 8 - 2 * STEP) <= 2,
            "{events:?}"
        );
    }

    #[test]
    fn the_end_of_the_loop_rounds_to_its_start() {
        let mut take = Take::playing(&[RowSettings::for_note(60)]);
        take.play(16 * STEP - STEP / 5);
        take.key(60, STEP);
        take.play(3 * STEP);
        take.key(72, STEP);
        assert_eq!(take.notes(0), [(0, 60)]);
        assert_eq!(take.notes(1), [(4, 72)]);
    }

    #[test]
    fn an_empty_pattern_plays_and_takes_its_first_row_in_time() {
        for length in [16, 5] {
            let mut take = Take::playing(&[]);
            take.edit(PatternEdit::SetLoop(crate::sequencer::PatternLoop {
                length,
                restart_rows: true,
            }));
            take.play((usize::from(length) + 3) * STEP + STEP / 5);
            take.key(60, STEP / 2);
            assert_eq!(take.notes(0), [(3, 60)]);
            // The rest of this step, and the steps to the next pass.
            let wait = usize::from(length) * STEP - STEP / 2;
            let events = take.play(wait + 5);
            assert_eq!(events.len(), 1, "{events:?}");
            assert!(events[0].abs_diff(wait) <= 5, "{events:?}");
        }
    }

    #[test]
    fn each_row_has_its_own_nearest_step() {
        let slow = RowSettings {
            rate: Rate::new(NoteValue::Quarter, RateFeel::Straight),
            ..RowSettings::for_note(61)
        };
        let backward = RowSettings {
            direction: Direction::Backward,
            ..RowSettings::for_note(62)
        };
        let swinging = RowSettings {
            swing: Swing::from_percent(75.0),
            ..RowSettings::for_note(63)
        };
        let mut take = Take::playing(&[RowSettings::for_note(60), slow, backward, swinging]);
        take.play(5 * STEP);
        for note in 60..64 {
            take.press(note);
        }
        take.play(STEP);
        for note in 60..64 {
            take.release(note);
        }
        assert_eq!(take.notes(0), [(5, 60)]);
        assert_eq!(take.notes(1), [(1, 61)]);
        assert_eq!(take.notes(2), [(10, 62)]);
        assert_eq!(take.notes(3), [(5, 63)]);
        let steps = take.bank.selected().rows[3].note_steps();
        assert_close(steps[5].offset.percent(), -100.0 / 3.0);
    }

    #[test]
    fn overlapping_keys_slide_in_mono() {
        let mut take = Take::playing(&[RowSettings::for_note(60)]);
        take.bank.selected_mut().record = RecordMode::Mono;
        take.key(60, STEP / 2);
        take.play(STEP / 2);
        take.press(62);
        take.play(2 * STEP - 100);
        take.press(64);
        take.play(50);
        take.release(62);
        take.play(STEP);
        take.release(64);
        assert_eq!(take.notes(0), [(0, 60), (1, 62), (3, 64)]);
        let steps = take.bank.selected().rows[0].note_steps();
        assert_eq!(
            [0, 1, 3].map(|step| steps[step].slide),
            [false, false, true]
        );
        assert_eq!(steps[1].length.steps(), 2.0);
    }

    #[test]
    fn replace_clears_the_pattern_once_while_it_plays() {
        for (mode, first_row) in [
            (RecordMode::RowPerNote, vec![]),
            (RecordMode::Mono, vec![(7, 60)]),
        ] {
            let mut take = Take::playing(&[RowSettings::for_note(60), RowSettings::for_note(61)]);
            let on = NoteStep {
                on: true,
                ..NoteStep::default()
            };
            for row in 0..2 {
                take.edit(PatternEdit::SetNoteStep {
                    row,
                    step: 7,
                    value: on,
                });
            }
            take.bank.selected_mut().record = mode;
            take.cursor.row = 1;
            take.recorder.replace = true;
            take.play(STEP);
            take.key(61, STEP);
            take.play(STEP);
            take.key(61, STEP);
            assert_eq!(take.notes(0), first_row);
            assert_eq!(take.notes(1), [(1, 61), (3, 61)]);
        }
    }

    #[test]
    fn keys_neither_run_nor_move_a_pattern_that_records() {
        let mut take = Take::playing(&[RowSettings::for_note(60)]);
        take.player.set_recording(&take.bank, false);
        take.edit(PatternEdit::SetKeys(crate::sequencer::KeySettings {
            run: RunMode::KeyStart { rewind: true },
            transpose: Transpose::Semitones,
        }));
        take.play(1);
        assert!(!take.player.is_running());
        assert!(take.player.takes_keys());
        take.player.set_recording(&take.bank, true);
        take.play(1);
        assert!(take.player.is_running());
        assert!(!take.player.takes_keys());
        take.player.set_recording(&take.bank, false);
        take.play(1);
        assert!(!take.player.is_running());
        assert!(take.player.takes_keys());
    }

    /// A recording with the player and the editor that a host connects.
    struct Take {
        player: PatternPlayer,
        /// The patterns of the player.
        played: PatternBank,
        /// The patterns of the editor.
        bank: PatternBank,
        recorder: PatternRecorder,
        cursor: RecordCursor,
    }

    impl Take {
        fn stopped(rows: &[RowSettings]) -> Self {
            let mut bank = PatternBank::default();
            for (row, &settings) in rows.iter().enumerate() {
                let row = row as u8;
                let edit = PatternEdit::InsertRow { row, settings };
                assert!(bank.selected_mut().apply(edit));
            }
            let mut player = PatternPlayer::new(SAMPLE_RATE, |time| time);
            player.set_tempo_bpm(120.0);
            assert_eq!(player.set_patterns(Some(&bank)), 0);
            player.set_recording(&bank, true);
            Self {
                player,
                played: bank.clone(),
                bank,
                recorder: PatternRecorder::default(),
                cursor: RecordCursor::default(),
            }
        }

        fn playing(rows: &[RowSettings]) -> Self {
            let mut take = Self::stopped(rows);
            assert_eq!(take.player.start(), 0);
            take
        }

        /// Plays `frames` frames and lists when notes start.
        fn play(&mut self, frames: usize) -> Vec<usize> {
            let mut starts = Vec::new();
            for frame in 0..frames {
                if self.player.is_switch_due() {
                    let _: RowMask = self.player.switch(&self.played);
                }
                let event = self.player.advance(&self.played);
                if event.is_some_and(|event| event.note_on != 0) {
                    starts.push(frame);
                }
            }
            starts
        }

        /// Holds a key for a number of frames.
        fn key(&mut self, note: u8, frames: usize) -> Vec<usize> {
            self.press(note);
            let starts = self.play(frames);
            self.release(note);
            starts
        }

        fn chord(&mut self, notes: &[u8]) {
            for &note in notes {
                self.press(note);
            }
            for &note in notes {
                self.release(note);
            }
        }

        fn press(&mut self, note: u8) {
            self.handle(KeyEvent::Press {
                note,
                velocity: 100,
                place: self.player.key_place(&self.played),
            });
        }

        fn release(&mut self, note: u8) {
            let tick = self.player.tick();
            self.handle(KeyEvent::Release { note, tick });
        }

        fn handle(&mut self, key: KeyEvent) {
            let mut edits = Vec::new();
            self.recorder
                .handle_key(key, &mut self.bank, &mut self.cursor, |edit| {
                    edits.push(edit);
                });
            for edit in edits {
                let _: RowMask = self.player.edit(&mut self.played, edit);
            }
        }

        fn rest(&mut self) {
            self.recorder.rest(&mut self.bank, &mut self.cursor, |_| {});
        }

        fn tie(&mut self) {
            self.recorder.tie(&mut self.bank, &mut self.cursor, |_| {});
        }

        fn edit(&mut self, edit: PatternEdit) {
            let edit = BankEdit::Pattern { pattern: 0, edit };
            assert!(self.bank.apply(edit));
            let _: RowMask = self.player.edit(&mut self.played, edit);
        }

        /// The steps of a row that are on, and their notes.
        fn notes(&self, row: usize) -> Vec<(usize, u8)> {
            let row = &self.bank.selected().rows[row];
            let base = base_note(row).unwrap();
            let steps = row.note_steps().iter().enumerate();
            let on = steps.filter(|(_, step)| step.on);
            on.map(|(index, step)| (index, step.note(base))).collect()
        }
    }

    fn assert_close(value: f32, expected: f32) {
        assert!((value - expected).abs() < 1.0, "{value} is not {expected}");
    }
}
