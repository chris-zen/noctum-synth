//! The modulation of a voice: its LFO and envelope, the wheel and the key
//! pressure, and the matrix that routes them.
//!
//! All of it runs once per control period. What it adds is put on top of the
//! smoothed macros, not into the patch, whose smoothing would dull a fast LFO
//! or envelope.

use noctum_core::dsp::{
    envelope::DadsrEnvelope, lfo::Lfo, lfo::LfoWaveform, parameter_smoother::ParameterSmoother,
};
use noctum_placement::control_rate;

use crate::{
    macros::{ModOffsets, envelope_seconds, pitch_mod_semitones},
    patch::{LfoPatch, ModDestination, ModEnvelopePatch, ModSource, Patch},
};

/// Rounds off the steps of a MIDI wheel and of pressure.
const CONTROLLER_SMOOTHING_SECONDS: f32 = 0.01;
/// Time constant in which a change of the routes or of the envelope takes
/// effect, which would jump otherwise.
const REROUTE_SECONDS: f32 = 0.005;
/// What is left of a change below this is dropped.
const SETTLED: f32 = 1e-4;
/// Tells the random wave of the LFO apart from the noise of the exciters.
const LFO_RANDOM_ROLE: usize = 7;
const LFO2_RANDOM_ROLE: usize = 8;

/// Which of the second pair a route takes.
#[derive(Clone, Copy, Default)]
struct Second {
    lfo: bool,
    envelope: bool,
}

impl Second {
    fn of(patch: &Patch) -> Self {
        let takes = |source| {
            patch
                .modulation
                .iter()
                .any(|slot| patch.is_live(slot) && slot.source == source)
        };
        Self {
            lfo: takes(ModSource::Lfo2),
            envelope: takes(ModSource::Envelope2),
        }
    }
}

pub(super) struct Modulator {
    lfo: Lfo<1>,
    lfo_value: f32,
    tempo_bpm: f32,
    envelope: DadsrEnvelope<1>,
    envelope_value: f32,
    /// The second pair, which only runs while a route takes it.
    lfo2: Lfo<1>,
    lfo2_value: f32,
    envelope2: DadsrEnvelope<1>,
    envelope2_value: f32,
    second: Second,
    wheel: ParameterSmoother,
    wheel_target: f32,
    pressure: ParameterSmoother,
    pressure_target: f32,
    /// What the matrix adds, as the voice reads it.
    offsets: ModOffsets,
    /// What is left of the offsets from before a change of the routes.
    residue: ModOffsets,
    residue_fall: f32,
    changed: bool,
    /// Whether any slot of the matrix has a route.
    routed: bool,
}

impl Modulator {
    /// `voice` seeds the random wave. A control rate must follow.
    pub(super) fn new(control_rate: f32, voice: usize, patch: &Patch) -> Self {
        let smoother = || ParameterSmoother::new(0.0, control_rate, CONTROLLER_SMOOTHING_SECONDS);
        let mut lfo = Lfo::new_seeded(control_rate, voice, LFO_RANDOM_ROLE);
        lfo.set_depth(1.0);
        let mut lfo2 = Lfo::new_seeded(control_rate, voice, LFO2_RANDOM_ROLE);
        lfo2.set_depth(1.0);
        let mut modulator = Self {
            lfo,
            lfo_value: 0.0,
            tempo_bpm: patch.clock.bpm,
            envelope: DadsrEnvelope::analog(control_rate),
            envelope_value: 0.0,
            lfo2,
            lfo2_value: 0.0,
            envelope2: DadsrEnvelope::analog(control_rate),
            envelope2_value: 0.0,
            second: Second::of(patch),
            wheel: smoother(),
            wheel_target: 0.0,
            pressure: smoother(),
            pressure_target: 0.0,
            offsets: Default::default(),
            residue: Default::default(),
            residue_fall: residue_fall(control_rate),
            changed: false,
            routed: is_routed(patch),
        };
        modulator.set_lfo(patch);
        modulator.set_envelope(patch);
        modulator.set_lfo2(patch);
        set_envelope(&mut modulator.envelope2, &patch.envelope2);
        modulator
    }

