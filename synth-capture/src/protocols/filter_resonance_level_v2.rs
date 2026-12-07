//! Resonance peak against filter input level, at raw resonance resolution.
//!
//! Version 1 stepped resonance in coarse fractions. This version sweeps the
//! raw 0..=127 Peak step through the region where the peak sharpens into
//! self-oscillation, at five noise levels, each with its own open-filter
//! reference. Takes are long enough that a peak narrower than 3 Hz resolves
//! at a 2^16-point analysis.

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

pub const FILTER_RESONANCE_LEVEL_V2_ID: &str = "filter-resonance-level-v2";
pub const FILTER_RESONANCE_LEVEL_V2_REVISION: &str = "filter-resonance-level-v2";

pub const RESONANCE_LEVEL_V2_NOTE: u8 = 60;
pub const RESONANCE_LEVEL_V2_CUTOFF: f32 = 0.5;
pub const RESONANCE_LEVEL_V2_NOISE_STEPS: [f32; 5] = [0.125, 0.25, 0.5, 0.75, 1.0];
pub const RESONANCE_LEVEL_V2_BASE_RAW_STEPS: [u16; 8] = [0, 64, 89, 102, 108, 112, 114, 116];
/// Last raw step swept, one below the 4-pole onset measured by
/// `filter-self-oscillation-v1` at the same cutoff. Steps above the base list
/// run consecutively up to this value. Measured onset on the Peak (firmware
/// 2.2, cutoff 0.5, 4-pole) is raw 119, so the sweep ends at 118.
pub const RESONANCE_LEVEL_V2_LAST_RAW_STEP: u16 = 118;
const RAW_MAX: f32 = 127.0;

#[derive(Clone, Debug, Default)]
pub struct FilterResonanceLevelV2;

pub fn resonance_raw_steps() -> Vec<u16> {
    let last_base = *RESONANCE_LEVEL_V2_BASE_RAW_STEPS
        .last()
        .expect("base steps are not empty");
    let mut steps = RESONANCE_LEVEL_V2_BASE_RAW_STEPS.to_vec();
    steps.extend(last_base + 1..=RESONANCE_LEVEL_V2_LAST_RAW_STEP);
    steps
}

impl CaptureProtocol for FilterResonanceLevelV2 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: FILTER_RESONANCE_LEVEL_V2_ID.to_string(),
            revision: FILTER_RESONANCE_LEVEL_V2_REVISION.to_string(),
        }
    }

    fn default_config(&self, target_revision: &str) -> Result<ProtocolConfig, ProtocolError> {
        let mut config = base_config(FILTER_RESONANCE_LEVEL_V2_REVISION, target_revision)?;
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
    for level in RESONANCE_LEVEL_V2_NOISE_STEPS {
        let level_label = format!("lvl{}", (level * 1000.0).round() as u32);
        cases.push(case(
            config,
            &format!("{level_label}/reference"),
            poles,
            [level, 1.0, 0.0],
        )?);
        for raw in resonance_raw_steps() {
            cases.push(case(
                config,
                &format!("{level_label}/r{raw}"),
                poles,
                [level, RESONANCE_LEVEL_V2_CUTOFF, f32::from(raw) / RAW_MAX],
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
    let note = MidiNote::try_new(RESONANCE_LEVEL_V2_NOTE)?;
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
        id: format!("{FILTER_RESONANCE_LEVEL_V2_REVISION}/{label}"),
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
            protocol_revision: FILTER_RESONANCE_LEVEL_V2_REVISION.to_string(),
            target_revision: config.target_revision.clone(),
            ..Default::default()
        },
    })
}

#[cfg(test)]
mod tests {
    use crate::{
        domain::ParameterSetting,
        protocols::{
            CaptureProtocol,
            filter_resonance_level_v2::{FilterResonanceLevelV2, resonance_raw_steps},
        },
    };

    #[test]
    fn steps_cover_the_requested_values_then_every_step_up_to_the_last() {
        let steps = resonance_raw_steps();
        assert_eq!(&steps[..8], &[0, 64, 89, 102, 108, 112, 114, 116]);
        assert!(steps.windows(2).all(|pair| pair[1] > pair[0]));
        assert!(steps[8..].windows(2).all(|pair| pair[1] == pair[0] + 1));
        assert!(steps.iter().all(|step| *step <= 126));
        assert_eq!(steps.last(), Some(&118));
    }

    #[test]
    fn builds_one_reference_per_level_ahead_of_its_resonance_sweep() {
        let protocol = FilterResonanceLevelV2;
        let config = protocol.default_config("peak-v1").unwrap();
        let cases = protocol.build_cases(&config).unwrap();
        let per_level = 1 + resonance_raw_steps().len();
        assert_eq!(cases.len(), 5 * per_level);
        assert_eq!(cases[0].id, "filter-resonance-level-v2/lvl125/reference");
        assert_eq!(
            cases[per_level].id,
            "filter-resonance-level-v2/lvl250/reference"
        );
        assert_eq!(
            cases.last().unwrap().id,
            format!(
                "filter-resonance-level-v2/lvl1000/r{}",
                resonance_raw_steps().last().unwrap()
            )
        );
        assert_eq!(config.stimulated_capture.get(), 8.0);
        let ids: std::collections::BTreeSet<_> = cases.iter().map(|case| &case.id).collect();
        assert_eq!(ids.len(), cases.len());
    }

    #[test]
    fn resonance_settings_round_trip_to_the_raw_step() {
        let protocol = FilterResonanceLevelV2;
        let config = protocol.default_config("peak-v1").unwrap();
        for case in protocol.build_cases(&config).unwrap() {
            let Some(raw) = case
                .id
                .rsplit_once("/r")
                .and_then(|(_, raw)| raw.parse::<u16>().ok())
            else {
                continue;
            };
            let resonance = case
                .settings
                .iter()
                .find_map(|setting| match setting {
                    ParameterSetting::FilterResonance(value) => Some(value.get()),
                    _ => None,
                })
                .unwrap();
            assert_eq!((resonance * 127.0).round() as u16, raw, "{}", case.id);
        }
    }

    #[test]
    fn rejects_targets_that_cannot_step_levels() {
        let protocol = FilterResonanceLevelV2;
        assert!(
            protocol
                .validate_target(&crate::targets::pro2_v1::capabilities())
                .is_err()
        );
        assert!(
            protocol
                .validate_target(&crate::targets::peak_v1::capabilities())
                .is_ok()
        );
    }
}
