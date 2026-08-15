use crate::{
    domain::{
        BipolarUnit, CaptureCase, CaseKind, CaseTags, MidiNote, NoteStimulus, OscillatorWaveform,
        ParameterSetting,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config, role_by_index, sort_cases_by_seed,
    },
};

pub const CONTROL_LAW_PITCH_V1_ID: &str = "control-law-pitch-v1";
pub const CONTROL_LAW_PITCH_V1_REVISION: &str = "control-law-pitch-v1";

#[derive(Clone, Debug, Default)]
pub struct ControlLawPitchV1;

impl ControlLawPitchV1 {
    pub fn default_config(
        target_revision: impl Into<String>,
    ) -> Result<ProtocolConfig, ProtocolError> {
        base_config(target_revision, "control-law-pitch-order-v1", 1.0)
    }
}

impl CaptureProtocol for ControlLawPitchV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: CONTROL_LAW_PITCH_V1_ID.to_string(),
            revision: CONTROL_LAW_PITCH_V1_REVISION.to_string(),
        }
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.pitch_control {
            return Err(ProtocolError::MissingCapability(
                "coarse and fine oscillator pitch",
            ));
        }
        if capabilities.min_midi_note.get() > 24 || capabilities.max_midi_note.get() < 96 {
            return Err(ProtocolError::MissingCapability("midi note range 24..=96"));
        }
        Ok(())
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        let mut cases = Vec::with_capacity(143);
        for (index, raw_note) in (24u8..=96).enumerate() {
            let note = MidiNote::try_new(raw_note)?;
            cases.push(pitch_case(
                config,
                format!("note/raw-{raw_note:03}"),
                note,
                Vec::new(),
                Some(note.frequency_hz()),
                index,
            )?);
        }
        for (index, semitones) in (-24i16..=24).enumerate() {
            cases.push(pitch_case(
                config,
                format!("coarse/semitones-{semitones:+03}"),
                MidiNote::try_new(60)?,
                vec![ParameterSetting::OscillatorTuneSemitones {
                    oscillator: config.oscillator,
                    semitones,
                }],
                None,
                index,
            )?);
        }
        for (index, raw) in (0u8..=100).step_by(5).enumerate() {
            let normalized = f32::from(raw) / 50.0 - 1.0;
            cases.push(pitch_case(
                config,
                format!("fine/raw-{raw:03}"),
                MidiNote::try_new(60)?,
                vec![ParameterSetting::OscillatorFineTune {
                    oscillator: config.oscillator,
                    normalized: BipolarUnit::try_new(normalized)?,
                }],
                None,
                index,
            )?);
        }
        sort_cases_by_seed(&config.capture_order_seed, &mut cases);
        Ok(cases)
    }
}

fn pitch_case(
    config: &ProtocolConfig,
    slug: String,
    note: MidiNote,
    mut settings: Vec<ParameterSetting>,
    expected: Option<crate::domain::FrequencyHz>,
    role_index: usize,
) -> Result<CaptureCase, ProtocolError> {
    settings.insert(
        0,
        ParameterSetting::OscillatorWaveform {
            oscillator: config.oscillator,
            waveform: OscillatorWaveform::Saw,
        },
    );
    Ok(CaptureCase {
        id: format!("{CONTROL_LAW_PITCH_V1_ID}/{slug}"),
        kind: CaseKind::Stimulated,
        settings,
        stimulus: Some(NoteStimulus {
            note,
            velocity: config.velocity,
        }),
        settle: config.settle,
        attack_discard: config.attack_discard,
        capture: config.stimulated_capture,
        post_note: config.post_note,
        expected_fundamental_hz: expected,
        permitted_pitch_error_cents: config.permitted_pitch_error_cents,
        role: role_by_index(role_index),
        tags: CaseTags {
            waveform: Some(OscillatorWaveform::Saw),
            note: Some(note),
            pulse_width: None,
            oscillator: Some(config.oscillator),
            protocol_revision: CONTROL_LAW_PITCH_V1_REVISION.to_string(),
            target_revision: config.target_revision.clone(),
        },
        note_off_offset: None,
        rms_floor_dbfs: None,
        peak_floor_dbfs: None,
    })
}

#[cfg(test)]
mod tests {
    use crate::protocols::{CaptureProtocol, ControlLawPitchV1};

    #[test]
    fn builds_note_coarse_and_fine_grids() {
        let config = ControlLawPitchV1::default_config("target-v1").unwrap();
        let cases = ControlLawPitchV1.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 143);
        assert!(cases.iter().any(|case| case.id.contains("note/raw-069")));
        assert!(
            cases
                .iter()
                .any(|case| case.id.contains("coarse/semitones-+00"))
        );
        assert!(cases.iter().any(|case| case.id.contains("fine/raw-050")));
    }
}
