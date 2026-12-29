//! Playing a pattern, one audio frame at a time.

use rand_core::{Rng, SeedableRng};
use rand_pcg::Pcg32;

use crate::sequencer::{
    bank::{BankEdit, PatternBank, place_after_move},
    pattern::{
        Direction, KeySettings, MAX_ROWS, NoteStep, ParamStep, ParamTarget, Pattern, PatternEdit,
        PatternRow, RowKind, RowSteps, RunMode, ScaleSettings, StepLength, StepOffset, Transpose,
        move_item,
    },
    recorder::{KeyPlace, StepPlace, first_row},
    scale::MIDDLE_C,
    timing::{StepGrid, TICKS_PER_SIXTEENTH, TickClock},
};

const RANDOM_SEED: u64 = 0x005e_90e9_ce12_ad01;

/// Frames between two moves of the values that glide.
pub const GLIDE_FRAMES: u8 = 8;
/// A value this close to where it glides has arrived.
const GLIDE_END: f32 = 1.0 / 25_000.0;

/// The value of each row, by its place in the pattern, from -1 to 1. It is 0
/// for a note row and for a parameter row that leaves its parameter alone.
pub type RowValues = [f32; MAX_ROWS];

/// The seconds that a glide takes for a glide time from 0 to 1, above 0. It is
/// the time in which the value covers 63 % of the way.
pub type GlideCurve = fn(f32) -> f32;

/// Lanes of a [`PatternEvent`], one bit each.
pub type RowMask = u32;
const _: () = assert!(MAX_ROWS <= RowMask::BITS as usize);

/// The notes that end and start at a frame, by lane. A lane belongs to one row
/// as long as the row exists. Notes end before others start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatternEvent {
    pub note_off: RowMask,
    pub note_on: RowMask,
    /// Lanes in `note_on` whose note goes on at another pitch and velocity,
    /// instead of a new one.
    pub slide: RowMask,
    /// The MIDI note of each lane in `note_on`.
    pub notes: [u8; MAX_ROWS],
    /// Its velocity, 1 to 127.
    pub velocities: [u8; MAX_ROWS],
    /// What the gate row does. Its lane is not in the masks.
    pub gate: Option<GateChange>,
}

/// What a gate row does to the held keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateChange {
    Close,
    /// Ends the notes of the keys and plays them again.
    Open {
        /// Semitones to move them by.
        pitch: i8,
        /// 1 to 127, scales theirs.
        velocity: u8,
        /// The notes move there without a new attack instead.
        slide: bool,
    },
}

impl PatternEvent {
    const EMPTY: Self = Self {
        note_off: 0,
        note_on: 0,
        slide: 0,
        notes: [0; MAX_ROWS],
        velocities: [0; MAX_ROWS],
        gate: None,
    };

    /// The note and velocity (0 to 1) that starts on `lane`.
    pub fn started(&self, lane: usize) -> Option<(u8, f32)> {
        (self.note_on & lane_bit(lane) != 0)
            .then(|| (self.notes[lane], f32::from(self.velocities[lane]) / 127.0))
    }

    /// Whether the note that starts on `lane` slides from the one before.
    pub fn slides(&self, lane: usize) -> bool {
        self.slide & lane_bit(lane) != 0
    }

    /// Whether the note of `lane` ends.
    pub fn ended(&self, lane: usize) -> bool {
        self.note_off & lane_bit(lane) != 0
    }
}

/// Where a pattern plays, for a display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PatternPosition {
    /// The pattern that plays. Another one may be selected and wait.
    pub pattern: u8,
    /// Sixteenth notes since the loop started.
    pub sixteenth: u16,
    /// The step each row played last.
    pub steps: [Option<u8>; MAX_ROWS],
}

/// Plays the patterns of a bank that its owner keeps and passes in.
///
/// The owner advances it once per frame and starts and ends the notes it
/// reports. Methods that end notes return their lanes. Stopped, it does nothing.
/// It reads the bank only when something is due or glides, so the bank may lie
/// in slow memory.
///
/// Before each frame the owner asks [`Self::is_switch_due`], and then calls
/// [`Self::switch`]: another pattern has other parameter rows, which the owner
/// has to know before it plays.
pub struct PatternPlayer {
    running: bool,
    /// Some pattern of the bank has rows, or may get one from a key.
    in_use: bool,
    /// Keys are recorded: they neither run nor transpose the pattern, which
    /// plays with the transport.
    recording: bool,
    /// The transport is on. Only a pattern that runs free needs it.
    transport: bool,
    /// Some key is held.
    held: bool,
    /// Keys whose steps the next frame plays.
    pending_steps: u8,
    /// The pattern that plays, and what it says about keys.
    playing: u8,
    run: RunMode,
    transpose: Transpose,
    /// The last key that transposed.
    key: u8,
    /// The pattern to play next.
    waiting: Option<u8>,
    /// It does not wait for the end of the loop.
    switch_now: bool,
    /// See [`Self::set_joins_new_loop`].
    joins_new_loop: bool,
    /// The pattern that waits takes over the loop that just began.
    takes_loop: bool,
    clock: TickClock,
    /// The transport follows MIDI clock pulses.
    external: bool,
    /// MIDI clock pulses before the one that marks the next sixteenth note.
    pulses_before_beat: u8,
    /// The tick of the next thing to happen.
    due: u64,
    repeat: LoopSpan,
    rows: [RowState; MAX_ROWS],
    /// Rows of the pattern, which `rows` starts with.
    row_count: u8,
    /// Its gate row, unless that is muted.
    gate_row: Option<u8>,
    random: Pcg32,
    values: RowValues,
    /// The values are others than when they were last taken.
    values_changed: bool,
    /// Some value moves, or `values` is not up to date.
    moving: bool,
    /// Something changed what the rows' values are or how fast they move.
    stale: bool,
    /// Frames until the values that glide move again.
    glide_wait: u8,
    glide_curve: GlideCurve,
    sample_rate: f32,
}

impl PatternPlayer {
    pub fn new(sample_rate: f32, glide_curve: GlideCurve) -> Self {
        Self {
            running: false,
            in_use: false,
            recording: false,
            transport: false,
            held: false,
            pending_steps: 0,
            playing: 0,
            run: RunMode::Free,
            transpose: Transpose::Off,
            key: MIDDLE_C,
            waiting: None,
            switch_now: false,
            joins_new_loop: false,
            takes_loop: false,
            clock: TickClock::new(sample_rate),
            external: false,
            pulses_before_beat: 0,
            due: 0,
            repeat: LoopSpan::new(0, &Pattern::default(), RunMode::Free),
            rows: core::array::from_fn(RowState::new),
            row_count: 0,
            gate_row: None,
            random: Pcg32::seed_from_u64(RANDOM_SEED),
            values: [0.0; MAX_ROWS],
            values_changed: false,
            moving: false,
            stale: false,
            glide_wait: 0,
            glide_curve,
            sample_rate: sample_rate.max(1.0),
        }
    }

    /// Whether any pattern has rows, or gets some from the keys that are
    /// recorded. The one that plays may have none.
    pub const fn is_in_use(&self) -> bool {
        self.in_use
    }

    pub const fn is_running(&self) -> bool {
        self.running
    }

    /// Whether the transport is on, even if the pattern waits for keys.
    pub const fn is_started(&self) -> bool {
        self.transport
    }

    /// Whether the transport runs the pattern, and not the keys.
    pub fn runs_free(&self) -> bool {
        self.run == RunMode::Free
    }

    /// Whether each key plays the next step.
    pub fn steps_with_keys(&self) -> bool {
        self.in_use && self.run == RunMode::KeyStep
    }

    /// Whether keys only transpose the pattern now, and do not sound.
    pub fn takes_keys(&self) -> bool {
        self.transposes() && self.gate_row.is_none()
    }

    /// Whether the pattern has a gate row that is not muted, also while it does
    /// not play.
    pub fn has_gate_row(&self) -> bool {
        self.gate_row.is_some() && !self.recording
    }

    /// Whether held keys sound only through the gate row now.
    pub fn gates_keys(&self) -> bool {
        self.has_gate_row() && (self.running || self.steps_with_keys())
    }

    /// Whether the gate row plays a step.
    pub fn is_gate_open(&self) -> bool {
        self.gate_row
            .is_some_and(|row| self.rows[usize::from(row)].note_end != NEVER)
    }

    fn transposes(&self) -> bool {
        self.in_use && self.transpose != Transpose::Off && (self.running || !self.runs_free())
    }

    /// The pattern that plays.
    pub const fn playing(&self) -> u8 {
        self.playing
    }

    /// The place in the pattern of the row that plays on `lane`. It is that of an
    /// event until the next edit or switch.
    ///
    /// The note of an event has the pitch of its step in it, so an instrument with
    /// a sound for each row finds the row this way.
    pub fn row_on_lane(&self, lane: usize) -> Option<u8> {
        let rows = &self.rows[..usize::from(self.row_count)];
        let row = rows.iter().position(|row| usize::from(row.lane) == lane)?;
        Some(row as u8)
    }

    /// Chooses what happens to a pattern that is selected, not `now`, up to a
    /// sixteenth note after a loop began: off, it waits for the end of that loop. On,
    /// it takes the loop over at once and keeps its beat, so a choice that was meant
    /// for the first beat may come a little late.
    ///
    /// The steps that it missed then play late, but for those of a note that the
    /// pattern before it already played in this loop. That is for drums, as the notes
    /// of the pattern before end all the same.
    pub fn set_joins_new_loop(&mut self, joins: bool) {
        self.joins_new_loop = joins;
    }

    pub fn set_tempo_bpm(&mut self, bpm: f32) {
        self.clock.set_tempo_bpm(bpm);
    }

    /// Chooses whether the position follows MIDI clock pulses.
    pub fn set_external_clock(&mut self, external: bool) {
        self.external = external;
        self.follow_clock();
    }

    /// Tells how many MIDI clock pulses come before the one that marks the next
    /// sixteenth note, for a pattern that joins the clock later.
    pub fn set_pulses_before_beat(&mut self, pulses: u8) {
        self.pulses_before_beat = pulses;
    }

    /// Steps that keys play need no beat, and without pulses their notes would
    /// not end: those go by the tempo.
    fn follow_clock(&mut self) {
        let external = self.external && self.run != RunMode::KeyStep;
        self.clock.set_external(external);
    }

    /// Adds a MIDI clock pulse.
    pub fn midi_clock_tick(&mut self) {
        if self.running {
            self.clock.midi_tick();
        }
    }

    /// Starts the transport: plays from the start, or has the next key play the
    /// first step. Held keys play on.
    #[must_use = "the notes of these lanes end"]
    pub fn start(&mut self) -> RowMask {
        self.transport = true;
        if let RunMode::KeyStart { .. } = self.run {
            return 0;
        }
        let ended = self.end_notes();
        self.running = self.runs_free();
        self.rewind();
        ended
    }

    /// After [`Self::start`], lets this many MIDI clock pulses pass before the
    /// first step, for a start between two beats of the clock.
    pub fn skip_midi_clock_ticks(&mut self, pulses: u8) {
        if self.running && self.runs_free() {
            self.clock.skip_pulses(pulses);
        }
    }

    /// Starts the transport and plays from where it stopped.
    pub fn resume(&mut self) {
        self.transport = true;
        if self.runs_free() {
            self.running = true;
            self.refresh_values();
        }
    }

    /// Stops the transport. Held keys play on.
    #[must_use = "the notes of these lanes end"]
    pub fn stop(&mut self) -> RowMask {
        self.transport = false;
        if let RunMode::KeyStart { .. } = self.run {
            return 0;
        }
        self.running = false;
        self.pending_steps = 0;
        self.set_values([0.0; MAX_ROWS]);
        self.end_notes()
    }

    /// Takes the press of a key.
    #[must_use = "the notes of these lanes end"]
    pub fn press_key(&mut self, note: u8) -> RowMask {
        self.held = true;
        if !self.in_use {
            return 0;
        }
        if self.transposes() {
            self.key = note;
        }
        match self.run {
            RunMode::Free => 0,
            RunMode::KeyStart { rewind } if rewind || !self.running => self.start_with_key(),
            RunMode::KeyStart { .. } => 0,
            RunMode::KeyStep => {
                self.pending_steps = self.pending_steps.saturating_add(1);
                self.running = true;
                self.clock.wake();
                self.due = 0;
                0
            }
        }
    }

    /// Tells whether any key is held, without a new press. The values of the
    /// parameter rows stay when the last key goes, for the notes that fade out.
    #[must_use = "the notes of these lanes end"]
    pub fn set_keys_held(&mut self, held: bool) -> RowMask {
        self.held = held;
        if self.run == RunMode::KeyStep
            && !held
            && let Some(row) = self.gate_row
        {
            // Its note has no other end.
            return self.rows[usize::from(row)].silence();
        }
        if self.runs_free() || self.run == RunMode::KeyStep || held == self.running {
            0
        } else if held && self.in_use {
            self.start_with_key()
        } else {
            self.running = false;
            self.end_notes()
        }
    }

    /// Stops a pattern that keys run, because something else takes them.
    #[must_use = "the notes of these lanes end"]
    pub fn give_up_keys(&mut self) -> RowMask {
        let ended = self.set_keys_held(false);
        if self.run != RunMode::KeyStep {
            return ended;
        }
        self.running = false;
        self.pending_steps = 0;
        self.end_notes()
    }

    pub const fn is_recording(&self) -> bool {
        self.recording
    }

    /// Has keys only be recorded, or run and transpose the pattern again as its
    /// settings say. A pattern that keys run starts again with the transport.
    pub fn set_recording(&mut self, bank: &PatternBank, recording: bool) {
        if self.recording == recording {
            return;
        }
        self.recording = recording;
        self.in_use = self.has_use_for(bank);
        let keys = bank.get(self.playing).map(|pattern| pattern.keys);
        let keys = self.effective_keys(keys.unwrap_or_default());
        self.transpose = keys.transpose;
        if self.run != keys.run {
            self.begin_again();
        }
    }

