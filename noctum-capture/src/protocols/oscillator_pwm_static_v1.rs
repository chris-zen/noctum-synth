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

pub const OSCILLATOR_PWM_STATIC_V1_ID: &str = "oscillator-pwm-static-v1";
pub const OSCILLATOR_PWM_STATIC_V1_REVISION: &str = "oscillator-pwm-static-v1";

pub const PWM_WIDTH_STEPS: [f32; 5] = [0.1, 0.25, 0.5, 0.75, 0.9];
pub const PWM_NOTES: [u8; 6] = [24, 36, 48, 60, 72, 84];

#[derive(Clone, Debug, Default)]
pub struct OscillatorPwmStaticV1;

impl CaptureProtocol for OscillatorPwmStaticV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: OSCILLATOR_PWM_STATIC_V1_ID.to_string(),
            revision: OSCILLATOR_PWM_STATIC_V1_REVISION.to_string(),
        }
    }

    fn default_config(&self, target_revision: &str) -> Result<ProtocolConfig, ProtocolError> {
        let mut config = base_config(OSCILLATOR_PWM_STATIC_V1_REVISION, target_revision)?;
        config.stimulated_capture = crate::domain::DurationSecs::try_new(8.0)?;
        Ok(config)
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.pulse_width_sweep.is_some() {
            return Err(ProtocolError::MissingCapability("pulse-width sweep"));
        }
        if !capabilities.waveforms.contains(&OscillatorWaveform::Pulse) {
            return Err(ProtocolError::MissingCapability("pulse waveform"));
        }
        if capabilities.min_midi_note.get() > *PWM_NOTES.first().unwrap()
            || capabilities.max_midi_note.get() < *PWM_NOTES.last().unwrap()
        {
            return Err(ProtocolError::MissingCapability("midi note range 24..=84"));
        }
        Ok(())
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        let mut cases = Vec::new();
        for &width in &PWM_WIDTH_STEPS {
            let normalized = UnitInterval::try_new(width)?;
            let width_slug = (width * 100.0).round() as u32;
            for &note_number in &PWM_NOTES {
                let note = MidiNote::try_new(note_number)?;
                let settings = vec![
                    ParameterSetting::OscillatorWaveform {
                        oscillator: config.capture_oscillator,
                        waveform: OscillatorWaveform::Pulse,
                    },
                    ParameterSetting::OscillatorPulseWidth {
                        oscillator: config.capture_oscillator,
                        normalized,
                    },
                ];
                cases.push(CaptureCase {
                    id: format!(
                        "{OSCILLATOR_PWM_STATIC_V1_REVISION}/pw{width_slug:02}/midi-{note_number:03}"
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
                    role: ScientificRole::Training,
                    tags: CaseTags {
                        waveform: Some(OscillatorWaveform::Pulse),
                        note: Some(note),
                        pulse_width: Some(normalized),
                        oscillator: Some(config.capture_oscillator),
                        protocol_revision: OSCILLATOR_PWM_STATIC_V1_REVISION.to_string(),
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
    use crate::protocols::{CaptureProtocol, oscillator_pwm_static_v1::OscillatorPwmStaticV1};

    #[test]
    fn builds_width_by_pitch_grid() {
        let protocol = OscillatorPwmStaticV1;
        let config = protocol.default_config("pro2-v1").unwrap();
        let cases = protocol.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 5 * 6);
        assert!(
            cases
                .iter()
                .any(|case| case.id == "oscillator-pwm-static-v1/pw50/midi-060")
        );
        assert!(cases.iter().all(|case| case.tags.pulse_width.is_some()));
        let ids: std::collections::BTreeSet<_> = cases.iter().map(|case| case.id.clone()).collect();
        assert_eq!(ids.len(), cases.len());
    }
}
