//! The global parameters: those of the whole Rev2, not of one layer.
//!
//! A [`GlobalParam`] is the typed form of
//! [`ControlMessage::SetGlobalParam`](noctum_core::ControlMessage::SetGlobalParam), and
//! [`GLOBAL_PARAMS`] describes all of them for hosts, as
//! [`PARAMS`](crate::instrument::PARAMS) does the parameters of a layer.

use noctum_core::{
    ControlMessage, MAX_CONTROL_DIVISOR, MeasuredBankId,
    control::GlobalParamIndex,
    dsp::{BandlimitingMethod, FilterOversampling, FilterType, effects::ReverbAlgorithm},
    midi::{MidiChannel, clock::MidiClockMode},
    param::{ParamIndex, ParamKind, ParamSpec, ParamTable, ParamUnit},
};

use crate::instrument::{
    LayerId, LayerMode, SourceEngineKind,
    program::{MAX_SPLIT_POINT, MIN_SPLIT_POINT},
};

/// A parameter of the whole instrument and its new value.
///
/// The parameters of a layer are [`ParamId`](crate::instrument::ParamId)s.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GlobalParam {
    /// Stored in the program.
    LayerMode(LayerMode),
    /// Stored in the program.
    SplitPoint(u8),
    /// The master output level.
    MasterVolume(f32),
    MidiClockMode(MidiClockMode),
    /// Which reverb the Reverb effect runs on both layers.
    ReverbAlgorithm(ReverbAlgorithm),
    /// Selects a filter model and resets its per-voice DSP state.
    FilterType(FilterType),
    /// Lets the two-pole filter self-oscillate at the top of the resonance
    /// knob, as the Peak's does, instead of stopping just short, as the Rev2's
    /// does.
    TwoPoleSelfOscillation(bool),
    /// Adds the saturation that follows the Peak's filter: harmonics on
    /// self-oscillation, distortion on loud patches.
    FilterOutputSaturation(bool),
    /// Changes nonlinear filter self-oscillation oversampling without
    /// rebuilding the audio stream.
    FilterOversampling(FilterOversampling),
    /// How many samples pass between modulation updates (1 = sample rate).
    ControlDivisor(u32),
    SourceEngine(SourceEngineKind),
    BlepMethod(BandlimitingMethod),
    MeasuredBank(MeasuredBankId),
    /// Plays each layer from a MIDI channel of its own, or `None` for the
    /// keyboard mode of the program.
    MultiMode(Option<MultiMode>),
}

/// The Rev2's Multi Mode: layer A plays from one MIDI channel and layer B from
/// the next, each on every key with half the voices. The keyboard mode of the
/// program does nothing meanwhile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MultiMode {
    base: MidiChannel,
}

impl MultiMode {
    /// Layer A on channel `base` and layer B on the one after it, which is
    /// channel 1 after channel 16.
    pub const fn new(base: MidiChannel) -> Self {
        Self { base }
    }

    /// The channel of layer A.
    pub const fn base(self) -> MidiChannel {
        self.base
    }

    pub const fn channel(self, layer: LayerId) -> MidiChannel {
        match layer {
            LayerId::A => self.base,
            LayerId::B => self.base.next(),
        }
    }

    /// The layer that plays from `channel`, if one does.
    pub fn layer(self, channel: MidiChannel) -> Option<LayerId> {
        [LayerId::A, LayerId::B]
            .into_iter()
            .find(|&layer| self.channel(layer) == channel)
    }
}

impl GlobalParam {
    pub const fn index(self) -> GlobalParamIndex {
        GlobalParamIndex(match self {
            Self::LayerMode(_) => 0,
            Self::SplitPoint(_) => 1,
            Self::MasterVolume(_) => 2,
            Self::MidiClockMode(_) => 3,
            Self::ReverbAlgorithm(_) => 4,
            Self::FilterType(_) => 5,
            Self::TwoPoleSelfOscillation(_) => 6,
            Self::FilterOutputSaturation(_) => 7,
            Self::FilterOversampling(_) => 8,
            Self::ControlDivisor(_) => 9,
            Self::SourceEngine(_) => 10,
            Self::BlepMethod(_) => 11,
            Self::MeasuredBank(_) => 12,
            Self::MultiMode(_) => 13,
        })
    }

