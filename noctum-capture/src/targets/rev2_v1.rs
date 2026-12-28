use std::time::Duration;

use crate::{
    domain::{
        DurationSecs, FilterId, FilterPoles, FilterTopology, LfoDestination, MidiChannel, MidiNote,
        MidiVelocity, OscillatorId, OscillatorWaveform, ParameterSetting, SlopScope, UnitInterval,
    },
    midi::{MidiReceiver, MidiTransport, receive_sysex_message},
    protocols::TargetCapabilities,
    targets::{
        AudioRequirements, OperatorSetupStep, SettlePolicy, SynthTarget, TargetDescriptor,
        TargetError, fingerprint_nrpn_mapping_table, note_off_status, note_on_status,
        nrpn::{send_nrpn, send_nrpn_reset},
        send_cc, unit_to_cc,
    },
};

pub const TARGET_ID: &str = "rev2-v1";
pub const EMULATION_TARGET_ID: &str = "rev2-emulation-v1";
pub const TARGET_REVISION: &str = "rev2-v1";
pub const EMULATION_TARGET_REVISION: &str = "rev2-emulation-v1";
pub const ADAPTER_REVISION: &str = "5";
pub const REQUIRED_SAMPLE_RATE_HZ: u32 = 96_000;

const SHAPE_OFF: u16 = 0;
const SHAPE_SAW: u16 = 1;
const SHAPE_TRIANGLE: u16 = 3;
const SHAPE_PULSE: u16 = 4;
const MOD_WHEEL_CC: u8 = 1;
const DAMPER_CC: u8 = 64;
const ALL_NOTES_OFF_CC: u8 = 123;
const INQUIRY_REQUEST: [u8; 6] = [0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7];
const DSI_MANUFACTURER_ID: u8 = 0x01;
const REV2_FAMILY_LSB: u8 = 0x2F;
const REV2_FAMILY_MSB: u8 = 0x01;
const INQUIRY_TIMEOUT: Duration = Duration::from_secs(2);

// (NRPN, semantic, maximum, capture-neutral value). This table is the adapter
// contract and therefore participates in the project scientific fingerprint.
const MAPPING_ROWS: &[(u16, &str, u16, u16)] = &[
    (0, "osc1_frequency", 120, 24),
    (1, "osc1_fine_tune", 100, 50),
    (2, "osc1_shape", 4, SHAPE_SAW),
    (3, "osc1_glide", 127, 0),
    (4, "osc1_keyboard", 1, 1),
    (5, "osc2_frequency", 120, 24),
    (6, "osc2_fine_tune", 100, 50),
    (7, "osc2_shape", 4, SHAPE_OFF),
    (8, "osc2_glide", 127, 0),
    (9, "osc2_keyboard", 1, 1),
    (10, "hard_sync", 1, 0),
    (11, "glide_mode", 3, 0),
    (12, "osc_slop", 127, 0),
    (13, "osc_mix", 127, 0),
    (14, "noise_level", 127, 0),
    (15, "filter_cutoff", 164, 164),
    (16, "filter_resonance", 127, 0),
    (17, "filter_key_track", 127, 0),
    (18, "filter_audio_mod", 127, 0),
    (19, "filter_poles", 1, 1),
    (20, "filter_env_amount", 254, 127),
    (21, "filter_velocity", 127, 0),
    (22, "filter_env_delay", 127, 0),
    (23, "filter_env_attack", 127, 0),
    (24, "filter_env_decay", 127, 0),
    (25, "filter_env_sustain", 127, 127),
    (26, "filter_env_release", 127, 8),
    (28, "pan_spread", 127, 0),
    (29, "program_volume", 127, 127),
    (30, "amp_env_amount", 127, 127),
    (31, "amp_velocity", 127, 0),
    (32, "amp_env_delay", 127, 0),
    (33, "amp_env_attack", 127, 0),
    (34, "amp_env_decay", 127, 0),
    (35, "amp_env_sustain", 127, 127),
    (36, "amp_env_release", 127, 8),
    (37, "lfo1_rate", 150, 0),
    (38, "lfo1_shape", 4, 0),
    (39, "lfo1_amount", 127, 0),
    (40, "lfo1_destination", 52, 0),
    (41, "lfo1_clock_sync", 1, 0),
    (42, "lfo2_rate", 150, 0),
    (43, "lfo2_shape", 4, 0),
    (44, "lfo2_amount", 127, 0),
    (45, "lfo2_destination", 52, 0),
    (46, "lfo2_clock_sync", 1, 0),
    (47, "lfo3_rate", 150, 0),
    (48, "lfo3_shape", 4, 0),
    (49, "lfo3_amount", 127, 0),
    (50, "lfo3_destination", 52, 0),
    (51, "lfo3_clock_sync", 1, 0),
    (52, "lfo4_rate", 150, 0),
    (53, "lfo4_shape", 4, 0),
    (54, "lfo4_amount", 127, 0),
    (55, "lfo4_destination", 52, 0),
    (56, "lfo4_clock_sync", 1, 0),
    (97, "aux_env_loop", 1, 0),
    (99, "osc1_note_reset", 1, 0),
    (102, "osc1_shape_mod", 99, 50),
    (103, "osc2_shape_mod", 99, 50),
    (104, "osc2_note_reset", 1, 0),
    (105, "lfo1_key_sync", 1, 0),
    (106, "lfo2_key_sync", 1, 0),
    (107, "lfo3_key_sync", 1, 0),
    (108, "lfo4_key_sync", 1, 0),
    (110, "sub_osc_level", 127, 0),
    (111, "glide_enabled", 1, 0),
    (153, "effect_enabled", 1, 0),
    (155, "effect_mix", 127, 0),
    (158, "effect_clock_sync", 1, 0),
    (163, "layer_mode", 2, 0),
    (167, "unison_detune", 16, 0),
    (168, "unison_enabled", 1, 0),
    (169, "unison_mode", 16, 0),
    (170, "key_mode", 5, 2),
    (172, "arp_enabled", 1, 0),
    (178, "arp_relatch", 1, 0),
    (180, "sequencer_running", 1, 0),
    (181, "sequencer_recording", 1, 0),
];

