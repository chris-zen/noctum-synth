//! What a pattern holds, and the edits that change it.

use core::ptr::addr_of_mut;

use crate::{
    control::ModDestinationIndex,
    sequencer::{
        bank::place_after_move,
        name::{NamePart, PatternName},
        recorder::RecordMode,
        scale::{MIDDLE_C, Scale},
        timing::{Rate, Swing},
    },
};

/// Rows a pattern can have. Without the `large-patterns` feature a pattern has
/// room for what a Prophet Rev2 sequence needs: seven rows and 64 steps.
pub const MAX_ROWS: usize = if cfg!(feature = "large-patterns") {
    32
} else {
    8
};
/// Steps a row can have.
pub const MAX_STEPS: usize = if cfg!(feature = "large-patterns") {
    128
} else {
    64
};
/// Largest pitch offset of a step, in semitones up or down.
pub const MAX_PITCH_OFFSET: i8 = 64;
/// Most times a step plays its note.
pub const MAX_REPEATS: u8 = 8;
/// Longest pattern loop, in sixteenth notes.
pub const MAX_LOOP_LENGTH: u16 = 2048;

/// Rows that loop together.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pattern {
    pub rows: heapless::Vec<PatternRow, MAX_ROWS>,
    pub repeat: PatternLoop,
    pub keys: KeySettings,
    pub scale: ScaleSettings,
    /// Where recorded notes go.
    pub record: RecordMode,
    pub name: PatternName,
}

impl Pattern {
    /// Writes an empty pattern without a copy on the stack.
    ///
    /// # Safety
    ///
    /// `this` must be valid for writes. What was there is not dropped.
    pub(super) unsafe fn init_at(this: *mut Self) {
        // SAFETY: the pointers are to the fields of a place that the caller
        // made sure can be written. All six are.
        unsafe {
            addr_of_mut!((*this).rows).write(heapless::Vec::new());
            addr_of_mut!((*this).repeat).write(PatternLoop::default());
            addr_of_mut!((*this).keys).write(KeySettings::default());
            addr_of_mut!((*this).scale).write(ScaleSettings::default());
            addr_of_mut!((*this).record).write(RecordMode::default());
            addr_of_mut!((*this).name).write(PatternName::NONE);
        }
    }

    /// Makes it an empty pattern, in place.
    pub fn clear(&mut self) {
        self.rows.clear();
        self.repeat = PatternLoop::default();
        self.keys = KeySettings::default();
        self.scale = ScaleSettings::default();
        self.record = RecordMode::default();
        self.name = PatternName::NONE;
    }

