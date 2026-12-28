use std::sync::{Arc, Mutex};

use tempfile::tempdir;

use noctum_capture::{
    audio::{
        StopFlag,
        fake::{FakeAudioInput, RenderEngine},
        stimulus::AudioOutputRoute,
    },
    domain::{
        CaptureCase, CaseKind, CaseTags, DurationSecs, MidiChannel, MidiNote, MidiVelocity,
        NoteStimulus, OscillatorId, OscillatorWaveform, ParameterSetting, PitchErrorCents,
        ScientificRole, UnitInterval,
    },
    extraction::{CaptureExtractor, TierAExtractorV1},
    midi::{FakeMidiTransport, TranscriptTransport},
    project::{CaptureProject, NewProjectRequest},
    runner::{RunConfig, run_capture},
    targets::fake_render::FakeRenderTarget,
};

#[test]
fn tier_a_pwm_extracts_completed_fake_project_with_provenance() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("pwm-extract-smoke");
    let mut project = CaptureProject::create_with_cases(
        NewProjectRequest {
            root,
            target_id: "fake-render-v1".to_string(),
            protocol_id: "oscillator-pwm-static-v1".to_string(),
            midi_port: "fake-midi".to_string(),
            midi_input_port: None,
            audio_device: "fake-audio".to_string(),
            input_channel: 0,
            stimulus_output: None,
            sample_rate_hz: 96_000,
            plugin_version: "firmware=fake;unit=test-001".to_string(),
        },
        pwm_extract_cases(),
    )
    .unwrap();

    let engine = Arc::new(Mutex::new(RenderEngine::new(96_000.0)));
    let mut target = FakeRenderTarget::new(MidiChannel::try_new(1).unwrap(), Arc::clone(&engine));
    let mut midi = TranscriptTransport::new(FakeMidiTransport::default());
    let mut audio = FakeAudioInput::new(Arc::clone(&engine));
    let stop = StopFlag::new();

    let summary = run_capture(
        &mut project,
        &mut target,
        &mut midi,
        &mut audio,
        &stop,
        RunConfig {
            session_id: "pwm-extract-s1".to_string(),
            max_cases: None,
            sleep_enabled: false,
        },
    )
    .unwrap();
    assert_eq!(summary.completed, 2);
    assert!(project.verify().unwrap().ok);

    let output = project.root().join("derived");
    let result = TierAExtractorV1.extract(&project, &output).unwrap();
    assert_eq!(result.note_count, 2);
    let artifact_path = output.join("oscillator-pwm-static-v1-summary-v1.json");
    let artifact: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(artifact_path).unwrap()).unwrap();
    assert_eq!(artifact["target_id"], "fake-render-v1");
    assert_eq!(artifact["protocol_id"], "oscillator-pwm-static-v1");
    assert_eq!(artifact["records"].as_array().unwrap().len(), 2);
    assert_eq!(artifact["fits"].as_array().unwrap().len(), 1);
    for record in artifact["records"].as_array().unwrap() {
        assert!(record["native_raw"].as_u64().is_some());
        assert!(record["duty_cycle"].as_f64().is_some());
        assert_eq!(record["wav_sha256"].as_str().unwrap().len(), 64);
    }
}