struct Rev2Target {
    channel: MidiChannel,
    osc_shapes: [u16; 2],
}

impl Rev2Target {
    fn new(channel: MidiChannel) -> Self {
        Self {
            channel,
            osc_shapes: [SHAPE_SAW, SHAPE_SAW],
        }
    }

    fn lookup(semantic: &str) -> Result<(u16, u16), TargetError> {
        MAPPING_ROWS
            .iter()
            .find(|(_, name, _, _)| *name == semantic)
            .map(|(nrpn, _, _, neutral)| (*nrpn, *neutral))
            .ok_or_else(|| TargetError::Message(format!("missing Rev2 mapping for {semantic}")))
    }

    fn nrpn(
        &self,
        midi: &mut dyn MidiTransport,
        semantic: &str,
        value: u16,
    ) -> Result<(), TargetError> {
        let (parameter, _) = Self::lookup(semantic)?;
        send_nrpn(midi, self.channel, parameter, value)
    }

    fn neutral(&self, midi: &mut dyn MidiTransport, semantic: &str) -> Result<(), TargetError> {
        let (parameter, value) = Self::lookup(semantic)?;
        send_nrpn(midi, self.channel, parameter, value)
    }

    fn reset_state(&mut self, midi: &mut dyn MidiTransport) -> Result<(), TargetError> {
        send_cc(midi, self.channel, ALL_NOTES_OFF_CC, 0)?;
        send_cc(midi, self.channel, DAMPER_CC, 0)?;
        send_cc(midi, self.channel, MOD_WHEEL_CC, 0)?;
        midi.send(&[0xE0 | (self.channel.get() - 1), 0, 64])?;
        for semantic in [
            "osc1_frequency",
            "osc1_fine_tune",
            "osc1_shape",
            "osc1_glide",
            "osc1_keyboard",
            "osc2_frequency",
            "osc2_fine_tune",
            "osc2_shape",
            "osc2_glide",
            "osc2_keyboard",
            "hard_sync",
            "glide_mode",
            "osc_slop",
            "osc_mix",
            "noise_level",
            "filter_cutoff",
            "filter_resonance",
            "filter_key_track",
            "filter_audio_mod",
            "filter_poles",
            "filter_env_amount",
            "filter_velocity",
            "filter_env_delay",
            "filter_env_attack",
            "filter_env_decay",
            "filter_env_sustain",
            "filter_env_release",
            "pan_spread",
            "program_volume",
            "amp_env_amount",
            "amp_velocity",
            "amp_env_delay",
            "amp_env_attack",
            "amp_env_decay",
            "amp_env_sustain",
            "amp_env_release",
            "aux_env_loop",
            "osc1_note_reset",
            "osc1_shape_mod",
            "osc2_shape_mod",
            "osc2_note_reset",
            "sub_osc_level",
            "glide_enabled",
            "effect_enabled",
            "effect_mix",
            "effect_clock_sync",
            "layer_mode",
            "unison_detune",
            "unison_enabled",
            "unison_mode",
            "key_mode",
            "arp_enabled",
            "arp_relatch",
            "sequencer_running",
            "sequencer_recording",
        ] {
            self.neutral(midi, semantic)?;
        }
        for lfo in 1..=4 {
            for suffix in [
                "rate",
                "shape",
                "amount",
                "destination",
                "clock_sync",
                "key_sync",
            ] {
                self.neutral(midi, &format!("lfo{lfo}_{suffix}"))?;
            }
        }
        for route in 0..8u16 {
            let base = 65 + route * 3;
            send_nrpn(midi, self.channel, base, 0)?;
            send_nrpn(midi, self.channel, base + 1, 127)?;
            send_nrpn(midi, self.channel, base + 2, 0)?;
        }
        for (amount, destination) in [(116, 117), (118, 119), (120, 121), (122, 123)] {
            send_nrpn(midi, self.channel, amount, 127)?;
            send_nrpn(midi, self.channel, destination, 0)?;
        }
        send_nrpn(midi, self.channel, 124, 0)?;
        send_nrpn(midi, self.channel, 125, 0)?;
        self.osc_shapes = [SHAPE_SAW, SHAPE_SAW];
        send_nrpn_reset(midi, self.channel)?;
        midi.flush()?;
        Ok(())
    }

