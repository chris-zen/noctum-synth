use noctum_core::{
    math::F32,
    voice::block_layout::{VOICES_PER_BLOCK, VoicesArrayOf, VoicesVecF32},
};

use crate::instrument::{
    GlideMode, HesperParam, OscParam, ParamId, SourceParam, VoiceParam, patch::LayerPatch,
};

// Give unassigned, keyboard-tracked lanes a real pitch so their
// phases advance before the first note when note reset is off.
pub(crate) const DEFAULT_NOTE_SEMITONES: f32 = 60.0;
// The guides specify direction and mode semantics but not measured timing.
// Keep this curve isolated for future hardware calibration.
//
// Calibrated against Arturia Prophet-5 V:
//   knob 10 % →  0.008 s    30 % → 0.040 s    50 % → 0.155 s
//   knob 80 % →  0.805 s    100 % → 2.0 s
//
// A 4th-power taper (↓) approximates the hardware log feel: the first
// half of the knob covers ~6 % of the range, leaving the upper half for
// musical glides.
//
// MAX is the glide time (seconds) for FixedTime or one octave in
// FixedRate at amount = 1.0.
//
//   ┌──────────┬──────────┬──────────┬──────────┐
//   │   knob   │ Arturia  │ power=4  │ power=2  │
//   ├──────────┼──────────┼──────────┼──────────┤
//   │   10 %   │ 0.008 s  │ 0.001 s  │ 0.021 s  │
//   │   30 %   │ 0.040 s  │ 0.017 s  │ 0.182 s  │
//   │   50 %   │ 0.155 s  │ 0.126 s  │ 0.502 s  │
//   │   80 %   │ 0.805 s  │ 0.820 s  │ 1.281 s  │
//   │  100 %   │ 2.0 s    │ 2.0 s    │ 2.0 s    │
//   └──────────┴──────────┴──────────┴──────────┘
const MIN_GLIDE_SECONDS: f32 = 0.001;
const MAX_GLIDE_SECONDS: f32 = 2.0;
const MIDI_GLIDE_STEP: f32 = 1.0 / 127.0;
const GLIDE_PITCH_SCALE: f32 = 65_536.0;

pub(crate) type KeyboardSemitones = [VoicesArrayOf<f32>; 2];

pub(crate) struct KeyboardPitch {
    glide: [GlideState; 2],
    keyboard_on: [bool; 2],
    amount: [f32; 2],
    mode: GlideMode,
    enabled: bool,
    control_rate: f32,
}

impl KeyboardPitch {
    pub(crate) fn new(control_rate: f32) -> Self {
        Self {
            glide: [GlideState::default(); 2],
            keyboard_on: [true; 2],
            amount: [0.0; 2],
            mode: GlideMode::default(),
            enabled: false,
            control_rate,
        }
    }

    pub(crate) fn semitones(&self) -> KeyboardSemitones {
        [self.glide[0].current, self.glide[1].current]
    }

    pub(crate) fn osc1_semitones(&self) -> VoicesVecF32 {
        VoicesVecF32::from_array(self.glide[0].current)
    }

    pub(crate) fn set_control_rate(&mut self, control_rate: f32) {
        self.control_rate = control_rate;
        self.retime(0);
        self.retime(1);
    }

    pub(crate) fn apply_params(&mut self, patch: &LayerPatch) {
        self.set_keyboard_on(0, patch.osc1.keyboard_on);
        self.set_amount(0, patch.osc1.glide);
        self.set_keyboard_on(1, patch.osc2.keyboard_on);
        self.set_amount(1, patch.osc2.glide);
        self.set_mode(patch.glide_mode);
        self.set_enabled(patch.glide_enabled);
    }

    pub(crate) fn set_param(&mut self, id: ParamId, value: f32) -> bool {
        match id {
            ParamId::Source(SourceParam::Hesper(HesperParam::Osc(slot, OscParam::KeyTrack))) => {
                self.set_keyboard_on(slot.index(), value >= 0.5)
            }
            ParamId::Source(SourceParam::Hesper(HesperParam::Osc(slot, OscParam::Glide))) => {
                self.set_amount(slot.index(), value)
            }
            ParamId::Voice(VoiceParam::GlideMode) => {
                self.set_mode(GlideMode::from_index(value as usize))
            }
            ParamId::Voice(VoiceParam::GlideEnabled) => self.set_enabled(value >= 0.5),
            _ => return false,
        }
        true
    }