    /// Where a key that is pressed now falls, while the pattern plays.
    pub fn key_place(&self, bank: &PatternBank) -> Option<KeyPlace> {
        let pattern = bank.get(self.playing).filter(|_| self.running)?;
        let now = self.clock.now();
        // A row that starts with the loop.
        let since = now.saturating_sub(self.repeat.start);
        let half = TICKS_PER_SIXTEENTH / 2;
        let nearest = (since + half) / TICKS_PER_SIXTEENTH;
        let late = since as f32 - (nearest * TICKS_PER_SIXTEENTH) as f32;
        let step = nearest % u64::from(pattern.repeat.length);
        let first_row = StepPlace {
            step: (step % u64::from(first_row(pattern).step_count)) as u8,
            offset: offset_of(late, TICKS_PER_SIXTEENTH),
        };
        let mut rows = [first_row; MAX_ROWS];
        for (place, (row, state)) in rows.iter_mut().zip(pattern.rows.iter().zip(&self.rows)) {
            *place = state.nearest_step(row, now);
        }
        Some(KeyPlace {
            pattern: self.playing,
            tick: now,
            rows,
            first_row,
        })
    }

    /// The position, which a stop leaves where it is.
    pub fn tick(&self) -> u64 {
        self.clock.now()
    }

    fn has_use_for(&self, bank: &PatternBank) -> bool {
        self.recording || bank.has_rows()
    }

    /// What a pattern with the settings `keys` does now.
    fn effective_keys(&self, keys: KeySettings) -> KeySettings {
        if self.recording {
            KeySettings::default()
        } else {
            keys
        }
    }

    /// Has the pattern start again at the next frame, as another one would.
    fn begin_again(&mut self) {
        self.waiting = self.waiting.or(Some(self.playing));
        self.switch_now = true;
    }

    /// Gets ready for other patterns, or for none, and plays the selected one
    /// from the start if it is to run. The next calls must pass the same bank.
    #[must_use = "the notes of these lanes end"]
    pub fn set_patterns(&mut self, bank: Option<&PatternBank>) -> RowMask {
        let ended = self.end_notes();
        self.recording = false;
        self.in_use = bank.is_some_and(PatternBank::has_rows);
        self.key = MIDDLE_C;
        self.pending_steps = 0;
        self.take_pattern(
            bank.map_or(0, PatternBank::selected_index),
            bank.map(PatternBank::selected),
        );
        self.rewind();
        self.skip_midi_clock_ticks(self.pulses_before_beat);
        ended
    }

    /// Whether another pattern plays from the next frame on.
    #[inline(always)]
    pub fn is_switch_due(&self) -> bool {
        self.waiting.is_some() && self.can_switch()
    }

    /// Goes on with the pattern that waited. The owner then reads what its
    /// parameter rows do.
    #[must_use = "the notes of these lanes end"]
    pub fn switch(&mut self, bank: &PatternBank) -> RowMask {
        let Some(next) = self.waiting else {
            return 0;
        };
        let was_running = self.running;
        let ran_free = self.runs_free();
        let loop_end = self.repeat.end();
        let at_loop_end = self.run != RunMode::KeyStep && self.clock.reached(loop_end);
        let ended = self.end_notes();
        let takes_loop = self.takes_loop;
        let old_loop = self.repeat.start;
        let mut heard = [0; MAX_ROWS];
        if takes_loop && let (Some(old), Some(new)) = (bank.get(self.playing), bank.get(next)) {
            for (heard, row) in heard.iter_mut().zip(&new.rows) {
                *heard = self.heard_until(old, row);
            }
        }
        self.take_pattern(next, bank.get(next));
        // The steps before it began with a key, not on a beat.
        let joins_clock = self.runs_free() && !ran_free && self.clock.is_external();
        if was_running && !joins_clock {
            self.begin(if at_loop_end {
                loop_end
            } else if takes_loop {
                old_loop
            } else {
                self.clock.now()
            });
            for (state, heard) in self.rows.iter_mut().zip(heard) {
                state.heard_until = heard;
            }
        } else {
            self.rewind();
            self.skip_midi_clock_ticks(self.pulses_before_beat);
        }
        ended
    }

    /// The end of the part of this loop in which the note of `row`, a row of another
    /// pattern, was played, as far as `old` knows, which plays now. 0 if it was not.
    fn heard_until(&self, old: &Pattern, row: &PatternRow) -> u64 {
        let RowKind::Note { note, .. } = row.settings.kind else {
            return 0;
        };
        let same = |kind| matches!(kind, RowKind::Note { note: other, .. } if other == note);
        old.rows
            .iter()
            .zip(&self.rows)
            .filter(|(row, _)| same(row.settings.kind))
            // What it skipped, because yet another pattern had played it, counts too.
            .map(|(_, state)| {
                state
                    .heard_until
                    .max(state.note_place.map_or(0, |place| place + 1))
            })
            .filter(|end| *end > self.repeat.start)
            .max()
            .unwrap_or(0)
    }

    /// Changes the patterns while they play on.
    #[must_use = "the notes of these lanes end"]
    pub fn edit(&mut self, bank: &mut PatternBank, edit: BankEdit) -> RowMask {
        if let BankEdit::Pattern { pattern, edit } = edit
            && pattern == self.playing
        {
            let pattern = bank.get_mut(pattern);
            let ended = pattern.map_or(0, |pattern| self.edit_playing(pattern, edit));
            self.in_use = self.has_use_for(bank);
            return ended;
        }
        if !bank.apply(edit) {
            return 0;
        }
        self.in_use = self.has_use_for(bank);
        match edit {
            BankEdit::Pattern { .. } => return 0,
            BankEdit::Insert { pattern } => {
                self.playing += u8::from(pattern <= self.playing);
            }
            BankEdit::Duplicate { pattern } => {
                self.playing += u8::from(pattern < self.playing);
            }
            BankEdit::Remove { pattern } => {
                self.switch_now |= pattern == self.playing;
                self.playing -= u8::from(pattern < self.playing);
            }
            BankEdit::Move { pattern, to } => {
                self.playing = place_after_move(self.playing, pattern, to);
            }
            BankEdit::Select { now, .. } => self.switch_now |= now,
        }
        let selected = bank.selected_index();
        self.waiting = (self.switch_now || selected != self.playing).then_some(selected);
        if let BankEdit::Select { .. } = edit {
            let since = self.clock.now().saturating_sub(self.repeat.start);
            self.takes_loop = self.joins_new_loop
                && self.waiting.is_some()
                && !self.switch_now
                && self.run != RunMode::KeyStep
                && since < TICKS_PER_SIXTEENTH;
        }
        self.due = self.next_due();
        0
    }

    /// Changes the pattern that plays.
    fn edit_playing(&mut self, pattern: &mut Pattern, edit: PatternEdit) -> RowMask {
        let old_settings = match edit {
            PatternEdit::SetRow { row, .. } => {
                let row = pattern.rows.get(usize::from(row));
                row.map(|row| row.settings)
            }
            _ => None,
        };
        if !pattern.apply(edit) {
            return 0;
        }
        self.row_count = pattern.rows.len() as u8;
        self.gate_row = playing_gate_row(pattern);
        self.refresh_values();
        let now = self.clock.next_tick();
        let mut ended = 0;
        match edit {
            // Another time for a step may have passed: then it plays at once.
            PatternEdit::SetNoteStep { row, step, .. } => {
                let state = &mut self.rows[usize::from(row)];
                let row = &pattern.rows[usize::from(row)];
                state.plan(row, self.repeat, &mut self.random);
                state.plan_repeat_of(row, step);
            }
            PatternEdit::RecordNoteStep { row, step, .. } => {
                let state = &mut self.rows[usize::from(row)];
                let row = &pattern.rows[usize::from(row)];
                state.plan(row, self.repeat, &mut self.random);
                let half = state.place.saturating_sub(state.place_before(row)) / 2;
                state.skips = state.step == Some(step) && state.next <= now + half;
            }
            // The value that the row holds follows its step.
            PatternEdit::SetParamStep { row, step, .. } => {
                let state = &mut self.rows[usize::from(row)];
                let value = pattern.rows[usize::from(row)].param_steps()[usize::from(step)];
                if value.on && state.holds == Some(step) {
                    state.set_value(&value, step);
                }
            }
            PatternEdit::FillParamRow { row, value } => {
                let state = &mut self.rows[usize::from(row)];
                if let Some(step) = state.holds.filter(|_| value.on) {
                    state.set_value(&value, step);
                }
            }
            PatternEdit::SetRow { row, .. } => {
                let index = usize::from(row);
                let state = &mut self.rows[index];
                let row = &pattern.rows[index];
                let settings = row.settings;
                if settings.muted {
                    ended = state.silence();
                }
                if let Some(old) = old_settings {
                    if core::mem::discriminant(&old.kind) != core::mem::discriminant(&settings.kind)
                    {
                        ended |= state.silence();
                        state.forget_value();
                        self.values[index] = 0.0;
                        self.values_changed = true;
                    }
                    if old.rate != settings.rate {
                        state.join_grid(row, now);
                    }
                    if old.direction != settings.direction || old.step_count != settings.step_count
                    {
                        state.step = None;
                    }
                }
                state.plan(row, self.repeat, &mut self.random);
            }
            PatternEdit::InsertRow { row, .. } => {
                let index = usize::from(row);
                // The lane of a row that does not exist is free.
                self.rows[index..pattern.rows.len()].rotate_right(1);
                // Notes may still fade out with the values, and nothing brings
                // those up to date while the pattern does not play.
                self.values[index..pattern.rows.len()].rotate_right(1);
                self.values[index] = 0.0;
                self.values_changed = true;
                let lane = self.rows[index].lane;
                let row = &pattern.rows[index];
                let state = &mut self.rows[index];
                *state = RowState::new(usize::from(lane));
                state.restart(self.repeat.start);
                state.join_grid(row, now);
                if self.recording {
                    state.join_steps(row);
                }
                state.plan(row, self.repeat, &mut self.random);
            }
            PatternEdit::RemoveRow { row } => {
                let index = usize::from(row);
                ended = self.rows[index].silence();
                self.rows[index..=pattern.rows.len()].rotate_left(1);
                self.values[index] = 0.0;
                self.values[index..=pattern.rows.len()].rotate_left(1);
                self.values_changed = true;
            }
            // Each row takes its lane and all it is doing with it.
            PatternEdit::MoveRow { row, to } => {
                move_item(&mut self.rows, row.into(), to.into());
                move_item(&mut self.values, row.into(), to.into());
                self.values_changed = true;
            }
            PatternEdit::SetLoop(_) => {
                self.repeat = LoopSpan::new(self.repeat.start, pattern, self.run);
                // A loop that is already over ends at its next multiple.
                let LoopSpan { start, length, .. } = self.repeat;
                if start + length < now {
                    self.repeat.start += (now - start) / length * length;
                }
                for (row, state) in pattern.rows.iter().zip(&mut self.rows) {
                    state.join_loop(row, self.repeat, now);
                    state.plan(row, self.repeat, &mut self.random);
                }
            }
            PatternEdit::SetKeys(keys) => {
                let keys = self.effective_keys(keys);
                self.transpose = keys.transpose;
                if core::mem::discriminant(&keys.run) == core::mem::discriminant(&self.run) {
                    self.run = keys.run;
                } else {
                    self.begin_again();
                }
            }
            // The next note takes a scale. The others change nothing that plays.
            PatternEdit::SetScale(_)
            | PatternEdit::SetRecordMode(_)
            | PatternEdit::SetNamePart(_) => {}
        }
        self.due = self.next_due();
        ended
    }

    /// Moves on by one frame and returns the notes that end and start at it.
    #[inline(always)]
    pub fn advance(&mut self, bank: &PatternBank) -> Option<PatternEvent> {
        if !self.running {
            return None;
        }
        let event = if self.clock.reached(self.due) {
            self.play_due(bank)
        } else {
            None
        };
        if self.moving {
            self.move_values(bank);
        }
        self.clock.advance();
        event
    }

    /// The value of each row now. It is up to date after [`Self::advance`].
    pub const fn values(&self) -> &RowValues {
        &self.values
    }

    /// The values, if they changed since the last call.
    pub fn take_changed_values(&mut self) -> Option<&RowValues> {
        core::mem::take(&mut self.values_changed).then_some(&self.values)
    }

    pub fn position(&self) -> PatternPosition {
        let elapsed = self.clock.now().saturating_sub(self.repeat.start);
        let mut steps = [None; MAX_ROWS];
        for (step, row) in steps
            .iter_mut()
            .zip(&self.rows[..usize::from(self.row_count)])
        {
            *step = row.played;
        }
        PatternPosition {
            pattern: self.playing,
            sixteenth: (elapsed / TICKS_PER_SIXTEENTH) as u16,
            steps,
        }
    }

    // Rare, so kept out of the per-sample code and its fast memory.
    #[inline(never)]
    fn play_due(&mut self, bank: &PatternBank) -> Option<PatternEvent> {
        let pattern = bank.get(self.playing)?;
        let mut event = PatternEvent::EMPTY;
        let mut moment = Moment {
            holds_gate: self.run == RunMode::KeyStep,
            tick: 0,
            now: self.clock.now(),
            repeat: self.repeat,
            steps_until: self.steps_until(),
            pitch: Pitch {
                scale: pattern.scale,
                transpose: self.transpose,
                key: self.key,
            },
        };
        let mut moved = false;
        if self.pending_steps > 0 {
            for _ in 0..core::mem::take(&mut self.pending_steps) {
                for (row, state) in pattern.rows.iter().zip(&mut self.rows) {
                    moved |= state.play_with_key(row, &moment, &mut self.random, &mut event);
                }
            }
            self.due = self.next_due();
        }
        // More than one tick is due only after a MIDI clock pulse that came
        // before its time.
        while self.due <= moment.now {
            moment.tick = self.due;
            if moment.tick == self.repeat.end() {
                self.repeat.start = moment.tick;
                moment.repeat = self.repeat;
            }
            for (row, state) in pattern.rows.iter().zip(&mut self.rows) {
                moved |= state.play_until(row, &moment, &mut self.random, &mut event);
            }
            self.due = self.next_due();
        }
        self.stale |= moved;
        self.moving |= moved;
        (event.note_off | event.note_on != 0 || event.gate.is_some()).then_some(event)
    }

