//! Audio-metric comparison of engine renders (see `plans/vectorisation/01-voice-migration.md`).
//!
//! Renders a fixed corpus of control sequences through the public engine API and
//! summarises each render with compact audio metrics. The summaries are recorded
//! as JSON and later renders are compared with them within tolerances, so a
//! different voice layout can be checked for sounding the same without requiring
//! identical samples.
//!
//! Record summaries for the current build (debug builds are slow; add `--release`):
//!
//! ```sh
//! AUDIO_METRICS_RECORD_DIR=/tmp/metrics/wide4 \
//!   cargo test -p synth-prophet --test audio_metrics -- --ignored record
//! ```

mod metrics;
mod scenarios;

use std::{fs, path::PathBuf};

use metrics::{Metrics, Tolerances};

/// Reference summaries, recorded at `wide-4` with the default filter model.
/// They were first taken from the legacy voice blocks (git tag
/// `legacy-voice-blocks`) and recorded again when the filter models were
/// replaced, since the old default model no longer exists. Accurate and
/// `fast-math` builds use different transcendental approximations, so each
/// has its own reference.
///
/// A change that alters the sound on purpose records new summaries in the
/// same commit (see the module docs); otherwise this suite stays red and
/// hides later regressions.
const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/audio_metrics");

fn fixture_dir() -> PathBuf {
    PathBuf::from(FIXTURES).join(if cfg!(feature = "fast-math") {
        "fast-math"
    } else {
        "std"
    })
}

#[test]
fn every_scenario_renders_finite_audible_audio() {
    for scenario in scenarios::all() {
        let audio = scenarios::render(&scenario);
        assert_eq!(audio.len(), scenario.frames * 2, "{}", scenario.name);
        assert!(
            audio.iter().all(|s| s.is_finite()),
            "{} produced a non-finite sample",
            scenario.name
        );
        let peak = audio.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(peak > 0.01, "{} is silent (peak {peak})", scenario.name);
        assert!(
            peak <= 1.5,
            "{} is unreasonably loud (peak {peak})",
            scenario.name
        );
    }
}

#[test]
fn renders_are_repeatable() {
    for scenario in scenarios::all()
        .iter()
        .filter(|s| s.name.starts_with("saw_") || s.random)
    {
        let first = metrics::analyse(&scenarios::render(scenario));
        let second = metrics::analyse(&scenarios::render(scenario));
        assert_eq!(first, second, "{} is not repeatable", scenario.name);
    }
}

/// Every render matches the recorded summary within the tolerances.
///
/// Only meaningful where the reference was recorded: the accurate-filter, blep
/// oscillator, full-rate configuration. Other feature sets change the sound on
/// purpose (single filter models, half-rate DSP, other oscillator engines).
#[cfg(all(
    feature = "filter-all",
    feature = "engine-analog-rev2",
    not(feature = "engine-measured-rev2"),
    not(feature = "oscillator-polyblep"),
    not(feature = "downsampling"),
    not(feature = "downsampling-3-2"),
    not(feature = "downsampling-4-3")
))]
#[test]
fn renders_match_the_recorded_summaries() {
    let mut failures = Vec::new();
    for scenario in scenarios::all() {
        let path = fixture_dir().join(format!("{}.json", scenario.name));
        let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let document: serde_json::Value = serde_json::from_str(&text).expect("fixture JSON");
        let reference = Metrics::from_json(&document["metrics"]).expect("fixture metrics");
        assert_eq!(
            document["random"], scenario.random,
            "{} random flag",
            scenario.name
        );

        let actual = metrics::analyse(&scenarios::render(&scenario));
        let tolerances = if scenario.random {
            Tolerances::RANDOM
        } else {
            Tolerances::DETERMINISTIC
        };
        if let Err(error) = reference.differences(&actual).check(&tolerances) {
            failures.push(format!("{}: {error}", scenario.name));
        }
    }
    assert!(
        failures.is_empty(),
        "renders differ from the recorded reference:\n{}",
        failures.join("\n")
    );
}

/// Fixtures and scenarios stay in step.
#[test]
fn every_fixture_has_a_scenario_and_back() {
    let names: Vec<String> = scenarios::all()
        .iter()
        .map(|s| s.name.to_string())
        .collect();
    for backend in ["std", "fast-math"] {
        let dir = PathBuf::from(FIXTURES).join(backend);
        let mut found: Vec<String> = fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|e| e == "json"))
            .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
            .collect();
        found.sort();
        assert_eq!(found, names, "{backend} fixtures");
    }
}

/// Writes one JSON summary per scenario into `$AUDIO_METRICS_RECORD_DIR`.
#[test]
#[ignore = "recorder: set AUDIO_METRICS_RECORD_DIR and run with --ignored"]
fn record() {
    let dir =
        PathBuf::from(std::env::var("AUDIO_METRICS_RECORD_DIR").expect("AUDIO_METRICS_RECORD_DIR"));
    fs::create_dir_all(&dir).expect("create output directory");
    for scenario in scenarios::all() {
        let summary = metrics::analyse(&scenarios::render(&scenario)).to_json();
        let document = serde_json::json!({ "scenario": scenario.name, "random": scenario.random, "metrics": summary });
        let text = serde_json::to_string(&document).expect("serialise");
        fs::write(dir.join(format!("{}.json", scenario.name)), text).expect("write summary");
    }
}