    /// The value as [`GLOBAL_PARAMS`] describes it: a number, a switch or the
    /// position of a choice.
    pub fn value(self) -> f32 {
        match self {
            Self::LayerMode(mode) => position(&LAYER_MODES, mode),
            Self::SplitPoint(note) => f32::from(note),
            Self::MasterVolume(volume) => volume,
            Self::MidiClockMode(mode) => mode.index() as f32,
            Self::ReverbAlgorithm(algorithm) => position(&ReverbAlgorithm::ALL, algorithm),
            Self::FilterType(filter_type) => position(&FilterType::ALL, filter_type),
            Self::TwoPoleSelfOscillation(on) | Self::FilterOutputSaturation(on) => {
                f32::from(u8::from(on))
            }
            Self::FilterOversampling(oversampling) => {
                position(&FilterOversampling::ALL, oversampling)
            }
            Self::ControlDivisor(divisor) => divisor as f32,
            Self::SourceEngine(engine) => engine.index() as f32,
            Self::BlepMethod(method) => position(BandlimitingMethod::ALL, method),
            Self::MeasuredBank(bank) => position(&MEASURED_BANKS, bank),
            Self::MultiMode(multi_mode) => {
                multi_mode.map_or(0.0, |multi_mode| f32::from(multi_mode.base().number()))
            }
        }
    }

    /// The parameter `index` stands for, with `value` brought into its range.
    ///
    /// `None` when the Rev2 has no such parameter, the value is NaN, or it
    /// chooses a filter model or source engine this build leaves out.
    pub fn from_index(index: GlobalParamIndex, value: f32) -> Option<Self> {
        let spec = GLOBAL_PARAMS.get(ParamIndex(index.0))?;
        if value.is_nan() {
            return None;
        }
        let value = spec.clamp(value);
        // Whole numbers, choices and switches; the sum rounds the first.
        let whole = (value + 0.5) as usize;
        Some(match index.0 {
            0 => Self::LayerMode(LAYER_MODES[whole]),
            1 => Self::SplitPoint(whole as u8),
            2 => Self::MasterVolume(value),
            3 => Self::MidiClockMode(MidiClockMode::from_index(whole)),
            4 => Self::ReverbAlgorithm(ReverbAlgorithm::ALL[whole]),
            5 => {
                let filter_type = FilterType::ALL[whole];
                if !filter_type.is_compiled() {
                    return None;
                }
                Self::FilterType(filter_type)
            }
            6 => Self::TwoPoleSelfOscillation(whole == 1),
            7 => Self::FilterOutputSaturation(whole == 1),
            8 => Self::FilterOversampling(FilterOversampling::ALL[whole]),
            9 => Self::ControlDivisor(whole as u32),
            10 => Self::SourceEngine(SourceEngineKind::from_index(whole)?),
            11 => Self::BlepMethod(BandlimitingMethod::ALL[whole]),
            12 => Self::MeasuredBank(MEASURED_BANKS[whole]),
            13 => Self::MultiMode(
                whole
                    .checked_sub(1)
                    .map(|index| MultiMode::new(MidiChannel::from_index(index as u8))),
            ),
            _ => return None,
        })
    }

    /// The global parameter that `message` changes, if it is one.
    pub fn from_message(message: &ControlMessage) -> Option<Self> {
        match *message {
            ControlMessage::SetGlobalParam { param, value } => Self::from_index(param, value),
            _ => None,
        }
    }

    /// Whether the parameter is stored in the program.
    pub const fn is_in_program(self) -> bool {
        matches!(self, Self::LayerMode(_) | Self::SplitPoint(_))
    }
}

impl From<GlobalParam> for ControlMessage {
    fn from(param: GlobalParam) -> Self {
        Self::SetGlobalParam {
            param: param.index(),
            value: param.value(),
        }
    }
}

const LAYER_MODES: [LayerMode; 3] = [LayerMode::Normal, LayerMode::Stack, LayerMode::Split];
const MEASURED_BANKS: [MeasuredBankId; 2] = [MeasuredBankId::Monologue, MeasuredBankId::Prophet5];

fn position<T: Copy + PartialEq>(all: &[T], value: T) -> f32 {
    all.iter()
        .position(|candidate| *candidate == value)
        .unwrap_or(0) as f32
}

/// Every global parameter, at the position of its [`GlobalParam::index`].
pub static GLOBAL_PARAMS: ParamTable = ParamTable::new(&SPECS);

const GLOBAL_PARAM_COUNT: usize = 14;

const fn row(
    index: u16,
    key: &'static str,
    label: &'static str,
    group: &'static str,
    kind: ParamKind,
    (min, max): (f32, f32),
    description: &'static str,
) -> ParamSpec {
    ParamSpec {
        index: ParamIndex(index),
        key,
        label,
        group,
        kind,
        min,
        max,
        description,
        hidden: false,
    }
}

const fn toggle(
    index: u16,
    key: &'static str,
    label: &'static str,
    group: &'static str,
    description: &'static str,
) -> ParamSpec {
    row(
        index,
        key,
        label,
        group,
        ParamKind::Toggle,
        (0.0, 1.0),
        description,
    )
}