    /// Moves the values that glide, and brings `values` up to date.
    // Out of the per-sample code, as `play_due` is.
    #[inline(never)]
    fn move_values(&mut self, bank: &PatternBank) {
        let Some(pattern) = bank.get(self.playing) else {
            return;
        };
        let rows = &pattern.rows;
        let due = self.glide_wait == 0;
        if self.stale || (due && rows.iter().any(changes_a_glide_time)) {
            for index in 0..rows.len() {
                if self.rows[index].glides {
                    self.rows[index].glide_share = self.glide_share(pattern, index);
                }
            }
        }
        if due {
            self.glide_wait = GLIDE_FRAMES;
        }
        self.glide_wait -= 1;
        let mut values = [0.0; MAX_ROWS];
        let mut moving = false;
        for (value, (row, state)) in values.iter_mut().zip(rows.iter().zip(&mut self.rows)) {
            state.glide(due);
            moving |= state.glides;
            if !row.settings.muted {
                *value = state.value;
            }
        }
        if due || self.stale {
            self.set_values(values);
        }
        self.stale = false;
        self.moving = moving;
        if !moving {
            self.glide_wait = 0;
        }
    }

    /// The part of the way that the value of row `index` glides at once: all of
    /// it without a glide time.
    fn glide_share(&self, pattern: &Pattern, index: usize) -> f32 {
        let Some(param) = pattern.rows[index].settings.param() else {
            return 1.0;
        };
        let mut time = param.glide.share();
        for (row, state) in pattern.rows.iter().zip(&self.rows) {
            if let Some(param) = row.settings.param()
                && !row.settings.muted
                && matches!(param.target, ParamTarget::GlideTime { row } if usize::from(row) == index)
            {
                time += state.value * param.amount.share();
            }
        }
        // Nearer to 0 than any time that can be set.
        if time < 1.0e-5 {
            return 1.0;
        }
        let frames = (self.glide_curve)(time.min(1.0)) * self.sample_rate;
        1.0 - libm::expf(-f32::from(GLIDE_FRAMES) / frames.max(1.0))
    }

    /// Has the next frame bring the values up to date.
    fn refresh_values(&mut self) {
        self.stale = true;
        self.moving = true;
    }

    fn set_values(&mut self, values: RowValues) {
        self.values_changed |= values != self.values;
        self.values = values;
    }

    fn next_due(&self) -> u64 {
        let steps_until = self.steps_until();
        self.rows[..usize::from(self.row_count)]
            .iter()
            .map(|row| {
                let step = row.next_until(steps_until);
                step.min(row.next_repeat).min(row.note_end)
            })
            .fold(self.repeat.end(), u64::min)
    }

    /// The clock plays the steps before this place on the grid: all of them,
    /// those before another pattern takes over, or none if keys play them.
    fn steps_until(&self) -> u64 {
        if self.run == RunMode::KeyStep {
            0
        } else if self.waiting.is_some() {
            self.repeat.end()
        } else {
            NEVER
        }
    }

    // Rare: only while a pattern waits.
    #[inline(never)]
    fn can_switch(&self) -> bool {
        let is_due = if self.run == RunMode::KeyStep {
            self.pending_steps > 0
        } else {
            self.clock.reached(self.repeat.end())
        };
        self.switch_now || self.takes_loop || !self.running || is_due
    }

    /// Reads the settings of the pattern to play from now on, and whether it
    /// runs.
    fn take_pattern(&mut self, index: u8, pattern: Option<&Pattern>) {
        self.playing = index;
        self.waiting = None;
        self.switch_now = false;
        self.takes_loop = false;
        self.row_count = pattern.map_or(0, |pattern| pattern.rows.len() as u8);
        self.gate_row = pattern.and_then(playing_gate_row);
        let keys = pattern.map(|pattern| pattern.keys).unwrap_or_default();
        let keys = self.effective_keys(keys);
        self.run = keys.run;
        self.transpose = keys.transpose;
        self.follow_clock();
        if let Some(pattern) = pattern {
            self.repeat = LoopSpan::new(0, pattern, self.run);
        }
        if self.run != RunMode::KeyStep {
            self.pending_steps = 0;
        }
        self.running = match self.run {
            RunMode::Free => self.transport,
            RunMode::KeyStart { .. } => self.held && self.in_use,
            RunMode::KeyStep => self.pending_steps > 0,
        };
    }

    /// Plays from the start, or from the next step on, at once.
    fn start_with_key(&mut self) -> RowMask {
        self.running = true;
        if self.run != (RunMode::KeyStart { rewind: false }) {
            let ended = self.end_notes();
            let values = self.rows.map(|row| (row.value, row.target));
            self.rewind();
            // They hold until a step changes them, as when the last key goes.
            for (row, (value, target)) in self.rows.iter_mut().zip(values) {
                row.value = value;
                row.target = target;
            }
            return ended;
        }
        let rows = &self.rows[..usize::from(self.row_count)];
        let next = rows.iter().map(|row| row.next).min().unwrap_or(0);
        self.clock.skip_to(next);
        self.refresh_values();
        0
    }

    /// Sets everything back to the start.
    fn rewind(&mut self) {
        self.clock.reset();
        // A key does not wait for the MIDI clock.
        if !self.runs_free() {
            self.clock.wake();
        }
        self.begin(0);
    }

    /// Has every row begin with its first step at `tick`.
    fn begin(&mut self, tick: u64) {
        self.repeat.start = tick;
        self.due = if self.pending_steps > 0 { 0 } else { tick };
        for row in &mut self.rows {
            row.restart(tick);
        }
        self.glide_wait = 0;
        self.refresh_values();
        self.set_values([0.0; MAX_ROWS]);
    }

    fn end_notes(&mut self) -> RowMask {
        self.rows
            .iter_mut()
            .fold(0, |ended, row| ended | row.silence())
    }
}

/// The pass of the pattern's loop that plays, in ticks.
#[derive(Clone, Copy)]
struct LoopSpan {
    start: u64,
    length: u64,
    restart_rows: bool,
}

impl LoopSpan {
    fn new(start: u64, pattern: &Pattern, run: RunMode) -> Self {
        Self {
            start,
            length: u64::from(pattern.repeat.length) * TICKS_PER_SIXTEENTH,
            restart_rows: pattern.repeat.restart_rows && run != RunMode::KeyStep,
        }
    }

    fn end(self) -> u64 {
        self.start + self.length
    }

    /// Where rows restart next after `tick`, or [`NEVER`].
    fn end_after(self, tick: u64) -> u64 {
        if !self.restart_rows {
            NEVER
        } else if tick < self.start {
            self.start
        } else {
            self.start + ((tick - self.start) / self.length + 1) * self.length
        }
    }
}

const NEVER: u64 = u64::MAX;
/// The end of a note that only a key ends.
const HELD: u64 = NEVER - 1;

/// What the rows of a pattern share while they play what is due.
struct Moment {
    /// Everything up to this tick is due.
    tick: u64,
    /// The last tick of the frame, which a note outlasts.
    now: u64,
    repeat: LoopSpan,
    /// See [`PatternPlayer::steps_until`].
    steps_until: u64,
    pitch: Pitch,
    /// The gate stays open until the next key, or until no key is held.
    holds_gate: bool,
}

/// What keys and the scale make of the notes.
struct Pitch {
    scale: ScaleSettings,
    transpose: Transpose,
    key: u8,
}

/// A row always knows its next step, because an early one plays before its
/// place on the grid, even before the loop ends.
#[derive(Clone, Copy)]
struct RowState {
    /// The row's place in events. It stays when rows come, go and move.
    lane: u8,
    /// The step played last, for the display and to find the next one.
    played: Option<u8>,
    /// The next step, once it is chosen.
    step: Option<u8>,
    /// The next step is the first since the row started.
    first: bool,
    /// The way a row that goes back and forth is going.
    back: bool,
    /// The next step begins another pass of the loop.
    restarts: bool,
    /// A key just played the note of the next step.
    skips: bool,
    /// Another pattern played the notes of the steps before this place.
    heard_until: u64,
    /// The place on the grid of the last step that played a note.
    note_place: Option<u64>,
    /// Steps since `origin`, on or off, up to the next one.
    count: u32,
    /// Where the row's grid starts.
    origin: u64,
    /// Where the row restarts with the loop, or [`NEVER`].
    pass_end: u64,
    /// The next step's place on the grid.
    place: u64,
    /// When the next step starts, with its offset.
    next: u64,
    /// When the note that sounds ends, or [`NEVER`].
    note_end: u64,
    /// The step that repeats its note, and how often it has played it.
    repeating: u8,
    repeats: u8,
    /// When its note plays again, or [`NEVER`].
    next_repeat: u64,
    /// When the step that repeats started.
    step_start: u64,
    /// The time it has for its repeats.
    step_ticks: u32,
    /// How long its last note lasts if it is longer than the step.
    long_ticks: u32,
    /// The value of a parameter row, and where it glides.
    value: f32,
    target: f32,
    /// The part of the way it glides at once.
    glide_share: f32,
    glides: bool,
    /// The step that set the value.
    holds: Option<u8>,
}

impl RowState {
    fn new(lane: usize) -> Self {
        Self {
            lane: lane as u8,
            played: None,
            step: None,
            first: true,
            back: false,
            restarts: false,
            skips: false,
            heard_until: 0,
            note_place: None,
            count: 0,
            origin: 0,
            pass_end: NEVER,
            place: 0,
            next: 0,
            note_end: NEVER,
            repeating: 0,
            repeats: 0,
            next_repeat: NEVER,
            step_start: 0,
            step_ticks: 0,
            long_ticks: 0,
            value: 0.0,
            target: 0.0,
            glide_share: 1.0,
            glides: false,
            holds: None,
        }
    }

    fn forget_value(&mut self) {
        self.value = 0.0;
        self.target = 0.0;
        self.glides = false;
        self.holds = None;
    }

    /// Moves the value, if it glides: at once if it takes no time, or else only
    /// when a move is `due`.
    fn glide(&mut self, due: bool) {
        if !self.glides || !(due || self.glide_share >= 1.0) {
            return;
        }
        self.value += (self.target - self.value) * self.glide_share;
        if self.glide_share >= 1.0 || (self.target - self.value).abs() < GLIDE_END {
            self.value = self.target;
            self.glides = false;
        }
    }

    /// Forgets what it played, to begin at `tick` with the first step.
    fn restart(&mut self, tick: u64) {
        *self = Self {
            origin: tick,
            next: tick,
            note_end: self.note_end,
            ..Self::new(usize::from(self.lane))
        };
    }

    /// Continues with the first step of the row's grid from `now` on.
    fn join_grid(&mut self, row: &PatternRow, now: u64) {
        self.count = grid_of(row).first_from(now.saturating_sub(self.origin));
    }

    /// Goes on as if the row had been there since its grid started, if its
    /// direction tells how.
    fn join_steps(&mut self, row: &PatternRow) {
        let count = u32::from(row.settings.step_count);
        let Some(played) = self.count.checked_sub(1).map(|step| (step % count) as u8) else {
            return;
        };
        self.first = false;
        self.played = Some(match row.settings.direction {
            Direction::Backward => row.settings.step_count - 1 - played,
            _ => played,
        });
    }

    /// The step nearest to `now`: the one played last or the next one.
    fn nearest_step(&self, row: &PatternRow, now: u64) -> StepPlace {
        let next = self.step.unwrap_or(0);
        let Some(played) = self.played.filter(|_| !self.first) else {
            return StepPlace {
                step: next,
                offset: StepOffset::NONE,
            };
        };
        let before = self.place_before(row);
        let span = self.place.saturating_sub(before).max(1);
        // Negative after a step that played early.
        let since = now as f32 - before as f32;
        if since * 2.0 < span as f32 {
            StepPlace {
                step: played,
                offset: offset_of(since, span),
            }
        } else {
            StepPlace {
                step: next,
                offset: offset_of(now as f32 - self.place as f32, span),
            }
        }
    }

    /// Follows a loop that changed. A step that begins a pass and is only late
    /// stays where it is.
    fn join_loop(&mut self, row: &PatternRow, repeat: LoopSpan, now: u64) {
        if self.restarts && self.place < now {
            return;
        }
        let after = self.place_before(row).max(now.saturating_sub(1));
        self.pass_end = repeat.end_after(after);
    }

    /// The place on the grid of the step before the next one.
    fn place_before(&self, row: &PatternRow) -> u64 {
        self.origin + grid_of(row).at(self.count.saturating_sub(1), 0)
    }

    /// Finds the next step's place and time, and chooses the step unless it is
    /// known.
    fn plan(&mut self, row: &PatternRow, repeat: LoopSpan, random: &mut Pcg32) {
        if self.first && self.pass_end == NEVER {
            self.pass_end = repeat.end_after(self.origin);
        }
        let grid = grid_of(row);
        let place = self.origin + grid.at(self.count, 0);
        let restarts = place >= self.pass_end;
        if restarts != self.restarts {
            self.restarts = restarts;
            self.step = None;
        }
        let index = match self.step {
            Some(step) => step,
            None => self.choose_step(row, random),
        };
        self.step = Some(index);
        let after;
        (self.place, after) = if restarts {
            let after = self.pass_end + grid.at(1, 0);
            (self.pass_end, after.min(repeat.end_after(self.pass_end)))
        } else {
            let after = self.origin + grid.at(self.count + 1, 0);
            (place, after.min(self.pass_end))
        };
        let offset = match &row.steps {
            RowSteps::Notes(steps) => steps[usize::from(index)].offset,
            RowSteps::Params(_) => StepOffset::NONE,
        };
        self.next = offset.apply(
            self.place,
            self.place - self.place_before(row).min(self.place),
            after - self.place,
        );
    }