    /// Whether nothing was changed in it, so that a file can leave it out.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
            && self.repeat == PatternLoop::default()
            && self.keys == KeySettings::default()
            && self.scale == ScaleSettings::default()
            && self.record == RecordMode::default()
            && self.name.is_empty()
    }

    /// Applies an edit, with its values brought into range. Returns whether
    /// there was a place for it.
    pub fn apply(&mut self, edit: PatternEdit) -> bool {
        match edit {
            PatternEdit::SetNoteStep { row, step, value }
            | PatternEdit::RecordNoteStep { row, step, value } => {
                let row = self.rows.get_mut(usize::from(row));
                let steps = row.map(PatternRow::note_steps_mut).unwrap_or_default();
                let Some(step) = steps.get_mut(usize::from(step)) else {
                    return false;
                };
                *step = value.bounded();
            }
            PatternEdit::SetParamStep { row, step, value } => {
                let row = self.rows.get_mut(usize::from(row));
                let steps = row.map(PatternRow::param_steps_mut).unwrap_or_default();
                let Some(step) = steps.get_mut(usize::from(step)) else {
                    return false;
                };
                *step = value.bounded();
            }
            PatternEdit::FillParamRow { row, value } => {
                let row = self.rows.get_mut(usize::from(row));
                let steps = row.map(PatternRow::param_steps_mut).unwrap_or_default();
                if steps.is_empty() {
                    return false;
                }
                steps.fill(value.bounded());
            }
            PatternEdit::SetRow { row, settings } => {
                let is_second_gate = settings.kind == RowKind::Gate
                    && self.gate_row().is_some_and(|gate| gate != usize::from(row));
                let row = self.rows.get_mut(usize::from(row));
                let Some(row) = row.filter(|_| !is_second_gate) else {
                    return false;
                };
                row.settings = settings.bounded();
                if !row.steps.fits(settings.kind) {
                    row.steps = RowSteps::new(settings.kind);
                }
            }
            PatternEdit::InsertRow { row, settings } => {
                let index = usize::from(row);
                let is_second_gate = settings.kind == RowKind::Gate && self.gate_row().is_some();
                if index > self.rows.len() || self.rows.is_full() || is_second_gate {
                    return false;
                }
                let others = self.rows.iter_mut().map(|row| &mut row.settings);
                follow_rows(others, |target| target.after_insertion(index));
                let _ = self.rows.insert(index, PatternRow::new(settings.bounded()));
            }
            PatternEdit::RemoveRow { row } => {
                let index = usize::from(row);
                if index >= self.rows.len() {
                    return false;
                }
                self.rows.remove(index);
                let others = self.rows.iter_mut().map(|row| &mut row.settings);
                follow_rows(others, |target| target.after_removal(index));
            }
            PatternEdit::MoveRow { row, to } => {
                let (from, place) = (usize::from(row), usize::from(to));
                if from.max(place) >= self.rows.len() {
                    return false;
                }
                move_item(&mut self.rows, from, place);
                let rows = self.rows.iter_mut().map(|row| &mut row.settings);
                follow_rows(rows, |target| target.after_move(row, to));
            }
            PatternEdit::SetLoop(repeat) => self.repeat = repeat.bounded(),
            PatternEdit::SetKeys(keys) => self.keys = keys,
            PatternEdit::SetScale(scale) => self.scale = scale.bounded(),
            PatternEdit::SetRecordMode(record) => self.record = record,
            PatternEdit::SetNamePart(part) => return self.name.set_part(part),
        }
        true
    }

    /// The row that plays the held keys. A pattern has at most one.
    pub fn gate_row(&self) -> Option<usize> {
        let mut rows = self.rows.iter();
        rows.position(|row| row.settings.kind == RowKind::Gate)
    }

    /// Brings every value into range, for a pattern from outside.
    pub fn validate(&mut self) {
        self.validate_settings();
        for row in &mut self.rows {
            row.steps.validate();
        }
    }

    /// Brings all but the steps into range. It is quick, and enough to play the
    /// pattern: a player bounds each step as it plays it.
    pub fn validate_settings(&mut self) {
        self.repeat = self.repeat.bounded();
        self.scale = self.scale.bounded();
        let gate = self.gate_row();
        for (index, row) in self.rows.iter_mut().enumerate() {
            row.settings = row.settings.bounded();
            if row.settings.kind == RowKind::Gate && gate != Some(index) {
                row.settings.kind = RowKind::default();
                row.settings.muted = true;
            }
        }
    }

    /// Calls `f` with edits that turn this pattern into `target`, in order.
    pub fn edits_to(&self, target: &Self, mut f: impl FnMut(PatternEdit)) {
        if self.repeat != target.repeat {
            f(PatternEdit::SetLoop(target.repeat));
        }
        if self.keys != target.keys {
            f(PatternEdit::SetKeys(target.keys));
        }
        if self.scale != target.scale {
            f(PatternEdit::SetScale(target.scale));
        }
        if self.record != target.record {
            f(PatternEdit::SetRecordMode(target.record));
        }
        for (old, new) in self.name.parts().zip(target.name.parts()) {
            if old != new {
                f(PatternEdit::SetNamePart(new));
            }
        }
        // The rows that differ lie between those that both patterns start and
        // end with.
        let shorter = self.rows.len().min(target.rows.len());
        let start = (0..shorter)
            .take_while(|&index| self.rows[index].is_like(&target.rows[index]))
            .count();
        let end = (0..shorter - start)
            .take_while(|&index| {
                self.rows[self.rows.len() - 1 - index]
                    .is_like(&target.rows[target.rows.len() - 1 - index])
            })
            .count();
        let old = &self.rows[start..self.rows.len() - end];
        let new = &target.rows[start..target.rows.len() - end];
        // What the edits so far make of the rows' settings.
        let mut settings: heapless::Vec<_, MAX_ROWS> =
            self.rows.iter().map(|row| row.settings).collect();
        // A row that moved would otherwise take an edit for every step.
        let moved = moved_row(old, new);
        if let Some((from, to)) = moved {
            let (from, to) = (start + from, start + to);
            let (row, place) = (from as u8, to as u8);
            move_item(&mut settings, from, to);
            follow_rows(settings.iter_mut(), |target| target.after_move(row, place));
            f(PatternEdit::MoveRow { row, to: place });
        }
        let (old, new) = if moved.is_some() {
            (&[][..], &[][..])
        } else {
            (old, new)
        };
        for row in (start + new.len()..start + old.len()).rev() {
            settings.remove(row);
            follow_rows(settings.iter_mut(), |target| target.after_removal(row));
            f(PatternEdit::RemoveRow { row: row as u8 });
        }
        // Another gate row can come only after the old one is gone.
        let gate = settings
            .iter()
            .position(|row| row.kind == RowKind::Gate)
            .filter(|&gate| {
                target.rows.get(gate).map(|row| row.settings.kind) != Some(RowKind::Gate)
            });
        if let Some(gate) = gate {
            settings[gate].kind = RowKind::default();
            f(PatternEdit::SetRow {
                row: gate as u8,
                settings: settings[gate],
            });
        }
        for (index, row) in new.iter().enumerate() {
            let place = start + index;
            if place >= start + old.len() {
                follow_rows(settings.iter_mut(), |target| target.after_insertion(place));
                let _ = settings.insert(place, row.settings);
                f(PatternEdit::InsertRow {
                    row: place as u8,
                    settings: row.settings,
                });
            } else if settings[place] != row.settings {
                settings[place] = row.settings;
                f(PatternEdit::SetRow {
                    row: place as u8,
                    settings: row.settings,
                });
            }
            let before = old.get(index).map(|row| &row.steps);
            row.steps.edits_from(place as u8, before, &mut f);
        }
        // Where the glide times that rows change are now.
        for (row, (settings, target)) in settings.iter().zip(&target.rows).enumerate() {
            if *settings != target.settings {
                f(PatternEdit::SetRow {
                    row: row as u8,
                    settings: target.settings,
                });
            }
        }
    }
}

/// Moves an item to another place. Those between make room.
///
/// It swaps neighbours, as rotating a slice of rows takes 1.7 KB more code.
pub(super) fn move_item<T>(items: &mut [T], from: usize, to: usize) {
    for place in from..to {
        items.swap(place, place + 1);
    }
    for place in (to..from).rev() {
        items.swap(place, place + 1);
    }
}

