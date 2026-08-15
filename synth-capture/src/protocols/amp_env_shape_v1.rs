use crate::{
    domain::{
        CaptureCase, CaseKind, CaseTags, DurationSecs, EnvelopeSetting, MidiNote, NoteStimulus,
        OscillatorWaveform, ParameterSetting, UnitInterval,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config, role_by_index, sort_cases_by_seed,
    },
};

pub const AMP_ENV_SHAPE_V1_ID: &str = "amp-env-shape-v1";
pub const AMP_ENV_SHAPE_V1_REVISION: &str = "amp-env-shape-v1";

#[derive(Clone, Debug, Default)]
pub struct AmpEnvShapeV1;

impl AmpEnvShapeV1 {
    pub fn default_config(
        target_revision: impl Into<String>,
    ) -> Result<ProtocolConfig, ProtocolError> {
        base_config(target_revision, "amp-env-shape-order-v1", 8.0)
    }
}

impl CaptureProtocol for AmpEnvShapeV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: AMP_ENV_SHAPE_V1_ID.to_string(),
            revision: AMP_ENV_SHAPE_V1_REVISION.to_string(),
        }
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.amplifier_envelope_control {
            return Err(ProtocolError::MissingCapability(
                "amplifier envelope control",
            ));
        }
        Ok(())
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        build_envelope_cases(config, false)
    }
}

pub(crate) fn build_envelope_cases(
    config: &ProtocolConfig,
    filter: bool,
) -> Result<Vec<CaptureCase>, ProtocolError> {
    let protocol_id = if filter {
        crate::protocols::FILTER_ENV_SHAPE_V1_ID
    } else {
        AMP_ENV_SHAPE_V1_ID
    };
    let mut cases = Vec::with_capacity(68);
    for (stage_index, stage) in ["attack", "decay", "sustain", "release"]
        .into_iter()
        .enumerate()
    {
        for (raw_index, raw) in (0u8..=128).step_by(8).enumerate() {
            let value = UnitInterval::try_new(f32::from(raw) / 128.0)?;
            let zero = UnitInterval::try_new(0.0)?;
            let one = UnitInterval::try_new(1.0)?;
            let envelope = match stage {
                "attack" => EnvelopeSetting {
                    attack: value,
                    decay: zero,
                    sustain: one,
                    release: zero,
                },
                "decay" => EnvelopeSetting {
                    attack: zero,
                    decay: value,
                    sustain: UnitInterval::try_new(0.25)?,
                    release: zero,
                },
                "sustain" => EnvelopeSetting {
                    attack: zero,
                    decay: zero,
                    sustain: value,
                    release: zero,
                },
                "release" => EnvelopeSetting {
                    attack: zero,
                    decay: zero,
                    sustain: one,
                    release: value,
                },
                _ => unreachable!("fixed stage table"),
            };
            let mut settings = vec![ParameterSetting::OscillatorWaveform {
                oscillator: config.oscillator,
                waveform: OscillatorWaveform::Saw,
            }];
            if filter {
                settings.extend([
                    ParameterSetting::FilterCutoffNormalized(UnitInterval::try_new(0.12)?),
                    ParameterSetting::FilterResonance(UnitInterval::try_new(0.15)?),
                    ParameterSetting::FilterEnvelopeAmount(crate::domain::BipolarUnit::try_new(
                        0.75,
                    )?),
                    ParameterSetting::FilterEnvelope(envelope),
                    ParameterSetting::AmplifierEnvelope(EnvelopeSetting {
                        attack: zero,
                        decay: zero,
                        sustain: one,
                        release: zero,
                    }),
                ]);
            } else {
                settings.push(ParameterSetting::AmplifierEnvelope(envelope));
            }
            cases.push(CaptureCase {
                id: format!("{protocol_id}/{stage}/raw-{raw:03}"),
                kind: CaseKind::Stimulated,
                settings,
                stimulus: Some(NoteStimulus {
                    note: MidiNote::try_new(60)?,
                    velocity: config.velocity,
                }),
                settle: config.settle,
                attack_discard: DurationSecs::try_new(0.0)?,
                capture: config.stimulated_capture,
                post_note: config.post_note,
                expected_fundamental_hz: None,
                permitted_pitch_error_cents: config.permitted_pitch_error_cents,
                role: role_by_index(stage_index * 17 + raw_index),
                tags: CaseTags {
                    waveform: Some(OscillatorWaveform::Saw),
                    note: Some(MidiNote::try_new(60)?),
                    pulse_width: None,
                    oscillator: Some(config.oscillator),
                    protocol_revision: protocol_id.to_string(),
                    target_revision: config.target_revision.clone(),
                },
                note_off_offset: (stage == "release").then_some(DurationSecs::try_new(2.0)?),
                rms_floor_dbfs: Some(-75.0),
                peak_floor_dbfs: None,
            });
        }
    }
    sort_cases_by_seed(&config.capture_order_seed, &mut cases);
    Ok(cases)
}

#[cfg(test)]
mod tests {
    use crate::protocols::{AmpEnvShapeV1, CaptureProtocol};

    #[test]
    fn builds_four_stage_grids_with_release_gate() {
        let config = AmpEnvShapeV1::default_config("target-v1").unwrap();
        let cases = AmpEnvShapeV1.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 68);
        assert_eq!(
            cases
                .iter()
                .filter(|case| case.note_off_offset.is_some())
                .count(),
            17
        );
    }
}
