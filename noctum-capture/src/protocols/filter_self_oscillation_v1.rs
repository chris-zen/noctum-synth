//! Self-oscillation onset by raw resonance step, with no filter input.
//!
//! Every raw resonance step from 110 to 127 is held at three cutoffs on the
//! four-pole filter and at one cutoff on the two-pole filter, with the
//! oscillators muted so the only possible signal is the filter ringing on its
//! own noise. Two noise-driven two-pole takes at the top steps show whether
//! the two-pole filter also compresses a driven resonance.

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

pub const FILTER_SELF_OSCILLATION_V1_ID: &str = "filter-self-oscillation-v1";
pub const FILTER_SELF_OSCILLATION_V1_REVISION: &str = "filter-self-oscillation-v1";

pub const SELF_OSCILLATION_NOTE: u8 = 60;
pub const SELF_OSCILLATION_RAW_FIRST: u16 = 110;
pub const SELF_OSCILLATION_RAW_MAX: u16 = 127;
pub const FOUR_POLE_CUTOFFS: [f32; 3] = [0.3, 0.5, 0.7];
pub const TWO_POLE_CUTOFF: f32 = 0.5;
pub const TWO_POLE_NOISE_LEVEL: f32 = 0.25;
pub const TWO_POLE_NOISE_RAW_STEPS: [u16; 2] = [120, 127];

#[derive(Clone, Debug, Default)]
pub struct FilterSelfOscillationV1;

impl CaptureProtocol for FilterSelfOscillationV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: FILTER_SELF_OSCILLATION_V1_ID.to_string(),
            revision: FILTER_SELF_OSCILLATION_V1_REVISION.to_string(),
        }
    }

    fn default_config(&self, target_revision: &str) -> Result<ProtocolConfig, ProtocolError> {
        let mut config = base_config(FILTER_SELF_OSCILLATION_V1_REVISION, target_revision)?;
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
        cases_for(config, true)
    }

    fn build_cases_for_target(
        &self,
        config: &ProtocolConfig,
        capabilities: &TargetCapabilities,
    ) -> Result<Vec<CaptureCase>, ProtocolError> {
        cases_for(
            config,
            capabilities
                .filter_topologies
                .contains(&FilterTopology::LowPass2Pole),
        )
    }
}

fn cases_for(config: &ProtocolConfig, two_pole: bool) -> Result<Vec<CaptureCase>, ProtocolError> {
    let mut cases = Vec::new();
    for cutoff in FOUR_POLE_CUTOFFS {
        for raw in SELF_OSCILLATION_RAW_FIRST..=SELF_OSCILLATION_RAW_MAX {
            cases.push(case(
                config,
                &format!("p4/c{}/r{raw}", percent(cutoff)),
                Spec {
                    poles: FilterPoles::Four,
                    cutoff,
                    raw,
                    noise_level: None,
                },
            )?);
        }
    }
    if two_pole {
        for raw in SELF_OSCILLATION_RAW_FIRST..=SELF_OSCILLATION_RAW_MAX {
            cases.push(case(
                config,
                &format!("p2/c{}/r{raw}", percent(TWO_POLE_CUTOFF)),
                Spec {
                    poles: FilterPoles::Two,
                    cutoff: TWO_POLE_CUTOFF,
                    raw,
                    noise_level: None,
                },
            )?);
        }
        for raw in TWO_POLE_NOISE_RAW_STEPS {
            cases.push(case(
                config,
                &format!(
                    "p2/c{}/noise{}/r{raw}",
                    percent(TWO_POLE_CUTOFF),
                    percent(TWO_POLE_NOISE_LEVEL)
                ),
                Spec {
                    poles: FilterPoles::Two,
                    cutoff: TWO_POLE_CUTOFF,
                    raw,
                    noise_level: Some(TWO_POLE_NOISE_LEVEL),
                },
            )?);
        }
    }
    Ok(cases)
}

fn percent(value: f32) -> u32 {
    (value * 100.0).round() as u32
}

struct Spec {
    poles: FilterPoles,
    cutoff: f32,
    raw: u16,
    noise_level: Option<f32>,
}

