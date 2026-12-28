use std::sync::{Arc, Mutex};

use tempfile::tempdir;

use noctum_capture::{
    CaptureProject, FakeMidiTransport, NewProjectRequest, TranscriptTransport,
    audio::{
        StopFlag,
        fake::{FakeAudioInput, RenderEngine},
    },
    domain::MidiChannel,
    peak_v1::PeakV1,
    resolve_extractor,
    runner::{RunConfig, run_capture},
};

const FILTER_PROTOCOL_CASES: [(&str, usize); 10] = [
    ("chain-loopback-v1", 4),
    ("control-law-cutoff-v1", 22),
    ("control-law-resonance-v1", 9),
    ("filter-frf-v1", 25),
    ("filter-resonance-level-v1", 18),
    ("filter-resonance-level-v2", 5 * 11),
    ("filter-self-oscillation-v1", 3 * 18 + 18 + 2),
    ("filter-stage-drive-v1", 16),
    ("level-nonlinearity-v1", 12),
    ("drive-level-v1", 16),
];

#[test]
fn peak_projects_can_be_created_for_every_filter_protocol() {
    let directory = tempdir().unwrap();
    for (protocol_id, case_count) in FILTER_PROTOCOL_CASES {
        let project =
            CaptureProject::create(request(directory.path().join(protocol_id), protocol_id))
                .unwrap_or_else(|error| panic!("{protocol_id}: {error}"));
        assert_eq!(project.document().target.id, "peak-v1");
        assert_eq!(project.document().cases.len(), case_count, "{protocol_id}");
    }
}

#[test]
fn peak_resonance_sweep_captures_over_fake_midi_and_extracts() {
    let directory = tempdir().unwrap();
    let mut project = CaptureProject::create(request(
        directory.path().join("resonance"),
        "control-law-resonance-v1",
    ))
    .unwrap();
    let engine = Arc::new(Mutex::new(RenderEngine::new(96_000.0)));
    let mut target = PeakV1::new(MidiChannel::try_new(1).unwrap());
    let mut midi = TranscriptTransport::new(FakeMidiTransport::default());
    let mut audio = FakeAudioInput::new(engine);

    let summary = run_capture(
        &mut project,
        &mut target,
        &mut midi,
        &mut audio,
        &StopFlag::new(),
        RunConfig {
            session_id: "peak".to_string(),
            max_cases: None,
            sleep_enabled: false,
        },
    )
    .unwrap();
    assert_eq!(summary.completed, 9);

    let protocol = project.document().protocol.clone();
    let output = project.root().join("derived");
    let extracted = resolve_extractor(&protocol)
        .unwrap()
        .extract(&project, &output)
        .unwrap();
    assert!(extracted.files.iter().all(|file| file.exists()));
}

fn request(root: std::path::PathBuf, protocol_id: &str) -> NewProjectRequest {
    NewProjectRequest {
        root,
        target_id: "peak-v1".to_string(),
        protocol_id: protocol_id.to_string(),
        midi_port: "exact-test-port".to_string(),
        midi_input_port: None,
        audio_device: "exact-test-device".to_string(),
        input_channel: 0,
        stimulus_output: None,
        sample_rate_hz: 96_000,
        plugin_version: "test-firmware".to_string(),
    }
}
