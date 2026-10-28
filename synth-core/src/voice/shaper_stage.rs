use crate::{
    ParamId,
    dsp::{FilterBank, FilterBankDrive, FilterOversampling, FilterType, dc_blocker::DcBlocker},
    math::WideF32,
    voice::{
        OscillatorsOutput,
        block_layout::{STAGE_REGISTERS, VoicesVecF32},
        pan::PanDrive,
    },
};

/// Control-rate values for the filter and VCA of one four-voice block.
///
/// This is what a DAC task consumes: one value per lane for each shaper control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShaperControls {
    pub cutoff_hz: [f32; WideF32::LANES],
    pub resonance: [f32; WideF32::LANES],
    pub gain: [f32; WideF32::LANES],
    pub pan: [f32; WideF32::LANES],
}

/// Exact control-rate terms the shaper stage applies to every audio sample.
#[derive(Clone, Copy)]
pub(crate) struct ShaperDrive {
    pub filter: FilterBankDrive<STAGE_REGISTERS>,
    pub gain: VoicesVecF32,
    pub lifecycle_gain: VoicesVecF32,
    pub pan: PanDrive,
}

impl ShaperDrive {
    pub(crate) const fn new() -> Self {
        Self {
            filter: FilterBankDrive::new(),
            gain: VoicesVecF32::ZERO,
            lifecycle_gain: VoicesVecF32::ZERO,
            pan: PanDrive::CENTERED,
        }
    }

    pub(crate) fn controls(&self) -> ShaperControls {
        ShaperControls {
            cutoff_hz: self.filter.cutoff_hz().into_array(),
            resonance: self.filter.resonance_control().into_array(),
            gain: (self.gain * self.lifecycle_gain).into_array(),
            pan: self.pan.position().into_array(),
        }
    }
}

/// Software model of the filter, DC coupling, VCA, and pan.
///
/// Hardware replaces this stage with a filter and VCA circuit driven by [`ShaperControls`].
pub struct ShaperStage {
    filter: FilterBank<STAGE_REGISTERS>,
    dc_blocker: DcBlocker<STAGE_REGISTERS>,
    sample_rate: f32,
}

impl ShaperStage {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            filter: FilterBank::default(),
            dc_blocker: DcBlocker::new(sample_rate),
            sample_rate,
        }
    }

    pub(crate) fn process(
        &mut self,
        oscillators: &OscillatorsOutput,
        drive: &ShaperDrive,
    ) -> (f32, f32) {
        self.filter
            .set_self_oscillation_color_enabled(!oscillators.audio_source_active);
        let filtered = self.filter.process_drive(
            oscillators.audio,
            oscillators.osc1,
            &drive.filter,
            self.sample_rate,
        );
        let blocked = self.dc_blocker.process(filtered);
        let output = blocked * drive.gain * drive.lifecycle_gain;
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