/// The row of `old` that was moved to make `new`, and where it went, if that is
/// all that changed.
fn moved_row(old: &[PatternRow], new: &[PatternRow]) -> Option<(usize, usize)> {
    let last = old.len().checked_sub(1).filter(|&last| last > 0)?;
    let alike = |old: &[PatternRow], new: &[PatternRow]| {
        old.iter().zip(new).all(|(old, new)| old.is_like(new))
    };
    if old.len() != new.len() {
        None
    } else if old[0].is_like(&new[last]) && alike(&old[1..], new) {
        Some((0, last))
    } else if old[last].is_like(&new[0]) && alike(old, &new[1..]) {
        Some((last, 0))
    } else {
        None
    }
}

/// Changes the rows' targets with `change`.
fn follow_rows<'a>(
    settings: impl Iterator<Item = &'a mut RowSettings>,
    change: impl Fn(ParamTarget) -> ParamTarget,
) {
    for settings in settings {
        if let RowKind::Param(param) = &mut settings.kind {
            param.target = change(param.target);
        }
    }
}

/// How a pattern repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatternLoop {
    /// Length in sixteenth notes, whatever the rates of the rows.
    pub length: u16,
    /// Whether every row goes back to its start when the loop ends. Off, the
    /// rows run free.
    pub restart_rows: bool,
}

impl PatternLoop {
    fn bounded(self) -> Self {
        Self {
            length: self.length.clamp(1, MAX_LOOP_LENGTH),
            ..self
        }
    }
}

impl Default for PatternLoop {
    fn default() -> Self {
        Self {
            length: 16,
            restart_rows: true,
        }
    }
}

/// What played keys do to a pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeySettings {
    pub run: RunMode,
    pub transpose: Transpose,
}

/// What makes a pattern play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RunMode {
    /// The transport starts and stops it.
    #[default]
    Free,
    /// It plays while a key is held, with or without the transport.
    KeyStart {
        /// Every new key goes back to the first step. Off, the first key goes on
        /// with the next step, and others change nothing.
        rewind: bool,
    },
    /// Each key plays the next step of every row. Rates, offsets and the loop
    /// do not matter. Starting the transport goes back to the first step.
    KeyStep,
}

/// Whether keys move the notes of a pattern. They then do not sound themselves.
/// [`MIDDLE_C`] is no change, and the last key counts until the next one.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Transpose {
    #[default]
    Off,
    /// By semitones, or by notes of the pattern's scale if it has one.
    On,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScaleSettings {
    /// Notes play as the nearest one of it, and keys transpose by its notes. The
    /// steps stay as they are. None leaves all twelve.
    pub scale: Option<Scale>,
}

impl ScaleSettings {
    /// The note that plays for `note` after `key` was pressed.
    pub fn played_note(&self, note: u8, transpose: Transpose, key: u8) -> u8 {
        let scale = self.scale;
        let moved = match (transpose, scale) {
            (Transpose::Off, _) => note,
            (Transpose::On, Some(scale)) => scale.transpose(note, key),
            (Transpose::On, None) => {
                let moved = i16::from(note) + i16::from(key) - i16::from(MIDDLE_C);
                moved.clamp(0, 127) as u8
            }
        };
        scale.map_or(moved, |scale| scale.nearest(moved))
    }

    fn bounded(self) -> Self {
        Self {
            scale: self.scale.map(Scale::bounded),
        }
    }
}

/// A row that plays one note at a time, or that moves a parameter.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternRow {
    pub settings: RowSettings,
    /// Of the kind that `settings.kind` names, or the row does nothing. The
    /// steps past `settings.step_count` do not play but are kept.
    pub steps: RowSteps,
}

impl PatternRow {
    pub fn new(settings: RowSettings) -> Self {
        Self {
            settings,
            steps: RowSteps::new(settings.kind),
        }
    }

    /// The steps of a note row or a gate row, or none.
    pub fn note_steps(&self) -> &[NoteStep] {
        match &self.steps {
            RowSteps::Notes(steps) => steps,
            RowSteps::Params(_) => &[],
        }
    }

    pub fn note_steps_mut(&mut self) -> &mut [NoteStep] {
        match &mut self.steps {
            RowSteps::Notes(steps) => steps,
            RowSteps::Params(_) => &mut [],
        }
    }

    /// The steps of a parameter row, or none.
    pub fn param_steps(&self) -> &[ParamStep] {
        match &self.steps {
            RowSteps::Params(steps) => steps,
            RowSteps::Notes(_) => &[],
        }
    }

    pub fn param_steps_mut(&mut self) -> &mut [ParamStep] {
        match &mut self.steps {
            RowSteps::Params(steps) => steps,
            RowSteps::Notes(_) => &mut [],
        }
    }

    /// Whether the rows are the same but for the place of the row whose glide
    /// time they change.
    fn is_like(&self, other: &Self) -> bool {
        let settings = |row: &Self| {
            let mut settings = row.settings;
            if let RowKind::Param(param) = &mut settings.kind
                && let ParamTarget::GlideTime { row } = &mut param.target
            {
                *row = 0;
            }
            settings
        };
        settings(self) == settings(other) && self.steps == other.steps
    }
}

/// The steps of a row, by its kind.
#[derive(Debug, Clone, PartialEq)]
pub enum RowSteps {
    Notes([NoteStep; MAX_STEPS]),
    Params([ParamStep; MAX_STEPS]),
}

