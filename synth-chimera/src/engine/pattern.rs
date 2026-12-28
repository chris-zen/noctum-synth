//! The pattern, which plays on the same voice as the keys and moves parameters. Keys
//! can run and transpose it. The arpeggiator waits for a pattern that runs free, and
//! takes the keys from one that needs them.
//!
//! What the pattern moves lies over the patch: [`SynthEngine::sound`] is the patch with
//! it, and the patch itself stays as it is.

use core::borrow::BorrowMut;

use synth_core::{
    control::TransportCommand,
    sequencer::{
        BankEdit, GateChange, KeyEvent, MAX_ROWS, ParamTarget, Pattern, PatternBank, PatternEvent,
        PatternPosition, RowMask, RowValues,
    },
    voice::{KeyGlide, SequenceSlides},
};
use synth_placement::audio_rate;

use crate::{
    CONTROL_PERIOD, SynthEngine, param::ParamId, patch::Patch, pattern_target::pattern_target,
};

/// Keys that wait for the host to record them.
pub(super) const RECORDED_KEYS: usize = 32;

/// The parameter rows of the pattern that plays.
pub(super) type PatternRoutes = heapless::Vec<PatternRoute, MAX_ROWS>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct PatternRoute {
    /// Its place in the pattern.
    row: u8,
    target: ParamId,
    amount: f32,
}

fn routes_of(pattern: Option<&Pattern>) -> PatternRoutes {
    let rows = pattern.map_or(&[][..], |pattern| &pattern.rows);
    let routes = rows.iter().enumerate().filter_map(|(row, settings)| {
        let settings = settings.settings.param()?;
        let ParamTarget::Destination(index) = settings.target else {
            return None;
        };
        Some(PatternRoute {
            row: row as u8,
            target: pattern_target(index)?,
            amount: settings.amount.share(),
        })
    });
    routes.collect()
}

/// `patch` with what the rows move. Rows on the same parameter add up before it comes
/// to its end.
fn moved(patch: &Patch, routes: &[PatternRoute], values: &RowValues) -> Patch {
    let mut sound = *patch;
    for (index, route) in routes.iter().enumerate() {
        let same = |other: &&PatternRoute| other.target == route.target;
        if routes[..index].iter().any(|other| same(&other)) {
            continue;
        }
        let rows = routes[index..].iter().filter(same);
        let by: f32 = rows
            .map(|route| route.amount * values[usize::from(route.row)])
            .sum();
        if by != 0.0 {
            sound.set_param(route.target, patch.param(route.target) + by);
        }
    }
    sound
}

