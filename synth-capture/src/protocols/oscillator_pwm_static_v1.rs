use crate::{
    domain::{
        CaptureCase, CaseKind, CaseTags, MidiNote, NoteStimulus, OscillatorWaveform,
        ParameterSetting, UnitInterval,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config, role_by_index, sort_cases_by_seed,
    },
};

pub const OSCILLATOR_PWM_STATIC_V1_ID: &str = "oscillator-pwm-static-v1";
pub const OSCILLATOR_PWM_STATIC_V1_REVISION: &str = "oscillator-pwm-static-v1";

const NOTES: [u8; 7] = [24, 36, 48, 60, 72, 84, 96];
const WIDTHS: [f32; 5] = [0.10, 0.25, 0.50, 0.75, 0.90];

#[derive(Clone, Debug, Default)]
pub struct OscillatorPwmStaticV1;

impl OscillatorPwmStaticV1 {
    pub fn default_config(
        target_revision: impl Into<String>,
    ) -> Result<ProtocolConfig, ProtocolError> {
        base_config(target_revision, "oscillator-pwm-static-order-v1", 2.0)
    }
}

impl CaptureProtocol for OscillatorPwmStaticV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: OSCILLATOR_PWM_STATIC_V1_ID.to_string(),
            revision: OSCILLATOR_PWM_STATIC_V1_REVISION.to_string(),
        }
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.waveforms.contains(&OscillatorWaveform::Pulse) {
            return Err(ProtocolError::MissingCapability("pulse waveform"));
        }
        let Some((minimum, maximum)) = capabilities.pulse_width_sweep else {
            return Err(ProtocolError::MissingCapability(
                "automated pulse-width sweep",
            ));
        };
        if minimum.get() > WIDTHS[0] || maximum.get() < WIDTHS[WIDTHS.len() - 1] {
            return Err(ProtocolError::MissingCapability(
                "pulse-width range 10%..=90%",
            ));
        }
        Ok(())
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        let mut cases = Vec::with_capacity(NOTES.len() * WIDTHS.len());
        for (width_index, width) in WIDTHS.into_iter().enumerate() {
            let pulse_width = UnitInterval::try_new(width)?;
            for (note_index, raw_note) in NOTES.into_iter().enumerate() {
                let note = MidiNote::try_new(raw_note)?;
                cases.push(CaptureCase {
                    id: format!(
                        "{OSCILLATOR_PWM_STATIC_V1_ID}/width-{:03}/midi-{raw_note:03}",
                        (width * 100.0).round() as u8
                    ),
                    kind: CaseKind::Stimulated,
                    settings: vec![
                        ParameterSetting::OscillatorWaveform {
                            oscillator: config.oscillator,
                            waveform: OscillatorWaveform::Pulse,
                        },
                        ParameterSetting::OscillatorPulseWidth {
                            oscillator: config.oscillator,
                            normalized: pulse_width,
                        },
                    ],
                    stimulus: Some(NoteStimulus {
                        note,
                        velocity: config.velocity,
                    }),
                    settle: config.settle,
                    attack_discard: config.attack_discard,
                    capture: config.stimulated_capture,
                    post_note: config.post_note,
                    expected_fundamental_hz: Some(note.frequency_hz()),
                    permitted_pitch_error_cents: config.permitted_pitch_error_cents,
                    role: role_by_index(width_index * NOTES.len() + note_index),
                    tags: CaseTags {
                        waveform: Some(OscillatorWaveform::Pulse),
                        note: Some(note),
                        pulse_width: Some(pulse_width),
                        oscillator: Some(config.oscillator),
                        protocol_revision: OSCILLATOR_PWM_STATIC_V1_REVISION.to_string(),
                        target_revision: config.target_revision.clone(),
                    },
                    note_off_offset: None,
                    rms_floor_dbfs: None,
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
    use crate::protocols::{CaptureProtocol, OscillatorPwmStaticV1};

    #[test]
    fn builds_five_widths_at_one_note_per_octave() {
        let config = OscillatorPwmStaticV1::default_config("target-v1").unwrap();
        let cases = OscillatorPwmStaticV1.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 35);
        assert_eq!(
            cases
                .iter()
                .filter(|case| case
                    .tags
                    .pulse_width
                    .is_some_and(|width| width.get() == 0.5))
                .count(),
            7
        );
    }
}
