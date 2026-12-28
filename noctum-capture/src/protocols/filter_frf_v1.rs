use crate::{
    domain::{
        CaptureCase, CaseKind, CaseTags, FilterId, FilterPoles, FilterTopology, MidiNote,
        NoteStimulus, OscillatorWaveform, ParameterSetting, ScientificRole, UnitInterval,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config,
    },
};

pub const FILTER_FRF_V1_ID: &str = "filter-frf-v1";
pub const FILTER_FRF_V1_REVISION: &str = "filter-frf-v1";

pub const FRF_DRIVE_NOTE: u8 = 60;
pub const FRF_CUTOFF_STEPS: [f32; 4] = [0.2, 0.4, 0.6, 0.8];
pub const FRF_RESONANCE_STEPS: [f32; 3] = [0.0, 0.5, 0.9];
pub const FRF_FILTER2_MODE_STEPS: [f32; 3] = [0.0, 0.5, 1.0];

#[derive(Clone, Copy)]
struct FrfCondition {
    filter: FilterId,
    poles: Option<FilterPoles>,
    cutoff: UnitInterval,
    resonance: UnitInterval,
    mode: UnitInterval,
    band_pass: UnitInterval,
}

#[derive(Clone, Debug, Default)]
pub struct FilterFrfV1;

impl CaptureProtocol for FilterFrfV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: FILTER_FRF_V1_ID.to_string(),
            revision: FILTER_FRF_V1_REVISION.to_string(),
        }
    }

    fn default_config(&self, target_revision: &str) -> Result<ProtocolConfig, ProtocolError> {
        let mut config = base_config(FILTER_FRF_V1_REVISION, target_revision)?;
        config.stimulated_capture = crate::domain::DurationSecs::try_new(8.0)?;
        Ok(config)
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.has_resonant_filter {
            return Err(ProtocolError::MissingCapability("resonant filter"));
        }
        if !capabilities.waveforms.contains(&OscillatorWaveform::Noise) {
            return Err(ProtocolError::MissingCapability("noise waveform"));
        }
        Ok(())
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        build_cases(config, true, &[FilterPoles::Four])
    }

    fn build_cases_for_target(
        &self,
        config: &ProtocolConfig,
        capabilities: &TargetCapabilities,
    ) -> Result<Vec<CaptureCase>, ProtocolError> {
        let mut poles = Vec::new();
        if capabilities
            .filter_topologies
            .contains(&FilterTopology::LowPass2Pole)
        {
            poles.push(FilterPoles::Two);
        }
        if capabilities
            .filter_topologies
            .contains(&FilterTopology::LowPass4Pole)
        {
            poles.push(FilterPoles::Four);
        }
        if poles.is_empty() {
            poles.push(FilterPoles::Four);
        }
        build_cases(config, capabilities.has_filter2, &poles)
    }
}

fn build_cases(
    config: &ProtocolConfig,
    include_filter2: bool,
    filter1_poles: &[FilterPoles],
) -> Result<Vec<CaptureCase>, ProtocolError> {
    let note = MidiNote::try_new(FRF_DRIVE_NOTE)?;
    let mut cases = Vec::new();
    cases.push(frf_case(
        config,
        note,
        "reference",
        FrfCondition {
            filter: FilterId::One,
            poles: filter1_poles.last().copied(),
            cutoff: UnitInterval::try_new(1.0)?,
            resonance: UnitInterval::try_new(0.0)?,
            mode: UnitInterval::try_new(0.0)?,
            band_pass: UnitInterval::try_new(0.0)?,
        },
    )?);
    for &poles in filter1_poles {
        for &cutoff in &FRF_CUTOFF_STEPS {
            for &resonance in &FRF_RESONANCE_STEPS {
                let pole_label = match poles {
                    FilterPoles::Two => "2p",
                    FilterPoles::Four => "4p",
                };
                let label = format!(
                    "f1-{pole_label}-c{}-r{}",
                    (cutoff * 100.0).round() as u32,
                    (resonance * 100.0).round() as u32
                );
                cases.push(frf_case(
                    config,
                    note,
                    &label,
                    FrfCondition {
                        filter: FilterId::One,
                        poles: Some(poles),
                        cutoff: UnitInterval::try_new(cutoff)?,
                        resonance: UnitInterval::try_new(resonance)?,
                        mode: UnitInterval::try_new(0.0)?,
                        band_pass: UnitInterval::try_new(0.0)?,
                    },
                )?);
            }
        }
    }
    if include_filter2 {
        for &cutoff in &FRF_CUTOFF_STEPS {
            for &resonance in &FRF_RESONANCE_STEPS {
                let label = format!(
                    "f2-lp-c{}-r{}",
                    (cutoff * 100.0).round() as u32,
                    (resonance * 100.0).round() as u32
                );
                cases.push(frf_case(
                    config,
                    note,
                    &label,
                    FrfCondition {
                        filter: FilterId::Two,
                        poles: None,
                        cutoff: UnitInterval::try_new(cutoff)?,
                        resonance: UnitInterval::try_new(resonance)?,
                        mode: UnitInterval::try_new(0.0)?,
                        band_pass: UnitInterval::try_new(0.0)?,
                    },
                )?);
            }
        }
        for &mode in &FRF_FILTER2_MODE_STEPS {
            let label = format!("f2-mode-{}", (mode * 100.0).round() as u32);
            cases.push(frf_case(
                config,
                note,
                &label,
                FrfCondition {
                    filter: FilterId::Two,
                    poles: None,
                    cutoff: UnitInterval::try_new(0.5)?,
                    resonance: UnitInterval::try_new(0.5)?,
                    mode: UnitInterval::try_new(mode)?,
                    band_pass: UnitInterval::try_new(0.0)?,
                },
            )?);
        }
        cases.push(frf_case(
            config,
            note,
            "f2-band-pass",
            FrfCondition {
                filter: FilterId::Two,
                poles: None,
                cutoff: UnitInterval::try_new(0.5)?,
                resonance: UnitInterval::try_new(0.5)?,
                mode: UnitInterval::try_new(0.0)?,
                band_pass: UnitInterval::try_new(1.0)?,
            },
        )?);
    }
    Ok(cases)
}