    /// Finds when the note of `step` plays again, if that is the step that
    /// repeats.
    fn plan_repeat_of(&mut self, row: &PatternRow, step: u8) {
        if self.next_repeat == NEVER || self.repeating != step {
            return;
        }
        let Some(step) = note_step(row, step) else {
            return;
        };
        self.next_repeat = if step.on && self.repeats < step.repeats {
            self.start_of_repeat(&step, self.repeats)
        } else {
            NEVER
        };
    }

    fn start_of_repeat(&self, step: &NoteStep, repeat: u8) -> u64 {
        self.step_start + u64::from(self.step_ticks) * u64::from(repeat) / u64::from(step.repeats)
    }

    /// Ends the note for good, without the repeats that are left.
    fn silence(&mut self) -> RowMask {
        self.next_repeat = NEVER;
        self.end_note()
    }

    fn end_note(&mut self) -> RowMask {
        if core::mem::replace(&mut self.note_end, NEVER) == NEVER {
            0
        } else {
            lane_bit(usize::from(self.lane))
        }
    }

    /// When the next step plays, if its place is before `steps_until`.
    fn next_until(&self, steps_until: u64) -> u64 {
        if self.place < steps_until {
            self.next
        } else {
            NEVER
        }
    }

    /// Plays the next step now, wherever its place is. Returns whether it set
    /// the value of the row.
    fn play_with_key(
        &mut self,
        row: &PatternRow,
        moment: &Moment,
        random: &mut Pcg32,
        event: &mut PatternEvent,
    ) -> bool {
        self.plan(row, moment.repeat, random);
        let Some(index) = self.step.take() else {
            return false;
        };
        self.place = moment.now;
        self.next = moment.now;
        let moved = self.play_step(row, index, moment, random, event);
        self.plan(row, moment.repeat, random);
        moved
    }

    /// Plays what is due. Returns whether a step set the value of the row.
    fn play_until(
        &mut self,
        row: &PatternRow,
        moment: &Moment,
        random: &mut Pcg32,
        event: &mut PatternEvent,
    ) -> bool {
        let Moment { tick, repeat, .. } = *moment;
        let mut moved = false;
        if self.next_until(moment.steps_until) <= tick && self.step.is_none() {
            self.plan(row, repeat, random);
        }
        if self.next_until(moment.steps_until) <= tick
            && let Some(index) = self.step.take()
        {
            moved = self.play_step(row, index, moment, random, event);
            self.pass_end = repeat.end_after(self.place);
            self.plan(row, repeat, random);
        }
        if self.next_repeat <= tick {
            match note_step(row, self.repeating) {
                Some(step) => self.play_note(row, &step, moment, event),
                None => self.next_repeat = NEVER,
            }
        }
        // Last, so that a step can slide from a note that lasts until then.
        if self.note_end <= tick {
            let ended = self.end_note();
            if row.settings.kind == RowKind::Gate {
                event.gate = Some(GateChange::Close);
            } else {
                event.note_off |= ended;
            }
        }
        moved
    }

    /// Returns whether the step set the value of the row.
    fn play_step(
        &mut self,
        row: &PatternRow,
        index: u8,
        moment: &Moment,
        random: &mut Pcg32,
        event: &mut PatternEvent,
    ) -> bool {
        if core::mem::take(&mut self.restarts) {
            self.origin = self.place;
            self.count = 0;
            self.back = false;
        }
        self.played = Some(index);
        self.first = false;
        let skips = core::mem::take(&mut self.skips) || self.place < self.heard_until;
        let count = self.count;
        self.count += 1;
        let step = match &row.steps {
            RowSteps::Notes(steps) => steps[usize::from(index)].bounded(),
            RowSteps::Params(steps) => {
                let step = steps[usize::from(index)].bounded();
                let plays = step.on && happens(step.chance, random);
                if plays {
                    self.set_value(&step, index);
                }
                return plays;
            }
        };
        if !step.on || skips || row.settings.muted || !happens(step.chance, random) {
            if self.note_end == HELD {
                self.note_end = NEVER;
                event.gate = Some(GateChange::Close);
            }
            return false;
        }
        let grid = grid_of(row);
        let start = grid.at(count, 0);
        // Measured on the grid, so that with swing a note of one step still ends
        // where the next step starts.
        let (steps, part) = step.length.split();
        self.long_ticks = (grid.at(count + steps, part) - start) as u32;
        self.step_ticks = (grid.at(count + 1, 0) - start) as u32;
        self.step_start = self.next;
        self.note_place = Some(self.place);
        self.repeating = index;
        self.repeats = 0;
        self.play_note(row, &step, moment, event);
        false
    }

    fn set_value(&mut self, step: &ParamStep, index: u8) {
        self.holds = Some(index);
        self.target = step.value.share();
        self.glides = step.glide;
        if !step.glide {
            self.value = self.target;
        }
    }

    /// Plays the note of `step`, or repeats it.
    fn play_note(
        &mut self,
        row: &PatternRow,
        step: &NoteStep,
        moment: &Moment,
        event: &mut PatternEvent,
    ) {
        let lane = usize::from(self.lane);
        let bit = lane_bit(lane);
        let repeat = self.repeats;
        let slides = step.slide && repeat == 0 && self.note_end != NEVER;
        let velocity = step.velocity_of(repeat);
        match row.settings.kind {
            RowKind::Note { note, fixed } => {
                if slides {
                    // A note that starts in this frame too only changes its pitch.
                    event.slide |= bit & !event.note_on;
                } else {
                    event.note_off |= self.end_note();
                    event.slide &= !bit;
                }
                event.note_on |= bit;
                event.notes[lane] = if fixed {
                    step.note(note)
                } else {
                    let Pitch {
                        scale,
                        transpose,
                        key,
                    } = &moment.pitch;
                    scale.played_note(step.note(note), *transpose, *key)
                };
                event.velocities[lane] = velocity;
            }
            RowKind::Gate => {
                let starts = matches!(event.gate, Some(GateChange::Open { slide: false, .. }));
                event.gate = Some(GateChange::Open {
                    pitch: step.pitch,
                    velocity,
                    slide: slides && !starts,
                });
            }
            RowKind::Param(_) => return,
        }

        self.repeats += 1;
        let more = self.repeats < step.repeats;
        let start = self.start_of_repeat(step, repeat);
        let next = self.start_of_repeat(step, self.repeats);
        self.next_repeat = if more { next } else { NEVER };
        let end = if step.length <= StepLength::ONE {
            let (steps, part) = step.length.split();
            start + (next - start) * u64::from(steps * 256 + part) / 256
        } else if more {
            next
        } else {
            self.step_start + u64::from(self.long_ticks)
        };
        self.note_end = if moment.holds_gate && !more && row.settings.kind == RowKind::Gate {
            HELD
        } else {
            end.max(moment.now + 1)
        };
    }

    /// The step after the one played last. It draws at random but changes
    /// nothing that a second choice depends on.
    fn choose_step(&mut self, row: &PatternRow, random: &mut Pcg32) -> u8 {
        let last = row.settings.step_count - 1;
        let direction = row.settings.direction;
        if direction == Direction::Random {
            return (random.next_u32() % (u32::from(last) + 1)) as u8;
        }
        let start = if direction == Direction::Backward {
            last
        } else {
            0
        };
        let Some(played) = self.played.filter(|_| !self.first && !self.restarts) else {
            return start;
        };
        let forward = if played < last { played + 1 } else { 0 };
        // A row that got shorter may have played a step it no longer has.
        let backward = match played {
            0 => last,
            _ => (played - 1).min(last),
        };
        match direction {
            Direction::Forward | Direction::Random => forward,
            Direction::Backward => backward,
            Direction::BackAndForth => {
                if last == 0 {
                    return 0;
                }
                if played >= last {
                    self.back = true;
                } else if played == 0 {
                    self.back = false;
                }
                if self.back { backward } else { forward }
            }
            Direction::RandomWalk => {
                if random.next_u32() & 1 == 0 {
                    forward
                } else {
                    backward
                }
            }
        }
    }
}

fn note_step(row: &PatternRow, index: u8) -> Option<NoteStep> {
    let step = row.note_steps().get(usize::from(index))?;
    Some(step.bounded())
}

/// Picks whether something with this chance, in percent, happens.
fn happens(chance: u8, random: &mut Pcg32) -> bool {
    chance >= 100 || random.next_u32() % 100 < u32::from(chance)
}

fn changes_a_glide_time(row: &PatternRow) -> bool {
    let target = row.settings.param().map(|param| param.target);
    matches!(target, Some(ParamTarget::GlideTime { .. }))
}

/// An offset of `ticks` from a step, of which the next is `span` away.
fn offset_of(ticks: f32, span: u64) -> StepOffset {
    StepOffset::from_percent(ticks * 100.0 / span as f32)
}

/// The place of the gate row, unless that is muted.
fn playing_gate_row(pattern: &Pattern) -> Option<u8> {
    let row = pattern.gate_row()?;
    (!pattern.rows[row].settings.muted).then_some(row as u8)
}

fn grid_of(row: &PatternRow) -> StepGrid {
    StepGrid::new(row.settings.rate, row.settings.swing)
}

const fn lane_bit(lane: usize) -> RowMask {
    1 << lane
}

#[cfg(test)]
mod tests {
    extern crate std;

    use core::ops::{Deref, DerefMut};
    use std::{vec, vec::Vec};

    use crate::sequencer::{
        NoteStep, NoteValue, ParamSettings, PatternLoop, Percent, Rate, RateFeel, RowSettings,
        Scale, ScaleKind, StepLength, StepOffset, Swing,
    };

    use super::*;

    /// At 120 bpm a sixteenth note lasts 1000 frames.
    const SAMPLE_RATE: f32 = 8_000.0;
    const STEP: usize = 1_000;

    #[test]
    fn a_selected_pattern_waits_for_the_end_of_the_loop() {
        let mut player = two_patterns(4);
        assert_eq!(play(&mut player, STEP), [(0, On(0, 60, 100))]);
        select(&mut player, 1, false);
        assert_eq!(player.position().pattern, 0);
        assert_eq!(
            play(&mut player, 4 * STEP + 1),
            [
                (3 * STEP, Off(0)),
                (3 * STEP, On(0, 72, 100)),
                (4 * STEP, Off(0)),
            ]
        );
        assert_eq!(player.position().pattern, 1);
        assert_eq!(player.position().sixteenth, 1);
    }

    #[test]
    fn a_pattern_can_start_at_once_and_its_loop_begins_there() {
        let mut player = two_patterns(4);
        play(&mut player, STEP + 300);
        select(&mut player, 1, true);
        assert_eq!(
            starts_of(&play(&mut player, 9 * STEP), 0),
            [0, 4 * STEP, 8 * STEP]
        );
    }

    #[test]
    fn a_pattern_chosen_just_after_the_loop_began_can_take_it_over() {
        for late in [1, 300, STEP - 1] {
            let mut player = two_patterns(4);
            player.set_joins_new_loop(true);
            play(&mut player, 4 * STEP + late);
            select(&mut player, 1, false);
            assert!(player.is_switch_due());
            let events = play(&mut player, 9 * STEP);
            assert_eq!(notes_of(&events), [72; 3]);
            // The note it missed plays at once, and the next ones on the beat.
            let beat = 4 * STEP - late;
            assert_eq!(starts_of(&events, 0), [0, beat, beat + 4 * STEP]);
        }
    }

    #[test]
    fn a_pattern_chosen_later_waits_also_if_it_may_take_over_a_new_loop() {
        let mut player = two_patterns(4);
        player.set_joins_new_loop(true);
        play(&mut player, 5 * STEP + 1);
        select(&mut player, 1, false);
        assert!(!player.is_switch_due());
        assert_eq!(starts_of(&play(&mut player, 4 * STEP), 0), [3 * STEP - 1]);
    }

    #[test]
    fn a_pattern_that_takes_over_a_loop_does_not_repeat_a_note_it_had() {
        let first = pattern(&[row(36, &[0]), row(42, &[4])]);
        let second = pattern(&[row(42, &[0, 1]), row(38, &[0]), row(36, &[0, 2])]);
        let mut player = started([first, second]);
        player.set_joins_new_loop(true);
        play(&mut player, 100);
        select(&mut player, 1, false);
        let events = play(&mut player, 3 * STEP);
        assert_eq!(starts_of(&events, 0), [0, STEP - 100]);
        assert_eq!(starts_of(&events, 1), [0]);
        assert_eq!(starts_of(&events, 2), [2 * STEP - 100]);
        // The next loop has all of them.
        play(&mut player, 13 * STEP - 100);
        assert_eq!(notes_of(&play(&mut player, 1)), [42, 38, 36]);
    }

    #[test]
    fn two_quick_choices_do_not_repeat_a_note_either() {
        let kick = || pattern(&[row(36, &[0])]);
        let mut player = started([kick(), kick()]);
        player.set_joins_new_loop(true);
        assert_eq!(notes_of(&play(&mut player, 100)), [36]);
        for pattern in [1, 0] {
            select(&mut player, pattern, false);
            assert!(notes_of(&play(&mut player, 100)).is_empty());
            assert_eq!(player.playing(), pattern);
        }
        assert_eq!(
            starts_of(&play(&mut player, 16 * STEP), 0),
            [16 * STEP - 300]
        );
    }

    #[test]
    fn a_note_of_the_loop_before_does_not_count_as_played() {
        let mut first = pattern(&[row(36, &[3])]);
        first.repeat.length = 4;
        let mut player = started([first, pattern(&[row(36, &[0])])]);
        player.set_joins_new_loop(true);
        play(&mut player, 4 * STEP + 10);
        select(&mut player, 1, false);
        assert_eq!(starts_of(&play(&mut player, STEP), 0), [0]);
    }

