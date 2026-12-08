use crate::{
    dsp::{FilterBank, FilterBankTerms, FilterOversampling, FilterType, dc_blocker::DcBlocker},
    prophet_rev2::{
        FilterParam, ParamId,
        voice::{SourceOutput, pan::PanTerms},
    },
    voice::block_layout::{BLOCK_REGISTERS, VoicesArrayOf, VoicesVecF32},
};

/// Control-rate values for the filter and VCA of one voice block.
///
/// This is what a DAC task consumes: one value per voice for each shaper control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShaperControls {
    pub cutoff_hz: VoicesArrayOf<f32>,
    pub resonance: VoicesArrayOf<f32>,
    pub gain: VoicesArrayOf<f32>,
    pub pan: VoicesArrayOf<f32>,
}

/// Exact control-rate terms the shaper stage applies to every audio sample.
#[derive(Clone, Copy)]
pub(crate) struct ShaperTerms {
    pub filter: FilterBankTerms<BLOCK_REGISTERS>,
    pub gain: VoicesVecF32,
    pub lifecycle_gain: VoicesVecF32,
    pub pan: PanTerms,
}

impl ShaperTerms {
    pub(crate) const fn new() -> Self {
        Self {
            filter: FilterBankTerms::new(),
            gain: VoicesVecF32::ZERO,
            lifecycle_gain: VoicesVecF32::ZERO,
            pan: PanTerms::CENTERED,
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
    filter: FilterBank<BLOCK_REGISTERS>,
    dc_blocker: DcBlocker<BLOCK_REGISTERS>,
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
        oscillators: &SourceOutput,
        terms: &ShaperTerms,
    ) -> (f32, f32) {
        let filtered = self.filter.process_terms(
            oscillators.audio,
            oscillators.osc1,
            &terms.filter,
            self.sample_rate,
        );
        let blocked = self.dc_blocker.process(filtered);
        let output = blocked * terms.gain * terms.lifecycle_gain;
        terms.pan.mix(output)
    }

    pub fn set_param(&mut self, id: ParamId, value: f32) -> bool {
        match id {
            ParamId::Filter(FilterParam::Poles) => self.set_poles(if value < 0.5 { 2 } else { 4 }),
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

    pub fn set_two_pole_self_oscillation(&mut self, enabled: bool) {
        self.filter.set_two_pole_self_oscillation(enabled);
    }

    pub fn set_output_saturation(&mut self, enabled: bool) {
        self.filter.set_output_saturation(enabled);
    }
}
