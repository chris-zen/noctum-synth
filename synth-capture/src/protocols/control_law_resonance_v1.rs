use crate::{
    domain::{
        CaptureCase, CaseKind, CaseTags, MidiNote, NoteStimulus, ParameterSetting, UnitInterval,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config, role_by_index, sort_cases_by_seed,
    },
};

pub const CONTROL_LAW_RESONANCE_V1_ID: &str = "control-law-resonance-v1";
pub const CONTROL_LAW_RESONANCE_V1_REVISION: &str = "control-law-resonance-v1";

#[derive(Clone, Debug, Default)]
pub struct ControlLawResonanceV1;

impl ControlLawResonanceV1 {
    pub fn default_config(
        target_revision: impl Into<String>,
    ) -> Result<ProtocolConfig, ProtocolError> {
        base_config(target_revision, "control-law-resonance-order-v1", 1.5)
    }
}

impl CaptureProtocol for ControlLawResonanceV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: CONTROL_LAW_RESONANCE_V1_ID.to_string(),
            revision: CONTROL_LAW_RESONANCE_V1_REVISION.to_string(),
        }
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.filter_control {
            return Err(ProtocolError::MissingCapability(
                "filter cutoff and resonance",
            ));
        }
        Ok(())
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        let mut cases = Vec::with_capacity(51);
        for cutoff_raw in [32u8, 64, 96] {
            for (index, resonance_raw) in (0u8..=128).step_by(8).enumerate() {
                let cutoff = UnitInterval::try_new(f32::from(cutoff_raw) / 128.0)?;
                let resonance = UnitInterval::try_new(f32::from(resonance_raw) / 128.0)?;
                cases.push(CaptureCase {
                    id: format!(
                        "{CONTROL_LAW_RESONANCE_V1_ID}/cutoff-{cutoff_raw:03}/raw-{resonance_raw:03}"
                    ),
                    kind: CaseKind::Stimulated,
                    settings: vec![
                        ParameterSetting::NoiseLevel(UnitInterval::try_new(0.4)?),
                        ParameterSetting::FilterCutoffNormalized(cutoff),
                        ParameterSetting::FilterResonance(resonance),
                    ],
                    stimulus: Some(NoteStimulus {
                        note: MidiNote::try_new(60)?,
                        velocity: config.velocity,
                    }),
                    settle: config.settle,
                    attack_discard: config.attack_discard,
                    capture: config.stimulated_capture,
                    post_note: config.post_note,
                    expected_fundamental_hz: None,
                    permitted_pitch_error_cents: config.permitted_pitch_error_cents,
                    role: role_by_index(index),
                    tags: CaseTags {
                        waveform: None,
                        note: Some(MidiNote::try_new(60)?),
                        pulse_width: None,
                        oscillator: None,
                        protocol_revision: CONTROL_LAW_RESONANCE_V1_REVISION.to_string(),
                        target_revision: config.target_revision.clone(),
                    },
                    note_off_offset: None,
                    // Low cutoff with little resonance strongly attenuates the
                    // noise stimulus; keep the gate above hardware noise while
                    // allowing those scientifically important onset cases.
                    rms_floor_dbfs: Some(-85.0),
                    peak_floor_dbfs: None,
                });
            }
        }
        sort_cases_by_seed(&config.capture_order_seed, &mut cases);
        Ok(cases)
    }
}

#[cfg(test)]
mod tests {
    use crate::protocols::{CaptureProtocol, ControlLawResonanceV1};

    #[test]
    fn builds_three_cutoff_resonance_grids() {
        let config = ControlLawResonanceV1::default_config("target-v1").unwrap();
        let cases = ControlLawResonanceV1.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 51);
        assert!(cases.iter().all(|case| case.rms_floor_dbfs == Some(-85.0)));
    }
}
