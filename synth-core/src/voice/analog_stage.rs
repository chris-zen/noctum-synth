use crate::{
    ParamId,
    dsp::{Filter, FilterDrive, FilterOversampling, FilterType, dc_blocker::DcBlocker},
    math::WideF32,
    voice::{OscillatorsOutput, pan::PanDrive},
};

/// Control-rate values for the analog filter and VCA of one four-voice block.
///
/// This is what a DAC task consumes: one value per lane for each analog control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlFrame {
    pub cutoff_hz: [f32; WideF32::LANES],
    pub resonance: [f32; WideF32::LANES],
    pub gain: [f32; WideF32::LANES],
    pub pan: [f32; WideF32::LANES],
}

/// Exact control-rate terms the simulated analog stage applies to every audio sample.
#[derive(Clone, Copy)]
pub(crate) struct AnalogDrive {
    pub filter: FilterDrive,
    pub gain: WideF32,
    pub lifecycle_gain: WideF32,
    pub pan: PanDrive,
}

impl AnalogDrive {
    pub(crate) const fn new() -> Self {
        Self {
            filter: FilterDrive::new(),
            gain: WideF32::ZERO,
            lifecycle_gain: WideF32::ZERO,
            pan: PanDrive::CENTERED,
        }
    }

    pub(crate) fn frame(&self) -> ControlFrame {
        ControlFrame {
            cutoff_hz: self.filter.cutoff_hz().to_array(),
            resonance: self.filter.resonance_control.to_array(),
            gain: (self.gain * self.lifecycle_gain).to_array(),
            pan: self.pan.position().to_array(),
        }
    }
}

/// Software model of the analog signal path: filter, DC coupling, VCA, and pan.
///
/// Hardware replaces this stage with the analog filter and VCA driven by [`ControlFrame`].
pub struct AnalogStage {
    filter: Filter,
    dc_blocker: DcBlocker,
    sample_rate: f32,
}

impl AnalogStage {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            filter: Filter::default(),
            dc_blocker: DcBlocker::new(sample_rate),
            sample_rate,
        }
    }

    pub(crate) fn process(
        &mut self,
        oscillators: &OscillatorsOutput,
        drive: &AnalogDrive,
    ) -> (f32, f32) {
        self.filter
            .set_self_oscillation_color_enabled(!oscillators.audio_source_active);
        let filtered = self.filter.process_drive(
            oscillators.audio,
            oscillators.osc1,
            &drive.filter,
            self.sample_rate,
        );
        let output = self.dc_blocker.process(filtered) * drive.gain * drive.lifecycle_gain;
        drive.pan.mix(output)
    }

    pub fn set_param(&mut self, id: ParamId, value: f32) -> bool {
        match id {
            ParamId::FilterPoles => self.set_poles(if value < 0.5 { 2 } else { 4 }),
            _ => return false,
        }
        true
    }

    pub fn set_poles(&mut self, poles: u8) {
        self.filter.set_poles(poles);
    }

    pub fn set_filter_type(&mut self, filter_type: FilterType) {
        self.filter.set_filter_type(filter_type);
    }

    pub fn set_oversampling(&mut self, oversampling: FilterOversampling) {
        self.filter.set_oversampling(oversampling);
    }
}
