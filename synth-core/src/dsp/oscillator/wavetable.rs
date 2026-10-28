//! Pitch-conditioned measured oscillator with procedural fallback.

use crate::{
    REV2_SHAPE_MOD_CENTER,
    dsp::{
        Waveform, WavetableSupportStatus,
        oscillator::analog_oscillator::{
            AnalogOscillator, OscillatorStep, pulse_width_from_shape, sanitize_frequency,
            shape_mod_offset,
        },
        oscillator::blep::{table_blep_post_step_correction_lane, table_points_per_side_lane},
        oscillator::wavetable_bank::{WavetableBank, WavetableTableOscillator},
    },
    math::{
        WideF32,
        vector::{VMask, Vectorised},
    },
    profiling::{RenderContext, RenderStage},
};

const SYNC_BLEP_SAMPLES: usize = 4;
/// Pitch-grid interpolation is control-rate work. Phase increments still track
/// oscillator slop every sample; only the logarithmic table lookup is decimated.
const PITCH_GRID_REFRESH_SAMPLES: u8 = 16;

/// Measured source with staged parameters and a procedural fallback.
/// Setters request changes; call `update_control` before `render_audio` to apply them.
pub struct Wavetable {
    requested: RequestedParams,
    applied: AppliedParams,
    dirty: DirtyFlags,
    sample_rate: f32,
    // One register until the wavetable is migrated to `Vectorised`.
    baseline: AnalogOscillator<1>,
    measured: [WavetableTableOscillator; WideF32::LANES],
    measured_secondary: [WavetableTableOscillator; WideF32::LANES],
    measured_waveform_lanes: [bool; WideF32::LANES],
    measured_lanes: [bool; WideF32::LANES],
    measured_amounts: [f32; WideF32::LANES],
    support_statuses: [WavetableSupportStatus; WideF32::LANES],
    sync_correction: [[f32; SYNC_BLEP_SAMPLES]; WideF32::LANES],
    sync_correction_index: usize,
    slop_enabled: bool,
    pitch_grid_refresh_countdown: u8,
    pitch_grid_dirty: bool,
}

impl Wavetable {
    pub fn new_seeded(
        bank: WavetableBank,
        sample_rate: f32,
        first_voice: usize,
        role: usize,
    ) -> Self {
        let requested = RequestedParams::new(bank);
        let mut source = Self {
            applied: AppliedParams::new(requested),
            requested,
            dirty: DirtyFlags::default(),
            sample_rate,
            baseline: AnalogOscillator::new_engine_seeded(sample_rate, first_voice, role),
            measured: core::array::from_fn(|_| WavetableTableOscillator::new(bank, sample_rate)),
            measured_secondary: core::array::from_fn(|_| {
                WavetableTableOscillator::new(bank, sample_rate)
            }),
            measured_waveform_lanes: [true; WideF32::LANES],
            measured_lanes: [true; WideF32::LANES],
            measured_amounts: [1.0; WideF32::LANES],
            support_statuses: [WavetableSupportStatus::Measured; WideF32::LANES],
            sync_correction: [[0.0; SYNC_BLEP_SAMPLES]; WideF32::LANES],
            sync_correction_index: 0,
            slop_enabled: false,
            pitch_grid_refresh_countdown: 0,
            pitch_grid_dirty: false,
        };
        source.apply_waveform(requested.waveform);
        source.update_measured_frequencies(source.baseline_frequency_hz(), true);
        source
    }

    /// Stages a waveform change until the next control update.
    pub fn set_waveform(&mut self, waveform: Waveform) {
        if self.requested.waveform != waveform {
            self.requested.waveform = waveform;
            self.dirty.waveform = true;
        }
    }

