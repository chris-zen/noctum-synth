use crate::math::{WideF32, vector::Vectorised};

use super::{
    AUDIO_MOD_DEPTH_SEMITONES, ENV_DEPTH_SEMITONES, KEY_TRACK_REFERENCE_NOTE, MAX_CUTOFF_HZ,
    MAX_KEY_TRACK, MIN_BASE_CUTOFF_HZ, MIN_CUTOFF_HZ, all_lanes_near_zero, shape_resonance_control,
    shape_resonance_scalar,
};

/// Scalar filter controls that do not depend on the note or on modulation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FilterSettings {
    cutoff: f32,
    resonance: f32,
    shaped_resonance: f32,
    key_track: f32,
    audio_mod: f32,
}

impl FilterSettings {
    pub(crate) const fn new() -> Self {
        Self {
            cutoff: MAX_CUTOFF_HZ,
            resonance: 0.0,
            shaped_resonance: 0.0,
            key_track: 0.0,
            audio_mod: 0.0,
        }
    }

    pub(crate) fn resolve(&self, modulation: &FilterModulation) -> FilterDrive {
        let resonance_control = (WideF32::splat(self.resonance) + modulation.resonance_mod)
            .clamp(WideF32::ZERO, WideF32::splat(1.0));
        let shaped_resonance = if modulation.resonance_mod == WideF32::ZERO {
            WideF32::splat(self.shaped_resonance)
        } else {
            shape_resonance_control(resonance_control)
        };
        let key_semitones = (modulation.note - WideF32::splat(KEY_TRACK_REFERENCE_NOTE))
            * WideF32::splat(self.key_track);
        let effective_env_amount = modulation.env_amount
            + modulation
                .velocity
                .clamp(WideF32::ZERO, WideF32::splat(1.0))
                * WideF32::splat(modulation.env_velocity_amount);
        let env_semitones = modulation
            .filter_env
            .clamp(WideF32::ZERO, WideF32::splat(1.0))
            * effective_env_amount
            * WideF32::splat(ENV_DEPTH_SEMITONES);
        let audio_mod_amount = (WideF32::splat(self.audio_mod) + modulation.audio_mod)
            .clamp(WideF32::ZERO, WideF32::splat(1.0));
        let key_env_semitones = key_semitones + env_semitones;
        let envelope_free = self.key_track == 0.0
            && modulation.env_amount == WideF32::ZERO
            && modulation.env_velocity_amount == 0.0
            && self.audio_mod == 0.0;
        let route_uniform_semitones = modulation
            .cutoff_mod_uniform_semitones
            .filter(|_| envelope_free && all_lanes_near_zero(modulation.audio_mod));
        let static_cutoff = envelope_free
            && all_lanes_near_zero(key_env_semitones + modulation.cutoff_mod_semitones)
            && all_lanes_near_zero(modulation.resonance_mod)
            && all_lanes_near_zero(modulation.audio_mod);

        FilterDrive {
            settings: *self,
            key_env_semitones,
            route_semitones: modulation.cutoff_mod_semitones,
            route_uniform_semitones,
            resonance_control,
            shaped_resonance,
            audio_mod_amount,
            static_cutoff,
            revision: None,
        }
    }

    pub(crate) fn set_cutoff(&mut self, cutoff: f32) {
        self.cutoff = cutoff.clamp(MIN_BASE_CUTOFF_HZ, MAX_CUTOFF_HZ);
    }

    pub(crate) const fn cutoff(&self) -> f32 {
        self.cutoff
    }

    pub(crate) fn set_resonance(&mut self, resonance: f32) {
        self.resonance = resonance.clamp(0.0, 1.0);
        self.shaped_resonance = shape_resonance_scalar(self.resonance);
    }

    pub(crate) const fn resonance(&self) -> f32 {
        self.resonance
    }

    pub(crate) fn set_key_track(&mut self, key_track: f32) {
        self.key_track = key_track.clamp(0.0, MAX_KEY_TRACK);
    }

    pub(crate) fn set_audio_mod(&mut self, audio_mod: f32) {
        self.audio_mod = audio_mod.clamp(0.0, 1.0);
    }
}

/// Everything that changes the filter at control rate.
#[derive(Clone, Copy)]
pub(crate) struct FilterModulation {
    pub note: WideF32,
    pub filter_env: WideF32,
    pub velocity: WideF32,
    pub env_amount: WideF32,
    pub env_velocity_amount: f32,
    pub cutoff_mod_semitones: WideF32,
    pub cutoff_mod_uniform_semitones: Option<f32>,
    pub resonance_mod: WideF32,
    pub audio_mod: WideF32,
}