/// What a host does with patterns.
impl<Memory, Patterns> SynthEngine<Memory, Patterns>
where
    Memory: AsMut<[f32]>,
    Patterns: BorrowMut<PatternBank>,
{
    /// Plays other patterns, or none. They are neither copied nor checked in full, only
    /// their settings are brought into range: see [`PatternBank::validate`]. If the
    /// transport is on, the selected one starts at once. Those it played come back from
    /// [`Self::take_used_patterns`].
    pub fn set_patterns(&mut self, mut patterns: Option<Patterns>) {
        if let Some(patterns) = &mut patterns {
            patterns.borrow_mut().validate_settings();
        }
        let held = !self.arp_params.enabled && self.holds_keys();
        let bank = patterns.as_ref().map(|patterns| patterns.borrow());
        let ended = self.pattern.set_keys_held(held) | self.pattern.set_patterns(bank);
        self.routes = routes_of(bank.map(PatternBank::selected));
        self.patterns.replace(patterns);
        self.end_pattern_notes(ended);
        self.after_pattern_change();
        self.send_moves();
    }

    /// The patterns as edited so far, if there are any.
    pub fn patterns(&self) -> Option<&PatternBank> {
        self.patterns.current().map(|patterns| patterns.borrow())
    }

    /// Patterns that [`Self::set_patterns`] replaced, which the host may use again. What
    /// it does not collect may be dropped here.
    pub fn take_used_patterns(&mut self) -> Option<Patterns> {
        self.patterns.take_used()
    }

    /// Whether the transport is on, even if the pattern waits for a key.
    pub const fn sequencer_running(&self) -> bool {
        self.pattern.is_started()
    }

    /// Where the pattern plays, or `None` while it is stopped.
    pub fn pattern_position(&self) -> Option<PatternPosition> {
        self.pattern.is_running().then(|| self.pattern.position())
    }

    /// Whether played keys are kept for [`Self::pop_recorded_key`].
    pub const fn pattern_recording(&self) -> bool {
        self.pattern.is_recording()
    }

    /// Takes the oldest recorded key. A host that records collects them after every
    /// render call, as the queue is short.
    pub fn pop_recorded_key(&mut self) -> Option<KeyEvent> {
        self.recorded_keys.pop_front()
    }

    /// Without patterns there is nowhere to put the edit.
    pub(super) fn edit_pattern(&mut self, edit: BankEdit) {
        let Some(patterns) = self.patterns.current_mut() else {
            return;
        };
        let bank = patterns.borrow_mut();
        let ended = self.pattern.edit(bank, edit);
        // After the pattern that plays was removed, the switch does it.
        if !self.pattern.is_switch_due() {
            self.routes = routes_of(bank.get(self.pattern.playing()));
        }
        self.end_pattern_notes(ended);
        self.after_pattern_change();
        self.send_moves();
    }

    pub(super) fn run_pattern(&mut self, command: TransportCommand) {
        let ended = match command {
            TransportCommand::Start => self.pattern.stop() | self.pattern.start(),
            TransportCommand::Continue => {
                self.pattern.resume();
                0
            }
            TransportCommand::Stop => self.pattern.stop(),
        };
        self.end_pattern_notes(ended);
        self.after_pattern_change();
        self.follow_values();
    }

    pub(super) fn record_pattern(&mut self, recording: bool) {
        if !recording {
            // The host writes the keys that are held as if they ended now.
            for note in 0..128 {
                if self.recorded_down & (1 << note) != 0 {
                    self.record_release(note);
                }
            }
        }
        if let Some(patterns) = self.patterns.current() {
            self.pattern.set_recording(patterns.borrow(), recording);
        }
        self.after_pattern_change();
        self.follow_values();
    }

    /// Tells the host about the press of a key, if it records.
    pub(super) fn record_press(&mut self, note: u8, velocity: f32) {
        if !self.pattern.is_recording() || note >= 128 {
            return;
        }
        let Some(patterns) = self.patterns.current() else {
            return;
        };
        let press = KeyEvent::Press {
            note,
            velocity: libm::roundf(velocity * 127.0).clamp(1.0, 127.0) as u8,
            place: self.pattern.key_place(patterns.borrow()),
        };
        if self.recorded_keys.push_back(press).is_ok() {
            self.recorded_down |= 1 << note;
        }
    }

    pub(super) fn record_release(&mut self, note: u8) {
        if note >= 128 || self.recorded_down & (1 << note) == 0 {
            return;
        }
        self.recorded_down &= !(1 << note);
        if self.recorded_keys.is_full() {
            // Without its release a note would never be written.
            let _ = self.recorded_keys.pop_front();
        }
        let tick = self.pattern.tick();
        let _ = self
            .recorded_keys
            .push_back(KeyEvent::Release { note, tick });
    }
}

