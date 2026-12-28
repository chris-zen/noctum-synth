//! Pitch-conditioned measured oscillator with procedural fallback.

use noctum_placement::{audio_rate, control_rate};

use crate::{
    dsp::{
        MeasuredSupportStatus, Waveform,
        oscillator::analog_oscillator::{
            AnalogOscillator, LaneMask, OscillatorStep, REV2_SHAPE_MOD_CENTER,
            pulse_width_from_shape, sanitize_frequency, shape_mod_offset,
        },
        oscillator::blep::{table_blep_post_step_correction_lane, table_points_per_side_lane},
        oscillator::measured::bank::{MeasuredBank, MeasuredTableOscillator},
    },
    math::{
        WideF32,
        vector::{F32Rows, Vectorised},
    },
    profiling::{RenderContext, RenderStage},
};

/// `N` registers of per-element values.
type VecF32<const N: usize> = Vectorised<WideF32, N>;

type Rows<T, const N: usize> = F32Rows<T, N>;

const SYNC_BLEP_SAMPLES: usize = 4;
/// Pitch-grid interpolation is control-rate work. Phase increments still track
/// oscillator slop every sample; only the logarithmic table lookup is decimated.
const PITCH_GRID_REFRESH_SAMPLES: u8 = 16;

/// Measured source with staged parameters and a procedural fallback.
/// Setters request changes; call `update_control` before `render_audio` to apply them.
pub struct MeasuredOscillator<const N: usize> {
    requested: RequestedParams<N>,
    applied: AppliedParams<N>,
    dirty: DirtyFlags,
    sample_rate: f32,
    baseline: AnalogOscillator<N>,
    measured: Rows<MeasuredTableOscillator, N>,
    measured_secondary: Rows<MeasuredTableOscillator, N>,
    measured_waveform_lanes: Rows<bool, N>,
    measured_lanes: Rows<bool, N>,
    measured_amounts: Rows<f32, N>,
    support_statuses: Rows<MeasuredSupportStatus, N>,
    sync_correction: Rows<[f32; SYNC_BLEP_SAMPLES], N>,
    sync_correction_index: usize,
    slop_enabled: bool,
    pitch_grid_refresh_countdown: u8,
    pitch_grid_dirty: bool,
}

impl<const N: usize> MeasuredOscillator<N> {
    /// Number of elements (voices) the source renders.
    const ELEMENTS: usize = VecF32::<N>::LEN;

