use crate::{
    domain::{
        CaptureCase, CaseKind, CaseTags, MidiNote, NoteStimulus, ParameterSetting, ScientificRole,
        UnitInterval,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config,
    },
};

pub const CONTROL_LAW_CUTOFF_V1_ID: &str = "control-law-cutoff-v1";
pub const CONTROL_LAW_CUTOFF_V1_REVISION: &str = "control-law-cutoff-v1";

pub const CUTOFF_RAW_STEPS: [u16; 22] = [
    0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160, 164,
];
pub const CUTOFF_RAW_MAX: u16 = 164;
pub const CUTOFF_TRIGGER_NOTE: u8 = 60;

#[derive(Clone, Debug, Default)]
pub struct ControlLawCutoffV1;

impl CaptureProtocol for ControlLawCutoffV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: CONTROL_LAW_CUTOFF_V1_ID.to_string(),
            revision: CONTROL_LAW_CUTOFF_V1_REVISION.to_string(),
        }
    }

    fn default_config(&self, target_revision: &str) -> Result<ProtocolConfig, ProtocolError> {
        base_config(CONTROL_LAW_CUTOFF_V1_REVISION, target_revision)
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.has_resonant_filter {
            return Err(ProtocolError::MissingCapability("resonant filter"));
        }
        Ok(())
    }

    fn build_cases_for_target(
        &self,
        config: &ProtocolConfig,
        capabilities: &TargetCapabilities,
    ) -> Result<Vec<CaptureCase>, ProtocolError> {
        if !capabilities.pitch_control && capabilities.filter_control {
            return crate::protocols::arturia_v1::cutoff_cases(config);
        }
        self.build_cases(config)
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        let note = MidiNote::try_new(CUTOFF_TRIGGER_NOTE)?;
        let mut cases = Vec::new();
        for raw in CUTOFF_RAW_STEPS {
            let normalized = UnitInterval::try_new(f32::from(raw) / f32::from(CUTOFF_RAW_MAX))?;
            let settings = vec![
                ParameterSetting::OscillatorLevel {
                    oscillator: config.capture_oscillator,
                    normalized: UnitInterval::try_new(0.0)?,
                },
                ParameterSetting::FilterResonance(UnitInterval::try_new(1.0)?),
                ParameterSetting::FilterCutoffNormalized(normalized),
            ];
            cases.push(CaptureCase {
                id: format!("{CONTROL_LAW_CUTOFF_V1_REVISION}/raw-{raw:03}"),
                kind: CaseKind::Response,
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
                expected_fundamental_hz: None,
                permitted_pitch_error_cents: config.permitted_pitch_error_cents,
                role: ScientificRole::Training,
                tags: CaseTags {
                    waveform: None,
                    note: None,
                    pulse_width: None,
                    oscillator: None,
                    protocol_revision: CONTROL_LAW_CUTOFF_V1_REVISION.to_string(),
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
    use crate::{
        domain::ParameterSetting,
        protocols::{CaptureProtocol, control_law_cutoff_v1::ControlLawCutoffV1},
    };

    #[test]
    fn builds_cutoff_grid_with_resonance_and_muted_oscillator() {
        let protocol = ControlLawCutoffV1;
        let config = protocol.default_config("pro2-v1").unwrap();
        let cases = protocol.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 22);
        assert_eq!(cases[0].id, "control-law-cutoff-v1/raw-000");
        assert!(cases.iter().all(|case| case.stimulus.is_some()));
        assert!(cases.iter().all(|case| {
            case.settings
                .iter()
                .any(|setting| matches!(setting, ParameterSetting::FilterResonance(_)))
        }));
    }
}
