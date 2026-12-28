//! Filter-stage distortion with the filter closed.
//!
//! A saw is held on a low note at two low cutoffs on the four-pole filter with
//! no resonance, stepping oscillator level and Overdrive. Harmonic ratios and
//! output RMS show whether the stages themselves distort more as the level
//! into them rises.

use crate::{
    domain::{
        CaptureCase, CaseKind, CaseTags, FilterPoles, FilterTopology, MidiNote, NoteStimulus,
        OscillatorWaveform, ParameterSetting, ScientificRole, UnitInterval,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config,
    },
};

pub const FILTER_STAGE_DRIVE_V1_ID: &str = "filter-stage-drive-v1";
pub const FILTER_STAGE_DRIVE_V1_REVISION: &str = "filter-stage-drive-v1";

pub const STAGE_DRIVE_NOTE: u8 = 48;
pub const STAGE_DRIVE_LEVELS: [f32; 4] = [0.25, 0.5, 0.75, 1.0];
pub const STAGE_DRIVE_CUTOFFS: [f32; 2] = [0.35, 0.45];
pub const STAGE_DRIVE_OVERDRIVES: [f32; 2] = [0.0, 0.33];

#[derive(Clone, Debug, Default)]
pub struct FilterStageDriveV1;

impl CaptureProtocol for FilterStageDriveV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: FILTER_STAGE_DRIVE_V1_ID.to_string(),
            revision: FILTER_STAGE_DRIVE_V1_REVISION.to_string(),
        }
    }

    fn default_config(&self, target_revision: &str) -> Result<ProtocolConfig, ProtocolError> {
        base_config(FILTER_STAGE_DRIVE_V1_REVISION, target_revision)
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.has_resonant_filter {
            return Err(ProtocolError::MissingCapability("resonant filter"));
        }
        if !capabilities.supports_drive {
            return Err(ProtocolError::MissingCapability("drive stage"));
        }
        if !capabilities.waveforms.contains(&OscillatorWaveform::Saw) {
            return Err(ProtocolError::MissingCapability("saw waveform"));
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
    let note = MidiNote::try_new(STAGE_DRIVE_NOTE)?;
    let mut cases = Vec::new();
    for overdrive in STAGE_DRIVE_OVERDRIVES {
        for cutoff in STAGE_DRIVE_CUTOFFS {
            for level in STAGE_DRIVE_LEVELS {
                let mut settings = vec![
                    ParameterSetting::OscillatorWaveform {
                        oscillator: config.capture_oscillator,
                        waveform: OscillatorWaveform::Saw,
                    },
                    ParameterSetting::OscillatorLevel {
                        oscillator: config.capture_oscillator,
                        normalized: UnitInterval::try_new(level)?,
                    },
                ];
                if let Some(poles) = poles {
                    settings.push(ParameterSetting::FilterPoles(poles));
                }
                settings.push(ParameterSetting::FilterCutoffNormalized(
                    UnitInterval::try_new(cutoff)?,
                ));
                settings.push(ParameterSetting::FilterResonance(UnitInterval::try_new(
                    0.0,
                )?));
                settings.push(ParameterSetting::DriveAmount(UnitInterval::try_new(
                    overdrive,
                )?));
                let label = format!(
                    "drv{}/c{}/lvl{}",
                    (overdrive * 100.0).round() as u32,
                    (cutoff * 100.0).round() as u32,
                    (level * 100.0).round() as u32
                );
                cases.push(CaptureCase {
                    id: format!("{FILTER_STAGE_DRIVE_V1_REVISION}/{label}"),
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
                        oscillator: Some(config.capture_oscillator),
                        filter_poles: poles,
                        protocol_revision: FILTER_STAGE_DRIVE_V1_REVISION.to_string(),
                        target_revision: config.target_revision.clone(),
                        ..Default::default()
                    },
                });
            }
        }
    }
    Ok(cases)
}

#[cfg(test)]
mod tests {
    use crate::{
        domain::{FilterPoles, ParameterSetting},
        protocols::{CaptureProtocol, filter_stage_drive_v1::FilterStageDriveV1},
    };

    #[test]
    fn builds_overdrive_by_cutoff_by_level_grid_with_the_filter_closed() {
        let protocol = FilterStageDriveV1;
        let config = protocol.default_config("peak-v1").unwrap();
        let cases = protocol.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 2 * 2 * 4);
        assert!(
            cases
                .iter()
                .any(|case| case.id == "filter-stage-drive-v1/drv33/c45/lvl75")
        );
        let ids: std::collections::BTreeSet<_> = cases.iter().map(|case| &case.id).collect();
        assert_eq!(ids.len(), cases.len());
        for case in &cases {
            assert_eq!(case.tags.filter_poles, Some(FilterPoles::Four));
            assert!(case.settings.iter().any(|setting| matches!(
                setting,
                ParameterSetting::FilterResonance(value) if value.get() == 0.0
            )));
            assert!(case.expected_fundamental_hz.is_some());
        }
    }

    #[test]
    fn rejects_targets_without_a_drive_stage() {
        let protocol = FilterStageDriveV1;
        let mut capabilities = crate::targets::peak_v1::capabilities();
        capabilities.supports_drive = false;
        assert!(protocol.validate_target(&capabilities).is_err());
        assert!(
            protocol
                .validate_target(&crate::targets::peak_v1::capabilities())
                .is_ok()
        );
    }
}
