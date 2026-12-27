//! The settings that only one engine has, beside the macros that all share. They
//! are the "More" page of a panel. At its default each leaves the engine as the
//! macros alone make it.
//!
//! A patch holds those of all engines, so that a change of engine and back loses
//! nothing.

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::{
    param::ParamId,
    patch::{ExciterEngine, ResonatorEngine, position},
};

/// Those of the exciters.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ExciterModels {
    pub saw: SawModel,
    pub noise: NoiseModel,
    pub mallet: MalletModel,
    pub fm: FmModel,
    pub wavetable: WavetableModel,
    pub additive: AdditiveModel,
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SawModel {
    /// Noise of the bow, from 0, what the resonator asks for, to 1, the most.
    pub scrape: f32,
    /// From 0, the plain wave, over a square to 1, a narrow pulse.
    pub width: f32,
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoiseModel {
    /// From 0, a few grains each second, to 1, as many as Shape asks for.
    pub density: f32,
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MalletModel {
    /// From -1, light and quick, to 1, heavy and slow.
    pub weight: f32,
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FmModel {
    /// Detunes the modulator, from -1 to 1: see
    /// [`fm_fine_semitones`](crate::fm_fine_semitones).
    pub fine: f32,
    /// How far the modulator modulates itself, from 0 to 1.
    pub feedback: f32,
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WavetableModel {
    pub bank: WavetableBank,
    /// Distance of a second copy, from 0, none, to 1: see
    /// [`wavetable_detune_cents`](crate::wavetable_detune_cents).
    pub detune: f32,
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AdditiveModel {
    /// From 0, the first partial alone, to 1, all there are.
    pub partials: f32,
    /// From -1, odd partials only, to 1, only even ones beside the first.
    pub odd_even: f32,
}

/// Those of the resonators.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ResonatorModels {
    pub string: PositionModel,
    pub modal: PositionModel,
    pub filter: FilterModel,
    pub comb: CombModel,
    pub tube: TubeModel,
}

/// Where a string or an object is struck and heard.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PositionModel {
    /// From -1, the middle, over the place that goes with Colour to 1, the end.
    pub strike: f32,
    /// From 0, all of it, to a pickup that goes from the end to the middle at 1.
    pub pickup: f32,
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FilterModel {
    pub mode: FilterMode,
    /// Saturation of what comes out of the filters, from 0 to 1.
    pub drive: f32,
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CombModel {
    pub polarity: CombPolarity,
    /// Moves the second comb from the interval of Structure, from -1 to 1: see
    /// [`comb_tuning_semitones`](crate::comb_tuning_semitones).
    pub tuning: f32,
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TubeModel {
    /// Air that is heard beside the tone, from -1, hardly any, to 1.
    pub breath: f32,
    /// Stiffness of the reed, from -1, soft and reedy, to 1, stiff and pure.
    pub reed: f32,
}

impl NoiseModel {
    pub const DEFAULT: Self = Self { density: 1.0 };
}

impl Default for NoiseModel {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl AdditiveModel {
    pub const DEFAULT: Self = Self {
        partials: 1.0,
        odd_even: 0.0,
    };
}

impl Default for AdditiveModel {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[cfg_attr(
    feature = "serde",
    derive(Serialize, Deserialize),
    serde(rename_all = "snake_case")
)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WavetableBank {
    /// Glass, vowels, a pulse, an organ, a sine, a square and a saw.
    #[default]
    Mixed,
    /// A resonance that climbs over the harmonics.
    Sweep,
    /// Wide gaps between the partials.
    Sparse,
}

impl WavetableBank {
    /// A new bank goes at the end: a parameter value is a place in this list.
    pub const ALL: [Self; 3] = [Self::Mixed, Self::Sweep, Self::Sparse];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Mixed => "Mixed",
            Self::Sweep => "Sweep",
            Self::Sparse => "Sparse",
        }
    }
}

#[cfg_attr(
    feature = "serde",
    derive(Serialize, Deserialize),
    serde(rename_all = "snake_case")
)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FilterMode {
    #[default]
    Low,
    Band,
    High,
}

impl FilterMode {
    /// A new mode goes at the end: a parameter value is a place in this list.
    pub const ALL: [Self; 3] = [Self::Low, Self::Band, Self::High];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Band => "Band",
            Self::High => "High",
        }
    }
}

#[cfg_attr(
    feature = "serde",
    derive(Serialize, Deserialize),
    serde(rename_all = "snake_case")
)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CombPolarity {
    /// Every partial.
    #[default]
    Positive,
    /// Odd partials only.
    Negative,
}

impl CombPolarity {
    pub const ALL: [Self; 2] = [Self::Positive, Self::Negative];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Positive => "Positive",
            Self::Negative => "Negative",
        }
    }
}

impl ExciterEngine {
    /// The settings that only this engine has, in the order of a panel.
    pub const fn settings(self) -> &'static [ParamId] {
        match self {
            Self::Saw => &[ParamId::SawScrape, ParamId::SawWidth],
            Self::Noise => &[ParamId::NoiseDensity],
            Self::Mallet => &[ParamId::MalletWeight],
            Self::Fm => &[ParamId::FmFine, ParamId::FmFeedback],
            Self::Wavetable => &[ParamId::WavetableBank, ParamId::WavetableDetune],
            Self::Additive => &[ParamId::AdditivePartials, ParamId::AdditiveOddEven],
        }
    }
}