    fn apply_setting(
        &mut self,
        midi: &mut dyn MidiTransport,
        setting: &ParameterSetting,
    ) -> Result<(), TargetError> {
        match setting {
            ParameterSetting::OscillatorWaveform {
                oscillator,
                waveform,
            } => {
                let index = usize::from(*oscillator == OscillatorId::Two);
                let semantic = if index == 0 {
                    "osc1_shape"
                } else {
                    "osc2_shape"
                };
                if *waveform == OscillatorWaveform::Noise {
                    self.nrpn(midi, "osc1_shape", SHAPE_OFF)?;
                    self.nrpn(midi, "osc2_shape", SHAPE_OFF)?;
                    self.nrpn(midi, "noise_level", 127)
                } else {
                    self.nrpn(midi, "noise_level", 0)?;
                    let shape = shape_for(*waveform)?;
                    self.osc_shapes[index] = shape;
                    self.nrpn(midi, semantic, shape)?;
                    self.nrpn(
                        midi,
                        if index == 0 {
                            "osc1_shape_mod"
                        } else {
                            "osc2_shape_mod"
                        },
                        50,
                    )
                }
            }
            ParameterSetting::OscillatorPulseWidth {
                oscillator,
                normalized,
            } => {
                let semantic = if *oscillator == OscillatorId::One {
                    "osc1_shape_mod"
                } else {
                    "osc2_shape_mod"
                };
                self.nrpn(midi, semantic, unit_to_u16(*normalized, 99))
            }
            ParameterSetting::OscillatorLevel {
                oscillator,
                normalized,
            } => {
                let index = usize::from(*oscillator == OscillatorId::Two);
                let semantic = if index == 0 {
                    "osc1_shape"
                } else {
                    "osc2_shape"
                };
                let shape = if normalized.get() <= 0.0 {
                    SHAPE_OFF
                } else {
                    self.osc_shapes[index]
                };
                self.nrpn(midi, semantic, shape)
            }
            ParameterSetting::OscillatorMix(normalized) => {
                self.nrpn(midi, "osc_mix", u16::from(unit_to_cc(*normalized)))
            }
            ParameterSetting::OscillatorTuneSemitones {
                oscillator,
                semitones,
            } => {
                let semantic = if *oscillator == OscillatorId::One {
                    "osc1_frequency"
                } else {
                    "osc2_frequency"
                };
                self.nrpn(
                    midi,
                    semantic,
                    (24i32 + i32::from(*semitones)).clamp(0, 120) as u16,
                )
            }
            ParameterSetting::OscillatorFineTune {
                oscillator,
                normalized,
            } => {
                let semantic = if *oscillator == OscillatorId::One {
                    "osc1_fine_tune"
                } else {
                    "osc2_fine_tune"
                };
                self.nrpn(midi, semantic, bipolar_raw(normalized.get(), 100, 50))
            }
            ParameterSetting::OscillatorKeyboardTracking {
                oscillator,
                enabled,
            } => {
                let semantic = if *oscillator == OscillatorId::One {
                    "osc1_keyboard"
                } else {
                    "osc2_keyboard"
                };
                self.nrpn(midi, semantic, u16::from(*enabled))
            }
            ParameterSetting::OscillatorSyncEnabled(enabled) => {
                self.nrpn(midi, "hard_sync", u16::from(*enabled))
            }
            ParameterSetting::OscillatorSlop { normalized, .. }
            | ParameterSetting::VoiceDispersion(normalized) => {
                self.nrpn(midi, "osc_slop", u16::from(unit_to_cc(*normalized)))
            }
            ParameterSetting::NoiseLevel(normalized) => {
                self.nrpn(midi, "noise_level", u16::from(unit_to_cc(*normalized)))
            }
            ParameterSetting::FilterCutoffNormalized(normalized) => {
                self.nrpn(midi, "filter_cutoff", unit_to_u16(*normalized, 164))
            }
            ParameterSetting::FilterResonance(normalized) => {
                self.nrpn(midi, "filter_resonance", u16::from(unit_to_cc(*normalized)))
            }
            ParameterSetting::FilterPoles(poles) => {
                self.nrpn(midi, "filter_poles", u16::from(*poles == FilterPoles::Four))
            }
            ParameterSetting::FilterSelection(FilterId::One) => Ok(()),
            ParameterSetting::FilterEnvelopeAmount(amount) => self.nrpn(
                midi,
                "filter_env_amount",
                bipolar_raw(amount.get(), 254, 127),
            ),
            ParameterSetting::AmplifierEnvelope(env) => {
                self.nrpn(midi, "amp_env_attack", unit_to_u16(env.attack, 127))?;
                self.nrpn(midi, "amp_env_decay", unit_to_u16(env.decay, 127))?;
                self.nrpn(midi, "amp_env_sustain", unit_to_u16(env.sustain, 127))?;
                self.nrpn(midi, "amp_env_release", unit_to_u16(env.release, 127))
            }
            ParameterSetting::FilterEnvelope(env) => {
                self.nrpn(midi, "filter_env_attack", unit_to_u16(env.attack, 127))?;
                self.nrpn(midi, "filter_env_decay", unit_to_u16(env.decay, 127))?;
                self.nrpn(midi, "filter_env_sustain", unit_to_u16(env.sustain, 127))?;
                self.nrpn(midi, "filter_env_release", unit_to_u16(env.release, 127))
            }
            ParameterSetting::UnisonEnabled(enabled) => {
                self.nrpn(midi, "unison_enabled", u16::from(*enabled))
            }
            ParameterSetting::MasterLevel(normalized) => {
                send_cc(midi, self.channel, 7, unit_to_cc(*normalized))
            }
            ParameterSetting::ProgramLevel(normalized) => {
                self.nrpn(midi, "program_volume", u16::from(unit_to_cc(*normalized)))
            }
            ParameterSetting::LfoDepth { .. } | ParameterSetting::LfoDestination { .. } => {
                Err(TargetError::UnsupportedParameter(
                    "legacy LFO setting; use LfoModulation with the current adapter",
                ))
            }
            ParameterSetting::LfoRate { lfo, normalized } => self.nrpn(
                midi,
                &format!("lfo{}_rate", lfo.get()),
                unit_to_u16(*normalized, 150),
            ),
            ParameterSetting::LfoModulation {
                lfo,
                destination,
                amount,
            } => {
                let dest = match destination {
                    LfoDestination::OscillatorFrequency {
                        oscillator: OscillatorId::One,
                    } => 1,
                    LfoDestination::OscillatorFrequency {
                        oscillator: OscillatorId::Two,
                    } => 2,
                    LfoDestination::FilterCutoff => 10,
                    LfoDestination::Off => 0,
                    LfoDestination::Pitch => 3,
                    LfoDestination::PulseWidth => 7,
                };
                self.nrpn(midi, &format!("lfo{}_destination", lfo.get()), dest)?;
                self.nrpn(
                    midi,
                    &format!("lfo{}_amount", lfo.get()),
                    u16::from(unit_to_cc(*amount)),
                )
            }
            ParameterSetting::OscillatorLowFrequencyMode { .. }
            | ParameterSetting::DriveAmount(_)
            | ParameterSetting::FilterSelection(FilterId::Two)
            | ParameterSetting::Filter2CutoffNormalized(_)
            | ParameterSetting::Filter2Resonance(_)
            | ParameterSetting::Filter2Mode(_)
            | ParameterSetting::Filter2BandPass(_) => Err(TargetError::UnsupportedParameter(
                "parameter is not available on rev2-v1",
            )),
        }
    }
}