impl RowSteps {
    fn new(kind: RowKind) -> Self {
        match kind {
            RowKind::Note { .. } | RowKind::Gate => Self::Notes([NoteStep::default(); MAX_STEPS]),
            RowKind::Param(_) => Self::Params([ParamStep::default(); MAX_STEPS]),
        }
    }

    fn fits(&self, kind: RowKind) -> bool {
        matches!(
            (self, kind),
            (Self::Notes(_), RowKind::Note { .. } | RowKind::Gate)
                | (Self::Params(_), RowKind::Param(_))
        )
    }

    fn validate(&mut self) {
        match self {
            Self::Notes(steps) => steps.iter_mut().for_each(|step| *step = step.bounded()),
            Self::Params(steps) => steps.iter_mut().for_each(|step| *step = step.bounded()),
        }
    }

    /// Calls `f` with the edits that turn the steps of row `row` into these.
    /// Without `before`, or if it is of another kind, they are untouched ones.
    fn edits_from(&self, row: u8, before: Option<&Self>, f: &mut impl FnMut(PatternEdit)) {
        match self {
            Self::Notes(steps) => {
                let before = match before {
                    Some(Self::Notes(before)) => Some(before),
                    _ => None,
                };
                for_each_change(before, steps, |step, value| {
                    f(PatternEdit::SetNoteStep { row, step, value });
                });
            }
            Self::Params(steps) => {
                let before = match before {
                    Some(Self::Params(before)) => Some(before),
                    _ => None,
                };
                for_each_change(before, steps, |step, value| {
                    f(PatternEdit::SetParamStep { row, step, value });
                });
            }
        }
    }
}

fn for_each_change<T: Copy + Default + PartialEq>(
    before: Option<&[T; MAX_STEPS]>,
    after: &[T; MAX_STEPS],
    mut f: impl FnMut(u8, T),
) {
    for (index, value) in after.iter().enumerate() {
        if before.map_or(T::default(), |before| before[index]) != *value {
            f(index as u8, *value);
        }
    }
}

/// What a row is, apart from its steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowSettings {
    pub kind: RowKind,
    pub step_count: u8,
    pub rate: Rate,
    pub direction: Direction,
    pub swing: Swing,
    /// A muted row is silent, or leaves its parameter alone, but its position
    /// keeps moving.
    pub muted: bool,
}

impl RowSettings {
    /// The settings of an untouched note row for a MIDI note.
    pub fn for_note(note: u8) -> Self {
        Self {
            kind: RowKind::note(note),
            ..Self::default()
        }
    }

    /// As [`Self::for_note`], for a note that is a drum: neither keys nor the scale change
    /// it.
    pub fn for_drum(note: u8) -> Self {
        Self {
            kind: RowKind::Note { note, fixed: true },
            ..Self::default()
        }
    }

    pub fn for_param(param: ParamSettings) -> Self {
        Self {
            kind: RowKind::Param(param),
            ..Self::default()
        }
    }

    /// What a parameter row does.
    pub fn param(&self) -> Option<ParamSettings> {
        match self.kind {
            RowKind::Param(param) => Some(param),
            RowKind::Note { .. } | RowKind::Gate => None,
        }
    }

    fn bounded(self) -> Self {
        Self {
            kind: match self.kind {
                RowKind::Note { note, fixed } => RowKind::Note {
                    note: note.min(127),
                    fixed,
                },
                RowKind::Gate => RowKind::Gate,
                RowKind::Param(param) => RowKind::Param(param.bounded()),
            },
            step_count: self.step_count.clamp(1, MAX_STEPS as u8),
            swing: self.swing.bounded(),
            ..self
        }
    }
}

impl Default for RowSettings {
    fn default() -> Self {
        Self {
            kind: RowKind::default(),
            step_count: 16,
            rate: Rate::default(),
            direction: Direction::default(),
            swing: Swing::default(),
            muted: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    /// Plays one note at a time.
    Note {
        /// The MIDI note a step plays without a pitch offset.
        note: u8,
        /// Neither keys nor the scale change its notes, as for drums.
        fixed: bool,
    },
    /// Plays all held keys together, which sound only through it. The velocity
    /// of a step scales theirs, and its pitch moves them all.
    Gate,
    /// Moves a parameter up and down from its own value.
    Param(ParamSettings),
}

impl RowKind {
    pub const fn note(note: u8) -> Self {
        Self::Note { note, fixed: false }
    }
}

impl Default for RowKind {
    fn default() -> Self {
        Self::note(MIDDLE_C)
    }
}

/// What a parameter row does with the values of its steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParamSettings {
    pub target: ParamTarget,
    /// Scales the values.
    pub amount: Percent,
    /// How long a step that glides takes, on the instrument's own curve. 0 %
    /// or less is no time.
    pub glide: Percent,
}

impl ParamSettings {
    fn bounded(self) -> Self {
        Self {
            target: self.target,
            amount: self.amount.bounded(),
            glide: self.glide.bounded().max(Percent::ZERO),
        }
    }
}

impl Default for ParamSettings {
    fn default() -> Self {
        Self {
            target: ParamTarget::Off,
            amount: Percent::MAX,
            glide: Percent::ZERO,
        }
    }
}

/// What a parameter row moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ParamTarget {
    /// Nothing. The row can still be a modulation source.
    #[default]
    Off,
    /// A destination from the instrument's own list.
    Destination(ModDestinationIndex),
    /// The glide time of a parameter row, from 0. It follows that row when
    /// others come, go and move.
    GlideTime { row: u8 },
}

