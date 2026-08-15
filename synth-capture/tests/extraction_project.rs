use std::sync::{Arc, Mutex};

use tempfile::tempdir;

use synth_capture::{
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
    extraction::{CaptureExtractor, OscillatorStaticExtractorV1, TierAExtractorV1},
    midi::{FakeMidiTransport, TranscriptTransport},
    project::{CaptureProject, NewProjectRequest},
    runner::{RunConfig, run_capture},
    targets::fake_render::FakeRenderTarget,
};

#[test]
fn extract_writes_npz_for_completed_fake_project() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("extract-smoke");
    let mut project = CaptureProject::create_with_cases(
        NewProjectRequest {
            root,
            target_id: "prophet5-v1".to_string(),
            protocol_id: "oscillator-static-v1".to_string(),
            midi_port: "fake".to_string(),
            audio_device: "fake".to_string(),
            input_channel: 0,
            stimulus_output: None,
            sample_rate_hz: 96_000,
            plugin_version: "test".to_string(),
        },
        extract_cases(),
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
            session_id: "extract-s1".to_string(),
            max_cases: None,
            sleep_enabled: false,
        },
    )
    .unwrap();
    assert_eq!(summary.completed, 3);
    assert!(project.verify().unwrap().ok);

    let output = project.root().join("derived");
    let result = OscillatorStaticExtractorV1
        .extract(&project, &output)
        .unwrap();
    assert_eq!(result.note_count, 2);
    assert_eq!(result.waveform_count, 2);
    assert!(output.join("saw-cycles-v1.npz").is_file());
    assert!(output.join("saw-summary-v1.json").is_file());
    assert!(output.join("triangle-cycles-v1.npz").is_file());
    assert!(output.join("triangle-summary-v1.json").is_file());
    assert!(!output.join("pulse50-cycles-v1.npz").exists());

    let saw_summary: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(output.join("saw-summary-v1.json")).unwrap())
            .unwrap();
    assert_eq!(saw_summary["extractor_revision"], 2);
    assert_eq!(saw_summary["pitches"].as_array().unwrap().len(), 1);
    assert!(saw_summary["npz_sha256"].as_str().unwrap().len() == 64);
}

#[test]
fn extract_refuses_incomplete_project() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("incomplete");
    let project = CaptureProject::create_with_cases(
        NewProjectRequest {
            root,
            target_id: "prophet5-v1".to_string(),
            protocol_id: "oscillator-static-v1".to_string(),
            midi_port: "fake".to_string(),
            audio_device: "fake".to_string(),
            input_channel: 0,
            stimulus_output: None,
            sample_rate_hz: 96_000,
            plugin_version: "test".to_string(),
        },
        extract_cases(),
    )
    .unwrap();

    let err = OscillatorStaticExtractorV1
        .extract(&project, &project.root().join("derived"))
        .unwrap_err();
    assert!(err.to_string().contains("incomplete") || err.to_string().contains("Pending"));
}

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

fn extract_cases() -> Vec<CaptureCase> {
    let settle = DurationSecs::try_new(0.0).unwrap();
    let discard = DurationSecs::try_new(0.0).unwrap();
    let capture = DurationSecs::try_new(1.0).unwrap();
    let post = DurationSecs::try_new(0.0).unwrap();
    let pitch = PitchErrorCents::try_new(50.0).unwrap();
    let note = MidiNote::try_new(60).unwrap();
    let mut cases = vec![CaptureCase {
        id: "extract/silence".to_string(),
        kind: CaseKind::Silence,
        settings: Vec::new(),
        stimulus: None,
        settle,
        attack_discard: discard,
        capture: DurationSecs::try_new(0.05).unwrap(),
        post_note: post,
        expected_fundamental_hz: None,
        permitted_pitch_error_cents: pitch,
        role: ScientificRole::NoiseFloor,
        tags: CaseTags {
            waveform: None,
            note: None,
            pulse_width: None,
            oscillator: None,
            protocol_revision: "test".to_string(),
            target_revision: "test".to_string(),
        },
        note_off_offset: None,
        rms_floor_dbfs: None,
        peak_floor_dbfs: None,
    }];
    for (slug, waveform) in [
        ("saw", OscillatorWaveform::Saw),
        ("triangle", OscillatorWaveform::Triangle),
    ] {
        cases.push(CaptureCase {
            id: format!("extract/{slug}/midi-060"),
            kind: CaseKind::Stimulated,
            settings: vec![ParameterSetting::OscillatorWaveform {
                oscillator: OscillatorId::Two,
                waveform,
            }],
            stimulus: Some(NoteStimulus {
                note,
                velocity: MidiVelocity::try_new(100).unwrap(),
            }),
            settle,
            attack_discard: discard,
            capture,
            post_note: post,
            expected_fundamental_hz: Some(note.frequency_hz()),
            permitted_pitch_error_cents: pitch,
            role: ScientificRole::Training,
            tags: CaseTags {
                waveform: Some(waveform),
                note: Some(note),
                pulse_width: None,
                oscillator: Some(OscillatorId::Two),
                protocol_revision: "test".to_string(),
                target_revision: "test".to_string(),
            },
            note_off_offset: None,
            rms_floor_dbfs: None,
            peak_floor_dbfs: None,
        });
    }
    cases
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
                tags: CaseTags {
                    waveform: Some(OscillatorWaveform::Pulse),
                    note: Some(note),
                    pulse_width: Some(normalized),
                    oscillator: Some(OscillatorId::Two),
                    protocol_revision: "test".to_string(),
                    target_revision: "test".to_string(),
                },
                note_off_offset: None,
                rms_floor_dbfs: None,
                peak_floor_dbfs: None,
            }
        })
        .collect()
}
