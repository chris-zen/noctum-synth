use crate::{
    domain::{
        CaptureCase, CaseKind, CaseTags, MidiNote, NoteStimulus, OscillatorWaveform,
        ParameterSetting, ScientificRole, UnitInterval,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config,
    },
};

pub const DRIVE_LEVEL_V1_ID: &str = "drive-level-v1";
pub const DRIVE_LEVEL_V1_REVISION: &str = "drive-level-v1";

pub const DRIVE_LEVEL_NOTE: u8 = 48;
pub const LEVEL_STEPS: [f32; 4] = [0.25, 0.5, 0.75, 1.0];
pub const DRIVE_STEPS: [f32; 4] = [0.0, 0.33, 0.66, 1.0];

#[derive(Clone, Debug, Default)]
pub struct DriveLevelV1;

impl CaptureProtocol for DriveLevelV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: DRIVE_LEVEL_V1_ID.to_string(),
            revision: DRIVE_LEVEL_V1_REVISION.to_string(),
        }
    }

    fn default_config(&self, target_revision: &str) -> Result<ProtocolConfig, ProtocolError> {
        base_config(DRIVE_LEVEL_V1_REVISION, target_revision)
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.supports_drive {
            return Err(ProtocolError::MissingCapability("drive stage"));
        }
        if !capabilities.waveforms.contains(&OscillatorWaveform::Saw) {
            return Err(ProtocolError::MissingCapability("saw waveform"));
        }
        Ok(())
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        let note = MidiNote::try_new(DRIVE_LEVEL_NOTE)?;
        let mut cases = Vec::new();
        for &level in &LEVEL_STEPS {
            for &drive in &DRIVE_STEPS {
                let settings = vec![
                    ParameterSetting::OscillatorWaveform {
                        oscillator: config.capture_oscillator,
                        waveform: OscillatorWaveform::Saw,
                    },
                    ParameterSetting::OscillatorLevel {
                        oscillator: config.capture_oscillator,
                        normalized: UnitInterval::try_new(level)?,
                    },
                    ParameterSetting::DriveAmount(UnitInterval::try_new(drive)?),
                ];
                let label = format!(
                    "lvl{}-drv{}",
                    (level * 100.0).round() as u32,
                    (drive * 100.0).round() as u32
                );
                cases.push(CaptureCase {
                    id: format!("{DRIVE_LEVEL_V1_REVISION}/{label}"),
                    kind: CaseKind::Stimulated,
                    settings,
                    stimulus: Some(NoteStimulus {
                        note,
                        velocity: config.velocity,
                    }),
                    settle: config.settle,
                    attack_discard: config.attack_discard,
                    capture: config.stimulated_capture,
                    release_capture: crate::domain::DurationSecs::default(),
                    note_off_offset: None,
                    rms_floor_dbfs: None,
                    peak_floor_dbfs: None,
                    post_note: config.post_note,
                    expected_fundamental_hz: Some(note.frequency_hz()),
                    permitted_pitch_error_cents: config.permitted_pitch_error_cents,
                    role: ScientificRole::Training,
                    tags: CaseTags {
                        waveform: Some(OscillatorWaveform::Saw),
                        note: Some(note),
                        pulse_width: None,
                        oscillator: Some(config.capture_oscillator),
                        protocol_revision: DRIVE_LEVEL_V1_REVISION.to_string(),
                        target_revision: config.target_revision.clone(),
                        ..Default::default()
                    },
                });
            }
        }
        Ok(cases)
    }
}

#[cfg(test)]
mod tests {
    use crate::protocols::{CaptureProtocol, drive_level_v1::DriveLevelV1};

    #[test]
    fn builds_level_by_drive_plane() {
        let protocol = DriveLevelV1;
        let config = protocol.default_config("pro2-v1").unwrap();
        let cases = protocol.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 4 * 4);
        assert!(
            cases
                .iter()
                .any(|case| case.id == "drive-level-v1/lvl50-drv33")
        );
        let ids: std::collections::BTreeSet<_> = cases.iter().map(|case| case.id.clone()).collect();
        assert_eq!(ids.len(), cases.len());
    }
}
