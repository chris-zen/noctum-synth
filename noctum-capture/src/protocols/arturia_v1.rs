//! Revision-7 Arturia control matrices retained from the Tier A live rehearsal.
use crate::{
    domain::{
        BipolarUnit, CaptureCase, CaseKind, CaseTags, DurationSecs, EnvelopeSetting, MidiNote,
        NoteStimulus, OscillatorWaveform, ParameterSetting, ScientificRole, UnitInterval,
    },
    protocols::{
        AMP_ENV_SHAPE_V1_ID, CONTROL_LAW_CUTOFF_V1_ID, CONTROL_LAW_RESONANCE_V1_ID, ProtocolConfig,
        ProtocolError,
    },
};

pub(crate) fn cutoff_cases(config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
    let mut cases = Vec::with_capacity(65);
    for (index, raw) in (0u16..=128).step_by(2).enumerate() {
        let normalized = UnitInterval::try_new(f32::from(raw) / 128.0)?;
        cases.push(CaptureCase {
            id: format!("{CONTROL_LAW_CUTOFF_V1_ID}/raw-{raw:03}"),
            kind: CaseKind::Stimulated,
            settings: vec![
                ParameterSetting::NoiseLevel(UnitInterval::try_new(0.5)?),
                ParameterSetting::FilterCutoffNormalized(normalized),
                ParameterSetting::FilterResonance(UnitInterval::try_new(0.85)?),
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
            tags: control_tags(config),
            release_capture: DurationSecs::default(),
            note_off_offset: None,
            rms_floor_dbfs: Some(-70.0),
            peak_floor_dbfs: None,
        });
    }
    crate::protocols::sort_cases_by_seed(&config.capture_order_seed, &mut cases);
    Ok(cases)
}
pub(crate) fn resonance_cases(config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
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
                release_capture: DurationSecs::default(),
                tags: CaseTags {
                    waveform: None,
                    note: Some(MidiNote::try_new(60)?),
                    pulse_width: None,
                    oscillator: None,
                    protocol_revision: CONTROL_LAW_RESONANCE_V1_ID.to_string(),
                    target_revision: config.target_revision.clone(),
                    ..Default::default()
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
    crate::protocols::sort_cases_by_seed(&config.capture_order_seed, &mut cases);
    Ok(cases)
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
                oscillator: config.capture_oscillator,
                waveform: OscillatorWaveform::Saw,
            }];
            if filter {
                settings.extend([
                    ParameterSetting::FilterCutoffNormalized(UnitInterval::try_new(0.12)?),
                    ParameterSetting::FilterResonance(UnitInterval::try_new(0.15)?),
                    ParameterSetting::FilterEnvelopeAmount(BipolarUnit::try_new(0.75)?),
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
                release_capture: DurationSecs::default(),
                tags: CaseTags {
                    waveform: Some(OscillatorWaveform::Saw),
                    note: Some(MidiNote::try_new(60)?),
                    pulse_width: None,
                    oscillator: Some(config.capture_oscillator),
                    protocol_revision: protocol_id.to_string(),
                    target_revision: config.target_revision.clone(),
                    ..Default::default()
                },
                note_off_offset: (stage == "release").then_some(DurationSecs::try_new(2.0)?),
                rms_floor_dbfs: Some(-75.0),
                peak_floor_dbfs: None,
            });
        }
    }
    crate::protocols::sort_cases_by_seed(&config.capture_order_seed, &mut cases);
    Ok(cases)
}

fn control_tags(config: &ProtocolConfig) -> CaseTags {
    CaseTags {
        waveform: None,
        note: Some(MidiNote::try_new(60).expect("60 is valid")),
        pulse_width: None,
        oscillator: None,
        protocol_revision: CONTROL_LAW_CUTOFF_V1_ID.to_string(),
        target_revision: config.target_revision.clone(),
        ..Default::default()
    }
}

fn role_by_index(index: usize) -> ScientificRole {
    match index % 4 {
        1 => ScientificRole::Validation,
        3 => ScientificRole::Test,
        _ => ScientificRole::Training,
    }
}