impl ParamTarget {
    fn after_insertion(self, inserted: usize) -> Self {
        match self {
            Self::GlideTime { row } if usize::from(row) >= inserted => Self::GlideTime {
                row: row.saturating_add(1),
            },
            target => target,
        }
    }

    fn after_removal(self, removed: usize) -> Self {
        match self {
            Self::GlideTime { row } if usize::from(row) == removed => Self::Off,
            Self::GlideTime { row } if usize::from(row) > removed => {
                Self::GlideTime { row: row - 1 }
            }
            target => target,
        }
    }

    fn after_move(self, from: u8, to: u8) -> Self {
        match self {
            Self::GlideTime { row } => Self::GlideTime {
                row: place_after_move(row, from, to),
            },
            target => target,
        }
    }
}

/// The order in which a row plays its steps.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Direction {
    #[default]
    Forward,
    Backward,
    /// Up and down again. The first and the last step play once per turn.
    BackAndForth,
    /// Any step.
    Random,
    /// The step before or after, wrapping at the ends.
    RandomWalk,
}

impl Direction {
    pub const ALL: [Self; 5] = [
        Self::Forward,
        Self::Backward,
        Self::BackAndForth,
        Self::Random,
        Self::RandomWalk,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Forward => "Forward",
            Self::Backward => "Backward",
            Self::BackAndForth => "Back and forth",
            Self::Random => "Random",
            Self::RandomWalk => "Random walk",
        }
    }
}

/// A step of a note row or a gate row. The values are kept while the step is off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoteStep {
    pub on: bool,
    /// The row's note moves to this step's pitch without a new attack, if it
    /// still sounds when the step starts. If not, the step starts a note.
    pub slide: bool,
    /// 1 to 127.
    pub velocity: u8,
    /// Semitones from the row's note.
    pub pitch: i8,
    /// How long the note lasts, unless the row's next note cuts it.
    pub length: StepLength,
    pub offset: StepOffset,
    /// How many times the note plays, evenly spread over the step: 1 to
    /// [`MAX_REPEATS`]. A length up to one step is a share of each of these
    /// parts. A longer one holds the last note.
    pub repeats: u8,
    /// Percent, -100 to 100. Repeats fade out below 0 and fade in above it. The
    /// loudest one has the step's velocity.
    pub ramp: i8,
    /// How often the step plays, in percent. When it does not, a note that
    /// sounds goes on.
    pub chance: u8,
}

impl NoteStep {
    /// Velocity of repeat `repeat`, counted from 0.
    pub fn velocity_of(&self, repeat: u8) -> u8 {
        let last = i32::from(self.repeats) - 1;
        if last < 1 {
            return self.velocity;
        }
        // How far the repeat is from the loudest one.
        let distance = if self.ramp < 0 {
            i32::from(repeat)
        } else {
            last - i32::from(repeat)
        };
        let velocity = i32::from(self.velocity);
        let quieter = velocity * i32::from(self.ramp).abs() * distance / (100 * last);
        (velocity - quieter).clamp(1, 127) as u8
    }

    /// The MIDI note that the step plays in a row for `note`, at the end of the
    /// range if the offset leads outside it.
    pub fn note(&self, note: u8) -> u8 {
        (i16::from(note) + i16::from(self.pitch)).clamp(0, 127) as u8
    }

    pub(crate) fn bounded(self) -> Self {
        Self {
            velocity: self.velocity.clamp(1, 127),
            pitch: self.pitch.clamp(-MAX_PITCH_OFFSET, MAX_PITCH_OFFSET),
            length: self.length.bounded(),
            offset: self.offset.bounded(),
            repeats: self.repeats.clamp(1, MAX_REPEATS),
            ramp: self.ramp.clamp(-100, 100),
            chance: self.chance.min(100),
            ..self
        }
    }
}

impl Default for NoteStep {
    fn default() -> Self {
        Self {
            on: false,
            slide: false,
            velocity: 100,
            pitch: 0,
            length: StepLength::ONE,
            offset: StepOffset::NONE,
            repeats: 1,
            ramp: 0,
            chance: 100,
        }
    }
}

/// A step of a parameter row. The value is kept while the step is off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParamStep {
    /// A step that is off holds the value before.
    pub on: bool,
    /// Moves to the value over the row's glide time instead of at once.
    pub glide: bool,
    pub value: Percent,
    /// How often the step plays, in percent. When it does not, it is like one
    /// that is off.
    pub chance: u8,
}

impl ParamStep {
    pub(crate) fn bounded(self) -> Self {
        Self {
            value: self.value.bounded(),
            chance: self.chance.min(100),
            ..self
        }
    }
}

impl Default for ParamStep {
    fn default() -> Self {
        Self {
            on: false,
            glide: false,
            value: Percent::ZERO,
            chance: 100,
        }
    }
}

/// A share of a range, from -100 to 100 %, in steps of 0.008 %: whole percents
/// and 125ths of the range are exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Percent(i16);

impl Percent {
    const UNITS: i16 = 12_500;
    pub const ZERO: Self = Self(0);
    pub const MAX: Self = Self(Self::UNITS);
    pub const MIN: Self = Self(-Self::UNITS);