/// The keys, as the pattern has them.
impl<Memory, Patterns> SynthEngine<Memory, Patterns>
where
    Memory: AsMut<[f32]>,
    Patterns: BorrowMut<PatternBank>,
{
    /// Presses a key that no arpeggiator takes: it sounds, runs the pattern or
    /// transposes it.
    pub(super) fn press_key(&mut self, note: u8, velocity: f32) {
        if note >= 128 {
            return;
        }
        if self.pattern.has_gate_row() {
            // The gate first: whether this key joins depends on it.
            let ended = self.pattern.press_key(note);
            self.end_pattern_notes(ended);
            self.follow_gate();
            if self.pattern.steps_with_keys() {
                self.player.press_gated_key(note, velocity);
            } else {
                self.player.note_on(&mut self.pool, note, velocity);
            }
            return;
        }
        if self.pattern.takes_keys() {
            self.silent_keys |= 1 << note;
        } else {
            self.player.note_on(&mut self.pool, note, velocity);
        }
        let ended = self.pattern.press_key(note);
        self.end_pattern_notes(ended);
    }

    pub(super) fn release_key(&mut self, note: u8) {
        if note >= 128 {
            return;
        }
        let was_silent = self.silent_keys & (1 << note) != 0;
        self.silent_keys &= !(1 << note);
        // A key that was pressed again without a release may also sound.
        if !was_silent || self.player.keys().iter().any(|(key, _)| key == note) {
            self.player.note_off(&mut self.pool, note);
        }
        self.follow_released_keys();
    }

    /// Stops a pattern that keys run if the last one is gone, also one that the pedal
    /// held.
    pub(super) fn follow_released_keys(&mut self) {
        // While the arpeggiator has the keys, the notes that it ends say nothing
        // about them: see `follow_arp`. A step of each key does end.
        let arp_plays = self.arp_has_keys && !self.pattern.steps_with_keys();
        if !arp_plays && !self.holds_keys() {
            let ended = self.pattern.set_keys_held(false);
            self.end_pattern_notes(ended);
        }
        self.follow_gate();
    }

    /// Whether any key is held, sounding or not.
    fn holds_keys(&self) -> bool {
        self.silent_keys != 0 || !self.player.keys().is_empty()
    }

    /// Whether a pattern that runs free plays.
    pub(super) fn sequence_active(&self) -> bool {
        self.pattern.is_running() && self.pattern.is_in_use() && self.pattern.runs_free()
    }

    /// Has a pattern that keys run, and that only moves parameters, run while the
    /// arpeggiator, which has the keys, `plays`. One with notes would play over it.
    pub(super) fn follow_arp(&mut self, plays: bool) {
        if self.pattern.runs_free() || self.pattern.steps_with_keys() {
            return;
        }
        let playing = self.patterns.current().and_then(|patterns| {
            let bank: &PatternBank = patterns.borrow();
            bank.get(self.pattern.playing())
        });
        let only_moves = playing.is_some_and(|pattern| {
            let mut rows = pattern.rows.iter();
            rows.all(|row| row.settings.param().is_some())
        });
        if only_moves {
            let ended = self.pattern.set_keys_held(plays);
            self.end_pattern_notes(ended);
        }
    }

    /// Stops a pattern that keys run, as the arpeggiator takes them.
    pub(super) fn take_keys_from_pattern(&mut self) {
        let ended = self.pattern.give_up_keys();
        self.end_pattern_notes(ended);
        self.silent_keys = 0;
    }

    /// Has the pattern run with the keys that the arpeggiator gave back.
    pub(super) fn give_keys_to_pattern(&mut self) {
        let ended = self.pattern.set_keys_held(self.holds_keys());
        self.end_pattern_notes(ended);
    }

    /// Stops the pattern and forgets the keys, whose notes have ended.
    pub(super) fn silence_pattern(&mut self) {
        let _ = self.pattern.stop();
        let _ = self.pattern.give_up_keys();
        self.silent_keys = 0;
        self.after_pattern_change();
        self.follow_values();
    }

    /// Ends notes of the pattern. The voice then goes back to a held key.
    fn end_pattern_notes(&mut self, ended: RowMask) {
        if ended != 0 {
            let lanes: [_; MAX_ROWS] = core::array::from_fn(|lane| ended & (1 << lane) != 0);
            self.player.stop_sequence(&mut self.pool, &lanes, true);
        }
    }

    /// For everything that changes the pattern, or what runs it, between two frames.
    fn after_pattern_change(&mut self) {
        self.follow_gate();
        self.route_keys();
    }

    /// Has the keys sound through the gate row, or as usual, and closes the gate if the
    /// pattern did.
    pub(super) fn follow_gate(&mut self) {
        let gated = self.pattern.gates_keys();
        if !gated && !self.player.gates_keys() {
            return;
        }
        if self.player.gates_keys() != gated {
            self.player.gate_keys(&mut self.pool, gated);
            if !gated {
                // The keys that only the pedal held are gone.
                if !self.holds_keys() {
                    let ended = self.pattern.set_keys_held(false);
                    self.end_pattern_notes(ended);
                }
                self.player.replay_keys(&mut self.pool);
            }
        }
        if gated && !self.pattern.is_gate_open() {
            self.player.close_gate(&mut self.pool);
        }
    }
}