const fn choice(
    index: u16,
    key: &'static str,
    label: &'static str,
    group: &'static str,
    count: usize,
    choices: fn(usize) -> &'static str,
    description: &'static str,
) -> ParamSpec {
    row(
        index,
        key,
        label,
        group,
        ParamKind::Choice {
            count,
            label: choices,
        },
        (0.0, (count - 1) as f32),
        description,
    )
}

#[rustfmt::skip]
static SPECS: [ParamSpec; GLOBAL_PARAM_COUNT] = [
    choice(0, "layer_mode", "Layer Mode", "keyboard", LAYER_MODES.len(), layer_mode_label, "Normal plays the edited layer with every voice. Stack plays both on every key, Split each on its side of the split point."),
    row(1, "split_point", "Split Point", "keyboard", ParamKind::Continuous(ParamUnit::NoteIndex), (MIN_SPLIT_POINT as f32, MAX_SPLIT_POINT as f32), "Lowest key of layer B in Split mode."),
    row(2, "master_volume", "Master Volume", "output", ParamKind::Continuous(ParamUnit::Amount), (0.0, 1.0), "Output level of the instrument, not saved with the program."),
    choice(3, "midi_clock_mode", "MIDI Clock", "clock", MidiClockMode::ALL.len(), |index| MidiClockMode::from_index(index).name(), "Whether the tempo comes from MIDI clock."),
    choice(4, "reverb_algorithm", "Reverb Algorithm", "effects", ReverbAlgorithm::ALL.len(), |index| ReverbAlgorithm::ALL[index].name(), "Which reverb the Reverb effect runs on both layers."),
    choice(5, "filter_model", "Filter Model", "filter", FilterType::ALL.len(), |index| FilterType::ALL[index].name(), "The filter circuit that is modelled. A change resets the filter. A model this build leaves out is ignored."),
    toggle(6, "two_pole_self_oscillation", "Two-Pole Self-Oscillation", "filter", "Lets the two-pole filter self-oscillate at full resonance, which the Rev2's does not."),
    toggle(7, "filter_output_saturation", "Filter Output Saturation", "filter", "Adds the saturation that follows a Peak's filter."),
    choice(8, "filter_oversampling", "Filter Oversampling", "quality", FilterOversampling::ALL.len(), |index| FilterOversampling::ALL[index].name(), "Filter quality against processing time."),
    row(9, "control_interval", "Control Interval", "quality", ParamKind::Continuous(ParamUnit::Samples), (1.0, MAX_CONTROL_DIVISOR as f32), "Samples between two modulation updates."),
    choice(10, "source_engine", "Source Engine", "oscillators", SourceEngineKind::KIND_COUNT, SourceEngineKind::name_of_index, "How the oscillators make their sound. An engine this build leaves out is ignored."),
    choice(11, "blep_method", "BLEP Method", "oscillators", BandlimitingMethod::ALL.len(), |index| BandlimitingMethod::ALL[index].name(), "How the analog engines keep aliasing down."),
    choice(12, "measured_bank", "Measured Bank", "oscillators", MEASURED_BANKS.len(), |index| MEASURED_BANKS[index].name(), "The instrument whose waveforms the measured engine plays."),
    choice(13, "multi_mode", "Multi Mode", "keyboard", MULTI_MODE_LABELS.len(), |index| MULTI_MODE_LABELS[index], "Plays layer A from the chosen MIDI channel and layer B from the next, each with half the voices, instead of the layer mode."),
];

const MULTI_MODE_LABELS: [&str; 1 + MidiChannel::COUNT as usize] = [
    "Off", "Ch 1+2", "Ch 2+3", "Ch 3+4", "Ch 4+5", "Ch 5+6", "Ch 6+7", "Ch 7+8", "Ch 8+9",
    "Ch 9+10", "Ch 10+11", "Ch 11+12", "Ch 12+13", "Ch 13+14", "Ch 14+15", "Ch 15+16", "Ch 16+1",
];