    /// The nearest one in range. NaN gives 0 %.
    pub fn from_percent(percent: f32) -> Self {
        Self(libm::roundf(percent * f32::from(Self::UNITS) / 100.0) as i16).bounded()
    }

    pub fn percent(self) -> f32 {
        self.share() * 100.0
    }

    /// From -1 to 1.
    pub fn share(self) -> f32 {
        f32::from(self.0) / f32::from(Self::UNITS)
    }

    fn bounded(self) -> Self {
        self.clamp(Self::MIN, Self::MAX)
    }
}

/// How early or late a step plays: up to half the way to the step before or
/// after, in 254ths of it. Steps therefore never change places.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, PartialOrd, Ord)]
pub struct StepOffset(i8);

impl StepOffset {
    const UNITS: i32 = 254;
    pub const NONE: Self = Self(0);
    /// Half a step late.
    pub const MAX: Self = Self(127);
    /// Half a step early.
    pub const MIN: Self = Self(-127);

    /// The nearest offset to `percent` of a step, in range. NaN gives none.
    pub fn from_percent(percent: f32) -> Self {
        Self(libm::roundf(percent * Self::UNITS as f32 / 100.0) as i8).bounded()
    }

    pub fn percent(self) -> f32 {
        f32::from(self.0) * 100.0 / Self::UNITS as f32
    }

    /// `tick` moved by the offset, between two neighbours that are `before` and
    /// `after` ticks away.
    pub(super) fn apply(self, tick: u64, before: u64, after: u64) -> u64 {
        let share = |ticks: u64| ticks * u64::from(self.0.unsigned_abs()) / Self::UNITS as u64;
        if self.0 < 0 {
            tick - share(before)
        } else {
            tick + share(after)
        }
    }

    fn bounded(self) -> Self {
        self.max(Self::MIN)
    }
}

/// A length in steps of the row, in 256ths of a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct StepLength(u16);

impl StepLength {
    const UNITS: u16 = 256;
    /// Long enough that a note never ends in the audio frame it starts in.
    pub const MIN: Self = Self(Self::UNITS / 16);
    pub const HALF: Self = Self(Self::UNITS / 2);
    pub const ONE: Self = Self(Self::UNITS);
    /// The longest row.
    pub const MAX: Self = Self(MAX_STEPS as u16 * Self::UNITS);

    /// The nearest length to `steps`, in range. NaN gives the shortest.
    pub fn from_steps(steps: f32) -> Self {
        Self(libm::roundf(steps * f32::from(Self::UNITS)) as u16).bounded()
    }

    pub fn steps(self) -> f32 {
        f32::from(self.0) / f32::from(Self::UNITS)
    }

    /// Whole steps, and the rest in 256ths.
    pub(super) const fn split(self) -> (u32, u32) {
        ((self.0 / Self::UNITS) as u32, (self.0 % Self::UNITS) as u32)
    }

    fn bounded(self) -> Self {
        self.clamp(Self::MIN, Self::MAX)
    }
}

/// A small change to a pattern. Rows and steps count from 0. A step of the kind
/// that its row does not have is ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternEdit {
    SetNoteStep {
        row: u8,
        step: u8,
        value: NoteStep,
    },
    /// As `SetNoteStep`, for a note that a key just played. The step does not
    /// play it again right away.
    RecordNoteStep {
        row: u8,
        step: u8,
        value: NoteStep,
    },
    SetParamStep {
        row: u8,
        step: u8,
        value: ParamStep,
    },
    /// Sets all steps that a parameter row can have.
    FillParamRow {
        row: u8,
        value: ParamStep,
    },
    /// A row of another kind also gets new steps.
    SetRow {
        row: u8,
        settings: RowSettings,
    },
    /// Puts an empty row before row `row`, or after the last one.
    InsertRow {
        row: u8,
        settings: RowSettings,
    },
    RemoveRow {
        row: u8,
    },
    /// Takes a row to place `to`. It plays on.
    MoveRow {
        row: u8,
        to: u8,
    },
    SetLoop(PatternLoop),
    SetKeys(KeySettings),
    SetScale(ScaleSettings),
    SetRecordMode(RecordMode),
    SetNamePart(NamePart),
}

#[cfg(test)]
mod tests {
    use crate::sequencer::ScaleKind;

    use super::*;

    #[test]
    fn keys_transpose_by_notes_of_the_scale_if_there_is_one() {
        let scale = Some(Scale {
            root: 0,
            kind: ScaleKind::Major,
        });
        let played = |scale: Option<Scale>, transpose, key| {
            let settings = ScaleSettings { scale };
            [60, 64, 67].map(|note| settings.played_note(note, transpose, key))
        };
        assert_eq!(played(None, Transpose::On, 62), [62, 66, 69]);
        assert_eq!(played(scale, Transpose::On, 62), [62, 65, 69]);
        assert_eq!(played(scale, Transpose::Off, 62), [60, 64, 67]);
    }

    #[test]
    fn an_edit_without_a_place_changes_nothing() {
        let mut pattern = pattern(&[40, 50]);
        let before = pattern.clone();
        let settings = RowSettings::default();
        for edit in [
            PatternEdit::SetNoteStep {
                row: 2,
                step: 0,
                value: NoteStep::default(),
            },
            PatternEdit::SetNoteStep {
                row: 0,
                step: MAX_STEPS as u8,
                value: NoteStep::default(),
            },
            PatternEdit::SetRow { row: 2, settings },
            PatternEdit::InsertRow { row: 3, settings },
            PatternEdit::RemoveRow { row: 2 },
        ] {
            assert!(!pattern.apply(edit), "{edit:?}");
            assert_eq!(pattern, before);
        }
    }