    #[test]
    fn a_choice_taken_back_changes_nothing() {
        let mut player = two_patterns(4);
        player.set_joins_new_loop(true);
        play(&mut player, 10);
        select(&mut player, 1, false);
        select(&mut player, 0, false);
        assert!(!player.is_switch_due());
        assert_eq!(starts_of(&play(&mut player, 4 * STEP), 0), [4 * STEP - 10]);
    }

    #[test]
    fn a_pattern_takes_over_a_loop_that_follows_the_midi_clock() {
        let mut player = two_patterns(4);
        player.set_joins_new_loop(true);
        player.set_external_clock(true);
        // Six pulses to a sixteenth note.
        let run = |player: &mut TestPlayer, pulses: usize| {
            let mut events = Vec::new();
            for pulse in 0..pulses {
                player.midi_clock_tick();
                let played = play(player, STEP / 6);
                events.extend(notes_of(&played).into_iter().map(|note| (pulse, note)));
            }
            events
        };
        assert_eq!(run(&mut player, 25), [(0, 60), (24, 60)]);
        select(&mut player, 1, false);
        assert_eq!(run(&mut player, 25), [(0, 72), (23, 72)]);
    }

    #[test]
    fn the_last_choice_counts_and_the_pattern_that_plays_goes_on() {
        let mut player = two_patterns(4);
        player.edit_bank(BankEdit::Duplicate { pattern: 0 });
        play(&mut player, STEP);
        select(&mut player, 2, false);
        select(&mut player, 1, false);
        play(&mut player, 4 * STEP);
        assert_eq!(player.position().pattern, 1);
        select(&mut player, 2, false);
        select(&mut player, 1, false);
        play(&mut player, 8 * STEP);
        assert_eq!(player.position().pattern, 1);
    }

    #[test]
    fn an_early_step_of_the_next_pass_does_not_play_before_a_switch() {
        let mut early = row(60, &[0]);
        early.note_steps_mut()[0].offset = StepOffset::MIN;
        let mut first = pattern(&[early]);
        first.repeat.length = 4;
        let second = pattern(&[row(72, &[0])]);
        let mut player = started([first, second]);
        play(&mut player, STEP);
        select(&mut player, 1, false);
        let events = play(&mut player, 4 * STEP);
        assert_eq!(notes_of(&events), [72]);
        assert_eq!(starts_of(&events, 0), [3 * STEP]);
    }

    #[test]
    fn a_stopped_pattern_changes_at_once_and_a_removed_one_too() {
        let mut player = two_patterns(4);
        let _ = player.stop();
        select(&mut player, 1, false);
        play(&mut player, 1);
        assert_eq!(player.playing(), 1);
        let _ = player.start();
        play(&mut player, STEP / 2);
        player.edit_bank(BankEdit::Remove { pattern: 1 });
        let events = play(&mut player, 1);
        assert_eq!(events, [(0, Off(0)), (0, On(0, 60, 100))]);
        assert_eq!(player.playing(), 0);
    }

    #[test]
    fn patterns_that_come_and_go_before_it_do_not_disturb_the_one_that_plays() {
        let mut player = started([pattern(&[row(60, &[0])])]);
        play(&mut player, 1);
        play(&mut player, STEP);
        player.edit_bank(BankEdit::Insert { pattern: 0 });
        assert_eq!(player.playing(), 1);
        assert_eq!(play(&mut player, STEP), []);
        player.edit_bank(BankEdit::Move { pattern: 1, to: 0 });
        assert_eq!(player.playing(), 0);
        player.edit_bank(BankEdit::Move { pattern: 0, to: 1 });
        assert_eq!(player.playing(), 1);
        assert_eq!(play(&mut player, STEP), []);
        player.edit_bank(BankEdit::Remove { pattern: 0 });
        assert_eq!(player.playing(), 0);
        assert_eq!(play(&mut player, STEP), []);
        assert!(!player.is_switch_due());
    }

    #[test]
    fn a_parameter_row_lets_go_when_another_pattern_plays() {
        let first = pattern(&[param_row(&[(0, 50.0)])]);
        let mut player = started([first, Pattern::default()]);
        play(&mut player, 10);
        assert_eq!(player.values()[0], 0.5);
        select(&mut player, 1, true);
        play(&mut player, 1);
        assert_eq!(player.values()[0], 0.0);
    }

    #[test]
    fn key_start_plays_while_a_key_is_held_whatever_the_transport_does() {
        let mut player = with_keys(RunMode::KeyStart { rewind: true }, Transpose::Off);
        assert_eq!(play(&mut player, STEP), []);
        let _ = player.start();
        assert_eq!(play(&mut player, STEP), []);
        press(&mut player, 48);
        assert_eq!(notes_of(&play(&mut player, STEP + 1)), [60, 61]);
        assert_eq!(player.stop(), 0);
        assert_eq!(notes_of(&play(&mut player, STEP)), [62]);
        assert_ne!(player.set_keys_held(false), 0);
        assert_eq!(play(&mut player, 4 * STEP), []);
    }

    #[test]
    fn a_new_key_rewinds_only_if_told_to() {
        for (rewind, expected) in [(true, 60), (false, 62)] {
            let mut player = with_keys(RunMode::KeyStart { rewind }, Transpose::Off);
            press(&mut player, 48);
            play(&mut player, STEP + STEP / 2);
            press(&mut player, 50);
            let events = play(&mut player, STEP / 2 + 1);
            assert_eq!(notes_of(&events)[0], expected, "{rewind}");
            let first = if rewind { 0 } else { STEP / 2 };
            assert_eq!(starts_of(&events, 0)[0], first);
            // After a pause the next step plays at once, or the first one.
            let _ = player.set_keys_held(false);
            press(&mut player, 48);
            let events = play(&mut player, 1);
            let expected = if rewind { 60 } else { 63 };
            assert_eq!(notes_of(&events), [expected], "{rewind}");
        }
    }

    #[test]
    fn key_start_does_not_wait_for_the_midi_clock() {
        let mut player = with_keys(RunMode::KeyStart { rewind: true }, Transpose::Off);
        player.set_external_clock(true);
        press(&mut player, 48);
        assert_eq!(notes_of(&play(&mut player, 1)), [60]);
    }

    #[test]
    fn each_key_plays_a_step_in_key_step() {
        let mut player = with_keys(RunMode::KeyStep, Transpose::Off);
        assert_eq!(play(&mut player, STEP), []);
        let mut notes = Vec::new();
        for _ in 0..3 {
            press(&mut player, 48);
            notes.extend(notes_of(&play(&mut player, 3 * STEP)));
        }
        assert_eq!(notes, [60, 61, 62], "whatever the tempo");
        // Two keys at once are two steps, and the last one sounds.
        press(&mut player, 48);
        press(&mut player, 50);
        let events = play(&mut player, 1);
        assert_eq!(events.last(), Some(&(0, On(0, 64, 100))));
        let _ = player.set_keys_held(false);
        press(&mut player, 48);
        assert_eq!(notes_of(&play(&mut player, 1)), [65], "no rewind by itself");
        let _ = player.start();
        press(&mut player, 48);
        assert_eq!(notes_of(&play(&mut player, 1)), [60]);
    }

    #[test]
    fn a_key_step_ignores_offsets_and_the_loop_and_its_notes_end() {
        let mut row = row(60, &[0, 1, 2]);
        row.settings.step_count = 3;
        for (step, value) in row.note_steps_mut()[..3].iter_mut().enumerate() {
            value.pitch = step as i8;
            value.offset = StepOffset::MAX;
        }
        let mut pattern = pattern(&[row]);
        pattern.repeat.length = 1;
        pattern.keys.run = RunMode::KeyStep;
        let mut player = stopped([pattern]);
        for note in [60, 61, 62, 60] {
            press(&mut player, 48);
            let events = play(&mut player, 2 * STEP);
            assert_eq!(events, [(0, On(0, note, 100)), (STEP, Off(0))]);
        }
    }

    #[test]
    fn in_key_step_another_pattern_waits_for_a_key() {
        let mut second = pattern(&[row(72, &[0])]);
        second.keys.run = RunMode::KeyStep;
        let mut player = stopped([melody(RunMode::KeyStep, Transpose::Off), second]);
        press(&mut player, 48);
        play(&mut player, 1);
        select(&mut player, 1, false);
        assert_eq!(notes_of(&play(&mut player, 40 * STEP)).len(), 0);
        assert_eq!(player.playing(), 0);
        press(&mut player, 48);
        assert_eq!(notes_of(&play(&mut player, 1)), [72]);
    }

    #[test]
    fn a_pattern_runs_as_its_own_keys_and_the_transport_say() {
        let key_start = melody(RunMode::KeyStart { rewind: true }, Transpose::Off);
        let mut player = started([pattern(&[row(72, &[0])]), key_start]);
        play(&mut player, 1);
        select(&mut player, 1, true);
        assert_eq!(play(&mut player, STEP), [(0, Off(0))], "no key is held");
        select(&mut player, 0, true);
        assert_eq!(notes_of(&play(&mut player, 1)), [72], "still started");
        press(&mut player, 48);
        select(&mut player, 1, true);
        assert_eq!(notes_of(&play(&mut player, 1)), [60]);
    }

    #[test]
    fn another_run_mode_begins_the_pattern_again() {
        let mut player = with_keys(RunMode::Free, Transpose::Off);
        let _ = player.start();
        play(&mut player, STEP + 10);
        let mut keys = KeySettings {
            run: RunMode::KeyStep,
            transpose: Transpose::Off,
        };
        player.edit(PatternEdit::SetKeys(keys));
        assert_eq!(play(&mut player, 4 * STEP), [(0, Off(0))]);
        keys.run = RunMode::Free;
        player.edit(PatternEdit::SetKeys(keys));
        assert_eq!(notes_of(&play(&mut player, 1)), [60]);
    }

    #[test]
    fn keys_move_the_notes_from_the_next_one_on_and_stay() {
        let mut player = with_keys(RunMode::Free, Transpose::On);
        assert!(!player.takes_keys(), "stopped");
        press(&mut player, 72);
        let _ = player.start();
        assert!(player.takes_keys());
        assert_eq!(notes_of(&play(&mut player, 10)), [60]);
        press(&mut player, 72);
        press(&mut player, 67);
        let _ = player.set_keys_held(false);
        assert_eq!(notes_of(&play(&mut player, 2 * STEP)), [68, 69]);
    }

    #[test]
    fn a_row_with_fixed_notes_ignores_keys_and_the_scale() {
        for fixed in [false, true] {
            let mut pattern = melody(RunMode::KeyStart { rewind: true }, Transpose::On);
            pattern.scale = ScaleSettings {
                scale: Some(Scale {
                    root: 0,
                    kind: ScaleKind::Major,
                }),
            };
            pattern.rows[0].settings.kind = RowKind::Note { note: 60, fixed };
            let mut player = stopped([pattern]);
            press(&mut player, 64);
            let notes = notes_of(&play(&mut player, 3 * STEP + 1));
            // 63 becomes 66, which is not in the scale.
            let moved = [64, 65, 65, 65];
            assert_eq!(notes, if fixed { [60, 61, 62, 63] } else { moved });
        }
    }

    #[test]
    fn values_stay_when_the_last_key_goes() {
        let mut pattern = pattern(&[param_row(&[(0, 50.0)])]);
        pattern.keys.run = RunMode::KeyStart { rewind: true };
        let mut player = stopped([pattern]);
        press(&mut player, 48);
        play(&mut player, 10);
        let _ = player.set_keys_held(false);
        play(&mut player, 10);
        assert_eq!(player.values()[0], 0.5);
    }

    #[test]
    fn offsets_move_a_note_with_its_end() {
        let mut row = row(60, &[1, 3]);
        row.note_steps_mut()[1].offset = StepOffset::MIN;
        row.note_steps_mut()[3].offset = StepOffset::MAX;
        let mut player = player(&[row]);
        assert_eq!(
            play(&mut player, 5 * STEP),
            [
                (STEP / 2, On(0, 60, 100)),
                (STEP + STEP / 2, Off(0)),
                (3 * STEP + STEP / 2, On(0, 60, 100)),
                (4 * STEP + STEP / 2, Off(0)),
            ]
        );
    }

    #[test]
    fn an_early_first_step_plays_before_the_loop_ends() {
        let mut row = row(60, &[0]);
        row.note_steps_mut()[0].offset = StepOffset::MIN;
        let mut pattern = pattern(&[row]);
        pattern.repeat.length = 4;
        let mut player = player_of(&pattern);
        let events = play(&mut player, 12 * STEP);
        // The first time there is nothing before it.
        let half = STEP / 2;
        assert_eq!(
            starts_of(&events, 0),
            [0, 4 * STEP - half, 8 * STEP - half, 12 * STEP - half]
        );
    }

    #[test]
    fn steps_keep_their_order_whatever_their_offsets() {
        for length in [3, 4, 5, 7] {
            let mut row = row(60, &[0, 1, 2]);
            row.settings.step_count = 3;
            row.settings.rate = Rate::new(NoteValue::Eighth, RateFeel::Straight);
            row.settings.swing = Swing::MAX;
            // Any further, and two steps would meet half way.
            for (step, percent) in [-49.0, 49.0, -49.0].into_iter().enumerate() {
                row.note_steps_mut()[step].offset = StepOffset::from_percent(percent);
                row.note_steps_mut()[step].pitch = step as i8;
            }
            let mut even = row.clone();
            for step in even.note_steps_mut() {
                step.offset = StepOffset::NONE;
            }
            let order = |row: &PatternRow| {
                let mut pattern = pattern(core::slice::from_ref(row));
                pattern.repeat.length = length;
                let events = play(&mut player_of(&pattern), 40 * STEP + STEP / 2);
                let notes = events.iter().filter_map(|(_, event)| match event {
                    On(_, note, _) => Some(*note),
                    _ => None,
                });
                notes.take(12).collect::<Vec<_>>()
            };
            assert_eq!(order(&row), order(&even), "loop of {length}");
        }
    }

