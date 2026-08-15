use crate::{
    domain::{
        CaptureCase, CaseKind, CaseTags, DurationSecs, LfoDestination, LfoId, MidiNote,
        NoteStimulus, OscillatorWaveform, ParameterSetting, UnitInterval,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config, role_by_index, sort_cases_by_seed,
    },
};

pub const LFO_RATE_LAW_V1_ID: &str = "lfo-rate-law-v1";
pub const LFO_RATE_LAW_V1_REVISION: &str = "lfo-rate-law-v1";

#[derive(Clone, Debug, Default)]
pub struct LfoRateLawV1;

impl LfoRateLawV1 {
    pub fn default_config(
        target_revision: impl Into<String>,
    ) -> Result<ProtocolConfig, ProtocolError> {
        base_config(target_revision, "lfo-rate-law-order-v1", 12.0)
    }
}

impl CaptureProtocol for LfoRateLawV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: LFO_RATE_LAW_V1_ID.to_string(),
            revision: LFO_RATE_LAW_V1_REVISION.to_string(),
        }
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.lfo_control {
            return Err(ProtocolError::MissingCapability(
                "LFO rate/depth/destination control",
            ));
        }
        Ok(())
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        let mut cases = Vec::with_capacity(33);
        for (index, raw) in (0u8..=128).step_by(4).enumerate() {
            let normalized = UnitInterval::try_new(f32::from(raw) / 128.0)?;
            let note = MidiNote::try_new(84)?;
            cases.push(CaptureCase {
                id: format!("{LFO_RATE_LAW_V1_ID}/raw-{raw:03}"),
                kind: CaseKind::Stimulated,
                settings: vec![
                    ParameterSetting::OscillatorWaveform {
                        oscillator: config.oscillator,
                        waveform: OscillatorWaveform::Saw,
                    },
                    ParameterSetting::LfoRate {
                        lfo: LfoId::One,
                        normalized,
                    },
                    ParameterSetting::LfoDepth {
                        lfo: LfoId::One,
                        normalized: UnitInterval::try_new(0.20)?,
                    },
                    ParameterSetting::LfoDestination {
                        lfo: LfoId::One,
                        destination: LfoDestination::Pitch,
                    },
                ],
                stimulus: Some(NoteStimulus {
                    note,
                    velocity: config.velocity,
                }),
                settle: config.settle,
                attack_discard: config.attack_discard,
                capture: DurationSecs::try_new(match raw {
                    0..=8 => 60.0,
                    9..=20 => 30.0,
                    _ => config.stimulated_capture.get(),
                })?,
                post_note: config.post_note,
                expected_fundamental_hz: None,
                permitted_pitch_error_cents: config.permitted_pitch_error_cents,
                role: role_by_index(index),
                tags: CaseTags {
                    waveform: Some(OscillatorWaveform::Saw),
                    note: Some(note),
                    pulse_width: None,
                    oscillator: Some(config.oscillator),
                    protocol_revision: LFO_RATE_LAW_V1_REVISION.to_string(),
                    target_revision: config.target_revision.clone(),
                },
                note_off_offset: None,
                rms_floor_dbfs: Some(-70.0),
                peak_floor_dbfs: None,
            });
        }
        sort_cases_by_seed(&config.capture_order_seed, &mut cases);
        Ok(cases)
    }
}

#[cfg(test)]
mod tests {
    use crate::protocols::{CaptureProtocol, LfoRateLawV1};

    #[test]
    fn builds_endpoint_inclusive_rate_grid() {
        let config = LfoRateLawV1::default_config("target-v1").unwrap();
        let cases = LfoRateLawV1.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 33);
        assert!(cases.iter().any(|case| case.id.ends_with("raw-000")));
        assert!(cases.iter().any(|case| case.id.ends_with("raw-128")));
    }
}
