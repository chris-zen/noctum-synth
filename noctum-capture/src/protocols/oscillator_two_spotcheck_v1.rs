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

pub const OSCILLATOR_TWO_SPOTCHECK_V1_ID: &str = "oscillator-two-spotcheck-v1";
pub const OSCILLATOR_TWO_SPOTCHECK_V1_REVISION: &str = "oscillator-two-spotcheck-v1";
const NOTES: [u8; 3] = [48, 60, 72];
const WAVEFORMS: [OscillatorWaveform; 3] = [
    OscillatorWaveform::Saw,
    OscillatorWaveform::Triangle,
    OscillatorWaveform::Pulse,
];

#[derive(Clone, Debug, Default)]
pub struct OscillatorTwoSpotcheckV1;

impl CaptureProtocol for OscillatorTwoSpotcheckV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: OSCILLATOR_TWO_SPOTCHECK_V1_ID.to_string(),
            revision: OSCILLATOR_TWO_SPOTCHECK_V1_REVISION.to_string(),
        }
    }

    fn default_config(&self, target_revision: &str) -> Result<ProtocolConfig, ProtocolError> {
        let mut config = base_config(OSCILLATOR_TWO_SPOTCHECK_V1_REVISION, target_revision)?;
        config.stimulated_capture = crate::domain::DurationSecs::try_new(4.0)?;
        Ok(config)
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.supports_oscillator_mix {
            return Err(ProtocolError::MissingCapability("oscillator mix control"));
        }
        if !capabilities.oscillators.contains(&OscillatorId::Two) {
            return Err(ProtocolError::MissingCapability("oscillator two"));
        }
        if WAVEFORMS
            .iter()
            .any(|waveform| !capabilities.waveforms.contains(waveform))
        {
            return Err(ProtocolError::MissingCapability("saw, triangle, and pulse"));
        }
        if capabilities.min_midi_note.get() > NOTES[0]
            || capabilities.max_midi_note.get() < NOTES[2]
        {
            return Err(ProtocolError::MissingCapability("MIDI notes 48..72"));
        }
        Ok(())
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        let mut cases = Vec::with_capacity(NOTES.len() * WAVEFORMS.len());
        for note_number in NOTES {
            let note = MidiNote::try_new(note_number)?;
            for waveform in WAVEFORMS {
                let mut settings = vec![
                    ParameterSetting::OscillatorMix(UnitInterval::try_new(1.0)?),
                    ParameterSetting::OscillatorWaveform {
                        oscillator: OscillatorId::Two,
                        waveform,
                    },
                ];
                let pulse_width = if waveform == OscillatorWaveform::Pulse {
                    let width = UnitInterval::try_new(0.5)?;
                    settings.push(ParameterSetting::OscillatorPulseWidth {
                        oscillator: OscillatorId::Two,
                        normalized: width,
                    });
                    Some(width)
                } else {
                    None
                };
                let wave_slug = match waveform {
                    OscillatorWaveform::Saw => "saw",
                    OscillatorWaveform::Triangle => "triangle",
                    OscillatorWaveform::Pulse => "pulse50",
                    OscillatorWaveform::Noise => unreachable!(),
                };
                cases.push(CaptureCase {
                    id: format!(
                        "{OSCILLATOR_TWO_SPOTCHECK_V1_REVISION}/{wave_slug}/midi-{note_number:03}"
                    ),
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
                    role: ScientificRole::Validation,
                    tags: CaseTags {
                        waveform: Some(waveform),
                        note: Some(note),
                        pulse_width,
                        oscillator: Some(OscillatorId::Two),
                        protocol_revision: OSCILLATOR_TWO_SPOTCHECK_V1_REVISION.to_string(),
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
    use crate::{
        domain::{OscillatorId, ParameterSetting},
        protocols::{CaptureProtocol, oscillator_two_spotcheck_v1::OscillatorTwoSpotcheckV1},
    };

    #[test]
    fn isolates_oscillator_two_at_three_pitches_and_all_classic_shapes() {
        let protocol = OscillatorTwoSpotcheckV1;
        let config = protocol.default_config("rev2-emulation-v1").unwrap();
        let cases = protocol.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 9);
        assert!(
            cases
                .iter()
                .all(|case| case.tags.oscillator == Some(OscillatorId::Two))
        );
        assert!(cases.iter().all(|case| case.settings.iter().any(|setting| {
            matches!(setting, ParameterSetting::OscillatorMix(value) if value.get() == 1.0)
        })));
    }
}
