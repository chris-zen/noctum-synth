use crate::{
    domain::{
        CaptureCase, CaseKind, CaseTags, MidiNote, NoteStimulus, OscillatorId, OscillatorWaveform,
        ParameterSetting, ScientificRole, UnitInterval,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config,
    },
};

pub const LEVEL_NONLINEARITY_V1_ID: &str = "level-nonlinearity-v1";
pub const LEVEL_NONLINEARITY_V1_REVISION: &str = "level-nonlinearity-v1";
pub const MIX_STEPS: [f32; 3] = [0.0, 0.5, 1.0];
pub const PROGRAM_LEVEL_STEPS: [f32; 4] = [0.25, 0.5, 0.75, 1.0];
pub const NOTE: u8 = 48;

#[derive(Clone, Debug, Default)]
pub struct LevelNonlinearityV1;

impl CaptureProtocol for LevelNonlinearityV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: LEVEL_NONLINEARITY_V1_ID.to_string(),
            revision: LEVEL_NONLINEARITY_V1_REVISION.to_string(),
        }
    }

    fn default_config(&self, target_revision: &str) -> Result<ProtocolConfig, ProtocolError> {
        base_config(LEVEL_NONLINEARITY_V1_REVISION, target_revision)
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.supports_level_nonlinearity {
            return Err(ProtocolError::MissingCapability("level nonlinearity sweep"));
        }
        if !capabilities.waveforms.contains(&OscillatorWaveform::Saw) {
            return Err(ProtocolError::MissingCapability("saw waveform"));
        }
        Ok(())
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        let note = MidiNote::try_new(NOTE)?;
        let mut cases = Vec::new();
        for mix in MIX_STEPS {
            for level in PROGRAM_LEVEL_STEPS {
                cases.push(CaptureCase {
                    id: format!(
                        "{LEVEL_NONLINEARITY_V1_REVISION}/mix-{:03}-program-{:03}",
                        (mix * 100.0).round() as u32,
                        (level * 100.0).round() as u32
                    ),
                    kind: CaseKind::Stimulated,
                    settings: vec![
                        ParameterSetting::OscillatorWaveform {
                            oscillator: OscillatorId::One,
                            waveform: OscillatorWaveform::Saw,
                        },
                        ParameterSetting::OscillatorWaveform {
                            oscillator: OscillatorId::Two,
                            waveform: OscillatorWaveform::Saw,
                        },
                        ParameterSetting::OscillatorMix(UnitInterval::try_new(mix)?),
                        ParameterSetting::ProgramLevel(UnitInterval::try_new(level)?),
                        ParameterSetting::VoiceDispersion(UnitInterval::try_new(0.0)?),
                    ],
                    stimulus: Some(NoteStimulus {
                        note,
                        velocity: config.velocity,
                    }),
                    settle: config.settle,
                    attack_discard: config.attack_discard,
                    capture: config.stimulated_capture,
                    release_capture: Default::default(),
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
                        oscillator: Some(OscillatorId::One),
                        protocol_revision: LEVEL_NONLINEARITY_V1_REVISION.to_string(),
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
    use super::*;
    #[test]
    fn builds_mix_by_program_level_plane() {
        let protocol = LevelNonlinearityV1;
        let cases = protocol
            .build_cases(&protocol.default_config("rev2-v1").unwrap())
            .unwrap();
        assert_eq!(cases.len(), MIX_STEPS.len() * PROGRAM_LEVEL_STEPS.len());
        assert!(
            cases
                .iter()
                .any(|case| case.id.ends_with("mix-050-program-075"))
        );
    }
}
