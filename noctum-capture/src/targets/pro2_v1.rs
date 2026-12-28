use std::time::Duration;

use crate::{
    domain::{
        DurationSecs, FilterId, FilterTopology, LfoDestination, MidiChannel, MidiNote,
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

pub const TARGET_ID: &str = "pro2-v1";
pub const TARGET_REVISION: &str = "pro2-v1";
pub const ADAPTER_REVISION: &str = "2";
pub const REQUIRED_SAMPLE_RATE_HZ: u32 = 96_000;

const SHAPE_SAW: u16 = 1;
const SHAPE_PULSE: u16 = 3;
const SHAPE_TRIANGLE: u16 = 4;
const SHAPE_WHITE_NOISE: u16 = 31;

const MOD_SOURCE_LFO1: u16 = 5;
const MOD_DEST_OSC1_FREQ: u16 = 1;
const MOD_DEST_F1_CUTOFF: u16 = 31;
const MOD_SLOT_COUNT: u16 = 16;

const DAMPER_CC: u8 = 64;
const ALL_NOTES_OFF_CC: u8 = 123;

const INQUIRY_REQUEST: [u8; 6] = [0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7];
const DSI_MANUFACTURER_ID: u8 = 0x01;
const PRO2_FAMILY_LSB: u8 = 0x2C;
const PRO2_FAMILY_MSB: u8 = 0x01;
const INQUIRY_TIMEOUT: Duration = Duration::from_secs(2);

const MAPPING_ROWS: &[(u16, &str, u16, u16)] = &[
    (0, "osc1_pitch", 120, 60),
    (1, "osc1_fine_tune", 100, 50),
    (2, "osc1_level", 127, 127),
    (3, "osc1_shape", 32, SHAPE_SAW),
    (4, "osc1_shape_mod", 127, 64),
    (7, "osc1_fm", 255, 0),
    (8, "osc1_am", 255, 0),
    (9, "osc1_slop", 127, 0),
    (10, "osc1_glide_amount", 127, 0),
    (11, "osc1_sync", 1, 0),
    (12, "osc1_key_follow", 1, 1),
    (13, "osc1_wave_reset", 1, 0),
    (18, "osc2_pitch", 120, 60),
    (19, "osc2_fine_tune", 100, 50),
    (20, "osc2_level", 127, 0),
    (21, "osc2_shape", 32, SHAPE_SAW),
    (22, "osc2_shape_mod", 127, 64),
    (38, "osc3_level", 127, 0),
    (56, "osc4_level", 127, 0),
    (72, "sub_osc_level", 127, 0),
    (73, "glide_mode", 3, 0),
    (74, "glide_on_off", 1, 0),
    (80, "character_air", 127, 0),
    (81, "character_girth", 127, 0),
    (82, "character_hack", 127, 0),
    (83, "character_decimate", 127, 0),
    (84, "character_drive", 127, 0),
    (90, "filter1_frequency", 164, 164),
    (91, "filter1_resonance", 127, 0),
    (92, "filter1_key_amount", 127, 0),
    (93, "filter1_boost", 127, 0),
    (94, "filter2_frequency", 127, 127),
    (95, "filter2_resonance", 127, 0),
    (96, "filter2_key_amount", 127, 0),
    (97, "filter2_mode", 127, 0),
    (98, "filter2_band_pass", 127, 0),
    (99, "filter_selection", 3, 0),
    (100, "filter_routing", 127, 0),
    (105, "feedback_amount", 254, 127),
    (106, "feedback_tuning", 48, 24),
    (107, "voice_volume", 127, 110),
    (109, "distortion_amount", 127, 0),
    (111, "vca_env_amount", 127, 127),
    (112, "velocity_to_vca_env", 127, 0),
    (113, "vca_env_delay", 127, 0),
    (114, "vca_env_attack", 127, 0),
    (115, "vca_env_decay", 127, 0),
    (116, "vca_env_sustain", 127, 127),
    (117, "vca_env_release", 127, 10),
    (118, "vca_env_repeat", 1, 0),
    (122, "filter1_env_amount", 254, 127),
    (123, "velocity_to_filter1_env", 127, 0),
    (124, "filter1_env_delay", 127, 0),
    (125, "filter1_env_attack", 127, 0),
    (126, "filter1_env_decay", 127, 0),
    (127, "filter1_env_sustain", 127, 127),
    (128, "filter1_env_release", 127, 10),
    (129, "filter1_env_repeat", 1, 0),
    (166, "lfo1_frequency", 255, 0),
    (176, "lfo2_frequency", 255, 0),
    (186, "lfo3_frequency", 255, 0),
    (196, "lfo4_frequency", 255, 0),
    (209, "delay1_amount", 127, 0),
    (219, "delay2_amount", 127, 0),
    (229, "delay3_amount", 127, 0),
    (239, "delay4_amount", 127, 0),
    (246, "mod1_source", 51, 0),
    (247, "mod1_amount", 254, 127),
    (248, "mod1_destination", 142, 0),
    (318, "key_mode", 3, 2),
    (320, "arpeggiator_on_off", 1, 0),
    (331, "sequencer_on_off", 1, 0),
];

fn mod_slot_nrpn(slot: u8) -> Result<(u16, u16, u16), TargetError> {
    if slot >= MOD_SLOT_COUNT as u8 {
        return Err(TargetError::Message(format!(
            "mod slot {slot} out of range for pro2-v1"
        )));
    }
    let base = 246u16 + 4 * u16::from(slot);
    Ok((base, base + 1, base + 2))
}

pub struct Pro2V1 {
    channel: MidiChannel,
}

impl Pro2V1 {
    pub fn new(channel: MidiChannel) -> Self {
        Self { channel }
    }

    fn lookup(semantic: &str) -> Result<(u16, u16), TargetError> {
        MAPPING_ROWS
            .iter()
            .find(|(_, name, _, _)| *name == semantic)
            .map(|(nrpn, _, _, neutral)| (*nrpn, *neutral))
            .ok_or_else(|| TargetError::Message(format!("missing mapping for {semantic}")))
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

    fn nrpn_neutral(
        &self,
        midi: &mut dyn MidiTransport,
        semantic: &str,
    ) -> Result<(), TargetError> {
        let (parameter, neutral) = Self::lookup(semantic)?;
        send_nrpn(midi, self.channel, parameter, neutral)
    }

    fn set_lfo_modulation(
        &mut self,
        midi: &mut dyn MidiTransport,
        lfo: crate::domain::LfoId,
        destination: LfoDestination,
        amount: UnitInterval,
    ) -> Result<(), TargetError> {
        let lfo_index = lfo.get();
        if !(1..=4).contains(&lfo_index) {
            return Err(TargetError::Message(format!(
                "pro2-v1 has no LFO {lfo_index}"
            )));
        }
        let slot = lfo_index - 1;
        let (source_nrpn, amount_nrpn, destination_nrpn) = mod_slot_nrpn(slot)?;
        let source = MOD_SOURCE_LFO1 + u16::from(slot);
        let destination_value = match destination {
            LfoDestination::OscillatorFrequency {
                oscillator: OscillatorId::One,
            } => MOD_DEST_OSC1_FREQ,
            LfoDestination::FilterCutoff => MOD_DEST_F1_CUTOFF,
            LfoDestination::Off | LfoDestination::Pitch | LfoDestination::PulseWidth => {
                return Err(TargetError::UnsupportedParameter("legacy LFO destination"));
            }
            LfoDestination::OscillatorFrequency { .. } => {
                return Err(TargetError::UnsupportedParameter(
                    "pro2-v1 modulation supports osc 1 frequency and filter 1 cutoff only",
                ));
            }
        };
        let amount_raw = (127.0 + f64::from(amount.get()) * 127.0)
            .round()
            .clamp(127.0, 254.0) as u16;
        send_nrpn(midi, self.channel, source_nrpn, source)?;
        send_nrpn(midi, self.channel, amount_nrpn, amount_raw)?;
        send_nrpn(midi, self.channel, destination_nrpn, destination_value)?;
        Ok(())
    }

    fn zero_mod_matrix(&self, midi: &mut dyn MidiTransport) -> Result<(), TargetError> {
        for slot in 0..MOD_SLOT_COUNT {
            let (_, amount_nrpn, _) = mod_slot_nrpn(slot as u8)?;
            send_nrpn(midi, self.channel, amount_nrpn, 127)?;
        }
        Ok(())
    }
}

pub fn descriptor() -> TargetDescriptor {
    TargetDescriptor {
        id: TARGET_ID.to_string(),
        revision: TARGET_REVISION.to_string(),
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
        min_midi_note: MidiNote::try_new(0).expect("0 is valid"),
        max_midi_note: MidiNote::try_new(127).expect("127 is valid"),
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
        supports_drive: true,
        has_resonant_filter: true,
        filter_topologies: vec![
            FilterTopology::LowPass4Pole,
            FilterTopology::StateVariable2Pole,
        ],
        has_filter2: true,
        slop_scope: Some(SlopScope::PerOscillator),
        supports_level_nonlinearity: false,
        supports_oscillator_mix: false,
        supported_voice_counts: Vec::new(),
        preferred_capture_oscillator: Some(OscillatorId::One),
        recommended_settle: DurationSecs::try_new(0.750).expect("0.750 is valid"),
    }
}

fn shape_for(waveform: OscillatorWaveform) -> u16 {
    match waveform {
        OscillatorWaveform::Saw => SHAPE_SAW,
        OscillatorWaveform::Triangle => SHAPE_TRIANGLE,
        OscillatorWaveform::Pulse => SHAPE_PULSE,
        OscillatorWaveform::Noise => SHAPE_WHITE_NOISE,
    }
}

fn unit_to_u14(normalized: UnitInterval, max: u16) -> u16 {
    (f64::from(normalized.get()) * f64::from(max))
        .round()
        .clamp(0.0, f64::from(max)) as u16
}

fn bipolar_to_u14(bipolar: crate::domain::BipolarUnit, span: u16, center: u16) -> u16 {
    let half = f64::from(span) / 2.0;
    (f64::from(center) + f64::from(bipolar.get()) * half)
        .round()
        .clamp(0.0, f64::from(span)) as u16
}

fn tune_to_u14(semitones: i16) -> u16 {
    (60i32 + i32::from(semitones)).clamp(0, 120) as u16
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
        return Err(TargetError::Message(format!(
            "unit manufacturer id {:#04x} is not DSI/Sequential ({:#04x})",
            bytes[5], DSI_MANUFACTURER_ID
        )));
    }
    if bytes[6] != PRO2_FAMILY_LSB || bytes[7] != PRO2_FAMILY_MSB {
        return Err(TargetError::Message(format!(
            "unit family {:#04x} {:#04x} is not a Pro-2 ({:#04x} {:#04x})",
            bytes[7], bytes[6], PRO2_FAMILY_MSB, PRO2_FAMILY_LSB
        )));
    }
    let version = bytes[10];
    let major = version & 0x0F;
    let minor = (version >> 4) & 0x07;
    Ok(format!("Pro-2 OS {major}.{minor}"))
}

impl SynthTarget for Pro2V1 {
    fn descriptor(&self) -> TargetDescriptor {
        descriptor()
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
        vec![
            OperatorSetupStep {
                id: "midi_param_receive_nrpn".to_string(),
                title: "Global: MIDI Param Receive = NRPN (or All); MIDI channel fixed".to_string(),
                instructions: format!(
                    "Set Global MIDI Param Receive to NRPN or All, and MIDI Channel to {}.",
                    self.channel.get()
                ),
            },
            OperatorSetupStep {
                id: "sysex_enable".to_string(),
                title: "Global: MIDI SysEx Enable = On".to_string(),
                instructions: "Required for the device identity probe.".to_string(),
            },
            OperatorSetupStep {
                id: "master_tune_centered".to_string(),
                title: "Global: Master Coarse Tune and Fine Tune centered".to_string(),
                instructions: String::new(),
            },
            OperatorSetupStep {
                id: "tuning_12tet".to_string(),
                title: "Tuning table = 12-Tone Equal Temperament".to_string(),
                instructions: "OS 1.4 alternate tunings invalidate pitch capture if left active."
                    .to_string(),
            },
            OperatorSetupStep {
                id: "wheels_centered".to_string(),
                title: "Pitch wheel centered; mod wheel zero".to_string(),
                instructions: String::new(),
            },
            OperatorSetupStep {
                id: "master_volume_and_gain".to_string(),
                title: "Front-panel master volume, cabling, and interface gain fixed".to_string(),
                instructions: "Do not change cabling or gain mid-profile.".to_string(),
            },
            OperatorSetupStep {
                id: "warm_up".to_string(),
                title: "Warm up the unit for at least 20 minutes".to_string(),
                instructions: String::new(),
            },
        ]
    }

    fn reset(&mut self, midi: &mut dyn MidiTransport) -> Result<(), TargetError> {
        send_cc(midi, self.channel, ALL_NOTES_OFF_CC, 0)?;
        send_cc(midi, self.channel, DAMPER_CC, 0)?;

        self.nrpn_neutral(midi, "osc1_pitch")?;
        self.nrpn_neutral(midi, "osc1_fine_tune")?;
        self.nrpn_neutral(midi, "osc1_level")?;
        self.nrpn_neutral(midi, "osc1_shape")?;
        self.nrpn_neutral(midi, "osc1_shape_mod")?;
        self.nrpn_neutral(midi, "osc1_fm")?;
        self.nrpn_neutral(midi, "osc1_am")?;
        self.nrpn_neutral(midi, "osc1_slop")?;
        self.nrpn_neutral(midi, "osc1_glide_amount")?;
        self.nrpn_neutral(midi, "osc1_sync")?;
        self.nrpn_neutral(midi, "osc1_key_follow")?;
        self.nrpn_neutral(midi, "osc1_wave_reset")?;

        self.nrpn_neutral(midi, "osc2_level")?;
        self.nrpn_neutral(midi, "osc2_shape")?;
        self.nrpn_neutral(midi, "osc3_level")?;
        self.nrpn_neutral(midi, "osc4_level")?;
        self.nrpn_neutral(midi, "sub_osc_level")?;
        self.nrpn_neutral(midi, "glide_mode")?;
        self.nrpn_neutral(midi, "glide_on_off")?;

        self.nrpn_neutral(midi, "character_air")?;
        self.nrpn_neutral(midi, "character_girth")?;
        self.nrpn_neutral(midi, "character_hack")?;
        self.nrpn_neutral(midi, "character_decimate")?;
        self.nrpn_neutral(midi, "character_drive")?;

        self.nrpn_neutral(midi, "filter1_frequency")?;
        self.nrpn_neutral(midi, "filter1_resonance")?;
        self.nrpn_neutral(midi, "filter1_key_amount")?;
        self.nrpn_neutral(midi, "filter1_boost")?;
        self.nrpn_neutral(midi, "filter2_frequency")?;
        self.nrpn_neutral(midi, "filter2_resonance")?;
        self.nrpn_neutral(midi, "filter2_key_amount")?;
        self.nrpn_neutral(midi, "filter2_mode")?;
        self.nrpn_neutral(midi, "filter2_band_pass")?;
        self.nrpn_neutral(midi, "filter_selection")?;
        self.nrpn_neutral(midi, "filter_routing")?;
        self.nrpn_neutral(midi, "feedback_amount")?;
        self.nrpn_neutral(midi, "feedback_tuning")?;

        self.nrpn_neutral(midi, "voice_volume")?;
        self.nrpn_neutral(midi, "distortion_amount")?;

        self.nrpn_neutral(midi, "vca_env_amount")?;
        self.nrpn_neutral(midi, "velocity_to_vca_env")?;
        self.nrpn_neutral(midi, "vca_env_delay")?;
        self.nrpn_neutral(midi, "vca_env_attack")?;
        self.nrpn_neutral(midi, "vca_env_decay")?;
        self.nrpn_neutral(midi, "vca_env_sustain")?;
        self.nrpn_neutral(midi, "vca_env_release")?;
        self.nrpn_neutral(midi, "vca_env_repeat")?;
        self.nrpn_neutral(midi, "filter1_env_amount")?;
        self.nrpn_neutral(midi, "velocity_to_filter1_env")?;
        self.nrpn_neutral(midi, "filter1_env_delay")?;
        self.nrpn_neutral(midi, "filter1_env_repeat")?;

        self.nrpn_neutral(midi, "delay1_amount")?;
        self.nrpn_neutral(midi, "delay2_amount")?;
        self.nrpn_neutral(midi, "delay3_amount")?;
        self.nrpn_neutral(midi, "delay4_amount")?;

        self.nrpn_neutral(midi, "key_mode")?;
        self.nrpn_neutral(midi, "arpeggiator_on_off")?;
        self.nrpn_neutral(midi, "sequencer_on_off")?;

        self.zero_mod_matrix(midi)?;

        send_nrpn_reset(midi, self.channel)?;
        midi.flush()?;
        Ok(())
    }

    fn set_parameter(
        &mut self,
        midi: &mut dyn MidiTransport,
        setting: &ParameterSetting,
    ) -> Result<(), TargetError> {
        match setting {
            ParameterSetting::OscillatorWaveform {
                oscillator: OscillatorId::One,
                waveform,
            } => self.nrpn(midi, "osc1_shape", shape_for(*waveform)),
            ParameterSetting::OscillatorWaveform {
                oscillator: OscillatorId::Two,
                waveform,
            } => self.nrpn(midi, "osc2_shape", shape_for(*waveform)),
            ParameterSetting::OscillatorPulseWidth {
                oscillator: OscillatorId::One,
                normalized,
            } => self.nrpn(midi, "osc1_shape_mod", unit_to_u14(*normalized, 127)),
            ParameterSetting::OscillatorPulseWidth {
                oscillator: OscillatorId::Two,
                normalized,
            } => self.nrpn(midi, "osc2_shape_mod", unit_to_u14(*normalized, 127)),
            ParameterSetting::OscillatorLevel {
                oscillator: OscillatorId::One,
                normalized,
            } => self.nrpn(midi, "osc1_level", u16::from(unit_to_cc(*normalized))),
            ParameterSetting::OscillatorLevel {
                oscillator: OscillatorId::Two,
                normalized,
            } => self.nrpn(midi, "osc2_level", u16::from(unit_to_cc(*normalized))),
            ParameterSetting::OscillatorTuneSemitones {
                oscillator: OscillatorId::One,
                semitones,
            } => self.nrpn(midi, "osc1_pitch", tune_to_u14(*semitones)),
            ParameterSetting::OscillatorTuneSemitones {
                oscillator: OscillatorId::Two,
                semitones,
            } => self.nrpn(midi, "osc2_pitch", tune_to_u14(*semitones)),
            ParameterSetting::OscillatorFineTune {
                oscillator: OscillatorId::One,
                normalized,
            } => self.nrpn(midi, "osc1_fine_tune", bipolar_to_u14(*normalized, 100, 50)),
            ParameterSetting::OscillatorFineTune {
                oscillator: OscillatorId::Two,
                normalized,
            } => self.nrpn(midi, "osc2_fine_tune", bipolar_to_u14(*normalized, 100, 50)),
            ParameterSetting::OscillatorSlop {
                oscillator: OscillatorId::One,
                normalized,
            } => self.nrpn(midi, "osc1_slop", u16::from(unit_to_cc(*normalized))),
            ParameterSetting::OscillatorKeyboardTracking {
                oscillator: OscillatorId::One,
                enabled,
            } => self.nrpn(midi, "osc1_key_follow", u16::from(u8::from(*enabled))),
            ParameterSetting::OscillatorSyncEnabled(enabled) => {
                self.nrpn(midi, "osc1_sync", u16::from(u8::from(*enabled)))
            }
            ParameterSetting::FilterCutoffNormalized(normalized) => {
                self.nrpn(midi, "filter1_frequency", unit_to_u14(*normalized, 164))
            }
            ParameterSetting::FilterResonance(normalized) => self.nrpn(
                midi,
                "filter1_resonance",
                u16::from(unit_to_cc(*normalized)),
            ),
            ParameterSetting::FilterPoles(crate::domain::FilterPoles::Four) => Ok(()),
            ParameterSetting::FilterSelection(filter) => self.nrpn(
                midi,
                "filter_selection",
                match filter {
                    FilterId::One => 0,
                    FilterId::Two => 1,
                },
            ),
            ParameterSetting::Filter2CutoffNormalized(normalized) => self.nrpn(
                midi,
                "filter2_frequency",
                u16::from(unit_to_cc(*normalized)),
            ),
            ParameterSetting::Filter2Resonance(normalized) => self.nrpn(
                midi,
                "filter2_resonance",
                u16::from(unit_to_cc(*normalized)),
            ),
            ParameterSetting::Filter2Mode(normalized) => {
                self.nrpn(midi, "filter2_mode", u16::from(unit_to_cc(*normalized)))
            }
            ParameterSetting::Filter2BandPass(normalized) => self.nrpn(
                midi,
                "filter2_band_pass",
                u16::from(unit_to_cc(*normalized)),
            ),
            ParameterSetting::FilterEnvelopeAmount(amount) => self.nrpn(
                midi,
                "filter1_env_amount",
                bipolar_to_u14(*amount, 254, 127),
            ),
            ParameterSetting::AmplifierEnvelope(envelope) => {
                self.nrpn(midi, "vca_env_delay", 0)?;
                self.nrpn(
                    midi,
                    "vca_env_attack",
                    u16::from(unit_to_cc(envelope.attack)),
                )?;
                self.nrpn(midi, "vca_env_decay", u16::from(unit_to_cc(envelope.decay)))?;
                self.nrpn(
                    midi,
                    "vca_env_sustain",
                    u16::from(unit_to_cc(envelope.sustain)),
                )?;
                self.nrpn(
                    midi,
                    "vca_env_release",
                    u16::from(unit_to_cc(envelope.release)),
                )
            }
            ParameterSetting::FilterEnvelope(envelope) => {
                self.nrpn(
                    midi,
                    "filter1_env_attack",
                    u16::from(unit_to_cc(envelope.attack)),
                )?;
                self.nrpn(
                    midi,
                    "filter1_env_decay",
                    u16::from(unit_to_cc(envelope.decay)),
                )?;
                self.nrpn(
                    midi,
                    "filter1_env_sustain",
                    u16::from(unit_to_cc(envelope.sustain)),
                )?;
                self.nrpn(
                    midi,
                    "filter1_env_release",
                    u16::from(unit_to_cc(envelope.release)),
                )
            }
            ParameterSetting::DriveAmount(normalized) => {
                self.nrpn(midi, "character_drive", u16::from(unit_to_cc(*normalized)))
            }
            ParameterSetting::LfoDepth { .. } | ParameterSetting::LfoDestination { .. } => {
                Err(TargetError::UnsupportedParameter(
                    "legacy LFO setting; use LfoModulation with the current adapter",
                ))
            }
            ParameterSetting::LfoRate { lfo, normalized } => {
                let semantic = match lfo.get() {
                    1 => "lfo1_frequency",
                    2 => "lfo2_frequency",
                    3 => "lfo3_frequency",
                    4 => "lfo4_frequency",
                    other => {
                        return Err(TargetError::Message(format!("pro2-v1 has no LFO {other}")));
                    }
                };
                self.nrpn(midi, semantic, unit_to_u14(*normalized, 255))
            }
            ParameterSetting::LfoModulation {
                lfo,
                destination,
                amount,
            } => self.set_lfo_modulation(midi, *lfo, *destination, *amount),
            ParameterSetting::MasterLevel(normalized) => {
                self.nrpn(midi, "voice_volume", u16::from(unit_to_cc(*normalized)))
            }
            ParameterSetting::NoiseLevel(_)
            | ParameterSetting::OscillatorMix(_)
            | ParameterSetting::FilterPoles(crate::domain::FilterPoles::Two)
            | ParameterSetting::ProgramLevel(_)
            | ParameterSetting::OscillatorLowFrequencyMode { .. }
            | ParameterSetting::OscillatorSlop {
                oscillator: OscillatorId::Two,
                ..
            }
            | ParameterSetting::OscillatorKeyboardTracking {
                oscillator: OscillatorId::Two,
                ..
            }
            | ParameterSetting::UnisonEnabled(_)
            | ParameterSetting::VoiceDispersion(_) => Err(TargetError::UnsupportedParameter(
                "parameter is owned by reset() for pro2-v1",
            )),
        }
    }

    fn note_on(
        &mut self,
        midi: &mut dyn MidiTransport,
        note: MidiNote,
        velocity: MidiVelocity,
    ) -> Result<(), TargetError> {
        midi.send(&[note_on_status(self.channel), note.get(), velocity.get()])?;
        Ok(())
    }

    fn note_off(
        &mut self,
        midi: &mut dyn MidiTransport,
        note: MidiNote,
    ) -> Result<(), TargetError> {
        midi.send(&[note_off_status(self.channel), note.get(), 0])?;
        Ok(())
    }

    fn panic(&mut self, midi: &mut dyn MidiTransport) -> Result<(), TargetError> {
        send_cc(midi, self.channel, ALL_NOTES_OFF_CC, 0)?;
        send_cc(midi, self.channel, DAMPER_CC, 0)?;
        midi.flush()?;
        Ok(())
    }

    fn prepare_session(&mut self, midi: &mut dyn MidiTransport) -> Result<(), TargetError> {
        self.panic(midi)?;
        for note in 0u8..=127 {
            midi.send(&[note_off_status(self.channel), note, 0])?;
        }
        midi.flush()?;
        Ok(())
    }

    fn settle_policy(&self) -> SettlePolicy {
        SettlePolicy {
            reset_settle: DurationSecs::try_new(0.750).expect("0.750 is valid"),
            parameter_settle: DurationSecs::try_new(0.250).expect("0.250 is valid"),
        }
    }

    fn identity_probe_label(&self) -> Option<&'static str> {
        Some("device-inquiry")
    }

    fn verify_identity(
        &mut self,
        midi: &mut dyn MidiTransport,
        input: Option<&mut dyn MidiReceiver>,
    ) -> Result<String, TargetError> {
        let input = input.ok_or_else(|| {
            TargetError::Message(
                "pro2-v1 identity probe requires a MIDI input port (--midi-input-port)".to_string(),
            )
        })?;
        midi.send(&INQUIRY_REQUEST)?;
        midi.flush()?;
        let response = receive_sysex_message(input, INQUIRY_TIMEOUT)?
            .ok_or_else(|| TargetError::Message("no device inquiry response".to_string()))?;
        parse_inquiry_response(&response)
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        domain::{
            BipolarUnit, MidiChannel, MidiNote, MidiVelocity, OscillatorId, OscillatorWaveform,
            ParameterSetting, UnitInterval,
        },
        midi::{FakeMidiTransport, TranscriptTransport},
        protocols::{registered_protocol_ids, resolve_protocol},
        targets::{
            SynthTarget, TargetError,
            pro2_v1::{Pro2V1, descriptor, mapping_fingerprint, parse_inquiry_response},
        },
    };

    fn channel_1() -> MidiChannel {
        MidiChannel::try_new(1).unwrap()
    }

    fn contains_nrpn(sent: &[Vec<u8>], parameter: u16, value: u16) -> bool {
        let msb_p = ((parameter >> 7) & 0x7F) as u8;
        let lsb_p = (parameter & 0x7F) as u8;
        let msb_v = ((value >> 7) & 0x7F) as u8;
        let lsb_v = (value & 0x7F) as u8;
        let select = [vec![0xB0, 99, msb_p], vec![0xB0, 98, lsb_p]];
        let write = [vec![0xB0, 6, msb_v], vec![0xB0, 38, lsb_v]];
        sent.windows(4).any(|window| {
            window[0] == select[0]
                && window[1] == select[1]
                && window[2] == write[0]
                && window[3] == write[1]
        })
    }

    #[test]
    fn descriptor_and_fingerprint_are_stable() {
        let descriptor = descriptor();
        assert_eq!(descriptor.id, "pro2-v1");
        assert_eq!(descriptor.revision, "pro2-v1");
        assert_eq!(descriptor.adapter_revision, "2");
        assert_eq!(descriptor.mapping_fingerprint, mapping_fingerprint());
        assert_eq!(mapping_fingerprint().len(), 64);
    }

    #[test]
    fn every_registered_protocol_case_uses_supported_parameters() {
        let capabilities = crate::targets::pro2_v1::capabilities();
        for protocol_id in registered_protocol_ids() {
            let protocol = resolve_protocol(protocol_id).unwrap();
            if protocol.validate_target(&capabilities).is_err() {
                continue;
            }
            let mut config = protocol.default_config("pro2-v1").unwrap();
            config.capture_oscillator = OscillatorId::One;
            let cases = protocol
                .build_cases_for_target(&config, &capabilities)
                .unwrap();
            for case in cases {
                let mut target = Pro2V1::new(channel_1());
                let mut midi = FakeMidiTransport::default();
                for setting in &case.settings {
                    target
                        .set_parameter(&mut midi, setting)
                        .unwrap_or_else(|error| panic!("{protocol_id} case {}: {error}", case.id));
                }
            }
        }
    }

    #[test]
    fn reset_emits_documented_capture_state() {
        let mut target = Pro2V1::new(channel_1());
        let mut midi = FakeMidiTransport::default();
        target.reset(&mut midi).unwrap();
        let sent = midi.sent.clone();

        assert_eq!(sent[0], vec![0xB0, 123, 0]);
        assert_eq!(sent[1], vec![0xB0, 64, 0]);

        assert!(contains_nrpn(&sent, 2, 127), "osc1 level nominal");
        assert!(contains_nrpn(&sent, 20, 0), "osc2 level silent");
        assert!(contains_nrpn(&sent, 38, 0), "osc3 level silent");
        assert!(contains_nrpn(&sent, 56, 0), "osc4 level silent");
        assert!(contains_nrpn(&sent, 72, 0), "sub level silent");
        assert!(contains_nrpn(&sent, 9, 0), "osc1 slop off");
        assert!(contains_nrpn(&sent, 74, 0), "glide off");
        assert!(contains_nrpn(&sent, 11, 0), "osc1 sync off");
        assert!(contains_nrpn(&sent, 80, 0), "character air off");
        assert!(contains_nrpn(&sent, 84, 0), "character drive off");
        assert!(contains_nrpn(&sent, 105, 127), "feedback amount zero");
        assert!(contains_nrpn(&sent, 109, 0), "distortion off");
        assert!(contains_nrpn(&sent, 209, 0), "delay1 amount zero");
        assert!(contains_nrpn(&sent, 320, 0), "arpeggiator off");
        assert!(contains_nrpn(&sent, 331, 0), "sequencer off");
        assert!(contains_nrpn(&sent, 318, 2), "key mode last note");
        assert!(contains_nrpn(&sent, 99, 0), "filter selection f1 only");
        assert!(contains_nrpn(&sent, 90, 164), "filter1 frequency maximum");
        assert!(contains_nrpn(&sent, 91, 0), "filter1 resonance zero");
        assert!(contains_nrpn(&sent, 92, 0), "filter1 key amount zero");
        assert!(contains_nrpn(&sent, 114, 0), "vca attack instant");
        assert!(contains_nrpn(&sent, 113, 0), "vca delay zero");
        assert!(contains_nrpn(&sent, 116, 127), "vca sustain full");
        assert!(contains_nrpn(&sent, 117, 10), "vca release short");
        assert!(contains_nrpn(&sent, 112, 0), "velocity to vca off");
        assert!(
            contains_nrpn(&sent, 122, 127),
            "filter1 env amount centered"
        );
        assert!(contains_nrpn(&sent, 123, 0), "filter1 env velocity off");
        assert!(contains_nrpn(&sent, 124, 0), "filter1 env delay zero");
        assert!(contains_nrpn(&sent, 129, 0), "filter1 env repeat off");
        assert!(contains_nrpn(&sent, 107, 110), "voice volume fixed");

        assert_eq!(sent[sent.len() - 2], vec![0xB0, 101, 127]);
        assert_eq!(sent[sent.len() - 1], vec![0xB0, 100, 127]);
    }

    #[test]
    fn reset_flushes_transport() {
        let mut target = Pro2V1::new(channel_1());
        let mut midi = TranscriptTransport::new(FakeMidiTransport::default());
        target.reset(&mut midi).unwrap();
        let (inner, entries) = midi.into_inner();
        assert_eq!(inner.flushed, 1);
        assert!(entries.len() > 100);
    }

    #[test]
    fn waveform_selection_maps_to_shape_nrpn() {
        let mut target = Pro2V1::new(channel_1());
        for (waveform, shape) in [
            (OscillatorWaveform::Saw, 1u16),
            (OscillatorWaveform::Pulse, 3),
            (OscillatorWaveform::Triangle, 4),
        ] {
            let mut midi = FakeMidiTransport::default();
            target
                .set_parameter(
                    &mut midi,
                    &ParameterSetting::OscillatorWaveform {
                        oscillator: OscillatorId::One,
                        waveform,
                    },
                )
                .unwrap();
            assert!(contains_nrpn(&midi.sent, 3, shape));
        }
    }

    #[test]
    fn osc2_waveform_selection_uses_osc2_shape_nrpn() {
        let mut target = Pro2V1::new(channel_1());
        let mut midi = FakeMidiTransport::default();
        target
            .set_parameter(
                &mut midi,
                &ParameterSetting::OscillatorWaveform {
                    oscillator: OscillatorId::Two,
                    waveform: OscillatorWaveform::Saw,
                },
            )
            .unwrap();
        assert!(contains_nrpn(&midi.sent, 21, 1));
    }

    #[test]
    fn pulse_width_maps_to_shape_mod_nrpn() {
        let mut target = Pro2V1::new(channel_1());
        let mut midi = FakeMidiTransport::default();
        target
            .set_parameter(
                &mut midi,
                &ParameterSetting::OscillatorPulseWidth {
                    oscillator: OscillatorId::One,
                    normalized: UnitInterval::try_new(0.5).unwrap(),
                },
            )
            .unwrap();
        assert!(contains_nrpn(&midi.sent, 4, 64));
    }

    #[test]
    fn reset_owned_parameters_are_rejected() {
        let mut target = Pro2V1::new(channel_1());
        let mut midi = FakeMidiTransport::default();
        for setting in [
            ParameterSetting::NoiseLevel(UnitInterval::try_new(0.5).unwrap()),
            ParameterSetting::OscillatorLowFrequencyMode {
                oscillator: OscillatorId::One,
                enabled: true,
            },
            ParameterSetting::UnisonEnabled(true),
            ParameterSetting::VoiceDispersion(UnitInterval::try_new(0.5).unwrap()),
            ParameterSetting::OscillatorSlop {
                oscillator: OscillatorId::Two,
                normalized: UnitInterval::try_new(0.5).unwrap(),
            },
            ParameterSetting::OscillatorKeyboardTracking {
                oscillator: OscillatorId::Two,
                enabled: true,
            },
        ] {
            let err = target.set_parameter(&mut midi, &setting).unwrap_err();
            assert!(matches!(err, TargetError::UnsupportedParameter(_)));
        }
        assert!(midi.sent.is_empty());
    }

    #[test]
    fn phase_two_settings_map_to_nrpn() {
        let mut target = Pro2V1::new(channel_1());
        let mut midi = FakeMidiTransport::default();

        target
            .set_parameter(
                &mut midi,
                &ParameterSetting::OscillatorFineTune {
                    oscillator: OscillatorId::One,
                    normalized: BipolarUnit::try_new(1.0).unwrap(),
                },
            )
            .unwrap();
        assert!(contains_nrpn(&midi.sent, 1, 100));

        target
            .set_parameter(
                &mut midi,
                &ParameterSetting::FilterCutoffNormalized(UnitInterval::try_new(1.0).unwrap()),
            )
            .unwrap();
        assert!(contains_nrpn(&midi.sent, 90, 164));

        target
            .set_parameter(
                &mut midi,
                &ParameterSetting::DriveAmount(UnitInterval::try_new(1.0).unwrap()),
            )
            .unwrap();
        assert!(contains_nrpn(&midi.sent, 84, 127));

        target
            .set_parameter(
                &mut midi,
                &ParameterSetting::OscillatorWaveform {
                    oscillator: OscillatorId::One,
                    waveform: OscillatorWaveform::Noise,
                },
            )
            .unwrap();
        assert!(contains_nrpn(&midi.sent, 3, 31));

        target
            .set_parameter(
                &mut midi,
                &ParameterSetting::LfoRate {
                    lfo: crate::domain::LfoId::try_new(1).unwrap(),
                    normalized: UnitInterval::try_new(1.0).unwrap(),
                },
            )
            .unwrap();
        assert!(contains_nrpn(&midi.sent, 166, 255));

        target
            .set_parameter(
                &mut midi,
                &ParameterSetting::LfoModulation {
                    lfo: crate::domain::LfoId::try_new(2).unwrap(),
                    destination: crate::domain::LfoDestination::FilterCutoff,
                    amount: UnitInterval::try_new(1.0).unwrap(),
                },
            )
            .unwrap();
        assert!(contains_nrpn(&midi.sent, 250, 6));
        assert!(contains_nrpn(&midi.sent, 251, 254));
        assert!(contains_nrpn(&midi.sent, 252, 31));
    }

    #[test]
    fn reset_zeroes_mod_matrix_amounts() {
        let mut target = Pro2V1::new(channel_1());
        let mut midi = FakeMidiTransport::default();
        target.reset(&mut midi).unwrap();
        for slot in 0..16u16 {
            assert!(
                contains_nrpn(&midi.sent, 247 + 4 * slot, 127),
                "mod slot {slot} amount not zeroed"
            );
        }
    }

    #[test]
    fn panic_sends_all_notes_off_and_damper_release() {
        let mut target = Pro2V1::new(channel_1());
        let mut midi = FakeMidiTransport::default();
        target.panic(&mut midi).unwrap();
        assert_eq!(midi.sent, vec![vec![0xB0, 123, 0], vec![0xB0, 64, 0]]);
    }

    #[test]
    fn note_on_off_use_channel_voice_messages() {
        let mut target = Pro2V1::new(MidiChannel::try_new(16).unwrap());
        let mut midi = FakeMidiTransport::default();
        target
            .note_on(
                &mut midi,
                MidiNote::try_new(60).unwrap(),
                MidiVelocity::try_new(100).unwrap(),
            )
            .unwrap();
        target
            .note_off(&mut midi, MidiNote::try_new(60).unwrap())
            .unwrap();
        assert_eq!(midi.sent, vec![vec![0x9F, 60, 100], vec![0x8F, 60, 0]]);
    }

    #[test]
    fn operator_steps_cover_capture_preconditions() {
        let target = Pro2V1::new(channel_1());
        let ids: Vec<String> = target
            .operator_setup_steps()
            .into_iter()
            .map(|step| step.id)
            .collect();
        assert_eq!(
            ids,
            vec![
                "midi_param_receive_nrpn",
                "sysex_enable",
                "master_tune_centered",
                "tuning_12tet",
                "wheels_centered",
                "master_volume_and_gain",
                "warm_up",
            ]
        );
    }

    #[test]
    fn identity_probe_requires_input_transport() {
        let mut target = Pro2V1::new(channel_1());
        let mut midi = FakeMidiTransport::default();
        assert_eq!(target.identity_probe_label(), Some("device-inquiry"));
        let err = target.verify_identity(&mut midi, None).unwrap_err();
        assert!(err.to_string().contains("MIDI input port"));
    }

    #[test]
    fn identity_probe_accepts_pro2_inquiry_response() {
        let mut target = Pro2V1::new(channel_1());
        let mut midi = FakeMidiTransport::default();
        let mut input = FakeMidiTransport::default();
        input.responses.push_back(vec![
            0xF0, 0x7E, 0x00, 0x06, 0x02, 0x01, 0x2C, 0x01, 0x00, 0x00, 0x41, 0xF7,
        ]);
        let detail = target.verify_identity(&mut midi, Some(&mut input)).unwrap();
        assert_eq!(detail, "Pro-2 OS 1.4");
        assert_eq!(midi.sent, vec![vec![0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7]]);
    }

    #[test]
    fn identity_probe_rejects_other_units_and_timeouts() {
        let mut target = Pro2V1::new(channel_1());

        let mut midi = FakeMidiTransport::default();
        let mut wrong_family = FakeMidiTransport::default();
        wrong_family.responses.push_back(vec![
            0xF0, 0x7E, 0x00, 0x06, 0x02, 0x01, 0x25, 0x01, 0x00, 0x00, 0x10, 0xF7,
        ]);
        let err = target
            .verify_identity(&mut midi, Some(&mut wrong_family))
            .unwrap_err();
        assert!(err.to_string().contains("not a Pro-2"));

        let mut silent_midi = FakeMidiTransport::default();
        let mut silent_input = FakeMidiTransport::default();
        let err = target
            .verify_identity(&mut silent_midi, Some(&mut silent_input))
            .unwrap_err();
        assert!(err.to_string().contains("no device inquiry response"));
    }

    #[test]
    fn parse_inquiry_response_validates_shape() {
        assert!(parse_inquiry_response(&[0xF0, 0x7E, 0x00, 0x06, 0x01, 0xF7]).is_err());
        assert!(
            parse_inquiry_response(&[
                0xF0, 0x7E, 0x00, 0x06, 0x02, 0x41, 0x2C, 0x01, 0x00, 0x00, 0x44, 0xF7
            ])
            .is_err()
        );
        let ok = parse_inquiry_response(&[
            0xF0, 0x7E, 0x0F, 0x06, 0x02, 0x01, 0x2C, 0x01, 0x00, 0x00, 0x41, 0xF7,
        ])
        .unwrap();
        assert_eq!(ok, "Pro-2 OS 1.4");
    }
}
