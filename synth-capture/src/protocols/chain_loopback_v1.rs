use crate::{
    domain::{
        CaptureCase, CaseKind, CaseTags, DurationSecs, MidiNote, NoteStimulus, OscillatorWaveform,
        ParameterSetting, ScientificRole,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config,
    },
};

pub const CHAIN_LOOPBACK_V1_ID: &str = "chain-loopback-v1";
pub const CHAIN_LOOPBACK_V1_REVISION: &str = "chain-loopback-v1";

const LATENCY_NOTES: [u8; 3] = [48, 64, 80];
const LATENCY_CAPTURE_SECS: f64 = 0.5;

#[derive(Clone, Debug, Default)]
pub struct ChainLoopbackV1;

impl CaptureProtocol for ChainLoopbackV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: CHAIN_LOOPBACK_V1_ID.to_string(),
            revision: CHAIN_LOOPBACK_V1_REVISION.to_string(),
        }
    }

    fn default_config(&self, target_revision: &str) -> Result<ProtocolConfig, ProtocolError> {
        let mut config = base_config(CHAIN_LOOPBACK_V1_REVISION, target_revision)?;
        config.capture_order_seed = "analog-osc-chain-loopback-v1".to_string();
        Ok(config)
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.supports_silence {
            return Err(ProtocolError::MissingCapability("silence capture"));
        }
        if !capabilities.waveforms.contains(&OscillatorWaveform::Saw) {
            return Err(ProtocolError::MissingCapability("saw waveform"));
        }
        Ok(())
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        let mut cases = vec![CaptureCase {
            id: format!("{CHAIN_LOOPBACK_V1_REVISION}/silence"),
            kind: CaseKind::Silence,
            settings: Vec::new(),
            stimulus: None,
            settle: config.settle,
            attack_discard: DurationSecs::try_new(0.0)?,
            capture: config.silence_duration,
            release_capture: DurationSecs::default(),
            note_off_offset: None,
            rms_floor_dbfs: None,
            peak_floor_dbfs: None,
            post_note: DurationSecs::try_new(0.0)?,
            expected_fundamental_hz: None,
            permitted_pitch_error_cents: config.permitted_pitch_error_cents,
            role: ScientificRole::NoiseFloor,
            tags: CaseTags {
                waveform: None,
                note: None,
                pulse_width: None,
                oscillator: None,
                protocol_revision: CHAIN_LOOPBACK_V1_REVISION.to_string(),
                target_revision: config.target_revision.clone(),
                ..Default::default()
            },
        }];

        for note_number in LATENCY_NOTES {
            let note = MidiNote::try_new(note_number)?;
            cases.push(CaptureCase {
                id: format!("{CHAIN_LOOPBACK_V1_REVISION}/latency/midi-{note_number:03}"),
                kind: CaseKind::Stimulated,
                settings: vec![ParameterSetting::OscillatorWaveform {
                    oscillator: config.capture_oscillator,
                    waveform: OscillatorWaveform::Saw,
                }],
                stimulus: Some(NoteStimulus {
                    note,
                    velocity: config.velocity,
                }),
                settle: DurationSecs::try_new(0.0)?,
                attack_discard: DurationSecs::try_new(0.0)?,
                capture: DurationSecs::try_new(LATENCY_CAPTURE_SECS)?,
                release_capture: DurationSecs::default(),
                note_off_offset: None,
                rms_floor_dbfs: None,
                peak_floor_dbfs: None,
                post_note: config.post_note,
                expected_fundamental_hz: None,
                permitted_pitch_error_cents: config.permitted_pitch_error_cents,
                role: ScientificRole::Training,
                tags: CaseTags {
                    waveform: Some(OscillatorWaveform::Saw),
                    note: Some(note),
                    pulse_width: None,
                    oscillator: Some(config.capture_oscillator),
                    protocol_revision: CHAIN_LOOPBACK_V1_REVISION.to_string(),
                    target_revision: config.target_revision.clone(),
                    ..Default::default()
                },
            });
        }
        Ok(cases)
    }
}

fn external_case(
    config: &ProtocolConfig,
    slug: &str,
    seconds: f64,
    rms_floor_dbfs: Option<f32>,
    peak_floor_dbfs: Option<f32>,
    tags: CaseTags,
) -> Result<CaptureCase, ProtocolError> {
    Ok(CaptureCase {
        id: format!("{CHAIN_LOOPBACK_V1_ID}/{slug}"),
        kind: CaseKind::Stimulated,
        settings: Vec::new(),
        stimulus: None,
        settle: config.settle,
        attack_discard: DurationSecs::try_new(0.0)?,
        capture: DurationSecs::try_new(seconds)?,
        post_note: DurationSecs::try_new(0.0)?,
        expected_fundamental_hz: None,
        permitted_pitch_error_cents: config.permitted_pitch_error_cents,
        role: ScientificRole::Training,
        tags,
        release_capture: DurationSecs::default(),
        note_off_offset: None,
        rms_floor_dbfs,
        peak_floor_dbfs,
    })
}

pub(crate) fn external_cases(config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
    let tags = CaseTags {
        protocol_revision: CHAIN_LOOPBACK_V1_REVISION.to_string(),
        target_revision: config.target_revision.clone(),
        ..Default::default()
    };
    Ok(vec![
        external_case(config, "impulse", 2.0, None, Some(-40.0), tags.clone())?,
        external_case(
            config,
            "log-sweep-20hz-40khz-10s",
            12.0,
            Some(-70.0),
            None,
            tags,
        )?,
    ])
}

#[cfg(test)]
mod tests {
    use crate::protocols::{CaptureProtocol, chain_loopback_v1::ChainLoopbackV1};

    #[test]
    fn builds_silence_and_latency_cases() {
        let protocol = ChainLoopbackV1;
        let config = protocol.default_config("pro2-v1").unwrap();
        let cases = protocol.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 4);
        assert_eq!(cases[0].id, "chain-loopback-v1/silence");
        assert_eq!(cases[1].id, "chain-loopback-v1/latency/midi-048");
        for case in &cases[1..] {
            assert_eq!(case.settle.get(), 0.0);
            assert_eq!(case.attack_discard.get(), 0.0);
        }
    }
}