    pub fn new_seeded(
        bank: MeasuredBank,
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
            measured: Rows::from_fn(|_| MeasuredTableOscillator::new(bank, sample_rate)),
            measured_secondary: Rows::from_fn(|_| MeasuredTableOscillator::new(bank, sample_rate)),
            measured_waveform_lanes: Rows::splat(true),
            measured_lanes: Rows::splat(true),
            measured_amounts: Rows::splat(1.0),
            support_statuses: Rows::splat(MeasuredSupportStatus::Measured),
            sync_correction: Rows::splat([0.0; SYNC_BLEP_SAMPLES]),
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
    #[control_rate]
    pub fn update_control(&mut self, context: &mut RenderContext<'_>) {
        if !self.dirty.any() {
            return;
        }
        let previous = self.baseline_frequency_hz();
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
            self.baseline.set_shape_lanes(self.requested.shape);
        }
        if self.dirty.gain {
            self.baseline.set_enabled(self.requested.enabled);
        }
        if slop_changed {
            self.baseline.set_slop_lanes(self.requested.slop);
        }
        if pitch_changed {
            self.baseline.set_frequency(self.requested.frequency_hz);
        }
        self.baseline.update_control(context);
        crate::profiler_begin!(context, RenderStage::OscillatorControl);
        if bank_changed {
            for lane in 0..Self::ELEMENTS {
                self.measured[lane].set_bank(self.requested.bank);
                self.measured_secondary[lane].set_bank(self.requested.bank);
            }
            self.applied.bank = self.requested.bank;
        }
        if self.dirty.shape {
            self.applied.shape = self.requested.shape;
            self.applied.shape_offset =
                Rows::from_fn(|lane| shape_mod_offset(self.requested.shape.lane(lane)));
            self.applied.morph_amount = Rows::from_fn(|lane| self.applied.shape_offset[lane].abs());
            self.applied.pulse_width =
                Rows::from_fn(|lane| pulse_width_from_shape(self.requested.shape.lane(lane)));
        }
        self.applied.enabled = self.requested.enabled;
        if waveform_changed || bank_changed {
            self.clear_sync_corrections();
            self.apply_waveform(self.requested.waveform);
        }
        if pitch_changed || slop_changed || bank_changed || waveform_changed {
            let next = self.baseline_frequency_hz();
            let force_pitch_grid = (0..Self::ELEMENTS)
                .any(|lane| pitch_grid_must_refresh(previous.lane(lane), next.lane(lane)));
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
        self.slop_enabled = self.applied.slop != VecF32::ZERO;
        self.dirty = DirtyFlags::default();
        crate::profiler_end!(context, RenderStage::OscillatorControl);
    }

    /// Effective normalized phase increment, including the current drift.
    pub fn phase_increment(&self) -> VecF32<N> {
        self.baseline.phase_increment()
    }

    fn apply_waveform(&mut self, waveform: Waveform) {
        self.applied.waveform = waveform;
        self.clear_sync_corrections();
        for lane in 0..Self::ELEMENTS {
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

    pub fn set_frequency(&mut self, frequency: VecF32<N>) {
        let frequency = sanitize_frequency(frequency, self.sample_rate);
        if self.requested.frequency_hz != frequency {
            self.requested.frequency_hz = frequency;
            self.dirty.pitch = true;
        }
    }

    fn update_measured_frequencies(&mut self, frequency: VecF32<N>, refresh_pitch_grid: bool) {
        for lane in 0..Self::ELEMENTS {
            let value = frequency.lane(lane);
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

    pub fn set_shape_lanes(&mut self, shape: VecF32<N>) {
        let shape = shape.clamp(VecF32::ZERO, VecF32::splat(1.0));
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

    pub fn set_slop_lanes(&mut self, amount: VecF32<N>) {
        let amount = amount.clamp(VecF32::ZERO, VecF32::splat(1.0));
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

    pub fn frequency_hz(&self) -> VecF32<N> {
        self.baseline_frequency_hz()
    }

    fn baseline_frequency_hz(&self) -> VecF32<N> {
        self.baseline.frequency_hz()
    }

    pub fn support_status(&self) -> MeasuredSupportStatus {
        self.support_statuses[0]
    }

    pub fn set_bank(&mut self, bank: MeasuredBank) {
        if !self.requested.bank.same_storage(bank) {
            self.requested.bank = bank;
            self.dirty.bank = true;
        }
    }

    pub fn hard_sync_reset(&mut self, reset: LaneMask<N>, subsample_offset: VecF32<N>) {
        self.baseline.hard_sync_reset(reset, subsample_offset);
        for lane in 0..Self::ELEMENTS {
            if reset.lane(lane) {
                let offset = subsample_offset.lane(lane).clamp(0.0, 1.0);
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
        let shape = self.applied.shape.lane(lane);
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
        self.sync_correction = Rows::splat([0.0; SYNC_BLEP_SAMPLES]);
        self.sync_correction_index = 0;
    }

    pub fn uses_measured_tables(&self) -> bool {
        self.measured_lanes.iter().all(|enabled| *enabled)
    }

    #[audio_rate]
    pub fn render_audio(&mut self, context: &mut RenderContext<'_>) -> OscillatorStep<N> {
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
        let mut output: Rows<f32, N> = Rows::from_fn(|lane| step.output.lane(lane));
        let shapes = self.applied.shape;
        for lane in 0..Self::ELEMENTS {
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
                        saw + (triangle - saw) * shapes.lane(lane)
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
        step.output = VecF32::from_fn(|lane| output[lane]);
        step
    }
}

fn combined_status(
    primary: MeasuredSupportStatus,
    secondary: MeasuredSupportStatus,
) -> MeasuredSupportStatus {
    use MeasuredSupportStatus::{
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
struct RequestedParams<const N: usize> {
    waveform: Waveform,
    frequency_hz: VecF32<N>,
    shape: VecF32<N>,
    slop: VecF32<N>,
    enabled: bool,
    bank: MeasuredBank,
}
impl<const N: usize> RequestedParams<N> {
    fn new(bank: MeasuredBank) -> Self {
        Self {
            waveform: Waveform::Saw,
            frequency_hz: VecF32::ZERO,
            shape: VecF32::splat(REV2_SHAPE_MOD_CENTER),
            slop: VecF32::ZERO,
            enabled: true,
            bank,
        }
    }
}
struct AppliedParams<const N: usize> {
    intended_frequency_hz: VecF32<N>,
    slop: VecF32<N>,
    waveform: Waveform,
    shape: VecF32<N>,
    shape_offset: Rows<f32, N>,
    morph_amount: Rows<f32, N>,
    pulse_width: Rows<f32, N>,
    enabled: bool,
    bank: MeasuredBank,
}
impl<const N: usize> AppliedParams<N> {
    fn new(params: RequestedParams<N>) -> Self {
        let shape_offset = Rows::from_fn(|lane| shape_mod_offset(params.shape.lane(lane)));
        Self {
            intended_frequency_hz: params.frequency_hz,
            slop: params.slop,
            waveform: params.waveform,
            shape: params.shape,
            shape_offset,
            morph_amount: Rows::from_fn(|lane| shape_offset[lane].abs()),
            pulse_width: Rows::from_fn(|lane| pulse_width_from_shape(params.shape.lane(lane))),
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

    use crate::dsp::MONOLOGUE_MEASURED_PROFILE;

    use super::*;

    fn constant_measured_bank() -> MeasuredBank {
        let profile = &MONOLOGUE_MEASURED_PROFILE;
        MeasuredBank::new_unchecked_for_test(
            Box::leak(vec![0.25; profile.sample_count].into_boxed_slice()),
            profile,
        )
    }

    fn ramp_measured_bank() -> MeasuredBank {
        let profile = &MONOLOGUE_MEASURED_PROFILE;
        let mut samples = vec![0.0; profile.sample_count];
        for waveform in 0..crate::dsp::MEASURED_WAVEFORMS {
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
        MeasuredBank::new_unchecked_for_test(Box::leak(samples.into_boxed_slice()), profile)
    }

    #[test]
    fn pending_shape_and_cancelled_bank_edit_do_not_touch_pitch_or_phase() {
        let bank = ramp_measured_bank();
        let mut source = MeasuredOscillator::<1>::new_seeded(bank, 48_000.0, 0, 0);
        let mut reference = MeasuredOscillator::<1>::new_seeded(bank, 48_000.0, 0, 0);
        let mut context = crate::create_render_context!();
        for oscillator in [&mut source, &mut reference] {
            oscillator.set_frequency(VecF32::<1>::splat(220.0));
            oscillator.update_control(&mut context);
        }
        source.set_shape_lanes(VecF32::<1>::splat(0.8));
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
        let mut source =
            MeasuredOscillator::<1>::new_seeded(constant_measured_bank(), 48_000.0, 0, 0);
        source.set_waveform(Waveform::Triangle);
        source.set_frequency(VecF32::<1>::splat(220.0));
        let mut context = crate::create_render_context!();
        let measured = render(&mut source, &mut context)
            .output
            .into_array::<{ WideF32::LANES }>();
        assert!(
            measured
                .iter()
                .all(|sample| (*sample - 0.25).abs() < 1.0e-6),
            "measured={measured:?} status={:?}",
            source.support_status()
        );

        source.set_waveform(Waveform::Pulse);
        source.set_shape_lanes(VecF32::<1>::splat(REV2_SHAPE_MOD_CENTER));
        let mut context = crate::create_render_context!();
        let neutral_pulse = render(&mut source, &mut context)
            .output
            .into_array::<{ WideF32::LANES }>();
        assert!(
            neutral_pulse
                .iter()
                .all(|sample| (*sample - 0.25).abs() < 1.0e-6)
        );
        source.set_shape_lanes(VecF32::<1>::splat(1.0));
        let mut context = crate::create_render_context!();
        let narrow_pulse = render(&mut source, &mut context)
            .output
            .into_array::<{ WideF32::LANES }>();
        assert!(
            narrow_pulse
                .iter()
                .all(|sample| (*sample + 0.98).abs() < 1.0e-6)
        );

        source.set_waveform(Waveform::SawTri);
        let mut context = crate::create_render_context!();
        let measured_saw_tri = render(&mut source, &mut context)
            .output
            .into_array::<{ WideF32::LANES }>();
        assert!(
            measured_saw_tri
                .iter()
                .all(|sample| (*sample - 0.25).abs() < 1.0e-6)
        );

        source.set_frequency(VecF32::<1>::splat(4_000.0));
        let mut context = crate::create_render_context!();
        let fallback = render(&mut source, &mut context)
            .output
            .into_array::<{ WideF32::LANES }>();
        assert!(fallback.iter().all(|sample| sample.is_finite()));
        assert!(fallback.iter().any(|sample| *sample != 0.25));
    }

    #[test]
    fn measured_live_source_applies_slop_to_the_audible_phase() {
        let bank = ramp_measured_bank();
        let mut stable = MeasuredOscillator::<1>::new_seeded(bank, 48_000.0, 0, 0);
        let mut sloppy = MeasuredOscillator::<1>::new_seeded(bank, 48_000.0, 0, 0);
        for source in [&mut stable, &mut sloppy] {
            source.set_waveform(Waveform::Saw);
            source.set_frequency(VecF32::<1>::splat(220.0));
            let mut context = crate::create_render_context!();
            source.update_control(&mut context);
        }
        sloppy.set_slop_lanes(VecF32::<1>::splat(1.0));
        let mut context = crate::create_render_context!();
        sloppy.update_control(&mut context);
        for lane in 0..WideF32::LANES {
            stable.trigger_lane(lane, true);
            sloppy.trigger_lane(lane, true);
        }
        assert!(
            stable
                .frequency_hz()
                .into_array::<{ WideF32::LANES }>()
                .iter()
                .zip(sloppy.frequency_hz().into_array::<{ WideF32::LANES }>())
                .any(|(stable, sloppy)| (stable - sloppy).abs() > 0.001)
        );

        let mut maximum_output_difference = 0.0_f32;
        for _ in 0..2_048 {
            let mut stable_context = crate::create_render_context!();
            let mut sloppy_context = crate::create_render_context!();
            let stable_output = render(&mut stable, &mut stable_context)
                .output
                .into_array::<{ WideF32::LANES }>();
            let sloppy_output = render(&mut sloppy, &mut sloppy_context)
                .output
                .into_array::<{ WideF32::LANES }>();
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
        let mut source = MeasuredOscillator::<1>::new_seeded(ramp_measured_bank(), 48_000.0, 0, 0);
        source.set_slop_lanes(VecF32::<1>::splat(0.0));
        source.set_waveform(Waveform::Saw);
        let before = source.measured[0].pitch_grid_refreshes_for_test();
        source.set_frequency(VecF32::<1>::splat(1_244.5));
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
            *sample = render(&mut source, &mut context)
                .output
                .into_array::<{ WideF32::LANES }>()[0];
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
        let mut source = MeasuredOscillator::<1>::new_seeded(ramp_measured_bank(), 48_000.0, 0, 0);
        source.set_waveform(Waveform::Saw);
        source.set_frequency(VecF32::<1>::splat(220.0));
        source.set_slop_lanes(VecF32::<1>::splat(1.0));
        let mut context = crate::create_render_context!();
        source.update_control(&mut context);
        let initial_refreshes = source.measured[0].pitch_grid_refreshes_for_test();

        for _ in 0..256 {
            let mut context = crate::create_render_context!();
            let _ = render(&mut source, &mut context);
            assert_eq!(
                source.measured[0].frequency_hz_for_test().to_bits(),
                source.baseline_frequency_hz().lane(0).to_bits(),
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
        let mut source = MeasuredOscillator::<1>::new_seeded(ramp_measured_bank(), 48_000.0, 0, 0);
        source.set_waveform(Waveform::Saw);
        source.set_frequency(VecF32::<1>::splat(110.0));
        let mut context = crate::create_render_context!();
        source.update_control(&mut context);
        let initial_refreshes = source.measured[0].pitch_grid_refreshes_for_test();

        for sample in 0..256 {
            let frequency = 110.0 * libm::exp2f(sample as f32 / 255.0);
            source.set_frequency(VecF32::<1>::splat(frequency));
            let mut context = crate::create_render_context!();
            let output = render(&mut source, &mut context)
                .output
                .into_array::<{ WideF32::LANES }>();
            assert!(output.iter().all(|value| value.is_finite()));
        }

        let refreshes = source.measured[0].pitch_grid_refreshes_for_test() - initial_refreshes;
        assert!(refreshes > 0);
        assert!(
            refreshes <= 18,
            "pitch-grid search unexpectedly ran {refreshes} times for 256 glide samples"
        );
    }
    fn render(
        source: &mut MeasuredOscillator<1>,
        context: &mut RenderContext<'_>,
    ) -> OscillatorStep<1> {
        source.update_control(context);
        source.render_audio(context)
    }

    #[test]
    fn an_element_sounds_the_same_in_any_grouping() {
        crate::math::testing::at_every_size!(check_grouping_independence);
    }

    fn check_grouping_independence<const N: usize>() {
        const FIRST_VOICE: usize = 3;
        let bank = ramp_measured_bank();
        for waveform in [
            Waveform::Saw,
            Waveform::SawTri,
            Waveform::Triangle,
            Waveform::Pulse,
        ] {
            let mut together = MeasuredOscillator::<N>::new_seeded(bank, 48_000.0, FIRST_VOICE, 0);
            let mut alone: [MeasuredOscillator<1>; N] = core::array::from_fn(|register| {
                MeasuredOscillator::new_seeded(
                    bank,
                    48_000.0,
                    FIRST_VOICE + register * WideF32::LANES,
                    0,
                )
            });
            let elements = VecF32::<N>::LEN;
            let pitch = |element: usize, step: usize| {
                let base = 90.0 * (1.0 + 0.45 * element as f32);
                if step >= 80 { base * 1.5 } else { base }
            };
            let mut context = crate::create_render_context!();
            for step in 0..200 {
                if step == 0 || step == 80 {
                    together.set_waveform(waveform);
                    together
                        .set_shape_lanes(VecF32::from_fn(|element| 0.3 + 0.04 * element as f32));
                    together.set_slop_lanes(VecF32::from_fn(|element| {
                        if element % 3 == 2 { 0.0 } else { 0.7 }
                    }));
                    together.set_frequency(VecF32::from_fn(|element| pitch(element, step)));
                    for (register, source) in alone.iter_mut().enumerate() {
                        let first = register * WideF32::LANES;
                        source.set_waveform(waveform);
                        source.set_shape_lanes(VecF32::from_fn(|lane| {
                            0.3 + 0.04 * (first + lane) as f32
                        }));
                        source.set_slop_lanes(VecF32::from_fn(|lane| {
                            if (first + lane) % 3 == 2 { 0.0 } else { 0.7 }
                        }));
                        source.set_frequency(VecF32::from_fn(|lane| pitch(first + lane, step)));
                    }
                }
                if step == 40 {
                    for element in (0..elements).step_by(2) {
                        together.trigger_lane(element, element % 4 == 0);
                        let register = element / WideF32::LANES;
                        let lane = element - register * WideF32::LANES;
                        alone[register].trigger_lane(lane, element % 4 == 0);
                    }
                }
                together.update_control(&mut context);
                for source in &mut alone {
                    source.update_control(&mut context);
                }
                if step == 120 {
                    let reset =
                        crate::dsp::oscillator::analog_oscillator::LaneMask::from_fn(|element| {
                            element % 2 == 1
                        });
                    let offsets = VecF32::from_fn(|element| 0.1 + 0.07 * element as f32);
                    together.hard_sync_reset(reset, offsets);
                    for (register, source) in alone.iter_mut().enumerate() {
                        let first = register * WideF32::LANES;
                        source.hard_sync_reset(
                            crate::dsp::oscillator::analog_oscillator::LaneMask::from_fn(|lane| {
                                (first + lane) % 2 == 1
                            }),
                            VecF32::from_fn(|lane| 0.1 + 0.07 * (first + lane) as f32),
                        );
                    }
                }
                let output = together.render_audio(&mut context);
                for (register, source) in alone.iter_mut().enumerate() {
                    let single = source.render_audio(&mut context);
                    for lane in 0..WideF32::LANES {
                        let element = register * WideF32::LANES + lane;
                        assert_eq!(
                            output.output.lane(element).to_bits(),
                            single.output.lane(lane).to_bits(),
                            "{waveform:?} step {step} element {element}"
                        );
                    }
                }
            }
        }
    }
}
