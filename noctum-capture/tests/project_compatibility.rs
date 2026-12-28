use std::{fs, path::PathBuf};

use tempfile::tempdir;

use noctum_capture::{CaptureProject, project::ProjectError};

#[test]
fn historical_projects_keep_their_scientific_and_case_fingerprints() {
    for name in ["research-v1", "tier-a-v2-lfo", "tier-a-v2-chain"] {
        let directory = tempdir().unwrap();
        copy_fixture(name, directory.path());
        let mut project = CaptureProject::open(directory.path()).unwrap();
        let original = project.document().scientific_fingerprint.clone();
        let report = project.verify().unwrap();
        assert!(report.ok, "{name}: {:?}", report.issues);
        project.prepare_resume().unwrap();
        let case_id = project.document().cases[0].id.clone();
        project.archive_and_reset_case(&case_id).unwrap();
        assert!(
            project.verify().unwrap().ok,
            "{name}: retry must preserve the original case hash"
        );
        assert_eq!(
            CaptureProject::open(directory.path())
                .unwrap()
                .document()
                .scientific_fingerprint,
            original
        );
    }
}

#[test]
fn historical_fingerprints_still_reject_scientific_edits() {
    for name in ["research-v1", "tier-a-v2-lfo", "tier-a-v2-chain"] {
        let directory = tempdir().unwrap();
        copy_fixture(name, directory.path());
        let path = directory.path().join("project.json");
        let mut document: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        document["protocol_config"]["sample_rate"] = serde_json::json!(48_000);
        fs::write(path, serde_json::to_vec(&document).unwrap()).unwrap();
        assert!(
            matches!(
                CaptureProject::open(directory.path()),
                Err(ProjectError::FingerprintMismatch { .. })
            ),
            "{name}"
        );
    }
}

#[test]
fn merged_project_fingerprint_covers_per_case_timing_controls_and_provenance() {
    let directory = tempdir().unwrap();
    let project = CaptureProject::create(noctum_capture::NewProjectRequest {
        root: directory.path().join("current"),
        target_id: "fake-render-v1".into(),
        protocol_id: "oscillator-static-v1".into(),
        midi_port: "test-midi".into(),
        midi_input_port: None,
        audio_device: "test-audio".into(),
        input_channel: 0,
        stimulus_output: None,
        sample_rate_hz: 96_000,
        plugin_version: "test-build".into(),
    })
    .unwrap();
    let path = project.root().join("project.json");
    let original: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for (pointer, value) in [
        (
            "/protocol_config/capture_oscillator",
            serde_json::json!("one"),
        ),
        ("/cases/0/capture", serde_json::json!(1.234)),
        ("/plugin_version", serde_json::json!("different-build")),
    ] {
        let mut document = original.clone();
        *document.pointer_mut(pointer).unwrap() = value;
        fs::write(&path, serde_json::to_vec(&document).unwrap()).unwrap();
        assert!(
            matches!(
                CaptureProject::open(project.root()),
                Err(ProjectError::FingerprintMismatch { .. })
            ),
            "{pointer}"
        );
    }
    for field in ["note_off_offset", "rms_floor_dbfs", "peak_floor_dbfs"] {
        let mut document = original.clone();
        document["cases"][0][field] = serde_json::json!(0.1);
        fs::write(&path, serde_json::to_vec(&document).unwrap()).unwrap();
        assert!(
            matches!(
                CaptureProject::open(project.root()),
                Err(ProjectError::FingerprintMismatch { .. })
            ),
            "{field}"
        );
    }
}

fn copy_fixture(name: &str, root: &std::path::Path) {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/projects");
    for file in ["project", "state"] {
        fs::copy(
            fixtures.join(format!("{name}-{file}.json")),
            root.join(format!("{file}.json")),
        )
        .unwrap();
    }
}