/// Filter controls resolved from [`FilterSettings`] and [`FilterModulation`].
///
/// The only term that stays at audio rate is the cutoff offset caused by
/// `audio_mod`, which depends on the oscillator output of the current sample.
/// `revision` identifies the control values when no such term exists, which lets
/// filter algorithms reuse coefficients until the controls change.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct FilterDrive {
    pub settings: FilterSettings,
    pub key_env_semitones: WideF32,
    pub route_semitones: WideF32,
    pub route_uniform_semitones: Option<f32>,
    pub resonance_control: WideF32,
    pub shaped_resonance: WideF32,
    pub audio_mod_amount: WideF32,
    pub static_cutoff: bool,
    pub revision: Option<u32>,
}

impl FilterDrive {
    pub(crate) const fn new() -> Self {
        Self {
            settings: FilterSettings::new(),
            key_env_semitones: WideF32::ZERO,
            route_semitones: WideF32::ZERO,
            route_uniform_semitones: Some(0.0),
            resonance_control: WideF32::ZERO,
            shaped_resonance: WideF32::ZERO,
            audio_mod_amount: WideF32::ZERO,
            static_cutoff: true,
            revision: None,
        }
    }

    pub(crate) fn has_audio_rate_terms(&self) -> bool {
        self.audio_mod_amount != WideF32::ZERO
    }

    pub(crate) fn cutoff_hz(&self) -> WideF32 {
        let semitones = self.key_env_semitones + self.route_semitones;
        (WideF32::splat(self.settings.cutoff()) * (semitones * WideF32::splat(1.0 / 12.0)).exp2())
            .clamp(WideF32::splat(MIN_CUTOFF_HZ), WideF32::splat(MAX_CUTOFF_HZ))
    }

    pub(crate) fn cutoff_mod_semitones(&self, osc1_audio: WideF32) -> WideF32 {
        if self.audio_mod_amount == WideF32::ZERO {
            return self.key_env_semitones + self.route_semitones;
        }
        let audio_semitones = osc1_audio.clamp(WideF32::splat(-1.0), WideF32::splat(1.0))
            * self.audio_mod_amount
            * WideF32::splat(AUDIO_MOD_DEPTH_SEMITONES);
        self.key_env_semitones + audio_semitones + self.route_semitones
    }
}

/// [`FilterModulation`] for a vector of `N` registers.
#[derive(Clone, Copy)]
pub(crate) struct FilterBankModulation<const N: usize> {
    pub note: Vectorised<WideF32, N>,
    pub filter_env: Vectorised<WideF32, N>,
    pub velocity: Vectorised<WideF32, N>,
    pub env_amount: Vectorised<WideF32, N>,
    pub env_velocity_amount: f32,
    pub cutoff_mod_semitones: Vectorised<WideF32, N>,
    pub cutoff_mod_uniform_semitones: Option<f32>,
    pub resonance_mod: Vectorised<WideF32, N>,
    pub audio_mod: Vectorised<WideF32, N>,
}

impl<const N: usize> FilterBankModulation<N> {
    /// The modulation of one register.
    pub(crate) fn register(&self, register: usize) -> FilterModulation {
        FilterModulation {
            note: self.note.registers()[register],
            filter_env: self.filter_env.registers()[register],
            velocity: self.velocity.registers()[register],
            env_amount: self.env_amount.registers()[register],
            env_velocity_amount: self.env_velocity_amount,
            cutoff_mod_semitones: self.cutoff_mod_semitones.registers()[register],
            cutoff_mod_uniform_semitones: self.cutoff_mod_uniform_semitones,
            resonance_mod: self.resonance_mod.registers()[register],
            audio_mod: self.audio_mod.registers()[register],
        }
    }
}

impl FilterSettings {
    /// Resolves the controls of every register of a vector.
    pub(crate) fn resolve_bank<const N: usize>(
        &self,
        modulation: &FilterBankModulation<N>,
    ) -> FilterBankDrive<N> {
        FilterBankDrive(core::array::from_fn(|register| {
            self.resolve(&modulation.register(register))
        }))
    }
}

/// [`FilterDrive`] for a vector of `N` registers: one drive per register, so a
/// register without audio-rate terms keeps its coefficient revision.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct FilterBankDrive<const N: usize>(pub(crate) [FilterDrive; N]);

impl<const N: usize> FilterBankDrive<N> {
    pub(crate) const fn new() -> Self {
        Self([FilterDrive::new(); N])
    }

    pub(crate) fn registers(&self) -> &[FilterDrive; N] {
        &self.0
    }

    /// Marks every register that has no audio-rate term with `revision`.
    pub(crate) fn set_revision(&mut self, revision: u32) {
        for drive in &mut self.0 {
            drive.revision = (!drive.has_audio_rate_terms()).then_some(revision);
        }
    }

    pub(crate) fn cutoff_hz(&self) -> Vectorised<WideF32, N> {
        Vectorised::from_registers(core::array::from_fn(|register| {
            self.0[register].cutoff_hz()
        }))
    }

    pub(crate) fn resonance_control(&self) -> Vectorised<WideF32, N> {
        Vectorised::from_registers(core::array::from_fn(|register| {
            self.0[register].resonance_control
        }))
    }
}
