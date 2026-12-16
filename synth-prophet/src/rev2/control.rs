//! Host-to-engine control messages.

use synth_core::{
    MeasuredBankId,
    dsp::{BandlimitingMethod, FilterOversampling, FilterType, effects::ReverbAlgorithm},
    midi::clock::{MidiClockMode, MidiRealtimeEvent},
};

use crate::rev2::{
    ChordMemory, LayerId, LayerMode, LayerTarget, ModDestination, ModRoute, ModSource, ParamId,
    SequenceClear, SequenceUpdate, SequencerRecordCommand, SourceEngineKind,
    sequencer::model::SequencerTransportCommand,
};

/// One independently addressable field of a modulation route.
///
/// MIDI NRPN messages update modulation source, amount, and destination as
/// separate parameters, whereas the UI normally submits a complete route.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ModulationParam {
    Source(ModSource),
    Destination(ModDestination),
    Amount(f32),
}

/// Host-to-engine control and performance input.
pub enum ControlMessage {
    SetParam {
        target: LayerTarget,
        param: ParamId,
        value: f32,
    },
    /// Replaces the native chord-memory voicing used by unison Chord mode.
    SetUnisonChord {
        target: LayerTarget,
        chord: ChordMemory,
    },
    /// Updates the local tempo used when an external MIDI clock is not active.
    SetTempoBpm {
        target: LayerTarget,
        bpm: f32,
    },
    SetMidiClockMode(MidiClockMode),
    /// Sets the device-global master output level (not stored in the patch).
    SetMasterVolume(f32),
    /// Chooses which reverb the Reverb effect runs on both layers. Device
    /// global, like the master volume: not stored in the patch.
    SetReverbAlgorithm(ReverbAlgorithm),
    MidiRealtime(MidiRealtimeEvent),
    SetModulation {
        target: LayerTarget,
        route: ModRoute,
        enabled: bool,
        source: ModSource,
        destination: ModDestination,
        amount: f32,
    },
    SetModulationParam {
        target: LayerTarget,
        route: ModRoute,
        parameter: ModulationParam,
    },
    SetSequence {
        target: LayerTarget,
        update: SequenceUpdate,
    },
    SetSequencerTransport {
        target: LayerTarget,
        command: SequencerTransportCommand,
    },
    /// Convenience transport control used by UI and Rev2 play/stop NRPN paths.
    SetSequencerRunning {
        target: LayerTarget,
        running: bool,
    },
    SequencerRecord {
        target: LayerTarget,
        command: SequencerRecordCommand,
    },
    ClearSequence {
        target: LayerTarget,
        section: SequenceClear,
    },
    SetLayerMode(LayerMode),
    SetSplitPoint(u8),
    SetEditLayer(LayerId),
    /// Changes nonlinear filter self-oscillation oversampling without rebuilding
    /// the audio stream.
    SetFilterOversampling(FilterOversampling),
    /// Sets how many samples pass between modulation updates (1 = sample rate).
    SetControlDivisor(u32),
    /// Selects a filter model and resets its per-voice DSP state.
    SetFilterType(FilterType),
    /// Lets the two-pole filter self-oscillate at the top of the resonance
    /// knob, as the Peak's does, instead of stopping just short, as the Rev2's
    /// does. An instrument voicing, not part of the patch.
    SetTwoPoleSelfOscillation(bool),
    /// Adds the saturation that follows the Peak's filter: harmonics on
    /// self-oscillation, distortion on loud patches. An instrument voicing,
    /// not part of the patch.
    SetFilterOutputSaturation(bool),
    /// Selects the source engine outside patch state.
    SetSourceEngine(SourceEngineKind),
    /// Selects the BLEP kernel without making it part of patch state.
    SetBlepMethod(BandlimitingMethod),
    /// Selects a compiled measured bank without making it part of patch state.
    SetMeasuredBank(MeasuredBankId),
    NoteOn {
        note: u8,
        velocity: f32,
    },
    NoteOff {
        note: u8,
    },
    AllNotesOff,
    PitchBend {
        value: f32,
    },
    ModWheel {
        value: f32,
    },
    Pressure {
        value: f32,
    },
    SustainPedal {
        pressed: bool,
    },
    ControlChange {
        controller: u8,
        value: f32,
    },
}

impl ControlMessage {
    /// Whether the message carries a NaN value.
    ///
    /// NaN has no meaning as a control value and survives every clamp, so the
    /// engine drops such a message instead of letting it into the DSP state.
    /// Infinities are left alone: the receiving parameter clamps them to the
    /// end of its range.
    pub(crate) fn carries_nan(&self) -> bool {
        match *self {
            Self::SetParam { value, .. }
            | Self::SetMasterVolume(value)
            | Self::PitchBend { value }
            | Self::ModWheel { value }
            | Self::Pressure { value }
            | Self::ControlChange { value, .. } => value.is_nan(),
            Self::SetTempoBpm { bpm, .. } => bpm.is_nan(),
            Self::NoteOn { velocity, .. } => velocity.is_nan(),
            Self::SetModulation { amount, .. } => amount.is_nan(),
            Self::SetModulationParam { parameter, .. } => {
                matches!(parameter, ModulationParam::Amount(amount) if amount.is_nan())
            }
            _ => false,
        }
    }

    /// Builds an edit-layer parameter update for controls without an explicit layer.
    pub const fn edit_param(param: ParamId, value: f32) -> Self {
        Self::SetParam {
            target: LayerTarget::Edit,
            param,
            value,
        }
    }

    /// Builds an edit-layer chord-memory update.
    pub const fn edit_unison_chord(chord: ChordMemory) -> Self {
        Self::SetUnisonChord {
            target: LayerTarget::Edit,
            chord,
        }
    }
}
