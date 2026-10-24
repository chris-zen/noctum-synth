use crate::{
    domain::{
        CaptureCase, CaseKind, CaseTags, DurationSecs, LfoDestination, LfoId, MidiNote,
        NoteStimulus, OscillatorWaveform, ParameterSetting, ScientificRole, UnitInterval,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config,
    },
};

pub const LFO_RATE_LAW_V2_ID: &str = "lfo-rate-law-v2";
pub const LFO_RATE_LAW_V2_REVISION: &str = "lfo-rate-law-v2";
pub const LFO_RATE_RAW_STEPS: [u16; 9] = [0, 32, 64, 96, 128, 160, 192, 224, 255];
const NOTE: u8 = 96;

#[derive(Clone, Debug, Default)]
pub struct LfoRateLawV2;

impl CaptureProtocol for LfoRateLawV2 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: LFO_RATE_LAW_V2_ID.to_string(),
            revision: LFO_RATE_LAW_V2_REVISION.to_string(),
        }
    }

    fn default_config(&self, target_revision: &str) -> Result<ProtocolConfig, ProtocolError> {
        let mut config = base_config(LFO_RATE_LAW_V2_REVISION, target_revision)?;
        config.stimulated_capture = DurationSecs::try_new(8.0)?;
        Ok(config)
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if capabilities.lfo_count < 1 {
            return Err(ProtocolError::MissingCapability("at least one LFO"));
        }
        if !capabilities.waveforms.contains(&OscillatorWaveform::Saw) {
            return Err(ProtocolError::MissingCapability("saw waveform"));
        }
        if capabilities.max_midi_note.get() < NOTE {
            return Err(ProtocolError::MissingCapability("MIDI note 96"));
        }
        Ok(())
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        let lfo = LfoId::try_new(1)?;
        let note = MidiNote::try_new(NOTE)?;
        LFO_RATE_RAW_STEPS
            .into_iter()
            .map(|raw| {
                let normalized = UnitInterval::try_new(f32::from(raw) / 255.0)?;
                let capture = match raw {
                    0 => DurationSecs::try_new(120.0)?,
                    32 => DurationSecs::try_new(40.0)?,
                    64 => DurationSecs::try_new(16.0)?,
                    _ => config.stimulated_capture,
                };
                Ok(CaptureCase {
                    id: format!("{LFO_RATE_LAW_V2_REVISION}/raw-{raw:03}"),
                    kind: CaseKind::Stimulated,
                    settings: vec![
                        ParameterSetting::OscillatorWaveform {
                            oscillator: config.capture_oscillator,
                            waveform: OscillatorWaveform::Saw,
                        },
                        ParameterSetting::LfoModulation {
                            lfo,
                            destination: LfoDestination::OscillatorFrequency {
                                oscillator: config.capture_oscillator,
                            },
                            amount: UnitInterval::try_new(0.5)?,
                        },
                        ParameterSetting::LfoRate { lfo, normalized },
                    ],
                    stimulus: Some(NoteStimulus {
                        note,
                        velocity: config.velocity,
                    }),
                    settle: config.settle,
                    attack_discard: config.attack_discard,
                    capture,
                    release_capture: DurationSecs::default(),
                    note_off_offset: None,
                    rms_floor_dbfs: None,
                    peak_floor_dbfs: None,
                    post_note: config.post_note,
                    expected_fundamental_hz: Some(note.frequency_hz()),
                    permitted_pitch_error_cents: crate::domain::PitchErrorCents::try_new(600.0)?,
                    role: ScientificRole::Training,
                    tags: CaseTags {
                        waveform: Some(OscillatorWaveform::Saw),
                        note: Some(note),
                        oscillator: Some(config.capture_oscillator),
                        protocol_revision: LFO_RATE_LAW_V2_REVISION.to_string(),
                        target_revision: config.target_revision.clone(),
                        ..Default::default()
                    },
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::protocols::{CaptureProtocol, lfo_rate_law_v2::LfoRateLawV2};

    #[test]
    fn low_rates_have_long_capture_and_carrier_sits_above_modulation_band() {
        let protocol = LfoRateLawV2;
        let config = protocol.default_config("rev2-emulation-v1").unwrap();
        let cases = protocol.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 9);
        assert_eq!(cases[0].capture.get(), 120.0);
        assert_eq!(cases[1].capture.get(), 40.0);
        assert_eq!(cases[2].capture.get(), 16.0);
        assert!(
            cases
                .iter()
                .all(|case| case.stimulus.as_ref().unwrap().note.get() == 96)
        );
    }
}
