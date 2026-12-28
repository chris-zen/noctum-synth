use noctum_core::{
    math::{WideF32, vector::Vectorised},
    voice::block_layout::{BLOCK_REGISTERS, VoicesVecF32},
};

use crate::instrument::{AmpParam, ParamId, patch::PanModMode};

const CENTERED_PAN_SCALE: f32 = core::f32::consts::FRAC_1_SQRT_2;
const CENTERED_PAN_SIN: VoicesVecF32 =
    Vectorised::from_registers([WideF32::splat(CENTERED_PAN_SCALE); BLOCK_REGISTERS]);
const CENTERED_PAN_COS: VoicesVecF32 = CENTERED_PAN_SIN;

pub struct Pan {
    spread: f32,
    mode: PanModMode,
}

impl Pan {
    pub fn new() -> Self {
        Self {
            spread: 0.0,
            mode: PanModMode::Alternate,
        }
    }

    pub fn apply_params(&mut self, spread: f32, mode: PanModMode) {
        self.set_spread(spread);
        self.set_mod_mode(mode);
    }

    pub fn set_param(&mut self, id: ParamId, value: f32) -> bool {
        match id {
            ParamId::Amp(AmpParam::PanSpread) => self.set_spread(value),
            ParamId::Amp(AmpParam::PanModMode) => self.set_mod_mode(PanModMode::from_param(value)),
            _ => return false,
        }
        true
    }

    pub fn set_spread(&mut self, spread: f32) {
        self.spread = spread.clamp(0.0, 1.0);
    }

    pub fn set_mod_mode(&mut self, mode: PanModMode) {
        self.mode = mode;
    }

    #[cfg(test)]
    pub(crate) fn spread(&self) -> f32 {
        self.spread
    }

    #[cfg(test)]
    pub(crate) fn mod_mode(&self) -> PanModMode {
        self.mode
    }

    #[cfg(test)]
    pub fn pan_lanes(
        &self,
        lanes: VoicesVecF32,
        pan_mod: VoicesVecF32,
        voice_position: VoicesVecF32,
    ) -> (f32, f32) {
        self.resolve(pan_mod, voice_position).mix(lanes)
    }

    pub(crate) fn resolve(&self, pan_mod: VoicesVecF32, voice_position: VoicesVecF32) -> PanTerms {
        if self.spread == 0.0
            && (self.mode == PanModMode::Alternate || pan_mod == VoicesVecF32::ZERO)
        {
            return PanTerms::CENTERED;
        }

        let position = match self.mode {
            PanModMode::Alternate => {
                let spread = (VoicesVecF32::splat(self.spread) + pan_mod)
                    .clamp(VoicesVecF32::ZERO, VoicesVecF32::splat(1.0));
                voice_position * spread
            }
            PanModMode::Fixed => (voice_position * VoicesVecF32::splat(self.spread) + pan_mod)
                .clamp(VoicesVecF32::splat(-1.0), VoicesVecF32::splat(1.0)),
        };
        let angle = (position + VoicesVecF32::splat(1.0))
            * VoicesVecF32::splat(core::f32::consts::FRAC_PI_4);
        let (sin, cos) = angle.sin_cos();

        PanTerms { position, sin, cos }
    }
}

/// Per-lane stereo position resolved at control rate, applied per sample by [`PanTerms::mix`].
#[derive(Clone, Copy)]
pub(crate) struct PanTerms {
    position: VoicesVecF32,
    sin: VoicesVecF32,
    cos: VoicesVecF32,
}

impl PanTerms {
    pub(crate) const CENTERED: Self = Self {
        position: VoicesVecF32::ZERO,
        sin: CENTERED_PAN_SIN,
        cos: CENTERED_PAN_COS,
    };

    pub(crate) fn position(&self) -> VoicesVecF32 {
        self.position
    }

    pub(crate) fn mix(&self, lanes: VoicesVecF32) -> (f32, f32) {
        (
            (lanes * self.cos).reduce_add(),
            (lanes * self.sin).reduce_add(),
        )
    }
}

impl Default for Pan {
    fn default() -> Self {
        Self::new()
    }
}