/// Playing it.
impl<Memory, Patterns> SynthEngine<Memory, Patterns>
where
    Memory: AsMut<[f32]>,
    Patterns: BorrowMut<PatternBank>,
{
    /// Whether the next frame may start or end a note of its own.
    #[inline]
    pub(super) fn plays_by_itself(&self) -> bool {
        self.arp_has_keys || self.pattern.is_running() || self.pattern.is_switch_due()
    }

    /// Plays the notes that start and end within a control period, and moves the
    /// parameters, all at its start: less than a millisecond early. Within one, each
    /// would have the voice compute all its coefficients again, which takes a block on
    /// the Daisy over its limit while engines change.
    #[audio_rate]
    pub(super) fn advance_period(&mut self) {
        for _ in 0..CONTROL_PERIOD {
            if self.pattern.is_switch_due() {
                self.switch_pattern();
            }
            if self.arp_has_keys
                && let Some(event) = self.arp.advance(1)
            {
                self.play_arp(event);
            }
            if self.pattern.is_running()
                && let Some(patterns) = self.patterns.current()
                && let Some(event) = self.pattern.advance(patterns.borrow())
            {
                self.play_pattern(event);
            }
        }
        self.follow_values();
    }

    // Rare, so kept out of the fast memory of the code around it.
    #[inline(never)]
    fn switch_pattern(&mut self) {
        let held = !self.arp_params.enabled && self.holds_keys();
        let Some(patterns) = self.patterns.current() else {
            return;
        };
        let bank = patterns.borrow();
        let ended = self.pattern.set_keys_held(held) | self.pattern.switch(bank);
        self.routes = routes_of(bank.get(self.pattern.playing()));
        self.end_pattern_notes(ended);
        self.after_pattern_change();
        self.send_moves();
    }

    #[inline(never)]
    fn play_pattern(&mut self, event: PatternEvent) {
        // A note starts with the values of its step.
        self.follow_values();
        self.end_pattern_notes(event.note_off);
        let glide = self.player.settings.glide != KeyGlide::Off;
        if event.note_on != 0 {
            let notes: [_; MAX_ROWS] = core::array::from_fn(|lane| event.started(lane));
            let slides = SequenceSlides {
                lanes: event.slide,
                glide,
            };
            self.player.play_sequence(&mut self.pool, &notes, slides);
        }
        match event.gate {
            Some(GateChange::Open {
                pitch,
                velocity,
                slide,
            }) => {
                let velocity = f32::from(velocity) / 127.0;
                if slide {
                    self.player
                        .slide_gate(&mut self.pool, pitch, velocity, glide);
                } else {
                    self.player.open_gate(&mut self.pool, pitch, velocity);
                }
            }
            Some(GateChange::Close) => self.player.close_gate(&mut self.pool),
            None => {}
        }
    }

    /// Moves the parameters if the values of the rows have changed.
    #[inline]
    pub(super) fn follow_values(&mut self) {
        if self.pattern.take_changed_values().is_some() && !self.routes.is_empty() {
            self.send_moves();
        }
    }

    #[inline(never)]
    fn send_moves(&mut self) {
        self.send_voice();
        self.send_effects();
    }

    /// The patch with what the pattern moves: what sounds.
    pub(super) fn sound(&self) -> Patch {
        moved(&self.patch, &self.routes, self.pattern.values())
    }
}
