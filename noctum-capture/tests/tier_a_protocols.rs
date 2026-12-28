use tempfile::tempdir;

use noctum_capture::{
    CaptureProject, FakeMidiTransport, MidiTransport, NewProjectRequest, TIER_A_PROTOCOL_IDS,
    TranscriptTransport, build_target,
};

#[test]
fn pro2_adapter_can_render_every_tier_a_case_to_midi() {
    exercise_all_protocols("pro2-v1");
}

#[test]
fn rev2_adapter_can_render_every_tier_a_case_to_midi() {
    exercise_all_protocols("rev2-v1");
}

#[test]
fn unsupported_arturia_pwm_fails_before_project_creation() {
    let dir = tempdir().unwrap();
    let error = CaptureProject::create(request(
        dir.path().join("unsupported"),
        "prophet5-v1",
        "oscillator-pwm-static-v1",
    ))
    .unwrap_err();
    assert!(error.to_string().contains("pulse-width"));
}

#[test]
fn arturia_retains_the_three_live_rehearsal_matrices() {
    let directory = tempdir().unwrap();
    for (protocol, count) in [
        ("control-law-cutoff-v1", 65),
        ("control-law-resonance-v1", 51),
        ("amp-env-shape-v1", 68),
    ] {
        let project = CaptureProject::create(request(
            directory.path().join(protocol),
            "prophet5-v1",
            protocol,
        ))
        .unwrap();
        assert_eq!(project.document().cases.len(), count);
        let mut target = build_target(
            "prophet5-v1",
            project.document().protocol_config.midi_channel,
        )
        .unwrap();
        let mut midi = FakeMidiTransport::default();
        target.reset(&mut midi).unwrap();
        for case in &project.document().cases {
            for setting in &case.settings {
                target.set_parameter(&mut midi, setting).unwrap();
            }
        }
    }
}

fn exercise_all_protocols(target_id: &str) {
    let dir = tempdir().unwrap();
    for protocol_id in TIER_A_PROTOCOL_IDS {
        let root = dir.path().join(protocol_id);
        let metadata = (target_id == "rev2-v1").then(|| noctum_capture::TargetMetadata {
            model: "Prophet Rev2".into(),
            voice_count: 8,
            serial: "test-unit".into(),
            os_version: "test".into(),
            calibration_state: "test".into(),
            midi_path: "test-midi".into(),
            audio_interface: "test-audio".into(),
            input_gain: "unity".into(),
            warm_up_minutes: 30,
        });
        let project = CaptureProject::create_with_target_metadata(
            request(root, target_id, protocol_id),
            metadata,
        )
        .unwrap();
        assert_eq!(project.document().target.id, target_id);
        assert_eq!(project.document().protocol.id, *protocol_id);
        assert!(!project.document().cases.is_empty());

        let mut target = build_target(target_id, project.document().protocol_config.midi_channel)
            .expect("hardware adapter");
        let mut midi = TranscriptTransport::new(FakeMidiTransport::default());
        target.reset(&mut midi).unwrap();
        for case in &project.document().cases {
            for setting in &case.settings {
                target
                    .set_parameter(&mut midi, setting)
                    .unwrap_or_else(|error| {
                        panic!("{target_id}/{protocol_id}/{}: {error}", case.id)
                    });
            }
            if let Some(stimulus) = &case.stimulus {
                target
                    .note_on(&mut midi, stimulus.note, stimulus.velocity)
                    .unwrap();
                target.note_off(&mut midi, stimulus.note).unwrap();
            }
        }
        target.panic(&mut midi).unwrap();
        midi.flush().unwrap();
        assert!(!midi.entries().is_empty());
    }
}

fn request(root: std::path::PathBuf, target_id: &str, protocol_id: &str) -> NewProjectRequest {
    NewProjectRequest {
        root,
        target_id: target_id.to_string(),
        protocol_id: protocol_id.to_string(),
        midi_port: "exact-test-port".to_string(),
        midi_input_port: None,
        audio_device: "exact-test-device".to_string(),
        input_channel: 0,
        stimulus_output: (protocol_id == "chain-loopback-v1").then(|| {
            noctum_capture::audio::stimulus::AudioOutputRoute {
                device: "exact-test-output".to_string(),
                channel: 0,
            }
        }),
        sample_rate_hz: 96_000,
        plugin_version: "test-firmware".to_string(),
    }
}
