use crate::{
    domain::{
        CaptureCase, CaseKind, CaseTags, LfoDestination, LfoId, MidiNote, NoteStimulus,
        OscillatorWaveform, ParameterSetting, ScientificRole, UnitInterval,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config,
    },
};

pub const LFO_RATE_LAW_V1_ID: &str = "lfo-rate-law-v1";
pub const LFO_RATE_LAW_V1_REVISION: &str = "lfo-rate-law-v1";

pub const LFO_RATE_NOTE: u8 = 60;
pub const LFO_RATE_RAW_STEPS: [u16; 9] = [0, 32, 64, 96, 128, 160, 192, 224, 255];
pub const LFO_RATE_RAW_MAX: u16 = 255;
pub const LFO_MOD_AMOUNT: f32 = 0.5;

#[derive(Clone, Debug, Default)]
pub struct LfoRateLawV1;

impl CaptureProtocol for LfoRateLawV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: LFO_RATE_LAW_V1_ID.to_string(),
            revision: LFO_RATE_LAW_V1_REVISION.to_string(),
        }
    }

    fn default_config(&self, target_revision: &str) -> Result<ProtocolConfig, ProtocolError> {
        let mut config = base_config(LFO_RATE_LAW_V1_REVISION, target_revision)?;
        config.stimulated_capture = crate::domain::DurationSecs::try_new(8.0)?;
        Ok(config)
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if capabilities.lfo_count < 1 {
            return Err(ProtocolError::MissingCapability("at least one LFO"));
        }
        if !capabilities.waveforms.contains(&OscillatorWaveform::Saw) {
            return Err(ProtocolError::MissingCapability("saw waveform"));
        }
        Ok(())
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        let lfo = LfoId::try_new(1)?;
        let note = MidiNote::try_new(LFO_RATE_NOTE)?;
        let mut cases = Vec::new();
        for raw in LFO_RATE_RAW_STEPS {
            let normalized = UnitInterval::try_new(f32::from(raw) / f32::from(LFO_RATE_RAW_MAX))?;
            let settings = vec![
                ParameterSetting::OscillatorWaveform {
                    oscillator: config.capture_oscillator,
                    waveform: OscillatorWaveform::Saw,
                },
                ParameterSetting::LfoModulation {
                    lfo,
                    destination: LfoDestination::OscillatorFrequency {
                        oscillator: config.capture_oscillator,
                    },
                    amount: UnitInterval::try_new(LFO_MOD_AMOUNT)?,
                },
                ParameterSetting::LfoRate { lfo, normalized },
            ];
            cases.push(CaptureCase {
                id: format!("{LFO_RATE_LAW_V1_REVISION}/raw-{raw:03}"),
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
                // The capture is intentionally frequency-modulated, so a
                // stationary-pitch gate must allow valid modulation sidebands.
                // Center pitch and rate are checked from the extracted
                // trajectory instead.
                permitted_pitch_error_cents: crate::domain::PitchErrorCents::try_new(600.0)?,
                role: ScientificRole::Training,
                tags: CaseTags {
                    waveform: Some(OscillatorWaveform::Saw),
                    note: Some(note),
                    pulse_width: None,
                    oscillator: Some(config.capture_oscillator),
                    protocol_revision: LFO_RATE_LAW_V1_REVISION.to_string(),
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
    use crate::protocols::{CaptureProtocol, lfo_rate_law_v1::LfoRateLawV1};

    #[test]
    fn builds_rate_grid_with_modulation_routing() {
        let protocol = LfoRateLawV1;
        let config = protocol.default_config("pro2-v1").unwrap();
        let cases = protocol.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 9);
        assert_eq!(cases[0].id, "lfo-rate-law-v1/raw-000");
        for case in &cases {
            assert!(case.settings.len() == 3);
            assert_eq!(case.permitted_pitch_error_cents.get(), 600.0);
        }
    }
}
