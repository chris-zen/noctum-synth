use crate::{
    domain::{
        CaptureCase, CaseKind, CaseTags, DurationSecs, MidiNote, NoteStimulus, OscillatorWaveform,
        ParameterSetting, ScientificRole, UnitInterval,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config,
    },
};

pub const DRIFT_LONGFORM_V1_ID: &str = "drift-longform-v1";
pub const DRIFT_LONGFORM_V1_REVISION: &str = "drift-longform-v1";

pub const DRIFT_NOTE: u8 = 48;
pub const DRIFT_CAPTURE_SECS: f64 = 180.0;
pub const SLOP_STEPS: [f32; 3] = [0.0, 0.5, 1.0];

#[derive(Clone, Debug, Default)]
pub struct DriftLongformV1;

impl CaptureProtocol for DriftLongformV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: DRIFT_LONGFORM_V1_ID.to_string(),
            revision: DRIFT_LONGFORM_V1_REVISION.to_string(),
        }
    }

    fn default_config(&self, target_revision: &str) -> Result<ProtocolConfig, ProtocolError> {
        let mut config = base_config(DRIFT_LONGFORM_V1_REVISION, target_revision)?;
        config.stimulated_capture = DurationSecs::try_new(DRIFT_CAPTURE_SECS)?;
        Ok(config)
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.supports_slop {
            return Err(ProtocolError::MissingCapability("oscillator slop"));
        }
        if !capabilities.waveforms.contains(&OscillatorWaveform::Saw) {
            return Err(ProtocolError::MissingCapability("saw waveform"));
        }
        Ok(())
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        let note = MidiNote::try_new(DRIFT_NOTE)?;
        let mut cases = Vec::new();
        for &slop in &SLOP_STEPS {
            let label = match slop {
                step if step <= 0.0 => "slop-000",
                step if step >= 1.0 => "slop-100",
                _ => "slop-050",
            };
            let settings = vec![
                ParameterSetting::OscillatorWaveform {
                    oscillator: config.capture_oscillator,
                    waveform: OscillatorWaveform::Saw,
                },
                ParameterSetting::OscillatorSlop {
                    oscillator: config.capture_oscillator,
                    normalized: UnitInterval::try_new(slop)?,
                },
            ];
            cases.push(CaptureCase {
                id: format!("{DRIFT_LONGFORM_V1_REVISION}/{label}"),
                kind: CaseKind::Stimulated,
                settings,
                stimulus: Some(NoteStimulus {
                    note,
                    velocity: config.velocity,
                }),
                settle: config.settle,
                attack_discard: config.attack_discard,
                capture: config.stimulated_capture,
                release_capture: DurationSecs::default(),
                note_off_offset: None,
                rms_floor_dbfs: None,
                peak_floor_dbfs: None,
                post_note: config.post_note,
                expected_fundamental_hz: Some(note.frequency_hz()),
                permitted_pitch_error_cents: crate::domain::PitchErrorCents::try_new(200.0)?,
                role: ScientificRole::Training,
                tags: CaseTags {
                    waveform: Some(OscillatorWaveform::Saw),
                    note: Some(note),
                    pulse_width: None,
                    oscillator: Some(config.capture_oscillator),
                    protocol_revision: DRIFT_LONGFORM_V1_REVISION.to_string(),
                    target_revision: config.target_revision.clone(),
                    ..Default::default()
                },
            });
        }
        Ok(cases)
    }
}

#[cfg(test)]
mod tests {
    use crate::protocols::{CaptureProtocol, drift_longform_v1::DriftLongformV1};

    #[test]
    fn builds_three_slop_longform_cases() {
        let protocol = DriftLongformV1;
        let config = protocol.default_config("pro2-v1").unwrap();
        let cases = protocol.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 3);
        assert_eq!(cases[0].id, "drift-longform-v1/slop-000");
        for case in &cases {
            assert_eq!(case.capture.get(), 180.0);
        }
    }
}