#[test]
fn chain_loopback_plays_exact_reference_and_extracts_transfer_function() {
    let dir = tempdir().unwrap();
    let mut project = CaptureProject::create(NewProjectRequest {
        root: dir.path().join("chain-loopback"),
        target_id: "fake-render-v1".to_string(),
        protocol_id: "chain-loopback-v1".to_string(),
        midi_port: "fake-midi".to_string(),
        midi_input_port: None,
        audio_device: "fake-input".to_string(),
        input_channel: 0,
        stimulus_output: Some(AudioOutputRoute {
            device: "fake-output".to_string(),
            channel: 1,
        }),
        sample_rate_hz: 96_000,
        plugin_version: "firmware=fake;unit=loopback".to_string(),
    })
    .unwrap();
    let engine = Arc::new(Mutex::new(RenderEngine::new(96_000.0)));
    let mut target = FakeRenderTarget::new(MidiChannel::try_new(1).unwrap(), Arc::clone(&engine));
    let mut midi = TranscriptTransport::new(FakeMidiTransport::default());
    let mut audio = FakeAudioInput::new(Arc::clone(&engine));
    let doctor = noctum_capture::run_doctor(
        &project,
        &mut target,
        &mut midi,
        None,
        &mut audio,
        &StopFlag::new(),
        &noctum_capture::DoctorConfig {
            sleep_enabled: false,
            ..Default::default()
        },
        &mut noctum_capture::SkipOperatorConfirmer,
        &mut noctum_capture::NullReporter,
    )
    .unwrap();
    assert_eq!(
        doctor.probes.len(),
        1,
        "routed loopback only needs the silence probe"
    );
    let summary = run_capture(
        &mut project,
        &mut target,
        &mut midi,
        &mut audio,
        &StopFlag::new(),
        RunConfig {
            session_id: "loopback-s1".to_string(),
            max_cases: None,
            sleep_enabled: false,
        },
    )
    .unwrap();
    assert_eq!(summary.completed, 3);

    let output = project.root().join("derived");
    TierAExtractorV1.extract(&project, &output).unwrap();
    let artifact: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(output.join("chain-loopback-v1-summary-v1.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(artifact["extractor_revision"], 2);
    assert_eq!(artifact["stimulus_output"]["device"], "fake-output");
    let sweep = artifact["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|record| record["case_id"].as_str().unwrap().contains("log-sweep"))
        .unwrap();
    assert_eq!(sweep["latency_frames"], 0);
    assert_eq!(
        sweep["stimulus"]["sha256_f32le"].as_str().unwrap().len(),
        64
    );
    for bin in sweep["transfer"].as_array().unwrap() {
        assert!(bin["magnitude_db"].as_f64().unwrap().abs() < 1e-6);
        assert!(bin["phase_radians"].as_f64().unwrap().abs() < 1e-6);
    }
}

fn pwm_extract_cases() -> Vec<CaptureCase> {
    let settle = DurationSecs::try_new(0.0).unwrap();
    let capture = DurationSecs::try_new(1.0).unwrap();
    let note = MidiNote::try_new(60).unwrap();
    [0.25, 0.75]
        .into_iter()
        .map(|width| {
            let normalized = UnitInterval::try_new(width).unwrap();
            CaptureCase {
                id: format!("oscillator-pwm-static-v1/pulse/midi-060/width-{width:.2}"),
                kind: CaseKind::Stimulated,
                settings: vec![
                    ParameterSetting::OscillatorWaveform {
                        oscillator: OscillatorId::Two,
                        waveform: OscillatorWaveform::Pulse,
                    },
                    ParameterSetting::OscillatorPulseWidth {
                        oscillator: OscillatorId::Two,
                        normalized,
                    },
                ],
                stimulus: Some(NoteStimulus {
                    note,
                    velocity: MidiVelocity::try_new(100).unwrap(),
                }),
                settle,
                attack_discard: settle,
                capture,
                post_note: settle,
                expected_fundamental_hz: Some(note.frequency_hz()),
                permitted_pitch_error_cents: PitchErrorCents::try_new(50.0).unwrap(),
                role: ScientificRole::Training,
                release_capture: DurationSecs::default(),
                tags: CaseTags {
                    waveform: Some(OscillatorWaveform::Pulse),
                    note: Some(note),
                    pulse_width: Some(normalized),
                    oscillator: Some(OscillatorId::Two),
                    protocol_revision: "test".to_string(),
                    target_revision: "test".to_string(),
                    ..Default::default()
                },
                note_off_offset: None,
                rms_floor_dbfs: None,
                peak_floor_dbfs: None,
            }
        })
        .collect()
}
