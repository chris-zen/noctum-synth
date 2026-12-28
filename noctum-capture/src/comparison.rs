use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use serde::Serialize;
use serde_json::Value;
use thiserror::Error;

use crate::{project::CaptureProject, targets::rev2_v1};

pub const COMPARISON_SCHEMA_ID: &str = "synth-capture-rev2-gap-v1";

#[derive(Debug, Error)]
pub enum ComparisonError {
    #[error("project error: {0}")]
    Project(#[from] crate::project::ProjectError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("incompatible comparison: {0}")]
    Incompatible(String),
}

#[derive(Clone, Debug, Serialize)]
pub struct GapReport {
    pub schema_id: &'static str,
    pub disposition: &'static str,
    pub hardware_project: String,
    pub emulator_project: String,
    pub hardware_target_revision: String,
    pub emulator_target_revision: String,
    pub protocol_id: String,
    pub protocol_revision: String,
    pub case_count: usize,
    pub cases: Vec<CaseGap>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CaseGap {
    pub case_id: String,
    pub metric_deltas_hardware_minus_emulator: BTreeMap<String, f64>,
}

pub fn compare_rev2_projects(
    hardware_root: &Path,
    emulator_root: &Path,
    output_dir: &Path,
) -> Result<Vec<PathBuf>, ComparisonError> {
    let hardware = CaptureProject::open(hardware_root)?;
    let emulator = CaptureProject::open(emulator_root)?;
    let left = hardware.document();
    let right = emulator.document();
    if left.target.id != rev2_v1::TARGET_ID {
        return Err(ComparisonError::Incompatible(format!(
            "hardware project target must be `{}`",
            rev2_v1::TARGET_ID
        )));
    }
    if right.target.id != rev2_v1::EMULATION_TARGET_ID {
        return Err(ComparisonError::Incompatible(format!(
            "emulator project target must be `{}`",
            rev2_v1::EMULATION_TARGET_ID
        )));
    }
    if left.target.mapping_fingerprint != right.target.mapping_fingerprint {
        return Err(ComparisonError::Incompatible(
            "target mapping fingerprints differ".to_string(),
        ));
    }
    if left.protocol != right.protocol {
        return Err(ComparisonError::Incompatible(
            "protocol IDs or revisions differ".to_string(),
        ));
    }
    let left_ids = left
        .cases
        .iter()
        .map(|case| case.id.as_str())
        .collect::<Vec<_>>();
    let right_ids = right
        .cases
        .iter()
        .map(|case| case.id.as_str())
        .collect::<Vec<_>>();
    if left_ids != right_ids {
        return Err(ComparisonError::Incompatible(
            "case matrices or ordering differ".to_string(),
        ));
    }

    let filename = format!("{}-summary-v1.json", left.protocol.id);
    let hardware_summary: Value =
        serde_json::from_slice(&fs::read(hardware_root.join("derived").join(&filename))?)?;
    let emulator_summary: Value =
        serde_json::from_slice(&fs::read(emulator_root.join("derived").join(&filename))?)?;
    let hardware_cases = summary_cases(&hardware_summary)?;
    let emulator_cases = summary_cases(&emulator_summary)?;
    if hardware_cases.len() != left_ids.len() || emulator_cases.len() != left_ids.len() {
        return Err(ComparisonError::Incompatible(
            "derived summary case count does not match the project".to_string(),
        ));
    }

    let mut cases = Vec::with_capacity(left_ids.len());
    for ((expected_id, hardware_case), emulator_case) in
        left_ids.iter().zip(hardware_cases).zip(emulator_cases)
    {
        let hardware_id = hardware_case.get("case_id").and_then(Value::as_str);
        let emulator_id = emulator_case.get("case_id").and_then(Value::as_str);
        if hardware_id != Some(*expected_id) || emulator_id != Some(*expected_id) {
            return Err(ComparisonError::Incompatible(format!(
                "derived case alignment failed at `{expected_id}`"
            )));
        }
        let mut left_metrics = BTreeMap::new();
        let mut right_metrics = BTreeMap::new();
        flatten_numbers("", hardware_case, &mut left_metrics);
        flatten_numbers("", emulator_case, &mut right_metrics);
        let deltas = left_metrics
            .into_iter()
            .filter_map(|(path, value)| {
                let other = right_metrics.get(&path)?;
                (value.is_finite() && other.is_finite()).then_some((path, value - other))
            })
            .collect();
        cases.push(CaseGap {
            case_id: (*expected_id).to_string(),
            metric_deltas_hardware_minus_emulator: deltas,
        });
    }
    let report = GapReport {
        schema_id: COMPARISON_SCHEMA_ID,
        disposition: "descriptive-only-not-a-fidelity-gate",
        hardware_project: left.project_id.clone(),
        emulator_project: right.project_id.clone(),
        hardware_target_revision: left.target.revision.clone(),
        emulator_target_revision: right.target.revision.clone(),
        protocol_id: left.protocol.id.clone(),
        protocol_revision: left.protocol.revision.clone(),
        case_count: cases.len(),
        cases,
    };
    fs::create_dir_all(output_dir)?;
    let json_path = output_dir.join("rev2-app-hardware-gap-v1.json");
    fs::write(&json_path, serde_json::to_string_pretty(&report)? + "\n")?;
    let md_path = output_dir.join("rev2-app-hardware-gap-v1.md");
    let metric_count = report
        .cases
        .iter()
        .map(|case| case.metric_deltas_hardware_minus_emulator.len())
        .sum::<usize>();
    fs::write(
        &md_path,
        format!(
            "# Rev2 app/hardware gap v1\n\nDisposition: **descriptive only; not a fidelity pass/fail gate**.\n\n- Hardware project: `{}` (`{}`)\n- Emulator project: `{}` (`{}`)\n- Protocol: `{}` revision `{}`\n- Aligned cases: {}\n- Numeric metric deltas: {}\n\nEvery delta is `hardware - synth-app`. Source identities and mapping fingerprints were validated before comparison.\n",
            report.hardware_project,
            report.hardware_target_revision,
            report.emulator_project,
            report.emulator_target_revision,
            report.protocol_id,
            report.protocol_revision,
            report.case_count,
            metric_count,
        ),
    )?;
    Ok(vec![json_path, md_path])
}

fn summary_cases(summary: &Value) -> Result<&Vec<Value>, ComparisonError> {
    summary
        .get("cases")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ComparisonError::Incompatible("derived summary has no cases array".to_string())
        })
}