fn frf_case(
    config: &ProtocolConfig,
    note: MidiNote,
    label: &str,
    condition: FrfCondition,
) -> Result<CaptureCase, ProtocolError> {
    let mut settings = vec![
        ParameterSetting::OscillatorWaveform {
            oscillator: config.capture_oscillator,
            waveform: OscillatorWaveform::Noise,
        },
        ParameterSetting::FilterSelection(condition.filter),
    ];
    match condition.filter {
        FilterId::One => {
            if let Some(poles) = condition.poles {
                settings.push(ParameterSetting::FilterPoles(poles));
            }
            settings.push(ParameterSetting::FilterCutoffNormalized(condition.cutoff));
            settings.push(ParameterSetting::FilterResonance(condition.resonance));
        }
        FilterId::Two => {
            settings.push(ParameterSetting::Filter2CutoffNormalized(condition.cutoff));
            settings.push(ParameterSetting::Filter2Resonance(condition.resonance));
            settings.push(ParameterSetting::Filter2Mode(condition.mode));
            settings.push(ParameterSetting::Filter2BandPass(condition.band_pass));
        }
    }
    Ok(CaptureCase {
        id: format!("{FILTER_FRF_V1_REVISION}/{label}"),
        kind: CaseKind::Response,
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
        expected_fundamental_hz: None,
        permitted_pitch_error_cents: config.permitted_pitch_error_cents,
        role: ScientificRole::Training,
        tags: CaseTags {
            waveform: Some(OscillatorWaveform::Noise),
            note: Some(note),
            pulse_width: None,
            oscillator: Some(config.capture_oscillator),
            filter_poles: condition.poles,
            repetition: None,
            voice_cycle_position: None,
            protocol_revision: FILTER_FRF_V1_REVISION.to_string(),
            target_revision: config.target_revision.clone(),
        },
    })
}

#[cfg(test)]
mod tests {
    use crate::{
        domain::{CaseKind, FilterId, FilterPoles, ParameterSetting},
        protocols::{CaptureProtocol, filter_frf_v1::FilterFrfV1},
    };

    #[test]
    fn builds_reference_and_condition_grid() {
        let protocol = FilterFrfV1;
        let config = protocol.default_config("pro2-v1").unwrap();
        let cases = protocol.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 1 + 4 * 3 + 4 * 3 + 3 + 1);
        assert_eq!(cases[0].id, "filter-frf-v1/reference");
        let ids: std::collections::BTreeSet<_> = cases.iter().map(|case| case.id.clone()).collect();
        assert_eq!(ids.len(), cases.len());
        assert!(
            cases
                .iter()
                .any(|case| case.id == "filter-frf-v1/f2-mode-50")
        );
        assert!(
            cases
                .iter()
                .any(|case| case.id == "filter-frf-v1/f2-band-pass")
        );
    }

    #[test]
    fn rev2_matrix_has_two_and_four_pole_filter_one_only() {
        let protocol = FilterFrfV1;
        let capabilities = crate::targets::rev2_v1::capabilities();
        let config = protocol.default_config("rev2-v1").unwrap();
        let cases = protocol
            .build_cases_for_target(&config, &capabilities)
            .unwrap();
        assert_eq!(cases.len(), 1 + 2 * 4 * 3);
        assert!(cases.iter().all(|case| case.kind == CaseKind::Response));
        assert!(
            cases
                .iter()
                .all(|case| !case.settings.iter().any(|setting| {
                    matches!(
                        setting,
                        ParameterSetting::FilterSelection(FilterId::Two)
                            | ParameterSetting::Filter2CutoffNormalized(_)
                            | ParameterSetting::Filter2Resonance(_)
                            | ParameterSetting::Filter2Mode(_)
                            | ParameterSetting::Filter2BandPass(_)
                    )
                }))
        );
        for poles in [FilterPoles::Two, FilterPoles::Four] {
            assert!(cases.iter().any(|case| {
                case.settings
                    .contains(&ParameterSetting::FilterPoles(poles))
                    && case.tags.filter_poles == Some(poles)
            }));
        }
    }
}