    pub(super) fn set_control_rate(&mut self, control_rate: f32) {
        self.lfo.set_sample_rate(control_rate);
        self.envelope.set_sample_rate(control_rate);
        self.lfo2.set_sample_rate(control_rate);
        self.envelope2.set_sample_rate(control_rate);
        self.wheel.set_sample_rate(control_rate);
        self.pressure.set_sample_rate(control_rate);
        self.residue_fall = residue_fall(control_rate);
    }

    pub(super) fn set_patch(&mut self, old: &Patch, new: &Patch) {
        // Switching an LFO changes which routes are live.
        let switched = (old.lfo.enabled, old.lfo2.enabled) != (new.lfo.enabled, new.lfo2.enabled);
        if old.modulation != new.modulation || switched {
            self.routed = is_routed(new);
            self.second = Second::of(new);
        }
        if old.lfo != new.lfo || old.clock.divide != new.clock.divide {
            self.set_lfo(new);
        }
        if old.envelope != new.envelope {
            self.set_envelope(new);
        }
        if old.lfo2 != new.lfo2 || old.clock.divide != new.clock.divide {
            self.set_lfo2(new);
        }
        if old.envelope2 != new.envelope2 {
            set_envelope(&mut self.envelope2, &new.envelope2);
        }
        self.changed |= switched
            || old.modulation != new.modulation
            || old.envelope != new.envelope
            || old.envelope2 != new.envelope2
            || old.lfo.wave != new.lfo.wave
            || old.lfo2.wave != new.lfo2.wave;
    }

    /// Sets the tempo of a clock-synced LFO: the patch's, or MIDI clock's.
    pub(super) fn set_tempo(&mut self, patch: &Patch, bpm: f32) {
        self.tempo_bpm = bpm;
        self.set_lfo(patch);
        self.set_lfo2(patch);
    }

    /// Advances by one control period of a silent voice.
    pub(super) fn rest(&mut self, patch: &Patch) {
        // A note that starts now finds them where they are.
        if runs_on(&patch.lfo) {
            self.lfo_value = self.lfo.render_audio().lane(0);
        }
        if self.second.lfo && runs_on(&patch.lfo2) {
            self.lfo2_value = self.lfo2.render_audio().lane(0);
        }
    }

    pub(super) fn set_mod_wheel(&mut self, amount: f32) {
        self.wheel_target = amount;
    }

    pub(super) fn set_pressure(&mut self, amount: f32) {
        self.pressure_target = amount;
    }

    /// For a voice that was silent: nothing is left of the note before.
    pub(super) fn wake(&mut self, patch: &Patch) {
        if patch.lfo.key_sync {
            self.lfo.reset_lane(0);
            self.lfo_value = 0.0;
        }
        self.envelope.reset_lane(0);
        self.envelope_value = 0.0;
        if patch.lfo2.key_sync {
            self.lfo2.reset_lane(0);
            self.lfo2_value = 0.0;
        }
        self.envelope2.reset_lane(0);
        self.envelope2_value = 0.0;
        self.wheel.snap(self.wheel_target);
        self.pressure.snap(self.pressure_target);
        // Without a route no strike writes them anew.
        self.offsets = Default::default();
        self.residue = Default::default();
        self.changed = false;
    }