pub struct Rev2V1(Rev2Target);
pub struct Rev2EmulationV1(Rev2Target);

impl Rev2V1 {
    pub fn new(channel: MidiChannel) -> Self {
        Self(Rev2Target::new(channel))
    }
}
impl Rev2EmulationV1 {
    pub fn new(channel: MidiChannel) -> Self {
        Self(Rev2Target::new(channel))
    }
}

pub fn descriptor() -> TargetDescriptor {
    target_descriptor(TARGET_ID, TARGET_REVISION)
}
pub fn emulation_descriptor() -> TargetDescriptor {
    target_descriptor(EMULATION_TARGET_ID, EMULATION_TARGET_REVISION)
}
fn target_descriptor(id: &str, revision: &str) -> TargetDescriptor {
    TargetDescriptor {
        id: id.to_string(),
        revision: revision.to_string(),
        adapter_revision: ADAPTER_REVISION.to_string(),
        mapping_fingerprint: mapping_fingerprint(),
    }
}
pub fn mapping_fingerprint() -> String {
    fingerprint_nrpn_mapping_table(MAPPING_ROWS)
}
pub fn mapping_rows() -> &'static [(u16, &'static str, u16, u16)] {
    MAPPING_ROWS
}
pub fn capabilities() -> TargetCapabilities {
    TargetCapabilities {
        oscillators: vec![OscillatorId::One, OscillatorId::Two],
        waveforms: vec![
            OscillatorWaveform::Saw,
            OscillatorWaveform::Triangle,
            OscillatorWaveform::Pulse,
            OscillatorWaveform::Noise,
        ],
        min_midi_note: MidiNote::try_new(0).expect("valid"),
        max_midi_note: MidiNote::try_new(127).expect("valid"),
        supports_silence: true,
        pitch_control: true,
        pulse_width_sweep: Some((
            crate::domain::UnitInterval::try_new(0.0).expect("valid"),
            crate::domain::UnitInterval::try_new(1.0).expect("valid"),
        )),
        filter_control: true,
        amplifier_envelope_control: true,
        filter_envelope_control: true,
        lfo_control: true,
        lfo_count: 4,
        supports_slop: true,
        supports_drive: false,
        has_resonant_filter: true,
        filter_topologies: vec![FilterTopology::LowPass2Pole, FilterTopology::LowPass4Pole],
        has_filter2: false,
        slop_scope: Some(SlopScope::Global),
        supports_level_nonlinearity: true,
        supports_oscillator_mix: true,
        supported_voice_counts: vec![8, 16],
        preferred_capture_oscillator: Some(OscillatorId::One),
        recommended_settle: DurationSecs::try_new(0.350).expect("valid"),
    }
}