    #[test]
    fn repeats_share_the_step_and_its_length() {
        let mut row = row(60, &[0, 2]);
        row.note_steps_mut()[0].repeats = 4;
        row.note_steps_mut()[0].ramp = -100;
        row.note_steps_mut()[0].length = StepLength::from_steps(0.5);
        row.note_steps_mut()[2].repeats = 2;
        row.note_steps_mut()[2].length = StepLength::from_steps(1.75);
        let mut player = player(&[row]);
        assert_eq!(
            play(&mut player, 4 * STEP),
            [
                (0, On(0, 60, 100)),
                (125, Off(0)),
                (250, On(0, 60, 67)),
                (375, Off(0)),
                (500, On(0, 60, 34)),
                (625, Off(0)),
                (750, On(0, 60, 1)),
                (875, Off(0)),
                (2000, On(0, 60, 100)),
                (2500, Off(0)),
                (2500, On(0, 60, 100)),
                (3750, Off(0)),
            ]
        );
    }

    #[test]
    fn a_note_ends_the_repeats_before_it_and_an_empty_step_does_not() {
        for next_on in [true, false] {
            let mut row = row(60, &[0]);
            row.note_steps_mut()[0].repeats = 2;
            row.note_steps_mut()[0].offset = StepOffset::MAX;
            row.note_steps_mut()[1].on = next_on;
            row.note_steps_mut()[1].pitch = 7;
            let events = play(&mut player(&[row]), STEP + STEP / 2);
            assert_eq!(starts_of(&events, 0), [STEP / 2, STEP]);
            let last = if next_on { 67 } else { 60 };
            assert_eq!(events.last(), Some(&(STEP, On(0, last, 100))));
        }
    }

    #[test]
    fn a_step_slides_only_from_a_note_that_reaches_it() {
        let mut row = row(60, &[0, 1, 3]);
        row.note_steps_mut()[1].slide = true;
        row.note_steps_mut()[1].pitch = 5;
        row.note_steps_mut()[3].slide = true;
        assert_eq!(
            play(&mut player(&[row]), 5 * STEP),
            [
                (0, On(0, 60, 100)),
                (STEP, Slide(0, 65, 100)),
                (2 * STEP, Off(0)),
                (3 * STEP, On(0, 60, 100)),
                (4 * STEP, Off(0)),
            ]
        );
    }

    #[test]
    fn only_the_first_repeat_slides() {
        let mut row = row(60, &[0, 1]);
        row.note_steps_mut()[1].slide = true;
        row.note_steps_mut()[1].repeats = 2;
        assert_eq!(
            play(&mut player(&[row]), 2 * STEP),
            [
                (0, On(0, 60, 100)),
                (STEP, Slide(0, 60, 100)),
                (STEP + STEP / 2, Off(0)),
                (STEP + STEP / 2, On(0, 60, 100)),
            ]
        );
    }

    #[test]
    fn a_step_skipped_by_chance_leaves_the_note_alone() {
        let mut row = row(60, &[0, 1]);
        row.note_steps_mut()[0].length = StepLength::from_steps(3.0);
        row.note_steps_mut()[1].chance = 0;
        assert_eq!(
            play(&mut player(&[row]), 4 * STEP),
            [(0, On(0, 60, 100)), (3 * STEP, Off(0))]
        );
    }

    #[test]
    fn chance_is_how_often_a_step_plays() {
        let mut row = row(60, &[0]);
        row.settings.step_count = 1;
        row.note_steps_mut()[0].chance = 30;
        let events = play(&mut player(&[row]), 2_000 * STEP);
        let played = starts_of(&events, 0).len();
        assert!((500..700).contains(&played), "{played} of 2000");
    }

    #[test]
    fn an_edit_moves_the_step_that_waits() {
        let mut player = player(&[row(60, &[0, 1])]);
        play(&mut player, STEP / 4);
        let edit = |offset| PatternEdit::SetNoteStep {
            row: 0,
            step: 1,
            value: NoteStep {
                on: true,
                offset,
                ..NoteStep::default()
            },
        };
        let _ = player.edit(edit(StepOffset::MAX));
        assert!(starts_of(&play(&mut player, STEP), 0).is_empty());
        // Its new time has passed.
        let _ = player.edit(edit(StepOffset::MIN));
        let events = play(&mut player, 2 * STEP);
        assert_eq!(starts_of(&events, 0), [0]);
    }

    #[test]
    fn an_edit_changes_the_repeats_that_are_left() {
        let mut row = row(60, &[0]);
        row.note_steps_mut()[0].repeats = 4;
        let mut player = player(&[row]);
        play(&mut player, STEP / 3);
        let _ = player.edit(set_on(0, 0));
        assert!(starts_of(&play(&mut player, 2 * STEP), 0).is_empty());
    }

    #[test]
    fn a_row_edited_before_the_first_frame_restarts_with_the_loop() {
        let mut row = row(60, &[]);
        row.settings.step_count = 3;
        let mut pattern = pattern(&[row]);
        pattern.repeat.length = 4;
        let mut player = player_of(&pattern);
        let _ = player.edit(set_on(0, 0));
        let events = play(&mut player, 8 * STEP);
        assert_eq!(starts_of(&events, 0), [0, 3000, 4000, 7000]);
    }

    #[test]
    fn a_shorter_loop_leaves_a_slow_row_waiting_for_its_end() {
        let mut row = row(60, &[0]);
        row.settings.rate = Rate::new(NoteValue::Whole, RateFeel::Straight);
        let mut player = player(&[row]);
        play(&mut player, 9 * STEP + 1);
        let _ = player.edit(PatternEdit::SetLoop(PatternLoop {
            length: 4,
            restart_rows: true,
        }));
        let events = play(&mut player, 4 * STEP);
        assert_eq!(starts_of(&events, 0), [3 * STEP - 1]);
    }

    #[test]
    fn a_stopped_player_does_nothing() {
        let mut player = player(&[row(60, &[0])]);
        assert_eq!(player.stop(), 0);
        assert!(play(&mut player, 5 * STEP).is_empty());
    }

    #[test]
    fn steps_start_and_end_on_their_frames() {
        let mut row = row(60, &[0, 1, 4]);
        row.note_steps_mut()[1].pitch = -12;
        row.note_steps_mut()[1].velocity = 30;
        row.note_steps_mut()[4].length = StepLength::from_steps(2.5);
        let mut player = player(&[row]);
        assert_eq!(
            play(&mut player, 8 * STEP),
            [
                (0, On(0, 60, 100)),
                (STEP, Off(0)),
                (STEP, On(0, 48, 30)),
                (2 * STEP, Off(0)),
                (4 * STEP, On(0, 60, 100)),
                (6 * STEP + STEP / 2, Off(0)),
            ]
        );
    }

    #[test]
    fn the_next_note_cuts_a_long_one_and_an_empty_step_does_not() {
        let mut row = row(60, &[0, 3]);
        row.note_steps_mut()[0].length = StepLength::from_steps(8.0);
        let mut player = player(&[row]);
        assert_eq!(
            play(&mut player, 4 * STEP),
            [
                (0, On(0, 60, 100)),
                (3 * STEP, Off(0)),
                (3 * STEP, On(0, 60, 100)),
            ]
        );
    }

    #[test]
    fn each_row_has_its_own_rate_and_length() {
        let mut fast = row(60, &[0]);
        fast.settings.step_count = 3;
        let mut slow = row(40, &[0]);
        slow.settings.step_count = 1;
        slow.settings.rate = Rate::new(NoteValue::Eighth, RateFeel::Triplet);
        let mut player = player(&[fast, slow]);
        let events = play(&mut player, 8 * STEP);
        assert_eq!(starts_of(&events, 0), [0, 3 * STEP, 6 * STEP]);
        // Three in the time of two eighths.
        assert_eq!(starts_of(&events, 1), [0, 1334, 2667, 4000, 5334, 6667]);
    }

    #[test]
    fn swing_delays_every_second_step_and_full_notes_still_touch() {
        let mut row = row(60, &[0, 1, 2, 3]);
        row.settings.swing = Swing::from_percent(75.0);
        let mut player = player(&[row]);
        let events = play(&mut player, 4 * STEP);
        assert_eq!(starts_of(&events, 0), [0, 1500, 2000, 3500]);
        assert_eq!(ends_of(&events, 0), [1500, 2000, 3500]);
    }

    #[test]
    fn rows_restart_with_the_loop_or_run_free() {
        for (restart_rows, expected) in [(true, vec![0, 3, 4, 7, 8, 11]), (false, vec![0, 3, 6, 9])]
        {
            let mut row = row(60, &[0]);
            row.settings.step_count = 3;
            let mut pattern = pattern(&[row]);
            pattern.repeat = PatternLoop {
                length: 4,
                restart_rows,
            };
            let mut player = player_of(&pattern);
            let events = play(&mut player, 12 * STEP);
            let steps: Vec<_> = starts_of(&events, 0).iter().map(|at| at / STEP).collect();
            assert_eq!(steps, expected);
        }
    }

    #[test]
    fn a_note_keeps_its_length_across_the_end_of_the_loop() {
        let mut row = row(60, &[3]);
        row.note_steps_mut()[3].length = StepLength::from_steps(3.0);
        let mut pattern = pattern(&[row]);
        pattern.repeat.length = 4;
        let mut player = player_of(&pattern);
        assert_eq!(
            play(&mut player, 7 * STEP),
            [(3 * STEP, On(0, 60, 100)), (6 * STEP, Off(0))]
        );
    }

    #[test]
    fn directions_play_the_steps_in_order() {
        for (direction, expected) in [
            (Direction::Forward, [0, 1, 2, 3, 0, 1, 2, 3, 0]),
            (Direction::Backward, [3, 2, 1, 0, 3, 2, 1, 0, 3]),
            (Direction::BackAndForth, [0, 1, 2, 3, 2, 1, 0, 1, 2]),
        ] {
            assert_eq!(steps_played(direction, 4, 9), expected, "{direction:?}");
        }
        assert_eq!(steps_played(Direction::BackAndForth, 1, 3), [0, 0, 0]);
        assert_eq!(steps_played(Direction::BackAndForth, 2, 4), [0, 1, 0, 1]);
    }

    #[test]
    fn random_directions_reach_every_step() {
        let random = steps_played(Direction::Random, 4, 200);
        let walk = steps_played(Direction::RandomWalk, 4, 200);
        assert_eq!(walk[0], 0);
        for pair in walk.windows(2) {
            assert_eq!((4 + pair[0] - pair[1]) % 2, 1, "{pair:?}");
        }
        for steps in [random, walk] {
            for step in 0..4 {
                assert!(steps.contains(&step));
            }
        }
    }

    #[test]
    fn muting_ends_the_note_and_keeps_the_position() {
        let mut player = player(&[row(60, &[0, 1, 2, 3])]);
        play(&mut player, STEP / 2);
        let mut settings = player.bank.selected().rows[0].settings;
        settings.muted = true;
        assert_eq!(player.edit(PatternEdit::SetRow { row: 0, settings }), 1);
        assert!(play(&mut player, 2 * STEP).is_empty());
        assert_eq!(player.position().steps[0], Some(2));
        settings.muted = false;
        assert_eq!(player.edit(PatternEdit::SetRow { row: 0, settings }), 0);
        assert_eq!(
            play(&mut player, STEP),
            [(STEP / 2, On(0, 60, 100))],
            "step 4 plays on time"
        );
    }

    #[test]
    fn a_row_keeps_its_lane_and_note_when_others_come_and_go() {
        let mut long = row(50, &[0]);
        long.note_steps_mut()[0].length = StepLength::from_steps(6.0);
        let mut player = player(&[row(40, &[0]), long]);
        play(&mut player, STEP / 2);
        assert_eq!(player.edit(PatternEdit::RemoveRow { row: 0 }), 0b01);
        let settings = RowSettings::default();
        assert_eq!(player.edit(PatternEdit::InsertRow { row: 0, settings }), 0);
        assert_eq!(player.edit(PatternEdit::InsertRow { row: 0, settings }), 0);
        let events = play(&mut player, 7 * STEP);
        assert_eq!(events, [(5 * STEP + STEP / 2, Off(1))]);
        let mut lanes: Vec<_> = player.rows.iter().map(|row| row.lane).collect();
        lanes.sort_unstable();
        assert!(lanes.iter().copied().eq(0..MAX_ROWS as u8));
    }

    #[test]
    fn a_lane_tells_its_row_whatever_the_pitch_of_the_step() {
        let mut high = row(36, &[0]);
        high.note_steps_mut()[0].pitch = 2;
        let mut player = player(&[row(50, &[]), high, row(38, &[0])]);
        let _ = player.edit(PatternEdit::MoveRow { row: 2, to: 0 });
        let event = player.advance().unwrap();
        let mut notes: Vec<_> = (0..MAX_ROWS)
            .filter_map(|lane| Some((player.row_on_lane(lane)?, event.started(lane)?.0)))
            .collect();
        notes.sort_unstable();
        assert_eq!(notes, [(0, 38), (2, 38)]);
        let _ = player.edit(PatternEdit::RemoveRow { row: 1 });
        let rows = (0..MAX_ROWS).filter_map(|lane| player.row_on_lane(lane));
        assert_eq!(rows.count(), 2);
    }