fn layer_mode_label(index: usize) -> &'static str {
    ["Normal", "Stack", "Split"][index]
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use super::*;

    fn all() -> Vec<GlobalParam> {
        let mut all = Vec::new();
        all.extend(LAYER_MODES.map(GlobalParam::LayerMode));
        all.extend([0, 60, MAX_SPLIT_POINT].map(GlobalParam::SplitPoint));
        all.extend([0.0, 0.3, 1.0].map(GlobalParam::MasterVolume));
        all.extend(MidiClockMode::ALL.map(GlobalParam::MidiClockMode));
        all.extend(ReverbAlgorithm::ALL.map(GlobalParam::ReverbAlgorithm));
        all.extend(FilterType::ALL.map(GlobalParam::FilterType));
        for on in [false, true] {
            all.push(GlobalParam::TwoPoleSelfOscillation(on));
            all.push(GlobalParam::FilterOutputSaturation(on));
        }
        all.extend(FilterOversampling::ALL.map(GlobalParam::FilterOversampling));
        all.extend([1, 7, MAX_CONTROL_DIVISOR].map(GlobalParam::ControlDivisor));
        all.extend(
            SourceEngineKind::ALL
                .iter()
                .map(|(_, engine)| GlobalParam::SourceEngine(*engine)),
        );
        all.extend(
            BandlimitingMethod::ALL
                .iter()
                .copied()
                .map(GlobalParam::BlepMethod),
        );
        all.extend(MEASURED_BANKS.map(GlobalParam::MeasuredBank));
        all.push(GlobalParam::MultiMode(None));
        all.extend((0..16).map(|index| {
            GlobalParam::MultiMode(Some(MultiMode::new(MidiChannel::from_index(index))))
        }));
        all
    }

    #[test]
    fn every_setting_survives_its_message() {
        for param in all() {
            let message = ControlMessage::from(param);
            let ignored = matches!(param, GlobalParam::FilterType(filter) if !filter.is_compiled());
            let read = (!ignored).then_some(param);
            assert_eq!(GlobalParam::from_message(&message), read);
        }
    }

    #[test]
    fn choices_are_labelled_with_the_name_of_what_they_set() {
        for param in all() {
            let spec = &GLOBAL_PARAMS.specs()[usize::from(param.index().0)];
            let label = spec.choice_label(param.value() as usize);
            let name = match param {
                GlobalParam::LayerMode(_) => continue,
                GlobalParam::MidiClockMode(mode) => Some(mode.name()),
                GlobalParam::ReverbAlgorithm(algorithm) => Some(algorithm.name()),
                GlobalParam::FilterType(filter_type) => Some(filter_type.name()),
                GlobalParam::FilterOversampling(oversampling) => Some(oversampling.name()),
                GlobalParam::SourceEngine(engine) => Some(engine.name()),
                GlobalParam::BlepMethod(method) => Some(method.name()),
                GlobalParam::MeasuredBank(bank) => Some(bank.name()),
                // Has its own test.
                GlobalParam::MultiMode(_) => continue,
                _ => None,
            };
            assert_eq!(label, name, "{param:?}");
        }
        for spec in GLOBAL_PARAMS.specs() {
            for index in 0..spec.choice_count() {
                assert!(!spec.choice_label(index).unwrap().is_empty());
            }
        }
    }

    #[test]
    fn multi_mode_names_the_channels_of_its_layers() {
        let label = |multi_mode| {
            let param = GlobalParam::MultiMode(multi_mode);
            GLOBAL_PARAMS.specs()[usize::from(param.index().0)].choice_label(param.value() as usize)
        };
        assert_eq!(label(None), Some("Off"));
        for index in 0..16 {
            let multi_mode = MultiMode::new(MidiChannel::from_index(index));
            let [a, b] = [LayerId::A, LayerId::B].map(|layer| multi_mode.channel(layer));
            let name = std::format!("Ch {}+{}", a.number(), b.number());
            assert_eq!(label(Some(multi_mode)), Some(name.as_str()));
            assert_eq!(multi_mode.layer(a), Some(LayerId::A));
            assert_eq!(multi_mode.layer(b), Some(LayerId::B));
            assert_eq!(multi_mode.layer(b.next()), None);
        }
    }

    #[test]
    fn values_are_brought_into_range_and_nonsense_is_refused() {
        assert_eq!(
            GlobalParam::from_index(GlobalParamIndex(0), 9.0),
            Some(GlobalParam::LayerMode(LayerMode::Split))
        );
        assert_eq!(
            GlobalParam::from_index(GlobalParamIndex(1), 127.0),
            Some(GlobalParam::SplitPoint(MAX_SPLIT_POINT))
        );
        assert_eq!(
            GlobalParam::from_index(GlobalParamIndex(2), -1.0),
            Some(GlobalParam::MasterVolume(0.0))
        );
        assert_eq!(
            GlobalParam::from_index(GlobalParamIndex(9), 0.0),
            Some(GlobalParam::ControlDivisor(1))
        );
        assert_eq!(GlobalParam::from_index(GlobalParamIndex(2), f32::NAN), None);
        assert_eq!(
            GlobalParam::from_index(GlobalParamIndex(GLOBAL_PARAM_COUNT as u16), 0.0),
            None
        );
    }
}
