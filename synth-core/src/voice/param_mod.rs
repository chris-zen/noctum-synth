use crate::{
    ParamId,
    math::WideF32,
    midi::prophet::{attack_decay_raw, attack_decay_seconds, release_raw, release_seconds},
    patch::{LayerPatch, MOD_MATRIX_FREE_SLOT_COUNT, ModDestination},
};

pub(crate) const PARAM_ENVELOPE_TIME_RAW_DEPTH: f32 = 127.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParamDestination {
    FilterEnvAmount,
    AmpEnvAmount,
    AuxEnvAmount,
    EnvAllAmount,
    EnvelopeTime(EnvelopeTimeTarget),
    EnvAllTime(EnvelopeTimeKind),
    MatrixAmount(u8),
    OscSlop,
}

pub(crate) fn param_destination(destination: ModDestination) -> Option<ParamDestination> {
    match destination {
        ModDestination::LpFilterEnvAmount => Some(ParamDestination::FilterEnvAmount),
        ModDestination::AmpEnvAmount => Some(ParamDestination::AmpEnvAmount),
        ModDestination::Env3Amount => Some(ParamDestination::AuxEnvAmount),
        ModDestination::EnvAllAmount => Some(ParamDestination::EnvAllAmount),
        ModDestination::LpFilterAttack => envelope_time(EnvelopeTimeTarget::FilterAttack),
        ModDestination::VcaAttack => envelope_time(EnvelopeTimeTarget::AmpAttack),
        ModDestination::Env3Attack => envelope_time(EnvelopeTimeTarget::AuxAttack),
        ModDestination::EnvAllAttack => envelope_all_time(EnvelopeTimeKind::Attack),
        ModDestination::LpFilterDecay => envelope_time(EnvelopeTimeTarget::FilterDecay),
        ModDestination::VcaDecay => envelope_time(EnvelopeTimeTarget::AmpDecay),
        ModDestination::Env3Decay => envelope_time(EnvelopeTimeTarget::AuxDecay),
        ModDestination::EnvAllDecay => envelope_all_time(EnvelopeTimeKind::Decay),
        ModDestination::LpFilterRelease => envelope_time(EnvelopeTimeTarget::FilterRelease),
        ModDestination::VcaRelease => envelope_time(EnvelopeTimeTarget::AmpRelease),
        ModDestination::Env3Release => envelope_time(EnvelopeTimeTarget::AuxRelease),
        ModDestination::EnvAllRelease => envelope_all_time(EnvelopeTimeKind::Release),
        ModDestination::Mod1Amount => Some(ParamDestination::MatrixAmount(0)),
        ModDestination::Mod2Amount => Some(ParamDestination::MatrixAmount(1)),
        ModDestination::Mod3Amount => Some(ParamDestination::MatrixAmount(2)),
        ModDestination::Mod4Amount => Some(ParamDestination::MatrixAmount(3)),
        ModDestination::Mod5Amount => Some(ParamDestination::MatrixAmount(4)),
        ModDestination::Mod6Amount => Some(ParamDestination::MatrixAmount(5)),
        ModDestination::Mod7Amount => Some(ParamDestination::MatrixAmount(6)),
        ModDestination::Mod8Amount => Some(ParamDestination::MatrixAmount(7)),
        ModDestination::OscSlop => Some(ParamDestination::OscSlop),
        _ => None,
    }
}

const fn envelope_time(target: EnvelopeTimeTarget) -> Option<ParamDestination> {
    Some(ParamDestination::EnvelopeTime(target))
}

const fn envelope_all_time(kind: EnvelopeTimeKind) -> Option<ParamDestination> {
    Some(ParamDestination::EnvAllTime(kind))
}

pub(crate) fn is_param_destination(destination: ModDestination) -> bool {
    param_destination(destination).is_some()
}

pub(crate) fn matrix_amount_slot(destination: ModDestination) -> Option<u8> {
    match param_destination(destination)? {
        ParamDestination::MatrixAmount(slot) => Some(slot),
        _ => None,
    }
}

pub(crate) fn is_modulatable_param(id: ParamId) -> bool {
    matches!(
        id,
        ParamId::FilterEnvAmount
            | ParamId::FilterEgAttack
            | ParamId::FilterEgDecay
            | ParamId::FilterEgRelease
            | ParamId::AmpEnvAmount
            | ParamId::AmpEgAttack
            | ParamId::AmpEgDecay
            | ParamId::AmpEgRelease
            | ParamId::AuxEgAttack
            | ParamId::AuxEgDecay
            | ParamId::AuxEgRelease
            | ParamId::OscSlop
            | ParamId::AnalogDrift
    )
}

#[derive(Clone, Copy)]
pub(crate) struct ParamBases {
    filter_env_amount: f32,
    amp_env_amount: f32,
    osc_slop: f32,
    envelope_time_raw: [u16; EnvelopeTimeTarget::COUNT],
}