    #[test]
    fn rows_play_the_same_while_they_change_places() {
        let mut long = row(50, &[1]);
        long.note_steps_mut()[1].length = StepLength::from_steps(5.0);
        long.settings.step_count = 7;
        let mut values = param_row(&[(0, 50.0), (3, -20.0)]);
        values.settings.step_count = 5;
        let rows = [row(40, &[0, 2, 3]), long, values];
        let mut still = player(&rows);
        let mut moved = player(&rows);
        let mut order = [0, 1, 2];
        let mut start = 0;
        for (from, to) in [(0, 2), (1, 0), (2, 1), (2, 0), (0, 1)] {
            let (row, place) = (from as u8, to as u8);
            assert_eq!(moved.edit(PatternEdit::MoveRow { row, to: place }), 0);
            move_item(&mut order, from, to);
            let frames = 3 * STEP + STEP / 3;
            assert_eq!(
                play(&mut moved, frames),
                play(&mut still, frames),
                "after {start} frames"
            );
            start += frames;
            for (place, row) in order.into_iter().enumerate() {
                assert_eq!(moved.values()[place], still.values()[row]);
                assert_eq!(moved.position().steps[place], still.position().steps[row]);
            }
        }
    }

    #[test]
    fn a_new_row_joins_on_the_grid() {
        let mut player = player(&[row(40, &[])]);
        play(&mut player, 2 * STEP + STEP / 3);
        let _ = player.edit(PatternEdit::InsertRow {
            row: 1,
            settings: RowSettings::default(),
        });
        for step in 0..2 {
            let _ = player.edit(set_on(1, step));
        }
        let events = play(&mut player, 2 * STEP);
        assert_eq!(
            starts_of(&events, 1),
            [STEP - STEP / 3, 2 * STEP - STEP / 3]
        );
    }

    #[test]
    fn another_rate_keeps_the_row_in_time() {
        let mut player = player(&[row(60, &[0, 1, 2, 3, 4, 5, 6, 7])]);
        play(&mut player, STEP + 1);
        let mut settings = player.bank.selected().rows[0].settings;
        settings.rate = Rate::new(NoteValue::Eighth, RateFeel::Straight);
        let _ = player.edit(PatternEdit::SetRow { row: 0, settings });
        let events = play(&mut player, 4 * STEP);
        assert_eq!(starts_of(&events, 0), [STEP - 1, 3 * STEP - 1]);
        assert_eq!(player.position().steps[0], Some(3));
    }

    #[test]
    fn an_edit_between_two_frames_does_not_repeat_or_skip_a_step() {
        // Slow enough that a tick lasts several frames.
        let mut player = TestPlayer::new(192_000.0);
        player.set_tempo_bpm(30.0);
        let _ = player.set_pattern(&pattern(&[row(60, &[0, 1])]));
        let _ = player.start();
        let mut settings = player.bank.selected().rows[0].settings;
        let mut starts = 0;
        for frame in 0..100_000 {
            starts += usize::from(player.advance().is_some_and(|event| event.note_on != 0));
            settings.swing = Swing::from_percent(50.0 + (frame % 2) as f32 / 12.0);
            let _ = player.edit(PatternEdit::SetRow { row: 0, settings });
        }
        assert_eq!(starts, 2);
    }

    #[test]
    fn a_shorter_loop_ends_at_its_next_multiple() {
        let mut row = row(60, &[0]);
        row.settings.step_count = 16;
        let mut player = player(&[row]);
        play(&mut player, 9 * STEP + 1);
        let _ = player.edit(PatternEdit::SetLoop(PatternLoop {
            length: 4,
            restart_rows: true,
        }));
        let events = play(&mut player, 8 * STEP);
        assert_eq!(starts_of(&events, 0), [3 * STEP - 1, 7 * STEP - 1]);
    }

    #[test]
    fn a_row_made_shorter_goes_back_to_its_start() {
        for direction in Direction::ALL {
            let mut row = row(60, &[]);
            row.settings.direction = direction;
            let mut player = player(&[row]);
            play(&mut player, 7 * STEP + 1);
            let mut settings = player.bank.selected().rows[0].settings;
            settings.step_count = 2;
            let _ = player.edit(PatternEdit::SetRow { row: 0, settings });
            for _ in 0..4 {
                play(&mut player, STEP);
                assert!(player.position().steps[0].unwrap() < 2, "{direction:?}");
            }
        }
    }

    #[test]
    fn resuming_continues_and_starting_begins_again() {
        let mut row = row(60, &[0, 1, 2, 3]);
        for (pitch, step) in row.note_steps_mut()[..4].iter_mut().enumerate() {
            step.pitch = pitch as i8;
        }
        let mut player = player(&[row]);
        play(&mut player, STEP + 1);
        assert_eq!(player.stop(), 1);
        assert!(play(&mut player, 10 * STEP).is_empty());
        player.resume();
        assert_eq!(play(&mut player, STEP), [(STEP - 1, On(0, 62, 100))]);
        assert_eq!(player.start(), 1);
        assert_eq!(play(&mut player, 1), [(0, On(0, 60, 100))]);
    }

    #[test]
    fn another_pattern_plays_from_its_start() {
        let mut player = player(&[row(60, &[0])]);
        play(&mut player, STEP / 2);
        assert_eq!(player.set_pattern(&pattern(&[row(70, &[0])])), 1);
        assert_eq!(play(&mut player, 1), [(0, On(0, 70, 100))]);
    }

    #[test]
    fn midi_clock_times_the_steps() {
        let mut player = player(&[row(60, &[0, 1])]);
        player.set_external_clock(true);
        let _ = player.start();
        // A slow estimate of a clock that sends a pulse every 100 frames.
        player.set_tempo_bpm(150.0);
        assert!(play(&mut player, STEP).is_empty(), "waits for the clock");
        let mut starts = Vec::new();
        for pulse in 0..12 {
            player.midi_clock_tick();
            for (frame, event) in play(&mut player, 100) {
                if matches!(event, On(..)) {
                    starts.push(pulse * 100 + frame);
                }
            }
        }
        assert_eq!(starts, [0, 600]);
        assert!(play(&mut player, 10 * STEP).is_empty(), "stops with it");
    }

    #[test]
    fn notes_that_keys_step_end_without_a_midi_clock() {
        let mut player = with_keys(RunMode::KeyStep, Transpose::Off);
        player.set_external_clock(true);
        press(&mut player, 48);
        let events = play(&mut player, STEP + 1);
        assert_eq!(events, [(0, On(0, 60, 100)), (STEP, Off(0))]);
    }

    #[test]
    fn a_pattern_joins_the_midi_clock_on_a_sixteenth_after_one_that_keys_ran() {
        for run in [RunMode::KeyStart { rewind: true }, RunMode::KeyStep] {
            for held in [false, true] {
                let mut first = melody(run, Transpose::Off);
                first.repeat.length = 1;
                let mut player = stopped([first, pattern(&[row(72, &[0, 1])])]);
                player.set_external_clock(true);
                let _ = player.start();
                let mut starts = Vec::new();
                for pulse in 0..48u8 {
                    if pulse == 27 && held {
                        press(&mut player, 48);
                    }
                    if pulse == 28 {
                        select(&mut player, 1, true);
                    }
                    player.midi_clock_tick();
                    player.set_pulses_before_beat((6 - (pulse + 1) % 6) % 6);
                    let events = play(&mut player, STEP / 6);
                    if notes_of(&events).contains(&72) {
                        starts.push(pulse);
                    }
                }
                assert_eq!(starts, [30, 36], "{run:?} {held}");
            }
        }
    }

    #[test]
    fn a_late_clock_jump_never_leaves_a_note_without_an_end() {
        let mut row = row(60, &[0, 1, 2, 3, 4, 5, 6, 7]);
        row.settings.rate = Rate::new(NoteValue::SixtyFourth, RateFeel::Triplet);
        for step in row.note_steps_mut() {
            step.length = StepLength::MIN;
        }
        let mut player = player(&[row]);
        player.set_external_clock(true);
        let _ = player.start();
        player.set_tempo_bpm(30.0);
        let mut sounding = 0_i32;
        for _ in 0..100 {
            player.midi_clock_tick();
            for (_, event) in play(&mut player, 10) {
                sounding += if matches!(event, On(..)) { 1 } else { -1 };
                assert!((0..=1).contains(&sounding));
            }
        }
        play(&mut player, STEP);
        assert_eq!(player.stop(), 0, "the last note ended");
    }

    #[test]
    fn rows_keep_their_values_when_others_come_and_go_after_the_last_key() {
        let mut rows = pattern(&[param_row(&[(0, 50.0)]), param_row(&[(0, -20.0)])]);
        rows.keys.run = RunMode::KeyStart { rewind: true };
        let mut player = stopped([rows]);
        press(&mut player, 48);
        play(&mut player, 10);
        let _ = player.set_keys_held(false);
        let settings = RowSettings::for_param(ParamSettings::default());
        for (edit, expected) in [
            (
                PatternEdit::InsertRow { row: 1, settings },
                [0.5, 0.0, -0.2],
            ),
            (PatternEdit::RemoveRow { row: 0 }, [0.0, -0.2, 0.0]),
            (PatternEdit::RemoveRow { row: 0 }, [-0.2, 0.0, 0.0]),
        ] {
            player.edit_bank(BankEdit::Pattern { pattern: 0, edit });
            play(&mut player, 10);
            assert_eq!(player.values()[..3], expected);
        }
    }

    #[test]
    fn a_display_sees_the_position_in_the_loop() {
        let mut player = player(&[row(60, &[])]);
        assert_eq!(player.position(), PatternPosition::default());
        play(&mut player, 18 * STEP + 1);
        assert_eq!(player.position().sixteenth, 2);
        assert_eq!(player.position().steps[0], Some(2));
    }

    #[test]
    fn a_parameter_row_holds_its_value_until_the_next_step() {
        let row = param_row(&[(1, 40.0), (3, -100.0)]);
        let mut player = player(&[self::row(60, &[]), row]);
        assert_eq!(
            value_changes(&mut player, 1, 6 * STEP),
            [(STEP, 0.4), (3 * STEP, -1.0)]
        );
        // The next pass of the loop starts with what the last one left.
        assert_eq!(value_changes(&mut player, 1, 12 * STEP), [(11 * STEP, 0.4)]);
    }

    #[test]
    fn a_skipped_value_changes_nothing() {
        let mut row = param_row(&[(0, 40.0), (1, 80.0)]);
        row.param_steps_mut()[1].chance = 0;
        assert_eq!(value_changes(&mut player(&[row]), 0, 3 * STEP), [(0, 0.4)]);
    }

    #[test]
    fn a_value_glides_most_of_the_way_in_the_glide_time() {
        let mut row = param_row(&[(1, 100.0)]);
        set_glide(&mut row, 0.1);
        let mut player = player(&[row]);
        play(&mut player, STEP);
        assert_eq!(player.values()[0], 0.0);
        // The curve of the test player makes it a tenth of a second.
        play(&mut player, SAMPLE_RATE as usize / 10);
        let value = player.values()[0];
        assert!((value - 0.632).abs() < 0.01, "{value}");
        play(&mut player, 9 * STEP);
        assert_eq!(player.values()[0], 1.0);
        assert!(!player.moving);
    }

    #[test]
    fn a_row_changes_the_glide_time_of_another() {
        let mut row = param_row(&[(1, 100.0)]);
        set_glide(&mut row, 0.0);
        let mut time = param_row(&[(0, 100.0), (2, -100.0)]);
        time.settings.kind = RowKind::Param(ParamSettings {
            target: ParamTarget::GlideTime { row: 0 },
            amount: Percent::from_percent(50.0),
            ..ParamSettings::default()
        });
        let mut player = player(&[row, time]);
        play(&mut player, 2 * STEP);
        let value = player.values()[0];
        // A step lasts an eighth of a second.
        assert!((value - (1.0 - libm::expf(-0.25))).abs() < 0.01, "{value}");
        // Without a glide time the value is there at once.
        play(&mut player, 1);
        assert_eq!(player.values()[0], 1.0);
    }

    #[test]
    fn a_row_that_is_muted_or_stopped_leaves_its_parameter_alone() {
        let mut player = player(&[param_row(&[(0, 50.0), (2, 70.0)])]);
        play(&mut player, 1);
        assert_eq!(player.values()[0], 0.5);
        let mut settings = player.bank.selected().rows[0].settings;
        for (muted, value) in [(true, 0.0), (false, 0.5)] {
            settings.muted = muted;
            let _ = player.edit(PatternEdit::SetRow { row: 0, settings });
            play(&mut player, 1);
            assert_eq!(player.values()[0], value);
        }
        let _ = player.stop();
        assert_eq!(player.values()[0], 0.0);
        player.resume();
        play(&mut player, 1);
        assert_eq!(player.values()[0], 0.5);
        let _ = player.start();
        assert_eq!(player.values()[0], 0.0);
    }

    #[test]
    fn the_value_that_a_row_holds_follows_its_step() {
        let mut player = player(&[param_row(&[(0, 50.0)])]);
        play(&mut player, STEP);
        for (step, expected) in [(1, 0.5), (0, -0.2)] {
            let _ = player.edit(PatternEdit::SetParamStep {
                row: 0,
                step,
                value: ParamStep {
                    on: step == 0,
                    value: Percent::from_percent(-20.0),
                    ..ParamStep::default()
                },
            });
            play(&mut player, 1);
            assert_eq!(player.values()[0], expected);
        }
    }

    #[test]
    fn values_move_with_their_rows() {
        let mut player = player(&[param_row(&[(0, 50.0)])]);
        play(&mut player, 10);
        let settings = RowSettings::default();
        let _ = player.edit(PatternEdit::InsertRow { row: 0, settings });
        play(&mut player, 1);
        assert_eq!(player.values()[..2], [0.0, 0.5]);
        let _ = player.edit(PatternEdit::RemoveRow { row: 1 });
        play(&mut player, 1);
        assert_eq!(*player.values(), [0.0; MAX_ROWS]);
    }