    /// Starts the envelope, and the LFO if the keys do, for a note that starts
    /// now.
    #[inline(never)]
    #[control_rate]
    pub(super) fn strike(&mut self, patch: &Patch, velocity: f32) {
        if patch.lfo.key_sync {
            self.lfo.reset_lane(0);
            self.lfo_value = 0.0;
        }
        self.envelope.trigger_lane(0);
        if patch.lfo2.key_sync {
            self.lfo2.reset_lane(0);
            self.lfo2_value = 0.0;
        }
        self.envelope2.trigger_lane(0);
        // Without a route a note need not wait for any of the rest.
        if !self.routed {
            return;
        }
        // The first step of the attack, so that a short one starts at its top.
        self.envelope_value = self.envelope.render_audio().lane(0);
        if self.second.envelope {
            self.envelope2_value = self.envelope2.render_audio().lane(0);
        }
        self.combine(patch, velocity);
    }

    pub(super) fn release(&mut self) {
        self.envelope.release_lane(0);
        self.envelope2.release_lane(0);
    }

    /// Advances by one control period.
    #[inline(never)]
    #[control_rate]
    pub(super) fn advance(&mut self, patch: &Patch, velocity: f32) {
        self.lfo_value = self.lfo.render_audio().lane(0);
        self.envelope_value = self.envelope.render_audio().lane(0);
        if self.second.lfo {
            self.lfo2_value = self.lfo2.render_audio().lane(0);
        }
        if self.second.envelope {
            self.envelope2_value = self.envelope2.render_audio().lane(0);
        }
        self.wheel.next_toward(self.wheel_target);
        self.pressure.next_toward(self.pressure_target);
        for residue in &mut self.residue {
            *residue *= self.residue_fall;
            if residue.abs() < SETTLED {
                *residue = 0.0;
            }
        }
        if self.changed {
            self.changed = false;
            let before = self.offsets;
            self.residue = Default::default();
            self.combine(patch, velocity);
            for ((residue, before), after) in self.residue.iter_mut().zip(before).zip(self.offsets)
            {
                *residue = before - after;
            }
            self.offsets = before;
        } else {
            self.combine(patch, velocity);
        }
    }

    /// What to add to each destination; all zero without a route.
    pub(super) const fn offsets(&self) -> &ModOffsets {
        &self.offsets
    }

    /// What is left of the resonator level, from 0 to 1.
    pub(super) fn level_gain(&self) -> f32 {
        (1.0 + self.offsets[ModDestination::Level as usize]).clamp(0.0, 1.0)
    }

    /// Adds up the routes of the matrix.
    #[control_rate]
    fn combine(&mut self, patch: &Patch, velocity: f32) {
        let mut offsets = self.residue;
        let mut gain = 1.0;
        for slot in &patch.modulation {
            if !patch.is_live(slot) {
                continue;
            }
            let value = match slot.source {
                ModSource::Off => 0.0,
                ModSource::Lfo => self.lfo_value,
                ModSource::Envelope => self.envelope_value,
                ModSource::Velocity => velocity,
                ModSource::ModWheel => self.wheel.value(),
                ModSource::Aftertouch => self.pressure.value(),
                ModSource::Lfo2 => self.lfo2_value,
                ModSource::Envelope2 => self.envelope2_value,
            };
            match slot.destination {
                ModDestination::Level => {
                    let both_ways = match slot.source {
                        ModSource::Lfo => Some(patch.lfo.wave),
                        ModSource::Lfo2 => Some(patch.lfo2.wave),
                        _ => None,
                    }
                    .is_some_and(|wave| {
                        matches!(wave, LfoWaveform::Triangle | LfoWaveform::SampleAndHold)
                    });
                    let open = if both_ways { 0.5 + 0.5 * value } else { value };
                    let below = if slot.amount > 0.0 { 1.0 - open } else { open };
                    gain *= 1.0 - slot.amount.abs() * below.clamp(0.0, 1.0);
                }
                ModDestination::Pitch => {
                    offsets[ModDestination::Pitch as usize] +=
                        pitch_mod_semitones(slot.amount) * value;
                }
                destination => offsets[destination as usize] += slot.amount * value,
            }
        }
        offsets[ModDestination::Level as usize] += gain - 1.0;
        self.offsets = offsets;
    }