pub fn parse_inquiry_response(bytes: &[u8]) -> Result<String, TargetError> {
    if bytes.len() < 12
        || bytes[0] != 0xF0
        || bytes[1] != 0x7E
        || bytes[3] != 0x06
        || bytes[4] != 0x02
        || bytes.last() != Some(&0xF7)
    {
        return Err(TargetError::Message(
            "response is not a universal device inquiry reply".to_string(),
        ));
    }
    if bytes[5] != DSI_MANUFACTURER_ID {
        return Err(TargetError::Message(
            "unit is not DSI/Sequential".to_string(),
        ));
    }
    if bytes[6] != REV2_FAMILY_LSB || bytes[7] != REV2_FAMILY_MSB {
        return Err(TargetError::Message(
            "unit is not a Prophet Rev2".to_string(),
        ));
    }
    let version = bytes[10];
    Ok(format!(
        "Prophet Rev2 OS {}.{}",
        version & 0x0F,
        (version >> 4) & 0x07
    ))
}

fn shape_for(waveform: OscillatorWaveform) -> Result<u16, TargetError> {
    match waveform {
        OscillatorWaveform::Saw => Ok(SHAPE_SAW),
        OscillatorWaveform::Triangle => Ok(SHAPE_TRIANGLE),
        OscillatorWaveform::Pulse => Ok(SHAPE_PULSE),
        OscillatorWaveform::Noise => Err(TargetError::UnsupportedParameter(
            "noise uses the dedicated Rev2 noise source",
        )),
    }
}
fn unit_to_u16(value: UnitInterval, maximum: u16) -> u16 {
    (f64::from(value.get()) * f64::from(maximum)).round() as u16
}
fn bipolar_raw(value: f32, span: u16, center: u16) -> u16 {
    (f64::from(center) + f64::from(value) * f64::from(span) / 2.0)
        .round()
        .clamp(0.0, f64::from(span)) as u16
}

fn setup_steps(channel: MidiChannel, emulation: bool) -> Vec<OperatorSetupStep> {
    if emulation {
        return vec![OperatorSetupStep { id: "synth_app_routing".to_string(), title: "Route noctum-capture MIDI to synth-app and synth-app audio back at 96 kHz".to_string(), instructions: "Use the production/default oscillator and filter configuration; record the app commit and audio/MIDI device names.".to_string() }];
    }
    vec![
        OperatorSetupStep { id: "rev2_identity".to_string(), title: "Record keyboard/desktop model, 8/16 voice count, serial, OS, and calibration state".to_string(), instructions: String::new() },
        OperatorSetupStep { id: "midi_nrpn".to_string(), title: format!("Set MIDI Param Receive = NRPN and MIDI channel = {}", channel.get()), instructions: "Select the same physical MIDI/USB path for SysEx.".to_string() },
        OperatorSetupStep { id: "capture_state".to_string(), title: "Use 12-TET, centered wheels, mono output, and fixed gain".to_string(), instructions: "Connect the left/mono output. Disable alternate tuning and do not change gain mid-profile.".to_string() },
        OperatorSetupStep { id: "warm_up".to_string(), title: "Warm up for at least 30 minutes".to_string(), instructions: String::new() },
    ]
}