impl ResonatorEngine {
    /// As [`ExciterEngine::settings`].
    pub const fn settings(self) -> &'static [ParamId] {
        match self {
            Self::Dry => &[],
            Self::String => &[ParamId::StringStrike, ParamId::StringPickup],
            Self::Modal => &[ParamId::ModalStrike, ParamId::ModalPickup],
            Self::Filter => &[ParamId::FilterMode, ParamId::FilterDrive],
            Self::Comb => &[ParamId::CombPolarity, ParamId::CombTuning],
            Self::Tube => &[ParamId::TubeBreath, ParamId::TubeReed],
        }
    }
}

impl ExciterModels {
    pub const DEFAULT: Self = Self {
        saw: SawModel {
            scrape: 0.0,
            width: 0.0,
        },
        noise: NoiseModel::DEFAULT,
        mallet: MalletModel { weight: 0.0 },
        fm: FmModel {
            fine: 0.0,
            feedback: 0.0,
        },
        wavetable: WavetableModel {
            bank: WavetableBank::Mixed,
            detune: 0.0,
        },
        additive: AdditiveModel::DEFAULT,
    };

    /// The value of a parameter of an exciter model, in the unit of its spec, or
    /// `None` for another.
    pub(crate) fn param(&self, id: ParamId) -> Option<f32> {
        Some(match id {
            ParamId::SawScrape => self.saw.scrape,
            ParamId::SawWidth => self.saw.width,
            ParamId::NoiseDensity => self.noise.density,
            ParamId::MalletWeight => self.mallet.weight,
            ParamId::FmFine => self.fm.fine,
            ParamId::FmFeedback => self.fm.feedback,
            ParamId::WavetableBank => position(&WavetableBank::ALL, self.wavetable.bank),
            ParamId::WavetableDetune => self.wavetable.detune,
            ParamId::AdditivePartials => self.additive.partials,
            ParamId::AdditiveOddEven => self.additive.odd_even,
            _ => return None,
        })
    }

    /// Whether `id` was of an exciter model and is now at `value`, which must be
    /// in its range.
    pub(crate) fn set_param(&mut self, id: ParamId, value: f32) -> bool {
        match id {
            ParamId::SawScrape => self.saw.scrape = value,
            ParamId::SawWidth => self.saw.width = value,
            ParamId::NoiseDensity => self.noise.density = value,
            ParamId::MalletWeight => self.mallet.weight = value,
            ParamId::FmFine => self.fm.fine = value,
            ParamId::FmFeedback => self.fm.feedback = value,
            ParamId::WavetableBank => self.wavetable.bank = WavetableBank::ALL[value as usize],
            ParamId::WavetableDetune => self.wavetable.detune = value,
            ParamId::AdditivePartials => self.additive.partials = value,
            ParamId::AdditiveOddEven => self.additive.odd_even = value,
            _ => return false,
        }
        true
    }

