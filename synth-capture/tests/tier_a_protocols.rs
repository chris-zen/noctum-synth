use tempfile::tempdir;

use synth_capture::{
    ALL_PROTOCOL_IDS, CaptureProject, FakeMidiTransport, MidiTransport, NewProjectRequest,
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

fn exercise_all_protocols(target_id: &str) {
    let dir = tempdir().unwrap();
    for protocol_id in ALL_PROTOCOL_IDS {
        let root = dir.path().join(protocol_id);
        let project = CaptureProject::create(request(root, target_id, protocol_id)).unwrap();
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
        audio_device: "exact-test-device".to_string(),
        input_channel: 0,
        stimulus_output: (protocol_id == "chain-loopback-v1").then(|| {
            synth_capture::audio::stimulus::AudioOutputRoute {
                device: "exact-test-output".to_string(),
                channel: 0,
            }
        }),
        sample_rate_hz: 96_000,
        plugin_version: "test-firmware".to_string(),
    }
}
