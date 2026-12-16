//! Resonance peak against filter input level: a noise-driven resonance sweep at
//! one cutoff, repeated at several noise levels, each with its own open-filter
//! reference. Shows the resonance law below self-oscillation and how far the
//! peak compresses as the filter is driven harder.

use crate::{
    domain::{
        CaptureCase, CaseKind, CaseTags, DurationSecs, FilterPoles, FilterTopology, MidiNote,
        NoteStimulus, OscillatorWaveform, ParameterSetting, ScientificRole, UnitInterval,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config,
    },
};

pub const FILTER_RESONANCE_LEVEL_V1_ID: &str = "filter-resonance-level-v1";
pub const FILTER_RESONANCE_LEVEL_V1_REVISION: &str = "filter-resonance-level-v1";

pub const RESONANCE_LEVEL_NOTE: u8 = 60;
pub const RESONANCE_LEVEL_CUTOFF: f32 = 0.5;
pub const RESONANCE_LEVEL_NOISE_STEPS: [f32; 3] = [0.25, 0.5, 1.0];
pub const RESONANCE_LEVEL_RESONANCE_STEPS: [f32; 5] = [0.0, 0.5, 0.7, 0.8, 0.9];

#[derive(Clone, Debug, Default)]
pub struct FilterResonanceLevelV1;

impl CaptureProtocol for FilterResonanceLevelV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: FILTER_RESONANCE_LEVEL_V1_ID.to_string(),
            revision: FILTER_RESONANCE_LEVEL_V1_REVISION.to_string(),
        }
    }

    fn default_config(&self, target_revision: &str) -> Result<ProtocolConfig, ProtocolError> {
        let mut config = base_config(FILTER_RESONANCE_LEVEL_V1_REVISION, target_revision)?;
        config.stimulated_capture = DurationSecs::try_new(8.0)?;
        Ok(config)
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.has_resonant_filter {
            return Err(ProtocolError::MissingCapability("resonant filter"));
        }
        if !capabilities.waveforms.contains(&OscillatorWaveform::Noise) {
            return Err(ProtocolError::MissingCapability("noise waveform"));
        }
        if !capabilities.supports_level_nonlinearity {
            return Err(ProtocolError::MissingCapability("level nonlinearity sweep"));
        }
        Ok(())
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        cases_with_poles(config, Some(FilterPoles::Four))
    }

    fn build_cases_for_target(
        &self,
        config: &ProtocolConfig,
        capabilities: &TargetCapabilities,
    ) -> Result<Vec<CaptureCase>, ProtocolError> {
        let poles = capabilities
            .filter_topologies
            .contains(&FilterTopology::LowPass4Pole)
            .then_some(FilterPoles::Four);
        cases_with_poles(config, poles)
    }
}

fn cases_with_poles(
    config: &ProtocolConfig,
    poles: Option<FilterPoles>,
) -> Result<Vec<CaptureCase>, ProtocolError> {
    let mut cases = Vec::new();
    for level in RESONANCE_LEVEL_NOISE_STEPS {
        let level_label = format!("lvl{}", (level * 100.0).round() as u32);
        cases.push(case(
            config,
            &format!("{level_label}/reference"),
            poles,
            [level, 1.0, 0.0],
        )?);
        for resonance in RESONANCE_LEVEL_RESONANCE_STEPS {
            cases.push(case(
                config,
                &format!("{level_label}/r{}", (resonance * 100.0).round() as u32),
                poles,
                [level, RESONANCE_LEVEL_CUTOFF, resonance],
            )?);
        }
    }
    Ok(cases)
}

fn case(
    config: &ProtocolConfig,
    label: &str,
    poles: Option<FilterPoles>,
    [level, cutoff, resonance]: [f32; 3],
) -> Result<CaptureCase, ProtocolError> {
    let note = MidiNote::try_new(RESONANCE_LEVEL_NOTE)?;
    let mut settings = vec![
        ParameterSetting::OscillatorWaveform {
            oscillator: config.capture_oscillator,
            waveform: OscillatorWaveform::Noise,
        },
        ParameterSetting::NoiseLevel(UnitInterval::try_new(level)?),
    ];
    if let Some(poles) = poles {
        settings.push(ParameterSetting::FilterPoles(poles));
    }
    settings.push(ParameterSetting::FilterCutoffNormalized(
        UnitInterval::try_new(cutoff)?,
    ));
    settings.push(ParameterSetting::FilterResonance(UnitInterval::try_new(
        resonance,
    )?));
    Ok(CaptureCase {
        id: format!("{FILTER_RESONANCE_LEVEL_V1_REVISION}/{label}"),
        kind: CaseKind::Response,
        settings,
        stimulus: Some(NoteStimulus {
            note,
            velocity: config.velocity,
        }),
        settle: config.settle,
        attack_discard: config.attack_discard,
        capture: config.stimulated_capture,
        release_capture: DurationSecs::default(),
        note_off_offset: None,
        rms_floor_dbfs: None,
        peak_floor_dbfs: None,
        post_note: config.post_note,
        expected_fundamental_hz: None,
        permitted_pitch_error_cents: config.permitted_pitch_error_cents,
        role: ScientificRole::Training,
        tags: CaseTags {
            waveform: Some(OscillatorWaveform::Noise),
            note: Some(note),
            oscillator: Some(config.capture_oscillator),
            filter_poles: poles,
            protocol_revision: FILTER_RESONANCE_LEVEL_V1_REVISION.to_string(),
            target_revision: config.target_revision.clone(),
            ..Default::default()
        },
    })
}

#[cfg(test)]
mod tests {
    use crate::{
        domain::ParameterSetting,
        protocols::{CaptureProtocol, filter_resonance_level_v1::FilterResonanceLevelV1},
    };

    #[test]
    fn builds_one_reference_per_level_ahead_of_its_resonance_sweep() {
        let protocol = FilterResonanceLevelV1;
        let config = protocol.default_config("peak-v1").unwrap();
        let cases = protocol.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 3 * (1 + 5));
        assert_eq!(cases[0].id, "filter-resonance-level-v1/lvl25/reference");
        assert_eq!(cases[6].id, "filter-resonance-level-v1/lvl50/reference");
        assert_eq!(cases[17].id, "filter-resonance-level-v1/lvl100/r90");
        assert!(cases.iter().all(|case| {
            case.settings
                .iter()
                .any(|setting| matches!(setting, ParameterSetting::NoiseLevel(_)))
        }));
    }

    #[test]
    fn rejects_targets_that_cannot_step_levels() {
        let protocol = FilterResonanceLevelV1;
        assert!(
            protocol
                .validate_target(&crate::targets::pro2_v1::capabilities())
                .is_err()
        );
        assert!(
            protocol
                .validate_target(&crate::targets::rev2_v1::capabilities())
                .is_ok()
        );
    }
}