    #[test]
    fn a_row_that_changes_its_kind_starts_afresh() {
        let mut player = player(&[row(60, &[0])]);
        play(&mut player, 1);
        let settings = RowSettings::for_param(ParamSettings::default());
        // Its note ends, also when the row is muted at the same time.
        let muted = RowSettings {
            muted: true,
            ..settings
        };
        assert_eq!(
            player.edit(PatternEdit::SetRow {
                row: 0,
                settings: muted
            }),
            1
        );
        let _ = player.edit(PatternEdit::SetRow { row: 0, settings });
        let _ = player.edit(PatternEdit::SetParamStep {
            row: 0,
            step: 1,
            value: ParamStep {
                on: true,
                value: Percent::MAX,
                ..ParamStep::default()
            },
        });
        assert!(play(&mut player, 2 * STEP).is_empty());
        assert_eq!(player.values()[0], 1.0);
        let settings = RowSettings::default();
        let _ = player.edit(PatternEdit::SetRow { row: 0, settings });
        play(&mut player, 1);
        assert_eq!(player.values()[0], 0.0);
    }

    #[test]
    fn whatever_the_steps_and_edits_every_note_ends_once() {
        let mut random = Pcg32::seed_from_u64(7);
        let mut player = player(&[row(60, &[]), row(50, &[]), row(40, &[])]);
        let mut sounding = [false; MAX_ROWS];
        for edit in 0..3_000 {
            let mut pick = |count: u32| random.next_u32() % count;
            let row = pick(player.bank.selected().rows.len() as u32) as u8;
            let edit = match edit % 10 {
                0 => PatternEdit::SetLoop(PatternLoop {
                    length: 1 + pick(20) as u16,
                    restart_rows: pick(4) != 0,
                }),
                1 | 2 => PatternEdit::SetRow {
                    row,
                    settings: RowSettings {
                        step_count: 1 + pick(8) as u8,
                        rate: Rate::all().nth(pick(21) as usize).unwrap(),
                        direction: Direction::ALL[pick(5) as usize],
                        swing: Swing::from_percent(50.0 + pick(26) as f32),
                        muted: pick(6) == 0,
                        ..RowSettings::default()
                    },
                },
                _ => PatternEdit::SetNoteStep {
                    row,
                    step: pick(8) as u8,
                    value: NoteStep {
                        on: pick(4) != 0,
                        slide: pick(3) == 0,
                        length: StepLength::from_steps(pick(30) as f32 / 10.0),
                        offset: StepOffset::from_percent(pick(101) as f32 - 50.0),
                        repeats: 1 + pick(8) as u8,
                        ramp: pick(201) as u8 as i8,
                        chance: pick(150) as u8,
                        ..NoteStep::default()
                    },
                },
            };
            let mut ended = player.edit(edit);
            for _ in 0..150 {
                let event = player.advance().unwrap_or(PatternEvent::EMPTY);
                ended |= event.note_off;
                for (lane, sounding) in sounding.iter_mut().enumerate() {
                    if ended & lane_bit(lane) != 0 {
                        *sounding = false;
                    }
                    if event.started(lane).is_some() {
                        assert_eq!(*sounding, event.slides(lane), "{edit:?}");
                        *sounding = true;
                    }
                }
                ended = 0;
            }
        }
        let ended = player.stop();
        for (lane, sounding) in sounding.into_iter().enumerate() {
            assert_eq!(sounding, ended & lane_bit(lane) != 0);
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Change {
        Off(usize),
        On(usize, u8, u8),
        Slide(usize, u8, u8),
    }
    use Change::{Off, On, Slide};

    #[test]
    fn a_gate_row_opens_and_closes_without_a_note() {
        let mut player = player(&[gate_row(&[0, 2]), row(60, &[1])]);
        assert!(player.has_gate_row() && !player.is_gate_open());
        assert_eq!(
            gates(&mut player, 3 * STEP),
            [(0, open(0)), (STEP, GateChange::Close), (2 * STEP, open(0)),]
        );
        let _ = player.start();
        assert!(starts_of(&play(&mut player, 3 * STEP), 0).is_empty());
    }

    #[test]
    fn a_gate_step_carries_its_pitch_velocity_and_slide() {
        let mut gate = gate_row(&[0, 1]);
        let steps = gate.note_steps_mut();
        steps[1] = NoteStep {
            length: StepLength::HALF,
            pitch: -5,
            velocity: 30,
            slide: true,
            ..steps[1]
        };
        let slide = GateChange::Open {
            pitch: -5,
            velocity: 30,
            slide: true,
        };
        assert_eq!(
            gates(&mut player(&[gate]), 2 * STEP),
            [
                (0, open(0)),
                (STEP, slide),
                (STEP + STEP / 2, GateChange::Close),
            ]
        );
    }

    #[test]
    fn with_key_step_the_gate_waits_for_the_next_key_or_none() {
        let mut pattern = pattern(&[gate_row(&[0, 1])]);
        pattern.rows[0].settings.step_count = 3;
        pattern.keys.run = RunMode::KeyStep;
        let mut player = stopped([pattern]);
        for _ in 0..2 {
            press(&mut player, 60);
            assert_eq!(gates(&mut player, 4 * STEP), [(0, open(0))]);
            assert!(player.is_gate_open());
        }
        // The step is off.
        press(&mut player, 60);
        assert_eq!(gates(&mut player, STEP), [(0, GateChange::Close)]);
        press(&mut player, 60);
        assert_eq!(gates(&mut player, STEP), [(0, open(0))]);
        let _ = player.set_keys_held(false);
        assert!(!player.is_gate_open());
    }

    #[test]
    fn a_muted_gate_row_leaves_the_keys_alone() {
        let mut player = player(&[gate_row(&[0])]);
        assert!(player.gates_keys());
        let settings = RowSettings {
            muted: true,
            ..gate_row(&[]).settings
        };
        let _ = player.edit(PatternEdit::SetRow { row: 0, settings });
        assert!(!player.gates_keys() && !player.is_gate_open());
    }

    /// Plays `frames` frames and lists what the gate does at which.
    fn gates(player: &mut TestPlayer, frames: usize) -> Vec<(usize, GateChange)> {
        let events = (0..frames).map(|frame| (frame, player.advance()));
        let changes = events.filter_map(|(frame, event)| Some((frame, event?.gate?)));
        changes.collect()
    }

    fn open(pitch: i8) -> GateChange {
        GateChange::Open {
            pitch,
            velocity: NoteStep::default().velocity,
            slide: false,
        }
    }

    fn gate_row(on: &[usize]) -> PatternRow {
        let mut row = row(0, on);
        row.settings.kind = RowKind::Gate;
        row
    }

    /// Plays `frames` frames and lists what happens at which.
    fn play(player: &mut TestPlayer, frames: usize) -> Vec<(usize, Change)> {
        let mut changes = Vec::new();
        for frame in 0..frames {
            let Some(event) = player.advance() else {
                continue;
            };
            for lane in 0..MAX_ROWS {
                if event.ended(lane) {
                    changes.push((frame, Off(lane)));
                }
                if event.started(lane).is_some() {
                    let velocity = event.velocities[lane];
                    let change = if event.slides(lane) { Slide } else { On };
                    changes.push((frame, change(lane, event.notes[lane], velocity)));
                }
            }
        }
        changes
    }

    fn starts_of(events: &[(usize, Change)], row: usize) -> Vec<usize> {
        let started = |event: &Change| matches!(event, On(lane, ..) if *lane == row);
        let events = events.iter().filter(|(_, event)| started(event));
        events.map(|(frame, _)| *frame).collect()
    }

    fn ends_of(events: &[(usize, Change)], row: usize) -> Vec<usize> {
        let events = events.iter().filter(|(_, event)| *event == Off(row));
        events.map(|(frame, _)| *frame).collect()
    }

    fn steps_played(direction: Direction, step_count: u8, count: usize) -> Vec<u8> {
        let mut row = row(60, &[]);
        row.settings.direction = direction;
        row.settings.step_count = step_count;
        let mut pattern = pattern(&[row]);
        pattern.repeat.restart_rows = false;
        let mut player = player_of(&pattern);
        (0..count)
            .map(|_| {
                play(&mut player, STEP);
                player.position().steps[0].unwrap()
            })
            .collect()
    }

    fn set_on(row: u8, step: u8) -> PatternEdit {
        PatternEdit::SetNoteStep {
            row,
            step,
            value: NoteStep {
                on: true,
                ..NoteStep::default()
            },
        }
    }

    /// The frames at which the value of `row` changes, and what it is then.
    fn value_changes(player: &mut TestPlayer, row: usize, frames: usize) -> Vec<(usize, f32)> {
        let mut changes = Vec::new();
        let mut value = player.values()[row];
        for frame in 0..frames {
            player.advance();
            let changed = player.take_changed_values().map(|values| values[row]);
            if let Some(new) = changed
                && new != value
            {
                changes.push((frame, new));
                value = new;
            }
            assert_eq!(player.values()[row], value);
        }
        changes
    }

    /// Makes every step glide, for `seconds` with the curve of [`TestPlayer`].
    fn set_glide(row: &mut PatternRow, seconds: f32) {
        row.settings.kind = RowKind::Param(ParamSettings {
            glide: Percent::from_percent(seconds * 100.0),
            ..ParamSettings::default()
        });
        for step in row.param_steps_mut() {
            step.glide = true;
        }
    }

    /// Two started patterns with a loop of this length: one long note 60, and a
    /// short 72.
    fn two_patterns(length: u16) -> TestPlayer {
        let mut long = row(60, &[0]);
        long.note_steps_mut()[0].length = StepLength::from_steps(8.0);
        let patterns = [long, row(72, &[0])].map(|row| {
            let mut pattern = pattern(&[row]);
            pattern.repeat.length = length;
            pattern
        });
        started(patterns)
    }

    /// A stopped pattern that keys act on, see [`melody`].
    fn with_keys(run: RunMode, transpose: Transpose) -> TestPlayer {
        stopped([melody(run, transpose)])
    }

    /// A row that goes up by semitones from 60.
    fn melody(run: RunMode, transpose: Transpose) -> Pattern {
        let mut row = row(60, &[0, 1, 2, 3, 4, 5, 6, 7]);
        for (step, value) in row.note_steps_mut()[..8].iter_mut().enumerate() {
            value.pitch = step as i8;
        }
        let mut pattern = pattern(&[row]);
        pattern.keys = KeySettings { run, transpose };
        pattern
    }

    fn started<const N: usize>(patterns: [Pattern; N]) -> TestPlayer {
        let mut player = stopped(patterns);
        let _ = player.start();
        player
    }

    fn stopped<const N: usize>(patterns: [Pattern; N]) -> TestPlayer {
        let mut player = TestPlayer::new(SAMPLE_RATE);
        player.set_tempo_bpm(120.0);
        let _ = player.set_patterns(PatternBank::from_patterns(patterns, 0));
        player
    }

    fn select(player: &mut TestPlayer, pattern: u8, now: bool) {
        player.edit_bank(BankEdit::Select { pattern, now });
    }

    fn press(player: &mut TestPlayer, note: u8) {
        let _ = player.press_key(note);
    }

    fn notes_of(events: &[(usize, Change)]) -> Vec<u8> {
        let notes = events.iter().filter_map(|(_, event)| match event {
            On(_, note, _) => Some(*note),
            _ => None,
        });
        notes.collect()
    }

    /// A parameter row with these steps on, in percent.
    fn param_row(on: &[(usize, f32)]) -> PatternRow {
        let mut row = PatternRow::new(RowSettings::for_param(ParamSettings::default()));
        for &(step, value) in on {
            row.param_steps_mut()[step] = ParamStep {
                on: true,
                value: Percent::from_percent(value),
                ..ParamStep::default()
            };
        }
        row
    }

    fn row(note: u8, on: &[usize]) -> PatternRow {
        let mut row = PatternRow::new(RowSettings::for_note(note));
        for &step in on {
            row.note_steps_mut()[step].on = true;
        }
        row
    }

    fn pattern(rows: &[PatternRow]) -> Pattern {
        let mut pattern = Pattern::default();
        for row in rows {
            pattern.rows.push(row.clone()).unwrap();
        }
        pattern
    }

    fn player(rows: &[PatternRow]) -> TestPlayer {
        player_of(&pattern(rows))
    }

    /// A player that was started.
    fn player_of(pattern: &Pattern) -> TestPlayer {
        let mut player = TestPlayer::new(SAMPLE_RATE);
        player.set_tempo_bpm(120.0);
        let _ = player.set_pattern(pattern);
        let _ = player.start();
        player
    }

    /// A player with the pattern it plays.
    struct TestPlayer {
        player: PatternPlayer,
        bank: PatternBank,
    }

    impl TestPlayer {
        fn new(sample_rate: f32) -> Self {
            Self {
                player: PatternPlayer::new(sample_rate, |time| time),
                bank: PatternBank::default(),
            }
        }

        fn set_pattern(&mut self, pattern: &Pattern) -> RowMask {
            self.set_patterns(pattern.clone().into())
        }

        fn set_patterns(&mut self, bank: PatternBank) -> RowMask {
            self.bank = bank;
            self.player.set_patterns(Some(&self.bank))
        }

        /// Edits the first pattern.
        fn edit(&mut self, edit: PatternEdit) -> RowMask {
            self.edit_bank(BankEdit::Pattern { pattern: 0, edit })
        }

        fn edit_bank(&mut self, edit: BankEdit) -> RowMask {
            self.player.edit(&mut self.bank, edit)
        }

        fn advance(&mut self) -> Option<PatternEvent> {
            let ended = if self.player.is_switch_due() {
                self.player.switch(&self.bank)
            } else {
                0
            };
            let event = self.player.advance(&self.bank);
            if ended == 0 {
                return event;
            }
            let mut event = event.unwrap_or(PatternEvent::EMPTY);
            event.note_off |= ended;
            Some(event)
        }
    }

    impl Deref for TestPlayer {
        type Target = PatternPlayer;

        fn deref(&self) -> &PatternPlayer {
            &self.player
        }
    }

    impl DerefMut for TestPlayer {
        fn deref_mut(&mut self) -> &mut PatternPlayer {
            &mut self.player
        }
    }
}