    #[test]
    fn a_full_pattern_takes_no_more_rows() {
        let mut pattern = pattern(&[60; MAX_ROWS]);
        let settings = RowSettings::default();
        assert!(!pattern.apply(PatternEdit::InsertRow { row: 0, settings }));
        assert_eq!(pattern.rows.len(), MAX_ROWS);
    }

    #[test]
    fn values_are_brought_into_range() {
        let mut pattern = pattern(&[60]);
        pattern.apply(PatternEdit::SetNoteStep {
            row: 0,
            step: 0,
            value: NoteStep {
                on: true,
                velocity: 0,
                pitch: -128,
                length: StepLength(0),
                offset: StepOffset(-128),
                repeats: 0,
                ramp: 127,
                chance: 255,
                ..NoteStep::default()
            },
        });
        assert_eq!(
            pattern.rows[0].note_steps()[0],
            NoteStep {
                on: true,
                velocity: 1,
                pitch: -64,
                length: StepLength::MIN,
                offset: StepOffset::MIN,
                repeats: 1,
                ramp: 100,
                chance: 100,
                ..NoteStep::default()
            }
        );
        pattern.apply(PatternEdit::SetRow {
            row: 0,
            settings: RowSettings {
                step_count: 0,
                ..RowSettings::for_note(200)
            },
        });
        assert_eq!(pattern.rows[0].settings.kind, RowKind::note(127));
        assert_eq!(pattern.rows[0].settings.step_count, 1);
        pattern.apply(PatternEdit::SetLoop(PatternLoop {
            length: 0,
            restart_rows: false,
        }));
        assert_eq!(pattern.repeat.length, 1);
    }

    #[test]
    fn lengths_survive_the_way_through_steps() {
        for length in [StepLength::MIN, StepLength::ONE, StepLength::MAX] {
            assert_eq!(StepLength::from_steps(length.steps()), length);
        }
        assert_eq!(StepLength::from_steps(f32::NAN), StepLength::MIN);
        assert_eq!(StepLength::from_steps(f32::INFINITY), StepLength::MAX);
        assert_eq!(StepLength::from_steps(-1.0), StepLength::MIN);
    }

    #[test]
    fn offsets_reach_half_way_to_both_neighbours() {
        for offset in [StepOffset::MIN, StepOffset::NONE, StepOffset::MAX] {
            assert_eq!(StepOffset::from_percent(offset.percent()), offset);
        }
        assert_eq!(StepOffset::from_percent(f32::NAN), StepOffset::NONE);
        assert_eq!(StepOffset::from_percent(-1e9), StepOffset::MIN);
        assert_eq!(StepOffset::MIN.apply(1_000, 600, 400), 700);
        assert_eq!(StepOffset::MAX.apply(1_000, 600, 400), 1_200);
        assert_eq!(StepOffset::MIN.apply(0, 0, 400), 0);
    }

    #[test]
    fn a_ramp_makes_the_repeats_quieter_than_the_step() {
        let velocities = |repeats, ramp| {
            let step = NoteStep {
                repeats,
                ramp,
                ..NoteStep::default()
            };
            [0, 1, 2].map(|repeat| step.velocity_of(repeat))
        };
        assert_eq!(velocities(3, 0), [100, 100, 100]);
        assert_eq!(velocities(3, -50), [100, 75, 50]);
        assert_eq!(velocities(3, 100), [1, 50, 100]);
        assert_eq!(velocities(1, -100)[0], 100);
    }

    #[test]
    fn edits_lead_from_any_pattern_to_any_other() {
        let mut edited = pattern(&[40, 50, 60]);
        edited.repeat.length = 32;
        edited.record = RecordMode::Chord;
        edited.rows[1].settings.muted = true;
        edited.rows[1].note_steps_mut()[3].on = true;
        let patterns = [
            Pattern::default(),
            pattern(&[40]),
            pattern(&[40, 50, 60]),
            pattern(&[40, 60]),
            pattern(&[50, 40, 60, 40]),
            edited,
            with_params(&[2, 0]),
            with_params(&[1, 1]),
            with_params(&[3, 2, 1, 0]),
            with_params(&[2]),
            pattern(&[60, 40, 50]),
            pattern(&[50, 60, 40]),
            with_gate(&[40, 50], 0),
            Pattern {
                name: PatternName::new("Bass"),
                ..pattern(&[40])
            },
            with_gate(&[40, 50], 2),
            with_gate(&[], 0),
        ];
        for from in &patterns {
            for to in &patterns {
                let mut result = from.clone();
                from.edits_to(to, |edit| assert!(result.apply(edit)));
                assert_eq!(&result, to);
            }
        }
    }

    #[test]
    fn a_pattern_has_one_gate_row() {
        let mut pattern = with_gate(&[40], 1);
        let before = pattern.clone();
        let settings = RowSettings {
            kind: RowKind::Gate,
            ..RowSettings::default()
        };
        assert!(!pattern.apply(PatternEdit::InsertRow { row: 0, settings }));
        assert!(!pattern.apply(PatternEdit::SetRow { row: 0, settings }));
        assert_eq!(pattern, before);
        assert!(pattern.apply(PatternEdit::SetRow { row: 1, settings }));

        pattern.rows[0].settings.kind = RowKind::Gate;
        pattern.validate();
        assert_eq!(pattern.gate_row(), Some(0));
        assert!(pattern.rows[1].settings.muted);
        assert_eq!(pattern.rows[1].settings.kind, RowKind::default());
    }