    pub(crate) fn set_keyboard_on(&mut self, oscillator: usize, keyboard_on: bool) {
        self.keyboard_on[oscillator] = keyboard_on;
        if !keyboard_on {
            self.snap(oscillator);
        }
    }

    pub(crate) fn set_amount(&mut self, oscillator: usize, amount: f32) {
        self.amount[oscillator] = amount.clamp(0.0, 1.0);
        self.retime(oscillator);
    }

    pub(crate) fn set_mode(&mut self, mode: GlideMode) {
        self.mode = mode;
        self.retime(0);
        self.retime(1);
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if enabled {
            self.retime(0);
            self.retime(1);
        } else {
            self.snap(0);
            self.snap(1);
        }
    }

    pub(crate) fn note_on(
        &mut self,
        lane: usize,
        target_semitones: VoicesArrayOf<f32>,
        start_semitones: Option<f32>,
        glide: bool,
    ) {
        self.set_target(lane, target_semitones, start_semitones, glide);
    }

    pub(crate) fn retune(
        &mut self,
        lane: usize,
        target_semitones: VoicesArrayOf<f32>,
        glide: bool,
    ) {
        self.set_target(lane, target_semitones, None, glide);
    }

    pub(crate) fn retune_preserving_glide(&mut self, target_semitones: VoicesArrayOf<f32>) {
        for state in &mut self.glide {
            for (lane, &target) in target_semitones.iter().enumerate() {
                let target_q16 = pitch_to_q16(target);
                if state.remaining[lane] == 0 {
                    state.current[lane] = target;
                    state.current_pitch_q16[lane] = target_q16;
                } else {
                    let shift_q16 = target_q16 - state.target_pitch_q16[lane];
                    state.current_pitch_q16[lane] += shift_q16;
                    state.current[lane] = q16_to_pitch(state.current_pitch_q16[lane]);
                }
                state.target[lane] = target;
                state.target_pitch_q16[lane] = target_q16;
            }
        }
    }