    fn set_lfo(&mut self, patch: &Patch) {
        set_lfo(&mut self.lfo, &patch.lfo, patch, self.tempo_bpm);
    }

    fn set_lfo2(&mut self, patch: &Patch) {
        set_lfo(&mut self.lfo2, &patch.lfo2, patch, self.tempo_bpm);
    }

    fn set_envelope(&mut self, patch: &Patch) {
        set_envelope(&mut self.envelope, &patch.envelope);
    }
}

fn set_lfo(lfo: &mut Lfo<1>, settings: &LfoPatch, patch: &Patch, tempo_bpm: f32) {
    lfo.set_rate_hz(settings.hertz(tempo_bpm, patch.clock.divide));
    lfo.set_waveform(settings.wave);
    lfo.set_key_sync(settings.key_sync);
}

fn set_envelope(envelope: &mut DadsrEnvelope<1>, settings: &ModEnvelopePatch) {
    envelope.set_attack_seconds(envelope_seconds(settings.attack));
    envelope.set_decay_seconds(envelope_seconds(settings.decay));
    envelope.set_sustain_level(settings.sustain);
    envelope.set_release_seconds(envelope_seconds(settings.release));
}

/// Whether an LFO goes on from note to note, through silence: a clock-synced one
/// keeps its place in the beat, unless the keys start it.
pub(super) fn runs_on(lfo: &LfoPatch) -> bool {
    lfo.clock_sync && !lfo.key_sync
}

fn is_routed(patch: &Patch) -> bool {
    patch.modulation.iter().any(|slot| patch.is_live(slot))
}

/// What a control period leaves of the difference that a change made.
fn residue_fall(control_rate: f32) -> f32 {
    libm::expf(-1.0 / (REROUTE_SECONDS * control_rate))
}

#[cfg(test)]
mod tests {
    use crate::macros::lfo_rate_hz;
    use crate::patch::ModSlot;

    use super::*;

    const CONTROL_RATE: f32 = 1_500.0;
    /// The sources that a slot can take.
    const SOURCES: [ModSource; 7] = [
        ModSource::Lfo2,
        ModSource::Envelope2,
        ModSource::Lfo,
        ModSource::Envelope,
        ModSource::Velocity,
        ModSource::ModWheel,
        ModSource::Aftertouch,
    ];