macro_rules! impl_rev2_target {
    ($type:ty, $descriptor:expr, $emulation:expr) => {
        impl SynthTarget for $type {
            fn descriptor(&self) -> TargetDescriptor {
                $descriptor
            }
            fn capabilities(&self) -> TargetCapabilities {
                capabilities()
            }
            fn audio_requirements(&self) -> AudioRequirements {
                AudioRequirements {
                    required_sample_rate_hz: Some(REQUIRED_SAMPLE_RATE_HZ),
                    require_native_float32: true,
                }
            }
            fn operator_setup_steps(&self) -> Vec<OperatorSetupStep> {
                setup_steps(self.0.channel, $emulation)
            }
            fn reset(&mut self, midi: &mut dyn MidiTransport) -> Result<(), TargetError> {
                self.0.reset_state(midi)
            }
            fn set_parameter(
                &mut self,
                midi: &mut dyn MidiTransport,
                setting: &ParameterSetting,
            ) -> Result<(), TargetError> {
                self.0.apply_setting(midi, setting)
            }
            fn note_on(
                &mut self,
                midi: &mut dyn MidiTransport,
                note: MidiNote,
                velocity: MidiVelocity,
            ) -> Result<(), TargetError> {
                midi.send(&[note_on_status(self.0.channel), note.get(), velocity.get()])?;
                Ok(())
            }
            fn note_off(
                &mut self,
                midi: &mut dyn MidiTransport,
                note: MidiNote,
            ) -> Result<(), TargetError> {
                midi.send(&[note_off_status(self.0.channel), note.get(), 0])?;
                Ok(())
            }
            fn panic(&mut self, midi: &mut dyn MidiTransport) -> Result<(), TargetError> {
                send_cc(midi, self.0.channel, ALL_NOTES_OFF_CC, 0)?;
                send_cc(midi, self.0.channel, DAMPER_CC, 0)?;
                midi.flush()?;
                Ok(())
            }
            fn settle_policy(&self) -> SettlePolicy {
                SettlePolicy {
                    reset_settle: DurationSecs::try_new(0.5).expect("valid"),
                    parameter_settle: DurationSecs::try_new(0.25).expect("valid"),
                }
            }
            fn identity_probe_label(&self) -> Option<&'static str> {
                if $emulation {
                    None
                } else {
                    Some("device-inquiry")
                }
            }
            fn verify_identity(
                &mut self,
                midi: &mut dyn MidiTransport,
                input: Option<&mut dyn MidiReceiver>,
            ) -> Result<String, TargetError> {
                if $emulation {
                    return Ok("synth-app emulation (identity intentionally skipped)".to_string());
                }
                let input = input.ok_or_else(|| {
                    TargetError::Message(
                        "rev2-v1 identity probe requires --midi-input-port".to_string(),
                    )
                })?;
                midi.send(&INQUIRY_REQUEST)?;
                midi.flush()?;
                let response = receive_sysex_message(input, INQUIRY_TIMEOUT)?.ok_or_else(|| {
                    TargetError::Message("no device inquiry response".to_string())
                })?;
                parse_inquiry_response(&response)
            }
        }
    };
}
impl_rev2_target!(Rev2V1, descriptor(), false);
impl_rev2_target!(Rev2EmulationV1, emulation_descriptor(), true);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::midi::{FakeMidiTransport, TranscriptTransport};

    fn channel() -> MidiChannel {
        MidiChannel::try_new(1).unwrap()
    }
    fn contains_nrpn(sent: &[Vec<u8>], parameter: u16, value: u16) -> bool {
        sent.windows(4).any(|w| {
            w == [
                vec![0xB0, 99, (parameter >> 7) as u8],
                vec![0xB0, 98, (parameter & 0x7f) as u8],
                vec![0xB0, 6, (value >> 7) as u8],
                vec![0xB0, 38, (value & 0x7f) as u8],
            ]
        })
    }

    #[test]
    fn descriptors_share_mapping_but_not_identity() {
        assert_eq!(
            descriptor().mapping_fingerprint,
            emulation_descriptor().mapping_fingerprint
        );
        assert_ne!(descriptor().id, emulation_descriptor().id);
        assert_eq!(capabilities().supported_voice_counts, vec![8, 16]);
    }

    #[test]
    fn reset_is_layer_a_mono_and_ends_with_nrpn_reset() {
        let mut target = Rev2V1::new(channel());
        let mut midi = FakeMidiTransport::default();
        target.reset(&mut midi).unwrap();
        assert!(contains_nrpn(&midi.sent, 2, SHAPE_SAW));
        assert!(contains_nrpn(&midi.sent, 0, 24));
        assert!(contains_nrpn(&midi.sent, 5, 24));
        assert!(contains_nrpn(&midi.sent, 7, SHAPE_OFF));
        assert!(contains_nrpn(&midi.sent, 19, 1));
        assert!(contains_nrpn(&midi.sent, 163, 0));
        assert!(contains_nrpn(&midi.sent, 168, 0));
        assert!(midi.sent.contains(&vec![0xB0, MOD_WHEEL_CC, 0]));
        assert!(midi.sent.contains(&vec![0xE0, 0, 64]));
        assert_eq!(
            &midi.sent[midi.sent.len() - 2..],
            &[vec![0xB0, 101, 127], vec![0xB0, 100, 127]]
        );
    }

    #[test]
    fn hardware_identity_accepts_rev2_and_emulation_skips_probe() {
        assert_eq!(
            parse_inquiry_response(&[
                0xF0, 0x7E, 0x7F, 0x06, 0x02, 0x01, 0x2F, 0x01, 0, 0, 0x12, 0xF7
            ])
            .unwrap(),
            "Prophet Rev2 OS 2.1"
        );
        assert!(
            parse_inquiry_response(&[
                0xF0, 0x7E, 0x7F, 0x06, 0x02, 0x01, 0x2C, 0x01, 0, 0, 0x12, 0xF7
            ])
            .is_err()
        );
        assert_eq!(
            Rev2V1::new(channel()).identity_probe_label(),
            Some("device-inquiry")
        );
        assert_eq!(Rev2EmulationV1::new(channel()).identity_probe_label(), None);
    }

    #[test]
    fn settings_emit_rev2_nrpn_values() {
        let mut target = Rev2V1::new(channel());
        let mut midi = TranscriptTransport::new(FakeMidiTransport::default());
        target
            .set_parameter(&mut midi, &ParameterSetting::FilterPoles(FilterPoles::Two))
            .unwrap();
        target
            .set_parameter(
                &mut midi,
                &ParameterSetting::ProgramLevel(UnitInterval::try_new(0.5).unwrap()),
            )
            .unwrap();
        target
            .set_parameter(
                &mut midi,
                &ParameterSetting::OscillatorTuneSemitones {
                    oscillator: OscillatorId::One,
                    semitones: 0,
                },
            )
            .unwrap();
        target
            .set_parameter(
                &mut midi,
                &ParameterSetting::VoiceDispersion(UnitInterval::try_new(1.0).unwrap()),
            )
            .unwrap();
        let (midi, _) = midi.into_inner();
        assert!(contains_nrpn(&midi.sent, 19, 0));
        assert!(contains_nrpn(&midi.sent, 29, 64));
        assert!(contains_nrpn(&midi.sent, 12, 127));
        assert!(contains_nrpn(&midi.sent, 0, 24));
    }

    #[test]
    fn classic_waveforms_select_the_intended_synth_app_waveforms() {
        use noctum_hesper::instrument::{OscParam, OscSlot, ParamId, midi::MidiUpdate};

        for (oscillator, parameter, enabled, waveform_param) in [
            (
                OscillatorId::One,
                2,
                ParamId::hesper_osc(OscSlot::Osc1, OscParam::Enabled),
                ParamId::hesper_osc(OscSlot::Osc1, OscParam::Waveform),
            ),
            (
                OscillatorId::Two,
                7,
                ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled),
                ParamId::hesper_osc(OscSlot::Osc2, OscParam::Waveform),
            ),
        ] {
            for (waveform, raw, waveform_index) in [
                (OscillatorWaveform::Saw, SHAPE_SAW, 0.0),
                (OscillatorWaveform::Triangle, SHAPE_TRIANGLE, 2.0),
                (OscillatorWaveform::Pulse, SHAPE_PULSE, 3.0),
            ] {
                let mut target = Rev2V1::new(channel());
                let mut midi = FakeMidiTransport::default();
                target
                    .set_parameter(
                        &mut midi,
                        &ParameterSetting::OscillatorWaveform {
                            oscillator,
                            waveform,
                        },
                    )
                    .unwrap();
                assert!(contains_nrpn(&midi.sent, parameter, raw));

                let mut decoder = noctum_hesper::instrument::midi::ControllerDecoder::default();
                let mut updates = Vec::new();
                for message in midi.sent {
                    decoder
                        .control_change(0, message[1], message[2], |update| updates.push(update));
                }
                assert!(updates.iter().any(|update| matches!(
                    update,
                    MidiUpdate::Param { param, value, .. }
                    if *param == enabled && *value == 1.0
                )));
                assert!(updates.iter().any(|update| matches!(
                    update,
                    MidiUpdate::Param { param, value, .. }
                    if *param == waveform_param && *value == waveform_index
                )));
            }
        }
    }

    #[test]
    fn pulse_width_sweeps_both_sides_of_square_in_synth_app_decoder() {
        use noctum_hesper::instrument::{OscParam, OscSlot, ParamId, midi::MidiUpdate};

        for (oscillator, number, param) in [
            (
                OscillatorId::One,
                102,
                ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape),
            ),
            (
                OscillatorId::Two,
                103,
                ParamId::hesper_osc(OscSlot::Osc2, OscParam::Shape),
            ),
        ] {
            for duty in [0.1_f32, 0.5, 0.9] {
                let mut target = Rev2V1::new(channel());
                let mut midi = FakeMidiTransport::default();
                target
                    .set_parameter(
                        &mut midi,
                        &ParameterSetting::OscillatorPulseWidth {
                            oscillator,
                            normalized: UnitInterval::try_new(duty).unwrap(),
                        },
                    )
                    .unwrap();
                let raw = (duty * 99.0).round() as u16;
                assert!(contains_nrpn(&midi.sent, number, raw));
                let mut decoder = noctum_hesper::instrument::midi::ControllerDecoder::default();
                let mut decoded = None;
                for message in midi.sent {
                    decoder.control_change(0, message[1], message[2], |update| {
                        if let MidiUpdate::Param {
                            param: id, value, ..
                        } = update
                            && id == param
                        {
                            decoded = Some(value);
                        }
                    });
                }
                let shape = decoded.expect("shape-mod NRPN must reach the app");
                let actual_duty =
                    noctum_core::dsp::oscillator::analog_oscillator::pulse_width_from_shape(shape);
                assert!(
                    (actual_duty - duty).abs() < 0.02,
                    "{oscillator:?}: {actual_duty} vs {duty}"
                );
            }
        }
    }

    #[test]
    fn lfo_rate_fingerprint_range_matches_emitted_rev2_values() {
        for lfo in 1..=4 {
            let semantic = format!("lfo{lfo}_rate");
            assert!(
                mapping_rows()
                    .iter()
                    .any(|row| row.1 == semantic && row.2 == 150)
            );
        }
        let mut target = Rev2V1::new(channel());
        let mut midi = FakeMidiTransport::default();
        target
            .set_parameter(
                &mut midi,
                &ParameterSetting::LfoRate {
                    lfo: crate::domain::LfoId::try_new(1).unwrap(),
                    normalized: UnitInterval::try_new(1.0).unwrap(),
                },
            )
            .unwrap();
        assert!(contains_nrpn(&midi.sent, 37, 150));
    }

    #[test]
    fn every_fingerprinted_nrpn_is_consumed_by_the_synth_app_decoder() {
        let mut decoder = noctum_hesper::instrument::midi::ControllerDecoder::default();
        for &(parameter, semantic, maximum, neutral) in mapping_rows() {
            for value in [neutral, maximum] {
                let mut midi = FakeMidiTransport::default();
                crate::targets::nrpn::send_nrpn(&mut midi, channel(), parameter, value).unwrap();
                let mut updates = Vec::new();
                for message in midi.sent {
                    let consumed = decoder
                        .control_change(0, message[1], message[2], |update| updates.push(update));
                    assert!(
                        consumed,
                        "synth-app decoder rejected {semantic} NRPN {parameter}"
                    );
                }
                assert!(
                    !updates.is_empty(),
                    "synth-app decoder emitted no update for {semantic} NRPN {parameter}"
                );
                if semantic == "osc1_frequency" && value == neutral {
                    assert!(updates.iter().any(|update| matches!(
                        update,
                        noctum_hesper::instrument::midi::MidiUpdate::Param {
                            param: noctum_hesper::instrument::ParamId::Source(noctum_hesper::instrument::SourceParam::Hesper(noctum_hesper::instrument::HesperParam::Osc(noctum_hesper::instrument::OscSlot::Osc1, noctum_hesper::instrument::OscParam::Pitch))),
                            value,
                            ..
                        } if *value == 24.0
                    )));
                }
            }
        }
    }

    #[test]
    fn every_rev2_protocol_case_is_accepted_by_hardware_and_emulation_profiles() {
        let capabilities = capabilities();
        let mut supported = 0usize;
        for protocol_id in crate::protocols::registered_protocol_ids() {
            let protocol = crate::protocols::resolve_protocol(protocol_id).unwrap();
            if protocol.validate_target(&capabilities).is_err() {
                assert!(
                    [
                        crate::protocols::drive_level_v1::DRIVE_LEVEL_V1_ID,
                        crate::protocols::filter_stage_drive_v1::FILTER_STAGE_DRIVE_V1_ID,
                    ]
                    .contains(&protocol_id),
                    "{protocol_id}"
                );
                continue;
            }
            supported += 1;
            let mut config = protocol.default_config(TARGET_REVISION).unwrap();
            config.capture_oscillator = OscillatorId::One;
            for case in protocol
                .build_cases_for_target(&config, &capabilities)
                .unwrap()
            {
                for hardware in [true, false] {
                    let mut target: Box<dyn SynthTarget> = if hardware {
                        Box::new(Rev2V1::new(channel()))
                    } else {
                        Box::new(Rev2EmulationV1::new(channel()))
                    };
                    let mut midi = FakeMidiTransport::default();
                    for setting in &case.settings {
                        target
                            .set_parameter(&mut midi, setting)
                            .unwrap_or_else(|error| {
                                panic!(
                                    "{protocol_id} case {} rejected {setting:?}: {error}",
                                    case.id
                                )
                            });
                    }
                }
            }
        }
        assert_eq!(
            supported,
            crate::protocols::registered_protocol_ids().len() - 2
        );
    }
}