    /// Applies requested source controls without advancing audio state.
    pub fn update_control(&mut self, context: &mut RenderContext<'_>) {
        if !self.dirty.any() {
            return;
        }
        let previous = self.baseline_frequency_hz().to_array();
        let bank_changed = self.dirty.bank && !self.applied.bank.same_storage(self.requested.bank);
        let waveform_changed =
            self.dirty.waveform && self.applied.waveform != self.requested.waveform;
        let pitch_changed =
            self.dirty.pitch && self.applied.intended_frequency_hz != self.requested.frequency_hz;
        let slop_changed = self.dirty.slop && self.applied.slop != self.requested.slop;
        if waveform_changed {
            self.baseline.set_waveform(self.requested.waveform);
        }
        if self.dirty.shape {
            self.baseline
                .set_shape_lanes(Vectorised::from_registers([self.requested.shape]));
        }
        if self.dirty.gain {
            self.baseline.set_enabled(self.requested.enabled);
        }
        if slop_changed {
            self.baseline
                .set_slop_lanes(Vectorised::from_registers([self.requested.slop]));
        }
        if pitch_changed {
            self.baseline
                .set_frequency(Vectorised::from_registers([self.requested.frequency_hz]));
        }
        self.baseline.update_control(context);
        crate::profiler_begin!(context, RenderStage::OscillatorControl);
        if bank_changed {
            for lane in 0..WideF32::LANES {
                self.measured[lane].set_bank(self.requested.bank);
                self.measured_secondary[lane].set_bank(self.requested.bank);
            }
            self.applied.bank = self.requested.bank;
        }
        if self.dirty.shape {
            self.applied.shape = self.requested.shape;
            self.applied.shape_offset = self.requested.shape.to_array().map(shape_mod_offset);
            self.applied.morph_amount = self.applied.shape_offset.map(f32::abs);
            self.applied.pulse_width = self.requested.shape.to_array().map(pulse_width_from_shape);
        }
        self.applied.enabled = self.requested.enabled;
        if waveform_changed || bank_changed {
            self.clear_sync_corrections();
            self.apply_waveform(self.requested.waveform);
        }
        if pitch_changed || slop_changed || bank_changed || waveform_changed {
            let next = self.baseline_frequency_hz().to_array();
            let force_pitch_grid = previous
                .iter()
                .zip(next.iter())
                .any(|(&before, &after)| pitch_grid_must_refresh(before, after));
            let refresh = force_pitch_grid
                || slop_changed
                || bank_changed
                || waveform_changed
                || self.pitch_grid_refresh_countdown == 0;
            self.update_measured_frequencies(self.baseline_frequency_hz(), refresh);
            self.pitch_grid_dirty = !refresh;
            if refresh {
                self.pitch_grid_refresh_countdown = PITCH_GRID_REFRESH_SAMPLES - 1;
            }
        }
        self.applied.intended_frequency_hz = self.requested.frequency_hz;
        self.applied.slop = self.requested.slop;
        self.slop_enabled = self.applied.slop != WideF32::ZERO;
        self.dirty = DirtyFlags::default();
        crate::profiler_end!(context, RenderStage::OscillatorControl);
    }

    /// Effective normalized phase increment, including the current drift.
    pub fn phase_increment(&self) -> WideF32 {
        self.baseline.phase_increment().registers()[0]
    }

    fn apply_waveform(&mut self, waveform: Waveform) {
        self.applied.waveform = waveform;
        self.clear_sync_corrections();
        for lane in 0..WideF32::LANES {
            let (primary, secondary) = match waveform {
                Waveform::SawTri => (Waveform::Saw, Waveform::Triangle),
                Waveform::Pulse => (Waveform::Pulse, Waveform::Saw),
                waveform => (waveform, waveform),
            };
            let primary_supported = self.measured[lane].set_waveform_live(primary);
            let secondary_supported = self.measured_secondary[lane].set_waveform_live(secondary);
            self.measured_waveform_lanes[lane] = primary_supported && secondary_supported;
        }
    }

    pub fn set_frequency(&mut self, frequency: WideF32) {
        let frequency =
            sanitize_frequency(Vectorised::from_registers([frequency]), self.sample_rate)
                .registers()[0];
        if self.requested.frequency_hz != frequency {
            self.requested.frequency_hz = frequency;
            self.dirty.pitch = true;
        }
    }

    fn update_measured_frequencies(&mut self, frequency: WideF32, refresh_pitch_grid: bool) {
        for (lane, value) in frequency.to_array().into_iter().enumerate() {
            let primary_status = if refresh_pitch_grid {
                self.measured[lane].set_frequency_live(value)
            } else {
                self.measured[lane].set_frequency_live_control_rate(value, false)
            };
            let secondary_status = if refresh_pitch_grid {
                self.measured_secondary[lane].set_frequency_live(value)
            } else {
                self.measured_secondary[lane].set_frequency_live_control_rate(value, false)
            };
            self.support_statuses[lane] = combined_status(primary_status, secondary_status);
            self.measured_lanes[lane] = self.measured_waveform_lanes[lane]
                && primary_status.uses_measured()
                && secondary_status.uses_measured();
            self.measured_amounts[lane] = self.measured[lane]
                .measured_amount()
                .min(self.measured_secondary[lane].measured_amount());
        }
    }