impl ParamBases {
    pub fn from_patch(patch: &LayerPatch) -> Self {
        Self {
            filter_env_amount: patch.filter.env_amount,
            amp_env_amount: patch.amplifier.env_amount,
            osc_slop: patch.osc_slop,
            envelope_time_raw: EnvelopeTimeTarget::ALL.map(|target| {
                target.seconds_to_raw(match target {
                    EnvelopeTimeTarget::FilterAttack => patch.filter.eg_attack,
                    EnvelopeTimeTarget::FilterDecay => patch.filter.eg_decay,
                    EnvelopeTimeTarget::FilterRelease => patch.filter.eg_release,
                    EnvelopeTimeTarget::AmpAttack => patch.amplifier.eg_attack,
                    EnvelopeTimeTarget::AmpDecay => patch.amplifier.eg_decay,
                    EnvelopeTimeTarget::AmpRelease => patch.amplifier.eg_release,
                    EnvelopeTimeTarget::AuxAttack => patch.aux_envelope.attack,
                    EnvelopeTimeTarget::AuxDecay => patch.aux_envelope.decay,
                    EnvelopeTimeTarget::AuxRelease => patch.aux_envelope.release,
                })
            }),
        }
    }

    pub fn resolved(&self) -> ResolvedParams {
        ResolvedParams {
            filter_env_amount: WideF32::splat(self.filter_env_amount.clamp(-1.0, 1.0)),
            amp_env_amount: WideF32::splat(self.amp_env_amount.clamp(0.0, 1.0)),
            osc_slop: WideF32::splat(self.osc_slop.clamp(0.0, 1.0)),
            envelope_time_raw: self.envelope_time_raw.map(|raw| [raw; WideF32::LANES]),
        }
    }

    pub fn set_filter_env_amount(&mut self, amount: f32) {
        self.filter_env_amount = amount;
    }

    pub fn set_amp_env_amount(&mut self, amount: f32) {
        self.amp_env_amount = amount;
    }

    pub fn set_osc_slop(&mut self, slop: f32) {
        self.osc_slop = slop;
    }

    pub fn set_envelope_time_seconds(&mut self, target: EnvelopeTimeTarget, seconds: f32) {
        self.envelope_time_raw[target.index()] = target.seconds_to_raw(seconds);
    }

    pub fn envelope_time_raw(&self, target: EnvelopeTimeTarget) -> u16 {
        self.envelope_time_raw[target.index()]
    }
}