fn case(config: &ProtocolConfig, label: &str, spec: Spec) -> Result<CaptureCase, ProtocolError> {
    let note = MidiNote::try_new(SELF_OSCILLATION_NOTE)?;
    let mut settings = Vec::new();
    match spec.noise_level {
        Some(level) => {
            settings.push(ParameterSetting::OscillatorWaveform {
                oscillator: config.capture_oscillator,
                waveform: OscillatorWaveform::Noise,
            });
            settings.push(ParameterSetting::NoiseLevel(UnitInterval::try_new(level)?));
        }
        None => settings.push(ParameterSetting::OscillatorLevel {
            oscillator: config.capture_oscillator,
            normalized: UnitInterval::try_new(0.0)?,
        }),
    }
    settings.push(ParameterSetting::FilterPoles(spec.poles));
    settings.push(ParameterSetting::FilterCutoffNormalized(
        UnitInterval::try_new(spec.cutoff)?,
    ));
    settings.push(ParameterSetting::FilterResonance(UnitInterval::try_new(
        f32::from(spec.raw) / f32::from(SELF_OSCILLATION_RAW_MAX),
    )?));
    Ok(CaptureCase {
        id: format!("{FILTER_SELF_OSCILLATION_V1_REVISION}/{label}"),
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
            waveform: spec.noise_level.map(|_| OscillatorWaveform::Noise),
            note: Some(note),
            oscillator: Some(config.capture_oscillator),
            filter_poles: Some(spec.poles),
            protocol_revision: FILTER_SELF_OSCILLATION_V1_REVISION.to_string(),
            target_revision: config.target_revision.clone(),
            ..Default::default()
        },
    })
}

#[cfg(test)]
mod tests {
    use crate::{
        domain::{FilterPoles, ParameterSetting},
        protocols::{CaptureProtocol, filter_self_oscillation_v1::FilterSelfOscillationV1},
    };

    #[test]
    fn covers_every_raw_step_at_three_four_pole_cutoffs_and_one_two_pole_cutoff() {
        let protocol = FilterSelfOscillationV1;
        let config = protocol.default_config("peak-v1").unwrap();
        let cases = protocol.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 3 * 18 + 18 + 2);
        let ids: std::collections::BTreeSet<_> = cases.iter().map(|case| &case.id).collect();
        assert_eq!(ids.len(), cases.len());
        assert!(
            cases
                .iter()
                .any(|case| case.id == "filter-self-oscillation-v1/p4/c30/r110")
        );
        assert!(
            cases
                .iter()
                .any(|case| case.id == "filter-self-oscillation-v1/p4/c70/r127")
        );
        assert!(
            cases
                .iter()
                .any(|case| case.id == "filter-self-oscillation-v1/p2/c50/noise25/r120")
        );
    }

    #[test]
    fn resonance_settings_round_trip_to_the_raw_step() {
        let protocol = FilterSelfOscillationV1;
        let config = protocol.default_config("peak-v1").unwrap();
        for case in protocol.build_cases(&config).unwrap() {
            let raw: u16 = case.id.rsplit_once("/r").unwrap().1.parse().unwrap();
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
    fn two_pole_cases_are_dropped_for_four_pole_only_targets() {
        let protocol = FilterSelfOscillationV1;
        let config = protocol.default_config("rev2-v1").unwrap();
        let mut capabilities = crate::targets::peak_v1::capabilities();
        capabilities.filter_topologies = vec![crate::domain::FilterTopology::LowPass4Pole];
        let cases = protocol
            .build_cases_for_target(&config, &capabilities)
            .unwrap();
        assert_eq!(cases.len(), 3 * 18);
        assert!(
            cases
                .iter()
                .all(|case| case.tags.filter_poles == Some(FilterPoles::Four))
        );
    }

    #[test]
    fn input_free_cases_mute_the_oscillator_and_noise_cases_do_not() {
        let protocol = FilterSelfOscillationV1;
        let config = protocol.default_config("peak-v1").unwrap();
        let cases = protocol.build_cases(&config).unwrap();
        let silent = cases
            .iter()
            .filter(|case| {
                case.settings.iter().any(|setting| {
                    matches!(setting, ParameterSetting::OscillatorLevel { normalized, .. } if normalized.get() == 0.0)
                })
            })
            .count();
        assert_eq!(silent, 3 * 18 + 18);
    }

    #[test]
    fn rejects_targets_that_cannot_step_levels() {
        let protocol = FilterSelfOscillationV1;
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
