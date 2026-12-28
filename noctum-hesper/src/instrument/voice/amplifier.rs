use noctum_core::{
    dsp::{
        DEFAULT_PARAMETER_SMOOTHING_SECONDS,
        parameter_smoother::{ParameterSmoother, WideParameterSmoother},
    },
    voice::block_layout::{BLOCK_REGISTERS, VoicesVecF32},
};

use crate::instrument::{AmpParam, EnvId, EnvParam, ParamId, patch::AmplifierParams};

pub struct Amplifier {
    initial_level: ParameterSmoother,
    env_amount: WideParameterSmoother<BLOCK_REGISTERS>,
    velocity_amount: ParameterSmoother,
}

impl Amplifier {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            initial_level: ParameterSmoother::new(
                0.0,
                sample_rate,
                DEFAULT_PARAMETER_SMOOTHING_SECONDS,
            ),
            env_amount: WideParameterSmoother::new(
                0.0,
                sample_rate,
                DEFAULT_PARAMETER_SMOOTHING_SECONDS,
            ),
            velocity_amount: ParameterSmoother::new(
                0.0,
                sample_rate,
                DEFAULT_PARAMETER_SMOOTHING_SECONDS,
            ),
        }
    }

    pub fn set_control_rate(&mut self, control_rate: f32) {
        self.initial_level.set_sample_rate(control_rate);
        self.env_amount.set_sample_rate(control_rate);
        self.velocity_amount.set_sample_rate(control_rate);
    }

    pub fn apply_params(&mut self, params: &AmplifierParams) {
        self.snap_initial_level(params.initial_level);
        self.snap_env_amount(params.env_amount);
        self.snap_velocity_amount(params.velocity);
    }

    pub fn set_param(&mut self, id: ParamId, value: f32) -> bool {
        match id {
            ParamId::Amp(AmpParam::Level) => self.set_initial_level(value),
            ParamId::Env(EnvId::Amp, EnvParam::Amount) => self.set_env_amount(value),
            ParamId::Env(EnvId::Amp, EnvParam::Velocity) => self.set_velocity_amount(value),
            _ => return false,
        }
        true
    }

    pub fn advance_smoothers(&mut self) {
        self.initial_level.render_audio();
        self.env_amount.render_audio();
        self.velocity_amount.render_audio();
    }

    pub fn initial_level(&self) -> f32 {
        self.initial_level.target()
    }

    pub fn set_initial_level(&mut self, level: f32) {
        self.initial_level.set_target(level.clamp(0.0, 1.0));
    }

    fn snap_initial_level(&mut self, level: f32) {
        self.initial_level.snap(level.clamp(0.0, 1.0));
    }

    pub fn set_env_amount(&mut self, amount: f32) {
        self.env_amount.set_target_all(amount.clamp(0.0, 1.0));
    }

    pub fn set_env_amount_lanes(&mut self, amount: VoicesVecF32) {
        self.env_amount
            .set_target_lanes(amount.clamp(VoicesVecF32::ZERO, VoicesVecF32::splat(1.0)));
    }

    fn snap_env_amount(&mut self, amount: f32) {
        self.env_amount.snap_all(amount.clamp(0.0, 1.0));
    }

    pub fn set_velocity_amount(&mut self, amount: f32) {
        self.velocity_amount.set_target(amount.clamp(0.0, 1.0));
    }

    fn snap_velocity_amount(&mut self, amount: f32) {
        self.velocity_amount.snap(amount.clamp(0.0, 1.0));
    }

    /// Computes the Rev2 VCA control signal.
    ///
    /// `Velocity Amount` modulates (adds to) `VCA Envelope Amount`; it is not a
    /// second gain applied after the envelope. Modulation routed to `VCA` joins
    /// the same control sum. See the Amplifier Envelope section of the
    /// [Prophet Rev2 User's Guide](https://www.sequential.com/wp-content/uploads/2021/02/Prophet-Rev2-Users-Guide-1.2.4.pdf#page=35).
    pub fn gain(
        &self,
        amp_env: VoicesVecF32,
        velocities: VoicesVecF32,
        amp_modulation: VoicesVecF32,
    ) -> VoicesVecF32 {
        let velocity_amount = self.velocity_amount.value();
        let effective_env_amount = (self.env_amount.value()
            + velocities.clamp(VoicesVecF32::ZERO, VoicesVecF32::splat(1.0))
                * VoicesVecF32::splat(velocity_amount))
        .clamp(VoicesVecF32::ZERO, VoicesVecF32::splat(1.0));
        let initial_level = self.initial_level.value();
        (VoicesVecF32::splat(initial_level)
            + amp_env.clamp(VoicesVecF32::ZERO, VoicesVecF32::splat(1.0)) * effective_env_amount
            + amp_modulation)
            .clamp(VoicesVecF32::ZERO, VoicesVecF32::splat(1.0))
    }
}