impl Default for ParamBases {
    fn default() -> Self {
        Self::from_patch(&LayerPatch::default())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ResolvedParams {
    pub filter_env_amount: WideF32,
    pub amp_env_amount: WideF32,
    pub osc_slop: WideF32,
    pub envelope_time_raw: [[u16; WideF32::LANES]; EnvelopeTimeTarget::COUNT],
}

impl ResolvedParams {
    pub fn set_filter_env_amount(&mut self, amount: f32) {
        self.filter_env_amount = WideF32::splat(amount.clamp(-1.0, 1.0));
    }

    pub fn set_amp_env_amount(&mut self, amount: f32) {
        self.amp_env_amount = WideF32::splat(amount.clamp(0.0, 1.0));
    }

    pub fn set_osc_slop(&mut self, slop: f32) {
        self.osc_slop = WideF32::splat(slop.clamp(0.0, 1.0));
    }

    pub fn set_envelope_time_raw(&mut self, target: EnvelopeTimeTarget, raw: u16) {
        self.envelope_time_raw[target.index()] = [raw; WideF32::LANES];
    }

    pub fn for_each_changed_envelope_time(
        &self,
        previous: &Self,
        mut write: impl FnMut(EnvelopeTimeTarget, usize, f32),
    ) -> u32 {
        let mut changed_targets = 0;
        for target in EnvelopeTimeTarget::ALL {
            let raws = self.envelope_time_raw[target.index()];
            let previous_raws = previous.envelope_time_raw[target.index()];
            let mut target_changed = false;
            for lane in 0..WideF32::LANES {
                if raws[lane] != previous_raws[lane] {
                    write(target, lane, target.raw_to_seconds(raws[lane]));
                    target_changed = true;
                }
            }
            changed_targets += u32::from(target_changed);
        }
        changed_targets
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct PreviousParamSignals {
    pub filter_env: WideF32,
    pub amp_env: WideF32,
    pub aux_env: WideF32,
    pub aux_signal: WideF32,
}

#[derive(Clone, Copy)]
pub(crate) struct ParamModulation {
    pub filter_env_amount: WideF32,
    pub amp_env_amount: WideF32,
    pub aux_env_amount: WideF32,
    pub env_all_amount: WideF32,
    pub envelope_time: [WideF32; EnvelopeTimeTarget::COUNT],
    pub env_all_time: [WideF32; EnvelopeTimeKind::COUNT],
    pub matrix_amounts: [WideF32; MOD_MATRIX_FREE_SLOT_COUNT],
    pub matrix_amount_mask: u8,
    pub osc_slop: WideF32,
}

impl Default for ParamModulation {
    fn default() -> Self {
        Self::NONE
    }
}

impl ParamModulation {
    pub const NONE: Self = Self {
        filter_env_amount: WideF32::ZERO,
        amp_env_amount: WideF32::ZERO,
        aux_env_amount: WideF32::ZERO,
        env_all_amount: WideF32::ZERO,
        envelope_time: [WideF32::ZERO; EnvelopeTimeTarget::COUNT],
        env_all_time: [WideF32::ZERO; EnvelopeTimeKind::COUNT],
        matrix_amounts: [WideF32::ZERO; MOD_MATRIX_FREE_SLOT_COUNT],
        matrix_amount_mask: 0,
        osc_slop: WideF32::ZERO,
    };

    pub fn accumulate(&mut self, destination: ModDestination, signal: WideF32) {
        match param_destination(destination) {
            Some(ParamDestination::FilterEnvAmount) => self.filter_env_amount += signal,
            Some(ParamDestination::AmpEnvAmount) => self.amp_env_amount += signal,
            Some(ParamDestination::AuxEnvAmount) => self.aux_env_amount += signal,
            Some(ParamDestination::EnvAllAmount) => self.env_all_amount += signal,
            Some(ParamDestination::EnvelopeTime(target)) => {
                self.envelope_time[target.index()] += signal
            }
            Some(ParamDestination::EnvAllTime(kind)) => self.env_all_time[kind.index()] += signal,
            Some(ParamDestination::MatrixAmount(slot)) => {
                self.accumulate_matrix_amount(slot as usize, signal)
            }
            Some(ParamDestination::OscSlop) => self.osc_slop += signal,
            None => {}
        }
    }

    pub fn resolve(&self, bases: &ParamBases) -> ResolvedParams {
        ResolvedParams {
            filter_env_amount: (WideF32::splat(bases.filter_env_amount)
                + self.filter_env_amount
                + self.env_all_amount)
                .clamp(WideF32::splat(-1.0), WideF32::splat(1.0)),
            amp_env_amount: (WideF32::splat(bases.amp_env_amount)
                + self.amp_env_amount
                + self.env_all_amount)
                .clamp(WideF32::ZERO, WideF32::splat(1.0)),
            osc_slop: (WideF32::splat(bases.osc_slop) + self.osc_slop)
                .clamp(WideF32::ZERO, WideF32::splat(1.0)),
            envelope_time_raw: EnvelopeTimeTarget::ALL.map(|target| {
                modulated_time_raw(
                    bases.envelope_time_raw(target),
                    self.envelope_time[target.index()] + self.env_all_time[target.kind().index()],
                )
            }),
        }
    }

    fn accumulate_matrix_amount(&mut self, slot: usize, signal: WideF32) {
        self.matrix_amounts[slot] += signal;
        self.matrix_amount_mask |= 1 << slot;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EnvelopeTimeTarget {
    FilterAttack,
    FilterDecay,
    FilterRelease,
    AmpAttack,
    AmpDecay,
    AmpRelease,
    AuxAttack,
    AuxDecay,
    AuxRelease,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EnvelopeTimeKind {
    Attack,
    Decay,
    Release,
}

impl EnvelopeTimeKind {
    pub const COUNT: usize = 3;

    pub const fn index(self) -> usize {
        self as usize
    }
}

impl EnvelopeTimeTarget {
    pub const COUNT: usize = 9;

    pub const ALL: [Self; Self::COUNT] = [
        Self::FilterAttack,
        Self::FilterDecay,
        Self::FilterRelease,
        Self::AmpAttack,
        Self::AmpDecay,
        Self::AmpRelease,
        Self::AuxAttack,
        Self::AuxDecay,
        Self::AuxRelease,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn kind(self) -> EnvelopeTimeKind {
        match self {
            Self::FilterAttack | Self::AmpAttack | Self::AuxAttack => EnvelopeTimeKind::Attack,
            Self::FilterDecay | Self::AmpDecay | Self::AuxDecay => EnvelopeTimeKind::Decay,
            Self::FilterRelease | Self::AmpRelease | Self::AuxRelease => EnvelopeTimeKind::Release,
        }
    }

    fn seconds_to_raw(self, seconds: f32) -> u16 {
        match self.kind() {
            EnvelopeTimeKind::Release => release_raw(seconds),
            _ => attack_decay_raw(seconds),
        }
    }

    fn raw_to_seconds(self, raw: u16) -> f32 {
        match self.kind() {
            EnvelopeTimeKind::Release => release_seconds(raw),
            _ => attack_decay_seconds(raw),
        }
    }
}

fn modulated_time_raw(base_raw: u16, delta: WideF32) -> [u16; WideF32::LANES] {
    if delta == WideF32::ZERO {
        return [base_raw; WideF32::LANES];
    }
    (WideF32::splat(f32::from(base_raw)) + delta * WideF32::splat(PARAM_ENVELOPE_TIME_RAW_DEPTH))
        .clamp(WideF32::ZERO, WideF32::splat(127.0))
        .to_array()
        .map(|raw| raw as u16)
}
