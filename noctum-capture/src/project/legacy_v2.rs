//! Serialization views for immutable projects written by the original Tier A capture code.
//! Keep field order and named LFO IDs stable: both are part of its SHA-256 material.

use serde::{Serialize, Serializer, ser::SerializeStructVariant};

use crate::{
    audio::stimulus::AudioOutputRoute,
    domain::{
        CaptureCase, CaseKind, CaseTags, DurationSecs, FrequencyHz, LfoId, MidiNote, NoteStimulus,
        OscillatorId, OscillatorWaveform, ParameterSetting, PitchErrorCents, ScientificRole,
        UnitInterval,
    },
    project::{ProjectDocument, ProjectError, case_fingerprint_bytes, sha256_bytes},
    protocols::{ProtocolConfig, ProtocolDescriptor},
    targets::TargetDescriptor,
};

pub(super) fn scientific_fingerprint(document: &ProjectDocument) -> Result<String, ProjectError> {
    #[derive(Serialize)]
    struct Material<'a> {
        schema_id: &'a str,
        target: &'a TargetDescriptor,
        protocol: &'a ProtocolDescriptor,
        protocol_config: ConfigV2<'a>,
        cases: Vec<CaseV2<'a>>,
        midi_port: &'a str,
        audio_device: &'a str,
        input_channel: u32,
        target_version_and_unit: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        stimulus_output: Option<&'a AudioOutputRoute>,
    }
    let material = Material {
        schema_id: &document.schema_id,
        target: &document.target,
        protocol: &document.protocol,
        protocol_config: ConfigV2::from(&document.protocol_config),
        cases: document.cases.iter().map(CaseV2::from).collect(),
        midi_port: &document.midi_port,
        audio_device: &document.audio_device,
        input_channel: document.input_channel,
        target_version_and_unit: &document.plugin_version,
        stimulus_output: document.stimulus_output.as_ref(),
    };
    Ok(sha256_bytes(&serde_json::to_vec(&material)?))
}

pub(super) fn case_fingerprint(case: &CaptureCase) -> Result<String, ProjectError> {
    // v2's case material predates peak-floor fingerprinting and used named LFO IDs.
    let mut legacy = case.clone();
    legacy.peak_floor_dbfs = None;
    let bytes = case_fingerprint_bytes(&legacy)?;
    let mut material = String::from_utf8(bytes).expect("JSON is UTF-8");
    for (number, name) in [(1, "one"), (2, "two"), (3, "three"), (4, "four")] {
        material = material.replace(
            &format!("\"lfo\":{number},"),
            &format!("\"lfo\":\"{name}\","),
        );
    }
    Ok(sha256_bytes(material.as_bytes()))
}

#[derive(Serialize)]
struct ConfigV2<'a> {
    capture_order_seed: &'a str,
    target_revision: &'a str,
    sample_rate: crate::domain::SampleRateHz,
    midi_channel: crate::domain::MidiChannel,
    velocity: crate::domain::MidiVelocity,
    settle: DurationSecs,
    attack_discard: DurationSecs,
    stimulated_capture: DurationSecs,
    post_note: DurationSecs,
    silence_duration: DurationSecs,
    permitted_pitch_error_cents: PitchErrorCents,
    pulse_width: UnitInterval,
    oscillator: OscillatorId,
}

impl<'a> From<&'a ProtocolConfig> for ConfigV2<'a> {
    fn from(config: &'a ProtocolConfig) -> Self {
        Self {
            capture_order_seed: &config.capture_order_seed,
            target_revision: &config.target_revision,
            sample_rate: config.sample_rate,
            midi_channel: config.midi_channel,
            velocity: config.velocity,
            settle: config.settle,
            attack_discard: config.attack_discard,
            stimulated_capture: config.stimulated_capture,
            post_note: config.post_note,
            silence_duration: config.silence_duration,
            permitted_pitch_error_cents: config.permitted_pitch_error_cents,
            pulse_width: config.pulse_width,
            oscillator: config.capture_oscillator,
        }
    }
}

#[derive(Serialize)]
struct CaseV2<'a> {
    id: &'a str,
    kind: CaseKind,
    settings: Vec<SettingV2<'a>>,
    stimulus: &'a Option<NoteStimulus>,
    settle: DurationSecs,
    attack_discard: DurationSecs,
    capture: DurationSecs,
    post_note: DurationSecs,
    expected_fundamental_hz: Option<FrequencyHz>,
    permitted_pitch_error_cents: PitchErrorCents,
    role: ScientificRole,
    tags: TagsV2<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note_off_offset: Option<DurationSecs>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rms_floor_dbfs: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    peak_floor_dbfs: Option<f32>,
}

impl<'a> From<&'a CaptureCase> for CaseV2<'a> {
    fn from(case: &'a CaptureCase) -> Self {
        Self {
            id: &case.id,
            kind: case.kind,
            settings: case.settings.iter().map(SettingV2).collect(),
            stimulus: &case.stimulus,
            settle: case.settle,
            attack_discard: case.attack_discard,
            capture: case.capture,
            post_note: case.post_note,
            expected_fundamental_hz: case.expected_fundamental_hz,
            permitted_pitch_error_cents: case.permitted_pitch_error_cents,
            role: case.role,
            tags: TagsV2::from(&case.tags),
            note_off_offset: case.note_off_offset,
            rms_floor_dbfs: case.rms_floor_dbfs,
            peak_floor_dbfs: case.peak_floor_dbfs,
        }
    }
}

#[derive(Serialize)]
struct TagsV2<'a> {
    waveform: Option<OscillatorWaveform>,
    note: Option<MidiNote>,
    pulse_width: Option<UnitInterval>,
    oscillator: Option<OscillatorId>,
    protocol_revision: &'a str,
    target_revision: &'a str,
}

impl<'a> From<&'a CaseTags> for TagsV2<'a> {
    fn from(tags: &'a CaseTags) -> Self {
        Self {
            waveform: tags.waveform,
            note: tags.note,
            pulse_width: tags.pulse_width,
            oscillator: tags.oscillator,
            protocol_revision: &tags.protocol_revision,
            target_revision: &tags.target_revision,
        }
    }
}

struct SettingV2<'a>(&'a ParameterSetting);

impl Serialize for SettingV2<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (name, lfo, normalized) = match self.0 {
            ParameterSetting::LfoRate { lfo, normalized } => ("lfo_rate", *lfo, normalized),
            ParameterSetting::LfoDepth { lfo, normalized } => ("lfo_depth", *lfo, normalized),
            ParameterSetting::LfoDestination { lfo, destination } => {
                let mut value = serializer.serialize_struct_variant(
                    "ParameterSetting",
                    0,
                    "lfo_destination",
                    2,
                )?;
                value.serialize_field("lfo", &lfo_name(*lfo))?;
                value.serialize_field("destination", destination)?;
                return value.end();
            }
            other => return other.serialize(serializer),
        };
        let mut value = serializer.serialize_struct_variant("ParameterSetting", 0, name, 2)?;
        value.serialize_field("lfo", &lfo_name(lfo))?;
        value.serialize_field("normalized", normalized)?;
        value.end()
    }
}

fn lfo_name(lfo: LfoId) -> &'static str {
    match lfo.get() {
        1 => "one",
        2 => "two",
        3 => "three",
        4 => "four",
        _ => "unsupported",
    }
}