    #[test]
    fn a_removed_row_in_the_middle_is_one_edit() {
        let mut edits = 0;
        pattern(&[40, 50, 60]).edits_to(&pattern(&[40, 60]), |edit| {
            assert_eq!(edit, PatternEdit::RemoveRow { row: 1 });
            edits += 1;
        });
        assert_eq!(edits, 1);
    }

    #[test]
    fn a_moved_row_is_one_edit() {
        let mut before = with_params(&[2, 1]);
        before.rows.push(pattern(&[50]).rows[0].clone()).unwrap();
        for (row, to) in (0..4).flat_map(|row| (0..4).map(move |to| (row, to))) {
            let mut after = before.clone();
            assert!(after.apply(PatternEdit::MoveRow { row, to }));
            let mut result = before.clone();
            let mut edits = 0;
            before.edits_to(&after, |edit| {
                assert!(matches!(edit, PatternEdit::MoveRow { .. }));
                assert!(result.apply(edit));
                edits += 1;
            });
            assert_eq!((result, edits), (after, usize::from(row != to)));
        }
        assert!(!before.apply(PatternEdit::MoveRow { row: 0, to: 4 }));
    }

    #[test]
    fn all_steps_of_a_parameter_row_are_set_at_once() {
        let mut pattern = with_params(&[2]);
        let value = ParamStep {
            on: true,
            ..ParamStep::default()
        };
        assert!(pattern.apply(PatternEdit::FillParamRow { row: 1, value }));
        assert_eq!(pattern.rows[1].param_steps(), [value; MAX_STEPS]);
        assert!(!pattern.apply(PatternEdit::FillParamRow { row: 0, value }));
        assert!(!pattern.apply(PatternEdit::FillParamRow { row: 2, value }));
    }

    #[test]
    fn a_glide_target_follows_its_row() {
        let target =
            |pattern: &Pattern, row: usize| pattern.rows[row].settings.param().unwrap().target;
        let mut pattern = with_params(&[2, 0]);
        let settings = RowSettings::default();
        pattern.apply(PatternEdit::InsertRow { row: 2, settings });
        assert_eq!(target(&pattern, 1), ParamTarget::GlideTime { row: 3 });
        assert_eq!(target(&pattern, 3), ParamTarget::GlideTime { row: 0 });
        pattern.apply(PatternEdit::RemoveRow { row: 0 });
        assert_eq!(target(&pattern, 0), ParamTarget::GlideTime { row: 2 });
        assert_eq!(target(&pattern, 2), ParamTarget::Off);
        pattern.apply(PatternEdit::MoveRow { row: 2, to: 0 });
        assert_eq!(target(&pattern, 1), ParamTarget::GlideTime { row: 0 });
    }

    #[test]
    fn a_row_of_another_kind_gets_new_steps() {
        let mut pattern = pattern(&[40]);
        let value = ParamStep {
            on: true,
            ..ParamStep::default()
        };
        let edit = PatternEdit::SetParamStep {
            row: 0,
            step: 0,
            value,
        };
        assert!(!pattern.apply(edit));
        pattern.apply(PatternEdit::SetRow {
            row: 0,
            settings: RowSettings::for_param(ParamSettings::default()),
        });
        assert!(pattern.rows[0].note_steps().is_empty());
        assert!(pattern.apply(edit));
        assert_eq!(pattern.rows[0].param_steps()[0], value);
    }

    #[test]
    fn percents_and_half_semitones_of_a_rev2_track_are_exact() {
        for value in -100..=100 {
            assert_eq!(Percent::from_percent(value as f32).0, value * 125);
        }
        for raw in 0..=125 {
            let value = Percent::from_percent(raw as f32 * 0.8);
            assert_eq!(value.0, raw * 100);
            assert_eq!(value.share() * 62.5, raw as f32 / 2.0);
        }
        assert_eq!(Percent::from_percent(f32::NAN), Percent::ZERO);
        assert_eq!(Percent::from_percent(1e9), Percent::MAX);
    }

    /// A note row, then parameter rows that change the glide time of the rows
    /// in `targets`.
    fn with_params(targets: &[u8]) -> Pattern {
        let mut pattern = pattern(&[40]);
        for (index, &row) in targets.iter().enumerate() {
            let mut param = PatternRow::new(RowSettings::for_param(ParamSettings {
                target: ParamTarget::GlideTime { row },
                ..ParamSettings::default()
            }));
            param.param_steps_mut()[index].on = true;
            pattern.rows.push(param).unwrap();
        }
        pattern
    }

    fn with_gate(notes: &[u8], row: usize) -> Pattern {
        let mut pattern = pattern(notes);
        let mut gate = PatternRow::new(RowSettings::for_note(0));
        gate.settings.kind = RowKind::Gate;
        gate.note_steps_mut()[1].on = true;
        assert!(pattern.rows.insert(row, gate).is_ok());
        pattern
    }

    fn pattern(notes: &[u8]) -> Pattern {
        let mut pattern = Pattern::default();
        for &note in notes {
            let mut row = PatternRow::new(RowSettings::for_note(note));
            row.note_steps_mut()[usize::from(note) % MAX_STEPS].on = true;
            pattern.rows.push(row).unwrap();
        }
        pattern
    }
}
