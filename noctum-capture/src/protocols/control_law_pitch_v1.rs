use crate::{
    domain::{
        BipolarUnit, CaptureCase, CaseKind, CaseTags, MidiNote, NoteStimulus, OscillatorWaveform,
        ParameterSetting, ScientificRole,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config,
    },
};

pub const CONTROL_LAW_PITCH_V1_ID: &str = "control-law-pitch-v1";
pub const CONTROL_LAW_PITCH_V1_REVISION: &str = "control-law-pitch-v1";

pub const PITCH_FIRST_NOTE: u8 = 24;
pub const PITCH_LAST_NOTE: u8 = 96;
pub const FINE_TUNE_NOTE: u8 = 60;
pub const FINE_TUNE_STEPS: [f32; 5] = [-1.0, -0.5, 0.0, 0.5, 1.0];

#[derive(Clone, Debug, Default)]
pub struct ControlLawPitchV1;

impl CaptureProtocol for ControlLawPitchV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: CONTROL_LAW_PITCH_V1_ID.to_string(),
            revision: CONTROL_LAW_PITCH_V1_REVISION.to_string(),
        }
    }

    fn default_config(&self, target_revision: &str) -> Result<ProtocolConfig, ProtocolError> {
        base_config(CONTROL_LAW_PITCH_V1_REVISION, target_revision)
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.pitch_control {
            return Err(ProtocolError::MissingCapability("pitch control"));
        }
        if capabilities.oscillators.is_empty() {
            return Err(ProtocolError::MissingCapability("at least one oscillator"));
        }
        if !capabilities.waveforms.contains(&OscillatorWaveform::Saw) {
            return Err(ProtocolError::MissingCapability("saw waveform"));
        }
        if capabilities.min_midi_note.get() > PITCH_FIRST_NOTE
            || capabilities.max_midi_note.get() < PITCH_LAST_NOTE
        {
            return Err(ProtocolError::MissingCapability("midi note range 24..=96"));
        }
        Ok(())
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        let mut cases = Vec::new();
        for note_number in PITCH_FIRST_NOTE..=PITCH_LAST_NOTE {
            let note = MidiNote::try_new(note_number)?;
            cases.push(note_case(
                config,
                note,
                Vec::new(),
                &format!("midi-{note_number:03}"),
            ));
        }
        let wide_tolerance = crate::domain::PitchErrorCents::try_new(200.0)?;
        for step in FINE_TUNE_STEPS {
            let normalized = BipolarUnit::try_new(step)?;
            let setting = ParameterSetting::OscillatorFineTune {
                oscillator: config.capture_oscillator,
                normalized,
            };
            let label = format!("fine-{:03}", (step * 100.0 + 100.0).round() as i32);
            let note = MidiNote::try_new(FINE_TUNE_NOTE)?;
            let mut case = note_case(config, note, vec![setting], &label);
            case.permitted_pitch_error_cents = wide_tolerance;
            cases.push(case);
        }
        Ok(cases)
    }
}

fn note_case(
    config: &ProtocolConfig,
    note: MidiNote,
    extra_settings: Vec<ParameterSetting>,
    label: &str,
) -> CaptureCase {
    let mut settings = vec![ParameterSetting::OscillatorWaveform {
        oscillator: config.capture_oscillator,
        waveform: OscillatorWaveform::Saw,
    }];
    settings.extend(extra_settings);
    CaptureCase {
        id: format!("{CONTROL_LAW_PITCH_V1_REVISION}/{label}"),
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
            waveform: Some(OscillatorWaveform::Saw),
            note: Some(note),
            pulse_width: None,
            oscillator: Some(config.capture_oscillator),
            protocol_revision: CONTROL_LAW_PITCH_V1_REVISION.to_string(),
            target_revision: config.target_revision.clone(),
            ..Default::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use crate::protocols::{CaptureProtocol, control_law_pitch_v1::ControlLawPitchV1};

    #[test]
    fn builds_note_grid_and_fine_tune_sweep() {
        let protocol = ControlLawPitchV1;
        let config = protocol.default_config("pro2-v1").unwrap();
        let cases = protocol.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 73 + 5);
        assert!(
            cases
                .iter()
                .any(|case| case.id == "control-law-pitch-v1/midi-024")
        );
        assert!(
            cases
                .iter()
                .any(|case| case.id == "control-law-pitch-v1/midi-096")
        );
        assert!(
            cases
                .iter()
                .any(|case| case.id == "control-law-pitch-v1/fine-100")
        );
        assert!(
            cases
                .iter()
                .any(|case| case.id == "control-law-pitch-v1/fine-200")
        );
        let ids: std::collections::BTreeSet<_> = cases.iter().map(|case| case.id.clone()).collect();
        assert_eq!(ids.len(), cases.len());
    }
}