fn flatten_numbers(prefix: &str, value: &Value, output: &mut BTreeMap<String, f64>) {
    match value {
        Value::Number(number) => {
            if let Some(value) = number.as_f64() {
                output.insert(prefix.to_string(), value);
            }
        }
        Value::Object(object) => {
            for (key, value) in object {
                let path = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                flatten_numbers(&path, value, output);
            }
        }
        Value::Array(values) => {
            for (index, value) in values.iter().enumerate() {
                flatten_numbers(&format!("{prefix}[{index}]"), value, output);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::NewProjectRequest;
    use tempfile::tempdir;
    #[test]
    fn numeric_flattening_is_stable_and_ignores_labels() {
        let mut output = BTreeMap::new();
        flatten_numbers(
            "",
            &serde_json::json!({"analysis": {"hz": 440.0, "bins": [1, 2]}, "label": "x"}),
            &mut output,
        );
        assert_eq!(output.get("analysis.hz"), Some(&440.0));
        assert_eq!(output.get("analysis.bins[1]"), Some(&2.0));
        assert!(!output.contains_key("label"));
    }

    fn project(root: &Path, target: &str, protocol: &str) -> CaptureProject {
        let request = NewProjectRequest {
            root: root.to_path_buf(),
            target_id: target.to_string(),
            protocol_id: protocol.to_string(),
            midi_port: "midi".to_string(),
            midi_input_port: None,
            audio_device: "audio".to_string(),
            input_channel: 0,
            stimulus_output: None,
            sample_rate_hz: 96_000,
            plugin_version: "commit-123".to_string(),
        };
        let metadata = (target == rev2_v1::TARGET_ID).then(|| crate::project::TargetMetadata {
            model: "keyboard".to_string(),
            voice_count: 8,
            serial: "test".to_string(),
            os_version: "1.2.0".to_string(),
            calibration_state: "calibrated".to_string(),
            midi_path: "usb".to_string(),
            audio_interface: "test".to_string(),
            input_gain: "fixed".to_string(),
            warm_up_minutes: 30,
        });
        CaptureProject::create_with_target_metadata(request, metadata).unwrap()
    }
    fn write_summary(project: &CaptureProject) {
        let cases = project.document().cases.iter().map(|case| serde_json::json!({
            "case_id": case.id, "rms_dbfs": -12.0, "analysis": {"measured_frequency_hz": 440.0}
        })).collect::<Vec<_>>();
        let path = project.root().join("derived").join(format!(
            "{}-summary-v1.json",
            project.document().protocol.id
        ));
        fs::write(
            path,
            serde_json::to_vec(&serde_json::json!({"cases": cases})).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn aligned_projects_produce_strictly_labeled_json_and_markdown() {
        let temp = tempdir().unwrap();
        let hardware = project(
            &temp.path().join("hardware"),
            rev2_v1::TARGET_ID,
            "chain-loopback-v1",
        );
        let emulator = project(
            &temp.path().join("emulator"),
            rev2_v1::EMULATION_TARGET_ID,
            "chain-loopback-v1",
        );
        write_summary(&hardware);
        write_summary(&emulator);
        let output = temp.path().join("output");
        let paths = compare_rev2_projects(hardware.root(), emulator.root(), &output).unwrap();
        assert_eq!(paths.len(), 2);
        let json: Value = serde_json::from_slice(
            &fs::read(output.join("rev2-app-hardware-gap-v1.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(json["disposition"], "descriptive-only-not-a-fidelity-gate");
        assert_eq!(json["hardware_target_revision"], "rev2-v1");
        assert_eq!(json["emulator_target_revision"], "rev2-emulation-v1");
    }

    #[test]
    fn comparison_rejects_reversed_sources_and_protocol_mismatch() {
        let temp = tempdir().unwrap();
        let hardware = project(
            &temp.path().join("hardware"),
            rev2_v1::TARGET_ID,
            "chain-loopback-v1",
        );
        let emulator = project(
            &temp.path().join("emulator"),
            rev2_v1::EMULATION_TARGET_ID,
            "oscillator-pwm-static-v1",
        );
        let output = temp.path().join("output");
        assert!(matches!(
            compare_rev2_projects(emulator.root(), hardware.root(), &output),
            Err(ComparisonError::Incompatible(_))
        ));
        assert!(matches!(
            compare_rev2_projects(hardware.root(), emulator.root(), &output),
            Err(ComparisonError::Incompatible(_))
        ));
    }
}