    #[test]
    fn every_source_moves_every_destination_and_nothing_else() {
        for source in SOURCES {
            for destination in ModDestination::ALL {
                for amount in [0.6, -0.6] {
                    let patch = routed(source, destination, amount);
                    let offsets = offsets_of_a_held_note(&patch);
                    // Each source stands at 1.
                    let expected = match destination {
                        ModDestination::Pitch => pitch_mod_semitones(amount),
                        // At the top a positive depth takes nothing away.
                        ModDestination::Level => amount.min(0.0),
                        _ => amount,
                    };
                    for (place, offset) in offsets.into_iter().enumerate() {
                        let expected = if place == destination as usize {
                            expected
                        } else {
                            0.0
                        };
                        assert!(
                            (offset - expected).abs() < 2e-2,
                            "{source:?} to {destination:?} by {amount}: {offset} at {place}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_source_at_rest_opens_the_level_by_the_depth_below_the_top() {
        for source in [
            ModSource::ModWheel,
            ModSource::Aftertouch,
            ModSource::Velocity,
        ] {
            for (amount, expected) in [(0.75, 0.25), (1.0, 0.0), (-0.75, 1.0)] {
                let patch = routed(source, ModDestination::Level, amount);
                let mut modulator = Modulator::new(CONTROL_RATE, 0, &patch);
                modulator.strike(&patch, 0.0);
                modulator.advance(&patch, 0.0);
                assert!(
                    (modulator.level_gain() - expected).abs() < 1e-3,
                    "{source:?}"
                );
            }
        }
    }

    #[test]
    fn routes_add_up_and_two_to_the_level_multiply() {
        let mut patch = routed(ModSource::ModWheel, ModDestination::ResonatorDamping, 0.25);
        patch.modulation[1] = patch.modulation[0];
        patch.modulation[2] = slot(ModSource::ModWheel, ModDestination::Level, -0.5);
        patch.modulation[7] = slot(ModSource::Velocity, ModDestination::Level, -0.5);
        let offsets = offsets_of_a_held_note(&patch);
        assert!((offsets[ModDestination::ResonatorDamping as usize] - 0.5).abs() < 1e-3);
        assert!((offsets[ModDestination::Level as usize] + 0.75).abs() < 1e-3);
    }

    #[test]
    fn a_route_without_source_or_amount_adds_nothing() {
        let mut patch = routed(ModSource::Off, ModDestination::Pitch, 1.0);
        patch.modulation[1] = slot(ModSource::Lfo, ModDestination::Level, 0.0);
        assert_eq!(offsets_of_a_held_note(&patch), ModOffsets::default());
    }

    /// Whatever the control rate, which comes from the sample rate.
    #[test]
    fn the_lfo_runs_at_its_rate_and_both_ways_or_from_zero() {
        for control_rate in [1_378.125, 1_500.0, 3_000.0] {
            for wave in [LfoWaveform::Triangle, LfoWaveform::Square] {
                let mut patch = routed(ModSource::Lfo, ModDestination::ExciterShape, 1.0);
                patch.lfo.wave = wave;
                let mut modulator = Modulator::new(control_rate, 0, &patch);
                modulator.strike(&patch, 1.0);
                let values: [f32; 6_000] = core::array::from_fn(|index| {
                    if (index as f32) < 2.0 * control_rate {
                        modulator.advance(&patch, 1.0);
                    }
                    modulator.offsets()[ModDestination::ExciterShape as usize]
                });
                let lowest = values.into_iter().fold(0.0, f32::min);
                let expected = if wave == LfoWaveform::Triangle {
                    -0.9
                } else {
                    0.0
                };
                assert!((lowest - expected).abs() < 0.1, "{wave:?}: {lowest}");
                let middle = if wave == LfoWaveform::Triangle {
                    0.0
                } else {
                    0.5
                };
                let periods = values
                    .windows(2)
                    .filter(|pair| pair[0] < middle && pair[1] >= middle)
                    .count() as f32;
                let expected = 2.0 * lfo_rate_hz(patch.lfo.rate);
                assert!(
                    (periods - expected).abs() <= 1.0,
                    "{wave:?} at {control_rate}: {periods} periods, not {expected}"
                );
            }
        }
    }

    #[test]
    fn a_strike_starts_the_lfo_anew_only_if_the_keys_retrigger_it() {
        for key_sync in [true, false] {
            let mut patch = routed(ModSource::Lfo, ModDestination::ExciterShape, 1.0);
            patch.lfo.key_sync = key_sync;
            let mut modulator = Modulator::new(CONTROL_RATE, 0, &patch);
            let mut first_of_a_note = || {
                modulator.wake(&patch);
                modulator.strike(&patch, 1.0);
                let values: [f32; 100] = core::array::from_fn(|_| {
                    modulator.advance(&patch, 1.0);
                    modulator.offsets()[ModDestination::ExciterShape as usize]
                });
                values
            };
            let (first, second) = (first_of_a_note(), first_of_a_note());
            assert_eq!(first == second, key_sync, "{key_sync}");
        }
    }

    #[test]
    fn the_envelope_rises_holds_and_falls() {
        let mut patch = routed(ModSource::Envelope, ModDestination::ExciterShape, 1.0);
        patch.envelope.attack = 0.5;
        patch.envelope.decay = 0.5;
        patch.envelope.sustain = 0.4;
        let mut modulator = Modulator::new(CONTROL_RATE, 0, &patch);
        modulator.strike(&patch, 1.0);
        let shape = ModDestination::ExciterShape as usize;
        let mut after = |seconds: f32, release: bool| {
            if release {
                modulator.release();
            }
            for _ in 0..(seconds * CONTROL_RATE) as usize {
                modulator.advance(&patch, 1.0);
            }
            modulator.offsets()[shape]
        };
        assert!(after(0.02, false) < 0.6);
        assert!(after(0.075, false) > 0.9);
        assert!((after(0.5, false) - 0.4).abs() < 1e-3);
        assert!(after(0.5, true) < 1e-3);
    }

    /// A route that is added, removed or turned at once must not step.
    #[test]
    fn a_change_of_the_routes_glides() {
        let pitch = ModDestination::Pitch as usize;
        let before = routed(ModSource::ModWheel, ModDestination::Pitch, 1.0);
        let mut modulator = Modulator::new(CONTROL_RATE, 0, &before);
        modulator.set_mod_wheel(1.0);
        modulator.wake(&before);
        modulator.strike(&before, 1.0);
        let mut patch = before;
        for after in [
            routed(ModSource::Off, ModDestination::Pitch, 1.0),
            routed(ModSource::Velocity, ModDestination::Pitch, -1.0),
        ] {
            let mut last = modulator.offsets()[pitch];
            modulator.set_patch(&patch, &after);
            patch = after;
            let mut steps = 0;
            for _ in 0..300 {
                modulator.advance(&patch, 1.0);
                let offset = modulator.offsets()[pitch];
                assert!((offset - last).abs() < 0.13 * 48.0, "{offset} after {last}");
                steps += usize::from(offset != last);
                last = offset;
            }
            assert!(steps > 20, "{steps}");
            let settled = patch.modulation[0];
            let expected = if settled.is_active() {
                pitch_mod_semitones(settled.amount)
            } else {
                0.0
            };
            assert_eq!(last, expected);
        }
    }

    #[test]
    fn a_voice_that_wakes_without_routes_has_no_offsets_left() {
        for destination in [ModDestination::Pitch, ModDestination::Level] {
            let before = routed(ModSource::Velocity, destination, -1.0);
            let mut modulator = Modulator::new(CONTROL_RATE, 0, &before);
            modulator.strike(&before, 1.0);
            let after = Patch::default();
            modulator.set_patch(&before, &after);
            modulator.wake(&after);
            modulator.strike(&after, 1.0);
            assert_eq!(*modulator.offsets(), ModOffsets::default());
            assert_eq!(modulator.level_gain(), 1.0);
        }
    }

    fn slot(source: ModSource, destination: ModDestination, amount: f32) -> ModSlot {
        ModSlot {
            enabled: true,
            source,
            destination,
            amount,
        }
    }

    /// A patch with one route, a square LFO that stays at 1 for the first ten
    /// seconds, and an envelope that stays at 1.
    fn routed(source: ModSource, destination: ModDestination, amount: f32) -> Patch {
        let mut patch = Patch::default();
        patch.lfo.wave = LfoWaveform::Square;
        patch.envelope.sustain = 1.0;
        patch.lfo2.wave = LfoWaveform::Square;
        patch.envelope2.sustain = 1.0;
        patch.modulation[0] = slot(source, destination, amount);
        patch
    }

    /// With velocity, wheel and pressure full.
    fn offsets_of_a_held_note(patch: &Patch) -> ModOffsets {
        let mut patch = *patch;
        if patch.lfo.wave == LfoWaveform::Square {
            patch.lfo.rate = 0.0;
        }
        if patch.lfo2.wave == LfoWaveform::Square {
            patch.lfo2.rate = 0.0;
        }
        let mut modulator = Modulator::new(CONTROL_RATE, 0, &patch);
        modulator.set_mod_wheel(1.0);
        modulator.set_pressure(1.0);
        modulator.wake(&patch);
        modulator.strike(&patch, 1.0);
        for _ in 0..600 {
            modulator.advance(&patch, 1.0);
        }
        *modulator.offsets()
    }
}
