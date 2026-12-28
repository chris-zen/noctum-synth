use crate::{
    domain::{
        CaptureCase, CaseKind, CaseTags, EnvelopeSetting, MidiNote, NoteStimulus,
        OscillatorWaveform, ParameterSetting, ScientificRole, UnitInterval,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config,
    },
};

pub const AMP_ENV_SHAPE_V1_ID: &str = "amp-env-shape-v1";
pub const AMP_ENV_SHAPE_V1_REVISION: &str = "amp-env-shape-v1";

pub const AMP_ENV_NOTE: u8 = 60;
pub const ATTACK_STEPS: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];
pub const DECAY_STEPS: [f32; 4] = [0.25, 0.5, 0.75, 1.0];
pub const SUSTAIN_STEPS: [f32; 3] = [0.25, 0.5, 0.75];
pub const RELEASE_STEPS: [f32; 4] = [0.25, 0.5, 0.75, 1.0];
pub const RELEASE_CAPTURE_SECS: f64 = 8.0;

#[derive(Clone, Debug, Default)]
pub struct AmpEnvShapeV1;

impl CaptureProtocol for AmpEnvShapeV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: AMP_ENV_SHAPE_V1_ID.to_string(),
            revision: AMP_ENV_SHAPE_V1_REVISION.to_string(),
        }
    }

    fn default_config(&self, target_revision: &str) -> Result<ProtocolConfig, ProtocolError> {
        let mut config = base_config(AMP_ENV_SHAPE_V1_REVISION, target_revision)?;
        config.stimulated_capture = crate::domain::DurationSecs::try_new(6.0)?;
        Ok(config)
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.amplifier_envelope_control {
            return Err(ProtocolError::MissingCapability(
                "amplifier envelope control",
            ));
        }
        if capabilities.oscillators.is_empty() {
            return Err(ProtocolError::MissingCapability("at least one oscillator"));
        }
        if !capabilities.waveforms.contains(&OscillatorWaveform::Saw) {
            return Err(ProtocolError::MissingCapability("saw waveform"));
        }
        Ok(())
    }

    fn build_cases_for_target(
        &self,
        config: &ProtocolConfig,
        capabilities: &TargetCapabilities,
    ) -> Result<Vec<CaptureCase>, ProtocolError> {
        if !capabilities.pitch_control && capabilities.filter_control {
            return crate::protocols::arturia_v1::build_envelope_cases(config, false);
        }
        self.build_cases(config)
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        let note = MidiNote::try_new(AMP_ENV_NOTE)?;
        let mut cases = Vec::new();
        for &attack in &ATTACK_STEPS {
            let envelope = EnvelopeSetting {
                attack: UnitInterval::try_new(attack)?,
                decay: UnitInterval::try_new(0.0)?,
                sustain: UnitInterval::try_new(1.0)?,
                release: UnitInterval::try_new(0.25)?,
            };
            let label = format!("attack-{}", (attack * 100.0).round() as u32);
            cases.push(env_case(
                config,
                note,
                &label,
                envelope,
                crate::domain::DurationSecs::default(),
            )?);
        }
        for &decay in &DECAY_STEPS {
            let envelope = EnvelopeSetting {
                attack: UnitInterval::try_new(0.0)?,
                decay: UnitInterval::try_new(decay)?,
                sustain: UnitInterval::try_new(0.5)?,
                release: UnitInterval::try_new(0.25)?,
            };
            let label = format!("decay-{}", (decay * 100.0).round() as u32);
            cases.push(env_case(
                config,
                note,
                &label,
                envelope,
                crate::domain::DurationSecs::default(),
            )?);
        }
        for &sustain in &SUSTAIN_STEPS {
            let envelope = EnvelopeSetting {
                attack: UnitInterval::try_new(0.0)?,
                decay: UnitInterval::try_new(0.25)?,
                sustain: UnitInterval::try_new(sustain)?,
                release: UnitInterval::try_new(0.25)?,
            };
            let label = format!("sustain-{}", (sustain * 100.0).round() as u32);
            cases.push(env_case(
                config,
                note,
                &label,
                envelope,
                crate::domain::DurationSecs::default(),
            )?);
        }
        for &release in &RELEASE_STEPS {
            let envelope = EnvelopeSetting {
                attack: UnitInterval::try_new(0.0)?,
                decay: UnitInterval::try_new(0.0)?,
                sustain: UnitInterval::try_new(1.0)?,
                release: UnitInterval::try_new(release)?,
            };
            let label = format!("release-{}", (release * 100.0).round() as u32);
            cases.push(env_case(
                config,
                note,
                &label,
                envelope,
                crate::domain::DurationSecs::try_new(RELEASE_CAPTURE_SECS)?,
            )?);
        }
        Ok(cases)
    }
}

fn env_case(
    config: &ProtocolConfig,
    note: MidiNote,
    label: &str,
    envelope: EnvelopeSetting,
    release_capture: crate::domain::DurationSecs,
) -> Result<CaptureCase, ProtocolError> {
    let settings = vec![
        ParameterSetting::OscillatorWaveform {
            oscillator: config.capture_oscillator,
            waveform: OscillatorWaveform::Saw,
        },
        ParameterSetting::AmplifierEnvelope(envelope),
    ];
    Ok(CaptureCase {
        id: format!("{AMP_ENV_SHAPE_V1_REVISION}/{label}"),
        kind: CaseKind::Stimulated,
        settings,
        stimulus: Some(NoteStimulus {
            note,
            velocity: config.velocity,
        }),
        settle: config.settle,
        attack_discard: crate::domain::DurationSecs::try_new(0.0)?,
        capture: config.stimulated_capture,
        release_capture,
        note_off_offset: None,
        rms_floor_dbfs: None,
        peak_floor_dbfs: None,
        post_note: config.post_note,
        expected_fundamental_hz: (release_capture.get() == 0.0).then(|| note.frequency_hz()),
        permitted_pitch_error_cents: config.permitted_pitch_error_cents,
        role: ScientificRole::Training,
        tags: CaseTags {
            waveform: Some(OscillatorWaveform::Saw),
            note: Some(note),
            pulse_width: None,
            oscillator: Some(config.capture_oscillator),
            protocol_revision: AMP_ENV_SHAPE_V1_REVISION.to_string(),
            target_revision: config.target_revision.clone(),
            ..Default::default()
        },
    })
}

#[cfg(test)]
mod tests {
    use crate::protocols::{CaptureProtocol, amp_env_shape_v1::AmpEnvShapeV1};

    #[test]
    fn builds_attack_decay_sustain_sweeps() {
        let protocol = AmpEnvShapeV1;
        let config = protocol.default_config("pro2-v1").unwrap();
        let cases = protocol.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 5 + 4 + 3 + 4);
        assert!(
            cases
                .iter()
                .any(|case| case.id == "amp-env-shape-v1/attack-0")
        );
        assert!(
            cases
                .iter()
                .any(|case| case.id == "amp-env-shape-v1/sustain-75")
        );
        assert!(
            cases
                .iter()
                .any(|case| case.id == "amp-env-shape-v1/release-100")
        );
        assert_eq!(cases.last().unwrap().release_capture.get(), 8.0);
        for case in &cases {
            assert_eq!(case.attack_discard.get(), 0.0);
        }
    }
}