    fn knobs(&mut self) -> [&mut f32; 9] {
        [
            &mut self.saw.scrape,
            &mut self.saw.width,
            &mut self.noise.density,
            &mut self.mallet.weight,
            &mut self.fm.fine,
            &mut self.fm.feedback,
            &mut self.wavetable.detune,
            &mut self.additive.partials,
            &mut self.additive.odd_even,
        ]
    }
}

impl ResonatorModels {
    pub const DEFAULT: Self = Self {
        string: PositionModel {
            strike: 0.0,
            pickup: 0.0,
        },
        modal: PositionModel {
            strike: 0.0,
            pickup: 0.0,
        },
        filter: FilterModel {
            mode: FilterMode::Low,
            drive: 0.0,
        },
        comb: CombModel {
            polarity: CombPolarity::Positive,
            tuning: 0.0,
        },
        tube: TubeModel {
            breath: 0.0,
            reed: 0.0,
        },
    };

    /// As [`ExciterModels::param`].
    pub(crate) fn param(&self, id: ParamId) -> Option<f32> {
        Some(match id {
            ParamId::StringStrike => self.string.strike,
            ParamId::StringPickup => self.string.pickup,
            ParamId::ModalStrike => self.modal.strike,
            ParamId::ModalPickup => self.modal.pickup,
            ParamId::FilterMode => position(&FilterMode::ALL, self.filter.mode),
            ParamId::FilterDrive => self.filter.drive,
            ParamId::CombPolarity => position(&CombPolarity::ALL, self.comb.polarity),
            ParamId::CombTuning => self.comb.tuning,
            ParamId::TubeBreath => self.tube.breath,
            ParamId::TubeReed => self.tube.reed,
            _ => return None,
        })
    }

    /// As [`ExciterModels::set_param`].
    pub(crate) fn set_param(&mut self, id: ParamId, value: f32) -> bool {
        match id {
            ParamId::StringStrike => self.string.strike = value,
            ParamId::StringPickup => self.string.pickup = value,
            ParamId::ModalStrike => self.modal.strike = value,
            ParamId::ModalPickup => self.modal.pickup = value,
            ParamId::FilterMode => self.filter.mode = FilterMode::ALL[value as usize],
            ParamId::FilterDrive => self.filter.drive = value,
            ParamId::CombPolarity => self.comb.polarity = CombPolarity::ALL[value as usize],
            ParamId::CombTuning => self.comb.tuning = value,
            ParamId::TubeBreath => self.tube.breath = value,
            ParamId::TubeReed => self.tube.reed = value,
            _ => return false,
        }
        true
    }

    fn knobs(&mut self) -> [&mut f32; 8] {
        [
            &mut self.string.strike,
            &mut self.string.pickup,
            &mut self.modal.strike,
            &mut self.modal.pickup,
            &mut self.filter.drive,
            &mut self.comb.tuning,
            &mut self.tube.breath,
            &mut self.tube.reed,
        ]
    }
}

/// All of them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Models {
    pub exciter: ExciterModels,
    pub resonator: ResonatorModels,
}

impl Models {
    /// Takes the knobs a `share` of the way to `target`, and the switches all of
    /// it: an engine fades between those by itself.
    pub(crate) fn approach(&mut self, target: &Self, share: f32) {
        /// Closer than this is there.
        const NEAR: f32 = 1e-4;
        if self == target {
            return;
        }
        let mut next = *target;
        let toward = |targets: &mut [&mut f32], values: &[&mut f32]| {
            for (target, value) in targets.iter_mut().zip(values) {
                let way = **target - **value;
                if way.abs() > NEAR {
                    **target = **value + share * way;
                }
            }
        };
        toward(&mut next.exciter.knobs(), &self.exciter.knobs());
        toward(&mut next.resonator.knobs(), &self.resonator.knobs());
        *self = next;
    }
}