    pub fn set_shape_lanes(&mut self, shape: WideF32) {
        let shape = shape.clamp(WideF32::ZERO, WideF32::splat(1.0));
        if self.requested.shape != shape {
            self.requested.shape = shape;
            self.dirty.shape = true;
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.requested.enabled != enabled {
            self.requested.enabled = enabled;
            self.dirty.gain = true;
        }
    }

    pub fn set_slop_lanes(&mut self, amount: WideF32) {
        let amount = amount.clamp(WideF32::ZERO, WideF32::splat(1.0));
        if self.requested.slop != amount {
            self.requested.slop = amount;
            self.dirty.slop = true;
        }
    }

    pub fn trigger_lane(&mut self, lane: usize, reset_phase: bool) {
        self.baseline.trigger_lane(lane, reset_phase);
        self.measured[lane].reset(reset_phase);
        self.measured_secondary[lane].reset(reset_phase);
        if reset_phase {
            self.sync_correction[lane] = [0.0; SYNC_BLEP_SAMPLES];
        }
    }

    pub fn frequency_hz(&self) -> WideF32 {
        self.baseline_frequency_hz()
    }

    fn baseline_frequency_hz(&self) -> WideF32 {
        self.baseline.frequency_hz().registers()[0]
    }

    pub fn support_status(&self) -> WavetableSupportStatus {
        self.support_statuses[0]
    }

    pub fn set_bank(&mut self, bank: WavetableBank) {
        if !self.requested.bank.same_storage(bank) {
            self.requested.bank = bank;
            self.dirty.bank = true;
        }
    }

    pub fn hard_sync_reset(&mut self, reset: WideF32, subsample_offset: WideF32) {
        self.baseline.hard_sync_reset(
            VMask::from_masks([reset]),
            Vectorised::from_registers([subsample_offset]),
        );
        let reset = reset.to_array();
        let offsets = subsample_offset.to_array();
        for lane in 0..WideF32::LANES {
            if reset[lane] != 0.0 {
                let offset = offsets[lane].clamp(0.0, 1.0);
                if self.measured_lanes[lane] {
                    let phase = self.measured[lane].phase();
                    let phase_increment = self.measured[lane].phase_increment();
                    let before_phase = phase + phase_increment * offset;
                    let before = self.measured_sample_at_phase(lane, before_phase);
                    let after = self.measured_sample_at_phase(lane, 0.0);
                    self.add_sync_correction(
                        lane,
                        after - before,
                        1.0 - offset,
                        table_points_per_side_lane(phase_increment),
                    );
                }
                self.measured[lane].hard_sync_reset(offset);
                self.measured_secondary[lane].hard_sync_reset(offset);
            }
        }
    }

    fn measured_sample_at_phase(&self, lane: usize, phase: f32) -> f32 {
        let shape = self.applied.shape.to_array()[lane];
        match self.applied.waveform {
            Waveform::Saw | Waveform::Triangle => {
                let raw = self.measured[lane].sample_at_phase(phase);
                let offset = self.applied.shape_offset[lane];
                let amount = self.applied.morph_amount[lane];
                if amount == 0.0 {
                    raw
                } else {
                    let shifted = self.measured[lane].sample_at_phase(phase + offset * 0.5);
                    raw + (shifted - raw) * amount
                }
            }
            Waveform::SawTri => {
                let saw = self.measured[lane].sample_at_phase(phase);
                let triangle = self.measured_secondary[lane].sample_at_phase(phase);
                saw + (triangle - saw) * shape
            }
            Waveform::Pulse => {
                let measured_pulse = self.measured[lane].sample_at_phase(phase);
                let width = self.applied.pulse_width[lane];
                let first = self.measured_secondary[lane].sample_at_phase(phase);
                let shifted = self.measured_secondary[lane].sample_at_phase(phase + width);
                let half_shifted = self.measured_secondary[lane].sample_at_phase(phase + 0.5);
                let pwm = shifted - first - (width * 2.0 - 1.0);
                let generated_half = half_shifted - first;
                let character_amount = 1.0 - self.applied.morph_amount[lane];
                pwm + (measured_pulse - generated_half) * character_amount
            }
        }
    }

    fn add_sync_correction(
        &mut self,
        lane: usize,
        step: f32,
        samples_since_edge: f32,
        points: u32,
    ) {
        for tap in 0..SYNC_BLEP_SAMPLES {
            let correction =
                table_blep_post_step_correction_lane(samples_since_edge + tap as f32, step, points);
            let index = (self.sync_correction_index + tap) % SYNC_BLEP_SAMPLES;
            self.sync_correction[lane][index] += correction;
        }
    }

    fn take_sync_correction(&mut self, lane: usize) -> f32 {
        let correction = self.sync_correction[lane][self.sync_correction_index];
        self.sync_correction[lane][self.sync_correction_index] = 0.0;
        correction
    }

    fn clear_sync_corrections(&mut self) {
        self.sync_correction = [[0.0; SYNC_BLEP_SAMPLES]; WideF32::LANES];
        self.sync_correction_index = 0;
    }

    pub fn uses_measured_tables(&self) -> bool {
        self.measured_lanes.iter().all(|enabled| *enabled)
    }

    pub fn render_audio(&mut self, context: &mut RenderContext<'_>) -> OscillatorStep<1> {
        let mut step = self.baseline.render_audio(context);
        if self.slop_enabled {
            self.update_measured_frequencies(self.baseline_frequency_hz(), false);
            self.pitch_grid_dirty = true;
        }
        if self.pitch_grid_refresh_countdown > 0 {
            self.pitch_grid_refresh_countdown -= 1;
        }
        if self.pitch_grid_dirty && self.pitch_grid_refresh_countdown == 0 {
            self.update_measured_frequencies(self.baseline_frequency_hz(), true);
            self.pitch_grid_dirty = false;
            self.pitch_grid_refresh_countdown = PITCH_GRID_REFRESH_SAMPLES - 1;
        }
        let mut output = step.output.registers()[0].to_array();
        let shapes = self.applied.shape.to_array();
        for lane in 0..WideF32::LANES {
            let sync_correction = self.take_sync_correction(lane);
            if self.measured_lanes[lane] {
                let measured = match self.applied.waveform {
                    Waveform::Saw | Waveform::Triangle => {
                        let value = self.measured[lane].next_prepared_shape(
                            self.applied.shape_offset[lane],
                            self.applied.morph_amount[lane],
                        );
                        self.measured_secondary[lane].advance_phase_only();
                        value
                    }
                    Waveform::SawTri => {
                        let saw = self.measured[lane].next_sample();
                        let triangle = self.measured_secondary[lane].next_sample();
                        saw + (triangle - saw) * shapes[lane]
                    }
                    Waveform::Pulse => {
                        let measured_pulse = self.measured[lane].next_sample();
                        let width = self.applied.pulse_width[lane];
                        let (pwm, generated_half) =
                            self.measured_secondary[lane].next_pwm_from_saw(width);
                        let character_amount = 1.0 - self.applied.morph_amount[lane];
                        pwm + (measured_pulse - generated_half) * character_amount
                    }
                };
                let measured = if sync_correction == 0.0 {
                    measured
                } else {
                    measured + sync_correction
                };
                if self.applied.enabled {
                    output[lane] += (measured - output[lane]) * self.measured_amounts[lane];
                }
            } else {
                self.measured[lane].advance_phase_only();
                self.measured_secondary[lane].advance_phase_only();
            }
        }
        self.sync_correction_index = (self.sync_correction_index + 1) % SYNC_BLEP_SAMPLES;
        step.output = Vectorised::from_registers([WideF32::new(output)]);
        step
    }
}

fn combined_status(
    primary: WavetableSupportStatus,
    secondary: WavetableSupportStatus,
) -> WavetableSupportStatus {
    use WavetableSupportStatus::{
        AboveCapturedRange, FundamentalAboveNyquistGuard, InvalidFrequency, Measured,
        TransitionToFallback, UnsupportedPlaybackRate,
    };

    match (primary, secondary) {
        (InvalidFrequency, _) | (_, InvalidFrequency) => InvalidFrequency,
        (FundamentalAboveNyquistGuard, _) | (_, FundamentalAboveNyquistGuard) => {
            FundamentalAboveNyquistGuard
        }
        (UnsupportedPlaybackRate, _) | (_, UnsupportedPlaybackRate) => UnsupportedPlaybackRate,
        (AboveCapturedRange, _) | (_, AboveCapturedRange) => AboveCapturedRange,
        (TransitionToFallback, _) | (_, TransitionToFallback) => TransitionToFallback,
        (Measured, Measured) => Measured,
    }
}

fn pitch_grid_must_refresh(before_hz: f32, after_hz: f32) -> bool {
    if !before_hz.is_finite() || before_hz <= 0.0 || !after_hz.is_finite() || after_hz <= 0.0 {
        return true;
    }
    libm::fabsf(libm::log2f(after_hz / before_hz)) > 0.5 / 12.0
}

#[derive(Clone, Copy)]
struct RequestedParams {
    waveform: Waveform,
    frequency_hz: WideF32,
    shape: WideF32,
    slop: WideF32,
    enabled: bool,
    bank: WavetableBank,
}
impl RequestedParams {
    fn new(bank: WavetableBank) -> Self {
        Self {
            waveform: Waveform::Saw,
            frequency_hz: WideF32::ZERO,
            shape: WideF32::splat(REV2_SHAPE_MOD_CENTER),
            slop: WideF32::ZERO,
            enabled: true,
            bank,
        }
    }
}
struct AppliedParams {
    intended_frequency_hz: WideF32,
    slop: WideF32,
    waveform: Waveform,
    shape: WideF32,
    shape_offset: [f32; WideF32::LANES],
    morph_amount: [f32; WideF32::LANES],
    pulse_width: [f32; WideF32::LANES],
    enabled: bool,
    bank: WavetableBank,
}
impl AppliedParams {
    fn new(params: RequestedParams) -> Self {
        let shape_offset = params.shape.to_array().map(shape_mod_offset);
        Self {
            intended_frequency_hz: params.frequency_hz,
            slop: params.slop,
            waveform: params.waveform,
            shape: params.shape,
            shape_offset,
            morph_amount: shape_offset.map(f32::abs),
            pulse_width: params.shape.to_array().map(pulse_width_from_shape),
            enabled: params.enabled,
            bank: params.bank,
        }
    }
}
#[derive(Default)]
struct DirtyFlags {
    waveform: bool,
    shape: bool,
    pitch: bool,
    slop: bool,
    gain: bool,
    bank: bool,
}
impl DirtyFlags {
    fn any(&self) -> bool {
        self.waveform || self.shape || self.pitch || self.slop || self.gain || self.bank
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::boxed::Box;
    use std::vec;

    use crate::voice::MONOLOGUE_WAVETABLE_BANK_PROFILE;

    use super::*;

    fn constant_measured_bank() -> WavetableBank {
        let profile = &MONOLOGUE_WAVETABLE_BANK_PROFILE;
        WavetableBank::new_unchecked_for_test(
            Box::leak(vec![0.25; profile.sample_count].into_boxed_slice()),
            profile,
        )
    }

    fn ramp_measured_bank() -> WavetableBank {
        let profile = &MONOLOGUE_WAVETABLE_BANK_PROFILE;
        let mut samples = vec![0.0; profile.sample_count];
        for waveform in 0..crate::dsp::WAVETABLE_WAVEFORMS {
            for (mip, &length) in profile.mip_table_lengths.iter().enumerate() {
                let length = usize::from(length);
                for pitch in 0..profile.saw_hz.len() {
                    let offset = waveform * profile.samples_per_waveform
                        + profile.mip_offsets[mip] as usize
                        + pitch * length;
                    for index in 0..length {
                        let phase = index as f32 / length as f32;
                        samples[offset + index] = phase * 2.0 - 1.0;
                    }
                }
            }
        }
        WavetableBank::new_unchecked_for_test(Box::leak(samples.into_boxed_slice()), profile)
    }

    #[test]
    fn pending_shape_and_cancelled_bank_edit_do_not_touch_pitch_or_phase() {
        let bank = ramp_measured_bank();
        let mut source = Wavetable::new_seeded(bank, 48_000.0, 0, 0);
        let mut reference = Wavetable::new_seeded(bank, 48_000.0, 0, 0);
        let mut context = crate::create_render_context!();
        for oscillator in [&mut source, &mut reference] {
            oscillator.set_frequency(WideF32::splat(220.0));
            oscillator.update_control(&mut context);
        }
        source.set_shape_lanes(WideF32::splat(0.8));
        source.set_bank(constant_measured_bank());
        source.set_bank(bank);
        for _ in 0..17 {
            assert_eq!(
                source.render_audio(&mut context).output,
                reference.render_audio(&mut context).output
            );
        }
        let phase = source.measured[0].phase();
        let refreshes = source.measured[0].pitch_grid_refreshes_for_test();
        let increment = source.phase_increment();
        source.update_control(&mut context);
        assert_eq!(source.measured[0].phase(), phase);
        assert_eq!(
            source.measured[0].pitch_grid_refreshes_for_test(),
            refreshes
        );
        assert_eq!(source.phase_increment(), increment);
        let mut differs = false;
        for _ in 0..64 {
            differs |= source.render_audio(&mut context).output
                != reference.render_audio(&mut context).output;
        }
        assert!(differs);
    }

    #[test]
    fn measured_live_source_renders_supported_lanes_and_falls_back_safely() {
        let mut source = Wavetable::new_seeded(constant_measured_bank(), 48_000.0, 0, 0);
        source.set_waveform(Waveform::Triangle);
        source.set_frequency(WideF32::splat(220.0));
        let mut context = crate::create_render_context!();
        let measured = render(&mut source, &mut context).output.registers()[0].to_array();
        assert!(
            measured
                .iter()
                .all(|sample| (*sample - 0.25).abs() < 1.0e-6),
            "measured={measured:?} status={:?}",
            source.support_status()
        );

        source.set_waveform(Waveform::Pulse);
        source.set_shape_lanes(WideF32::splat(REV2_SHAPE_MOD_CENTER));
        let mut context = crate::create_render_context!();
        let neutral_pulse = render(&mut source, &mut context).output.registers()[0].to_array();
        assert!(
            neutral_pulse
                .iter()
                .all(|sample| (*sample - 0.25).abs() < 1.0e-6)
        );
        source.set_shape_lanes(WideF32::splat(1.0));
        let mut context = crate::create_render_context!();
        let narrow_pulse = render(&mut source, &mut context).output.registers()[0].to_array();
        assert!(
            narrow_pulse
                .iter()
                .all(|sample| (*sample + 0.98).abs() < 1.0e-6)
        );

        source.set_waveform(Waveform::SawTri);
        let mut context = crate::create_render_context!();
        let measured_saw_tri = render(&mut source, &mut context).output.registers()[0].to_array();
        assert!(
            measured_saw_tri
                .iter()
                .all(|sample| (*sample - 0.25).abs() < 1.0e-6)
        );

        source.set_frequency(WideF32::splat(4_000.0));
        let mut context = crate::create_render_context!();
        let fallback = render(&mut source, &mut context).output.registers()[0].to_array();
        assert!(fallback.iter().all(|sample| sample.is_finite()));
        assert!(fallback.iter().any(|sample| *sample != 0.25));
    }

    #[test]
    fn measured_live_source_applies_slop_to_the_audible_phase() {
        let bank = ramp_measured_bank();
        let mut stable = Wavetable::new_seeded(bank, 48_000.0, 0, 0);
        let mut sloppy = Wavetable::new_seeded(bank, 48_000.0, 0, 0);
        for source in [&mut stable, &mut sloppy] {
            source.set_waveform(Waveform::Saw);
            source.set_frequency(WideF32::splat(220.0));
            let mut context = crate::create_render_context!();
            source.update_control(&mut context);
        }
        sloppy.set_slop_lanes(WideF32::splat(1.0));
        let mut context = crate::create_render_context!();
        sloppy.update_control(&mut context);
        for lane in 0..WideF32::LANES {
            stable.trigger_lane(lane, true);
            sloppy.trigger_lane(lane, true);
        }
        assert!(
            stable
                .frequency_hz()
                .to_array()
                .iter()
                .zip(sloppy.frequency_hz().to_array())
                .any(|(stable, sloppy)| (stable - sloppy).abs() > 0.001)
        );

        let mut maximum_output_difference = 0.0_f32;
        for _ in 0..2_048 {
            let mut stable_context = crate::create_render_context!();
            let mut sloppy_context = crate::create_render_context!();
            let stable_output =
                render(&mut stable, &mut stable_context).output.registers()[0].to_array();
            let sloppy_output =
                render(&mut sloppy, &mut sloppy_context).output.registers()[0].to_array();
            for lane in 0..WideF32::LANES {
                maximum_output_difference = maximum_output_difference
                    .max((stable_output[lane] - sloppy_output[lane]).abs());
            }
        }
        assert!(
            maximum_output_difference > 1.0e-4,
            "slop did not reach the measured output: {maximum_output_difference}"
        );
    }

    #[test]
    fn set_frequency_after_slop_init_does_not_defer_pitch_grid() {
        let mut source = Wavetable::new_seeded(ramp_measured_bank(), 48_000.0, 0, 0);
        source.set_slop_lanes(WideF32::splat(0.0));
        source.set_waveform(Waveform::Saw);
        let before = source.measured[0].pitch_grid_refreshes_for_test();
        source.set_frequency(WideF32::splat(1_244.5));
        let mut context = crate::create_render_context!();
        source.update_control(&mut context);
        let after = source.measured[0].pitch_grid_refreshes_for_test();
        assert!(
            after > before,
            "note-sized frequency change deferred the pitch-grid refresh"
        );

        let mut context = crate::create_render_context!();
        source.trigger_lane(0, true);
        let mut samples = [0.0; 20];
        for sample in &mut samples {
            *sample = render(&mut source, &mut context).output.registers()[0].to_array()[0];
        }
        let max_jump = samples
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .fold(0.0_f32, f32::max);
        assert!(
            max_jump < 0.15,
            "first ramp still has a deferred pitch-grid jump of {max_jump}"
        );
    }

    #[test]
    fn slop_updates_phase_increment_per_sample_but_pitch_grid_at_control_rate() {
        let mut source = Wavetable::new_seeded(ramp_measured_bank(), 48_000.0, 0, 0);
        source.set_waveform(Waveform::Saw);
        source.set_frequency(WideF32::splat(220.0));
        source.set_slop_lanes(WideF32::splat(1.0));
        let mut context = crate::create_render_context!();
        source.update_control(&mut context);
        let initial_refreshes = source.measured[0].pitch_grid_refreshes_for_test();

        for _ in 0..256 {
            let mut context = crate::create_render_context!();
            let _ = render(&mut source, &mut context);
            assert_eq!(
                source.measured[0].frequency_hz_for_test().to_bits(),
                source.baseline_frequency_hz().to_array()[0].to_bits(),
                "measured phase increment did not track the current slop frequency"
            );
        }

        let refreshes = source.measured[0].pitch_grid_refreshes_for_test() - initial_refreshes;
        assert!(refreshes > 0);
        assert!(
            refreshes <= 17,
            "pitch-grid search unexpectedly ran {refreshes} times for 256 samples"
        );
    }

    #[test]
    fn glide_updates_mips_per_sample_but_pitch_grid_at_control_rate() {
        let mut source = Wavetable::new_seeded(ramp_measured_bank(), 48_000.0, 0, 0);
        source.set_waveform(Waveform::Saw);
        source.set_frequency(WideF32::splat(110.0));
        let mut context = crate::create_render_context!();
        source.update_control(&mut context);
        let initial_refreshes = source.measured[0].pitch_grid_refreshes_for_test();

        for sample in 0..256 {
            let frequency = 110.0 * libm::exp2f(sample as f32 / 255.0);
            source.set_frequency(WideF32::splat(frequency));
            let mut context = crate::create_render_context!();
            let output = render(&mut source, &mut context).output.registers()[0].to_array();
            assert!(output.iter().all(|value| value.is_finite()));
        }

        let refreshes = source.measured[0].pitch_grid_refreshes_for_test() - initial_refreshes;
        assert!(refreshes > 0);
        assert!(
            refreshes <= 18,
            "pitch-grid search unexpectedly ran {refreshes} times for 256 glide samples"
        );
    }
    fn render(source: &mut Wavetable, context: &mut RenderContext<'_>) -> OscillatorStep<1> {
        source.update_control(context);
        source.render_audio(context)
    }
}