    pub(crate) fn advance(&mut self) -> bool {
        let mut changed = false;
        for state in &mut self.glide {
            if state.active_mask == 0 {
                continue;
            }
            for lane in 0..VOICES_PER_BLOCK {
                if state.active_mask & (1 << lane) == 0 {
                    continue;
                }
                state.remaining[lane] -= 1;
                if state.remaining[lane] == 0 {
                    state.current[lane] = state.target[lane];
                    state.current_pitch_q16[lane] = state.target_pitch_q16[lane];
                    clear_glide_progress(state, lane);
                    state.active_mask &= !(1 << lane);
                    changed = true;
                } else {
                    let previous_q16 = state.current_pitch_q16[lane];
                    state.current_pitch_q16[lane] += state.step_q16[lane];
                    state.error_q16[lane] += state.remainder_q16[lane];
                    let total = state.total[lane] as i32;
                    if state.error_q16[lane] >= total {
                        state.current_pitch_q16[lane] += 1;
                        state.error_q16[lane] -= total;
                    } else if state.error_q16[lane] <= -total {
                        state.current_pitch_q16[lane] -= 1;
                        state.error_q16[lane] += total;
                    }
                    if state.current_pitch_q16[lane] != previous_q16 {
                        state.current[lane] = q16_to_pitch(state.current_pitch_q16[lane]);
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    fn set_target(
        &mut self,
        lane: usize,
        target_semitones: VoicesArrayOf<f32>,
        start_semitones: Option<f32>,
        should_glide: bool,
    ) {
        for oscillator in 0..2 {
            let enabled = self.enabled && should_glide && self.keyboard_on[oscillator];
            let state = &mut self.glide[oscillator];
            state.target[lane] = target_semitones[lane];
            state.target_pitch_q16[lane] = pitch_to_q16(target_semitones[lane]);
            if let Some(start) = start_semitones {
                state.current[lane] = start;
                state.current_pitch_q16[lane] = pitch_to_q16(start);
            }
            if enabled {
                self.configure_lane(oscillator, lane);
            } else {
                state.current[lane] = target_semitones[lane];
                state.current_pitch_q16[lane] = state.target_pitch_q16[lane];
                clear_glide_progress(state, lane);
                state.active_mask &= !(1 << lane);
            }
        }
    }

    fn configure_lane(&mut self, oscillator: usize, lane: usize) {
        let amount = self.amount[oscillator];
        let fixed_time = self.mode.is_fixed_time();
        let state = &mut self.glide[oscillator];
        let distance_q16 = state.target_pitch_q16[lane] - state.current_pitch_q16[lane];
        let distance = (distance_q16 as f32 / GLIDE_PITCH_SCALE).abs();
        if amount <= 0.0 || distance_q16 == 0 {
            state.current[lane] = state.target[lane];
            state.current_pitch_q16[lane] = state.target_pitch_q16[lane];
            clear_glide_progress(state, lane);
            state.active_mask &= !(1 << lane);
            return;
        }
        let base_seconds = glide_seconds(amount);
        let seconds = if fixed_time {
            base_seconds
        } else {
            base_seconds * distance / 12.0
        };
        let max_samples = i32::MAX as f32 - 128.0;
        let samples = F32(seconds * self.control_rate)
            .round()
            .as_f32()
            .clamp(1.0, max_samples) as u32;
        let samples_i32 = samples as i32;
        state.step_q16[lane] = distance_q16 / samples_i32;
        state.remainder_q16[lane] = distance_q16 % samples_i32;
        state.error_q16[lane] = 0;
        state.total[lane] = samples;
        state.remaining[lane] = samples;
        state.active_mask |= 1 << lane;
    }

    fn retime(&mut self, oscillator: usize) {
        for lane in 0..VOICES_PER_BLOCK {
            if !self.enabled || !self.keyboard_on[oscillator] {
                self.snap_lane(oscillator, lane);
            } else if self.glide[oscillator].remaining[lane] > 0 {
                self.configure_lane(oscillator, lane);
            }
        }
    }

    fn snap(&mut self, oscillator: usize) {
        for lane in 0..VOICES_PER_BLOCK {
            self.snap_lane(oscillator, lane);
        }
    }

    fn snap_lane(&mut self, oscillator: usize, lane: usize) {
        let state = &mut self.glide[oscillator];
        state.current[lane] = state.target[lane];
        state.current_pitch_q16[lane] = state.target_pitch_q16[lane];
        clear_glide_progress(state, lane);
        state.active_mask &= !(1 << lane);
    }
}

#[derive(Clone, Copy)]
struct GlideState {
    current: VoicesArrayOf<f32>,
    target: VoicesArrayOf<f32>,
    current_pitch_q16: VoicesArrayOf<i32>,
    target_pitch_q16: VoicesArrayOf<i32>,
    step_q16: VoicesArrayOf<i32>,
    remainder_q16: VoicesArrayOf<i32>,
    error_q16: VoicesArrayOf<i32>,
    total: VoicesArrayOf<u32>,
    remaining: VoicesArrayOf<u32>,
    active_mask: u8,
}

impl Default for GlideState {
    fn default() -> Self {
        Self {
            current: [DEFAULT_NOTE_SEMITONES; VOICES_PER_BLOCK],
            target: [DEFAULT_NOTE_SEMITONES; VOICES_PER_BLOCK],
            current_pitch_q16: [60 * 65_536; VOICES_PER_BLOCK],
            target_pitch_q16: [60 * 65_536; VOICES_PER_BLOCK],
            step_q16: [0; VOICES_PER_BLOCK],
            remainder_q16: [0; VOICES_PER_BLOCK],
            error_q16: [0; VOICES_PER_BLOCK],
            total: [0; VOICES_PER_BLOCK],
            remaining: [0; VOICES_PER_BLOCK],
            active_mask: 0,
        }
    }
}

pub fn glide_seconds(amount: f32) -> f32 {
    let normalized = ((amount.clamp(MIDI_GLIDE_STEP, 1.0) - MIDI_GLIDE_STEP)
        / (1.0 - MIDI_GLIDE_STEP))
        .clamp(0.0, 1.0);
    let n2 = normalized * normalized;
    MIN_GLIDE_SECONDS + (MAX_GLIDE_SECONDS - MIN_GLIDE_SECONDS) * n2 * n2
}

fn pitch_to_q16(semitones: f32) -> i32 {
    F32(semitones * GLIDE_PITCH_SCALE).round().as_f32() as i32
}

fn q16_to_pitch(pitch_q16: i32) -> f32 {
    pitch_q16 as f32 / GLIDE_PITCH_SCALE
}

fn clear_glide_progress(state: &mut GlideState, lane: usize) {
    state.step_q16[lane] = 0;
    state.remainder_q16[lane] = 0;
    state.error_q16[lane] = 0;
    state.total[lane] = 0;
    state.remaining[lane] = 0;
}

#[cfg(test)]
mod tests {
    use super::KeyboardPitch;
    use noctum_core::voice::block_layout::VOICES_PER_BLOCK;

    use crate::instrument::GlideMode;

    fn configured_glide(mode: GlideMode, osc1: f32, osc2: f32) -> KeyboardPitch {
        let mut pitch = KeyboardPitch::new(1_000.0);
        pitch.set_amount(0, osc1);
        pitch.set_amount(1, osc2);
        pitch.set_mode(mode);
        pitch.set_enabled(true);
        pitch
    }

    fn settle(pitch: &mut KeyboardPitch, frames: usize) {
        for _ in 0..frames {
            pitch.advance();
        }
    }

    #[test]
    fn fixed_time_duration_is_independent_of_interval() {
        let mut octave = configured_glide(GlideMode::FixedTime, 0.5, 0.5);
        octave.note_on(0, [72.0; VOICES_PER_BLOCK], Some(60.0), true);
        let octave_samples = octave.glide[0].remaining[0];

        let mut two_octaves = configured_glide(GlideMode::FixedTime, 0.5, 0.5);
        two_octaves.note_on(0, [84.0; VOICES_PER_BLOCK], Some(60.0), true);

        assert_eq!(two_octaves.glide[0].remaining[0], octave_samples);
    }

    #[test]
    fn fixed_rate_duration_scales_with_interval() {
        let mut octave = configured_glide(GlideMode::FixedRate, 0.5, 0.5);
        octave.note_on(0, [72.0; VOICES_PER_BLOCK], Some(60.0), true);
        let octave_samples = octave.glide[0].remaining[0];

        let mut two_octaves = configured_glide(GlideMode::FixedRate, 0.5, 0.5);
        two_octaves.note_on(0, [84.0; VOICES_PER_BLOCK], Some(60.0), true);

        let expected = octave_samples * 2;
        assert!(two_octaves.glide[0].remaining[0].abs_diff(expected) <= 1);
    }

    #[test]
    fn oscillator_glide_amounts_are_independent() {
        let mut pitch = configured_glide(GlideMode::FixedTime, 0.25, 0.75);
        pitch.note_on(0, [72.0; VOICES_PER_BLOCK], Some(60.0), true);

        assert!(pitch.glide[0].remaining[0] < pitch.glide[1].remaining[0]);
    }

    #[test]
    fn glide_duration_is_sample_rate_independent() {
        let mut low_rate = configured_glide(GlideMode::FixedTime, 0.5, 0.5);
        low_rate.note_on(0, [72.0; VOICES_PER_BLOCK], Some(60.0), true);

        let mut high_rate = KeyboardPitch::new(2_000.0);
        high_rate.set_amount(0, 0.5);
        high_rate.set_mode(GlideMode::FixedTime);
        high_rate.set_enabled(true);
        high_rate.note_on(0, [72.0; VOICES_PER_BLOCK], Some(60.0), true);

        assert!(high_rate.glide[0].remaining[0].abs_diff(low_rate.glide[0].remaining[0] * 2) <= 1);
    }

    #[test]
    fn glide_duration_follows_the_control_rate() {
        let mut pitch = configured_glide(GlideMode::FixedTime, 0.5, 0.5);
        pitch.note_on(0, [72.0; VOICES_PER_BLOCK], Some(60.0), true);
        let full_rate_samples = pitch.glide[0].remaining[0];

        pitch.set_control_rate(500.0);

        assert!(pitch.glide[0].remaining[0].abs_diff(full_rate_samples / 2) <= 1);
    }

    #[test]
    fn keyboard_tracking_off_bypasses_glide_for_that_oscillator() {
        let mut pitch = configured_glide(GlideMode::FixedTime, 1.0, 1.0);
        pitch.set_keyboard_on(0, false);
        pitch.note_on(0, [72.0; VOICES_PER_BLOCK], Some(60.0), true);

        assert_eq!(pitch.glide[0].remaining[0], 0);
        assert!(pitch.glide[1].remaining[0] > 0);
    }

    #[test]
    fn disabling_glide_snaps_an_active_transition_to_target() {
        let mut pitch = configured_glide(GlideMode::FixedTime, 1.0, 1.0);
        pitch.note_on(0, [72.0; VOICES_PER_BLOCK], Some(60.0), true);
        settle(&mut pitch, 10);
        assert!(pitch.glide[0].current[0] < 72.0);

        pitch.set_enabled(false);

        assert_eq!(pitch.glide[0].current[0], 72.0);
        assert_eq!(pitch.glide[0].remaining[0], 0);
    }

    #[test]
    fn interrupted_glide_continues_from_current_pitch() {
        let mut pitch = configured_glide(GlideMode::FixedTime, 1.0, 1.0);
        pitch.note_on(0, [72.0; VOICES_PER_BLOCK], Some(60.0), true);
        settle(&mut pitch, 100);
        let before = pitch.glide[0].current[0];

        pitch.retune(0, [48.0; VOICES_PER_BLOCK], true);

        assert_eq!(pitch.glide[0].current[0], before);
        assert!(pitch.glide[0].step_q16[0] < 0);
    }

    #[test]
    fn longest_one_semitone_glides_make_progress_in_both_directions() {
        for target in [70.0, 68.0] {
            let mut pitch = KeyboardPitch::new(96_000.0);
            pitch.set_amount(0, 1.0);
            pitch.set_mode(GlideMode::FixedTime);
            pitch.set_enabled(true);
            pitch.note_on(0, [target; VOICES_PER_BLOCK], Some(69.0), true);
            let duration = pitch.glide[0].remaining[0];

            for _ in 0..duration / 2 {
                pitch.advance();
            }

            let halfway = pitch.glide[0].current[0];
            let expected = (69.0 + target) * 0.5;
            assert!(
                (halfway - expected).abs() < 0.001,
                "glide toward {target} stalled or drifted: {halfway}"
            );

            for _ in duration / 2..duration {
                pitch.advance();
            }
            assert_eq!(pitch.glide[0].current[0], target);
            assert_eq!(pitch.glide[0].remaining[0], 0);
        }
    }

    #[test]
    #[cfg(feature = "wide-4")]
    fn starting_another_lane_does_not_retarget_an_active_glide() {
        let mut pitch = configured_glide(GlideMode::FixedTime, 1.0, 1.0);
        pitch.note_on(0, [72.0; VOICES_PER_BLOCK], Some(60.0), true);
        settle(&mut pitch, 100);
        let current = pitch.glide[0].current[0];
        let remaining = pitch.glide[0].remaining[0];

        pitch.note_on(
            1,
            core::array::from_fn(|i| [84.0, 67.0, 60.0, 60.0][i % 4]),
            Some(64.0),
            true,
        );

        assert_eq!(pitch.glide[0].target[0], 72.0);
        assert_eq!(pitch.glide[0].current[0], current);
        assert_eq!(pitch.glide[0].remaining[0], remaining);
        pitch.advance();
        assert!(pitch.glide[0].current[0] > current);
    }

    #[test]
    fn tuning_updates_shift_active_glides_without_cancelling_them() {
        let mut pitch = configured_glide(GlideMode::FixedTime, 1.0, 1.0);
        pitch.note_on(0, [72.0; VOICES_PER_BLOCK], Some(60.0), true);
        settle(&mut pitch, 100);
        let current = pitch.glide[0].current[0];
        let remaining = pitch.glide[0].remaining[0];

        pitch.retune_preserving_glide(core::array::from_fn(|i| if i == 0 { 72.25 } else { 60.0 }));

        assert_eq!(pitch.glide[0].remaining[0], remaining);
        assert!((pitch.glide[0].current[0] - (current + 0.25)).abs() < 0.000_02);
        assert_eq!(pitch.glide[0].target[0], 72.25);
    }
}
