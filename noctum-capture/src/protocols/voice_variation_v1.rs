use crate::{
    domain::{
        CaptureCase, CaseKind, CaseTags, DurationSecs, FilterPoles, MidiNote, NoteStimulus,
        OscillatorId, OscillatorWaveform, ParameterSetting, ScientificRole, UnitInterval,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config,
    },
};

pub const VOICE_VARIATION_V1_ID: &str = "voice-variation-v1";
pub const VOICE_VARIATION_V1_REVISION: &str = "voice-variation-v1";
pub const NOTES: [u8; 3] = [36, 60, 84];
pub const REPETITIONS: u16 = 32;

#[derive(Clone, Debug, Default)]
pub struct VoiceVariationV1;

impl CaptureProtocol for VoiceVariationV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: VOICE_VARIATION_V1_ID.to_string(),
            revision: VOICE_VARIATION_V1_REVISION.to_string(),
        }
    }
    fn default_config(&self, target_revision: &str) -> Result<ProtocolConfig, ProtocolError> {
        let mut config = base_config(VOICE_VARIATION_V1_REVISION, target_revision)?;
        config.stimulated_capture = DurationSecs::try_new(1.0)?;
        config.post_note = DurationSecs::try_new(0.15)?;
        Ok(config)
    }
    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if capabilities.supported_voice_counts.is_empty() {
            return Err(ProtocolError::MissingCapability(
                "polyphonic voice allocation",
            ));
        }
        Ok(())
    }
    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        let mut cases = Vec::new();
        for note_raw in NOTES {
            let note = MidiNote::try_new(note_raw)?;
            for repetition in 0..REPETITIONS {
                cases.push(CaptureCase {
                    id: format!(
                        "{VOICE_VARIATION_V1_REVISION}/note-{note_raw:03}/repeat-{repetition:02}"
                    ),
                    kind: CaseKind::Stimulated,
                    settings: vec![
                        ParameterSetting::OscillatorWaveform {
                            oscillator: OscillatorId::One,
                            waveform: OscillatorWaveform::Saw,
                        },
                        ParameterSetting::OscillatorLevel {
                            oscillator: OscillatorId::Two,
                            normalized: UnitInterval::try_new(0.0)?,
                        },
                        ParameterSetting::VoiceDispersion(UnitInterval::try_new(0.0)?),
                        ParameterSetting::UnisonEnabled(false),
                        ParameterSetting::FilterPoles(FilterPoles::Four),
                        ParameterSetting::FilterCutoffNormalized(UnitInterval::try_new(1.0)?),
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
                        filter_poles: Some(FilterPoles::Four),
                        repetition: Some(repetition),
                        voice_cycle_position: None,
                        protocol_revision: VOICE_VARIATION_V1_REVISION.to_string(),
                        target_revision: config.target_revision.clone(),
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
    fn creates_two_cycles_for_sixteen_voice_units() {
        let protocol = VoiceVariationV1;
        let cases = protocol
            .build_cases(&protocol.default_config("rev2-v1").unwrap())
            .unwrap();
        assert_eq!(cases.len(), NOTES.len() * usize::from(REPETITIONS));
        assert!(
            cases
                .iter()
                .any(|case| case.id.ends_with("note-060/repeat-31"))
        );
        assert_eq!(cases[31].tags.repetition, Some(31));
        assert_eq!(cases[31].tags.voice_cycle_position, None);
    }
}
