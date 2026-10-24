"""Check the Rev2 software preflight and publish its compact report/figures.

The WAVs stay in target/. Run only after all fourteen projects are extracted.
This report tests control plumbing and metric usefulness, not Rev2 fidelity.
"""

from __future__ import annotations

import json
import math
from collections import defaultdict
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt


REPO = Path(__file__).resolve().parents[4]
RESEARCH = REPO / "plans/analog-osc/research"
RUN = REPO / "target/analog-osc/captures/rev2-emulation-v1-preflight-r3-20260924"
PROTOCOLS = json.loads((RESEARCH / "profiles/rev2-characterisation-v1.json").read_text())["protocols"]
PLOTS = RESEARCH / "plots"
REPORTS = RESEARCH / "reports"


def read_json(path: Path):
    return json.loads(path.read_text())


def setting(case, key):
    return next((item[key] for item in case["settings"] if key in item), None)


def finite(value):
    if isinstance(value, float):
        return math.isfinite(value)
    if isinstance(value, list):
        return all(map(finite, value))
    if isinstance(value, dict):
        return all(map(finite, value.values()))
    return True


def increasing(values, tolerance=0.0):
    return all(right >= left - tolerance for left, right in zip(values, values[1:]))


def figure(name):
    PLOTS.mkdir(parents=True, exist_ok=True)
    path = PLOTS / f"rev2-preflight-r3-{name}-v1.svg"
    plt.tight_layout()
    plt.savefig(path, format="svg", bbox_inches="tight")
    plt.close()
    return str(path.relative_to(REPO))


def main():
    projects = {p: read_json(RUN / p / "project.json") for p in PROTOCOLS}
    states = {p: read_json(RUN / p / "state.json") for p in PROTOCOLS}
    doctors = {p: read_json(RUN / p / "doctor.json") for p in PROTOCOLS}
    summaries = {
        p: read_json(RUN / p / "derived" / f"{p}-summary-v1.json")
        for p in PROTOCOLS if p != "oscillator-static-v1"
    }
    static = {
        shape: read_json(RUN / "oscillator-static-v1/derived" / f"{shape}-summary-v1.json")
        for shape in ("saw", "triangle", "pulse50")
    }
    failures = []

    def require(condition, message):
        if not condition:
            failures.append(message)

    all_case_ids = {}
    all_checksums = {}
    for protocol in PROTOCOLS:
        project = projects[protocol]
        state = states[protocol]["cases"]
        expected = {case["id"] for case in project["cases"]}
        require(set(state) == expected, f"{protocol}: state case matrix differs")
        require(all(entry["status"] == "complete" for entry in state.values()),
                f"{protocol}: incomplete capture")
        require(doctors[protocol]["ok"], f"{protocol}: doctor failed")
        extracted = (static.values() if protocol == "oscillator-static-v1" else [summaries[protocol]])
        observed = {
            case["case_id"]: case["wav_sha256"]
            for summary in extracted
            for case in (summary["pitches"] if protocol == "oscillator-static-v1" else summary["cases"])
        }
        if protocol == "oscillator-static-v1":
            expected = expected - {case_id for case_id in expected if case_id.endswith("/silence")}
        require(set(observed) == expected, f"{protocol}: derived case matrix differs")
        require(all(observed.get(case_id) == state[case_id]["wav_sha256"] for case_id in expected),
                f"{protocol}: missing/mismatched WAV checksum")
        require(all(finite(summary) for summary in extracted), f"{protocol}: non-finite metric")
        all_case_ids[protocol] = len(project["cases"])
        all_checksums[protocol] = observed

    provenance = projects[PROTOCOLS[0]]["emulator_provenance"]
    target = projects[PROTOCOLS[0]]["target"]
    for protocol, project in projects.items():
        require(project["emulator_provenance"] == provenance, f"{protocol}: provenance drift")
        require(project["target"] == target, f"{protocol}: adapter drift")
        require(project["protocol"]["revision"] == protocol, f"{protocol}: revision drift")
    require(provenance["sample_rate_hz"] == 96_000, "wrong sample rate")
    require(len(provenance["app_binary_sha256"]) == 64, "missing app executable SHA-256")
    require(provenance["oscillator_engine"] == "blep", "not production BLEP engine")
    require(provenance["filter_model"] == "gain-limited-tpt", "filter model mismatch")

    osc2 = summaries["oscillator-two-spotcheck-v1"]["cases"]
    harmonics = {}
    for case in osc2:
        shape = case["case_id"].split("/")[1]
        harmonics.setdefault(shape, {})[case["midi_note"]] = [
            item["relative_db"] for item in case["analysis"]["harmonic_ratios"][:10]
        ]
    require(set(harmonics) == {"saw", "triangle", "pulse50"}, "Osc 2 shape coverage missing")
    for note in (48, 60, 72):
        require(-9 < harmonics["saw"][note][0] < -3, f"Osc 2 saw harmonics wrong at {note}")
        require(harmonics["triangle"][note][0] < -20, f"Osc 2 triangle harmonics wrong at {note}")
        require(harmonics["pulse50"][note][0] < -20, f"Osc 2 pulse harmonics wrong at {note}")
    static_pitch = [pitch for summary in static.values() for pitch in summary["pitches"]]
    max_pitch_error = max(abs(pitch["pitch_error_cents"]) for pitch in static_pitch)
    require(max_pitch_error < 20, "static pitch outside sanity tolerance")
    pitch_fit = summaries["control-law-pitch-v1"]["aggregate"]
    require(abs(pitch_fit["midi_note_fit"]["semitones_per_midi_note"] - 1.0) < 0.02,
            "MIDI pitch law slope wrong")
    require(abs(pitch_fit["fine_tune_fit"]["cents_per_normalized_unit"] - 50.0) < 5.0,
            "fine-tune law slope wrong")

    pwm = defaultdict(list)
    for case in summaries["oscillator-pwm-static-v1"]["cases"]:
        pwm[round(case["analysis"]["requested_duty"], 2)].append(case["analysis"]["duty_above_midpoint"])
    pwm_median = {key: sorted(values)[len(values) // 2] for key, values in sorted(pwm.items())}
    require(increasing(list(pwm_median.values())), "PWM is not monotonic")
    require(all(abs(requested - measured) < 0.08 for requested, measured in pwm_median.items()),
            "PWM duty differs materially from requested duty")

    cutoff = summaries["control-law-cutoff-v1"]
    cutoff_points = [(float(setting(case, "filter_cutoff_normalized")), case["analysis"]["frequency_hz"])
                     for case in cutoff["cases"]]
    require(increasing([point[1] for point in cutoff_points], 1.0), "cutoff non-monotonic")
    active_fit = cutoff["aggregate"]["active_range_log2_fit"]
    require(active_fit is not None and active_fit["residual_rms_cents"] < 60,
            "active cutoff law fit not useful")
    resonance = summaries["control-law-resonance-v1"]
    resonance_onset = resonance["aggregate"]["self_oscillation_onset_normalized"]
    require(resonance_onset is not None and 0.5 < resonance_onset <= 1.0,
            "resonance onset failed audibility screen")
    frf = summaries["filter-frf-v1"]["cases"]
    poles = {setting(case, "filter_poles") for case in frf if setting(case, "filter_poles")}
    require(poles == {"two", "four"}, "2-/4-pole FRF coverage missing")
    require(all(case["analysis"]["phase_response"] is None for case in frf),
            "mono FRF must report null phase")
    require(all("filter2" not in case["case_id"].lower() for case in frf), "Filter 2 operation emitted")

    amp = summaries["amp-env-shape-v1"]["cases"]
    attack = [case["analysis"]["attack_10_to_90_secs"] for case in amp if "/attack-" in case["case_id"]]
    release = [case["analysis"]["release_90_to_10_secs"] for case in amp if "/release-" in case["case_id"]]
    require(increasing([value for value in attack if value is not None]), "amp attack non-monotonic")
    require(increasing([value for value in release if value is not None]), "amp release non-monotonic")
    require(len([value for value in attack if value is not None]) >= 4, "amp attack measurements missing")
    filter_env = summaries["filter-env-shape-v1"]["cases"]
    filter_baseline = filter_env[0]["analysis"]["end_frequency_hz"]
    filter_decay = []
    for case in filter_env[1:]:
        path = case["analysis"]["trajectory"]
        threshold = filter_baseline + (path[0]["frequency_hz"] - filter_baseline) / 2
        midway = next((point["time_secs"] for point in path
                       if point["frequency_hz"] <= threshold), None)
        filter_decay.append((int(case["case_id"].rsplit("-", 1)[1]), midway))
    require(increasing([time for _, time in filter_decay if time is not None]),
            "filter envelope decay non-monotonic")
    require(len([time for _, time in filter_decay if time is not None]) >= 3,
            "filter envelope time measurements missing")

    lfo = summaries["lfo-rate-law-v2"]["cases"]
    lfo_points = []
    for case in lfo:
        raw = int(case["case_id"].rsplit("-", 1)[1])
        expected = 0.022 * (500 / 0.022) ** (round(raw * 150 / 255) / 150)
        measured = case["analysis"]["rate_hz"]
        lfo_points.append((raw, expected, measured))
    require(all(measured is not None for _, _, measured in lfo_points), "LFO rate estimate missing")
    require(increasing([measured for _, _, measured in lfo_points if measured is not None]),
            "LFO rate non-monotonic")
    require(all(abs(measured / expected - 1) < 0.2 for _, expected, measured in lfo_points if measured),
            "LFO rate outside capture-resolution tolerance")

    levels = defaultdict(list)
    for case in summaries["level-nonlinearity-v1"]["cases"]:
        levels[float(setting(case, "oscillator_mix"))].append(
            (float(setting(case, "program_level")), case["rms_dbfs"]))
    require(all(increasing([value for _, value in sorted(group)]) for group in levels.values()),
            "program level non-monotonic")
    voice = summaries["voice-variation-v1"]["aggregate"]
    require(len(voice["per_pitch"]) == 3, "voice analysis does not separate pitches")
    require(not voice["voice_identity_assigned"], "software run assigned unsupported voice identities")

    plt.figure(figsize=(7, 3.5))
    for shape, label in (("saw", "Saw"), ("triangle", "Triangle"), ("pulse50", "Pulse 50%")):
        plt.plot(range(2, 12), harmonics[shape][60], marker="o", label=label)
    plt.xlabel("Harmonic number"); plt.ylabel("Relative level (dB)")
    plt.title("Oscillator 2, MIDI 60"); plt.grid(alpha=.25); plt.legend()
    harmonics_plot = figure("osc2-harmonics")

    plt.figure(figsize=(6, 3.5))
    plt.plot(list(pwm_median), list(pwm_median.values()), "o-", label="Measured")
    plt.plot([0, 1], [0, 1], "--", color="0.5", label="Requested")
    plt.xlabel("Requested duty"); plt.ylabel("Measured duty")
    plt.title("Pulse-width sweep"); plt.grid(alpha=.25); plt.legend()
    pwm_plot = figure("pwm")

    fig, axes = plt.subplots(1, 2, figsize=(9, 3.5))
    axes[0].plot(*zip(*cutoff_points), marker="o")
    axes[0].set(xlabel="Cutoff control", ylabel="Measured Hz", yscale="log", title="Cutoff (low-end measurement floor)")
    axes[1].plot([float(setting(case, "filter_resonance")) for case in resonance["cases"]],
                 [max(case["rms_dbfs"], -120) for case in resonance["cases"]], marker="o")
    axes[1].axhline(-80, color="0.5", linestyle="--")
    axes[1].set(xlabel="Resonance control", ylabel="RMS dBFS", title="Audible self-oscillation")
    for axis in axes: axis.grid(alpha=.25)
    filter_plot = figure("filter-controls")

    plt.figure(figsize=(7, 3.5))
    plt.plot([row[0] for row in lfo_points], [row[1] for row in lfo_points], "--", label="Decoder target")
    plt.plot([row[0] for row in lfo_points], [row[2] for row in lfo_points], "o-", label="Measured")
    plt.yscale("log"); plt.xlabel("Protocol step"); plt.ylabel("LFO Hz")
    plt.title("LFO rate law"); plt.grid(alpha=.25); plt.legend()
    lfo_plot = figure("lfo-rate")

    fig, axes = plt.subplots(1, 2, figsize=(9, 3.5))
    axes[0].plot([int(case["case_id"].rsplit("-", 1)[1]) for case in amp if "/attack-" in case["case_id"]],
                 attack, "o-", label="Attack 10–90%")
    axes[0].plot([int(case["case_id"].rsplit("-", 1)[1]) for case in amp if "/release-" in case["case_id"]],
                 release, "s-", label="Release 90–10%")
    axes[0].set(xlabel="Envelope control", ylabel="Seconds", title="Amplifier envelope")
    axes[0].legend()
    for mix, group in sorted(levels.items()):
        group = sorted(group)
        axes[1].plot([x for x, _ in group], [y for _, y in group], "o-", label=f"Mix {mix:g}")
    axes[1].set(xlabel="Program level", ylabel="RMS dBFS", title="Level law")
    axes[1].legend()
    for axis in axes: axis.grid(alpha=.25)
    envelope_plot = figure("envelope-level")

    result = {
        "schema_id": "rev2-synth-app-preflight-v1",
        "source_label": "rev2-emulation-v1: synth-app software, not Prophet Rev2 hardware",
        "scientific_gate": "passed" if not failures else "not_passed",
        "failures": failures,
        "project_root": str(RUN.relative_to(REPO)),
        "cases_by_protocol": all_case_ids,
        "total_cases": sum(all_case_ids.values()),
        "adapter": target,
        "emulator_provenance": provenance,
        "checksums_by_protocol": all_checksums,
        "measurements": {
            "oscillator2_harmonic_ratios_db": harmonics,
            "static_max_absolute_pitch_error_cents": max_pitch_error,
            "pitch_law_fit": pitch_fit,
            "pwm_median_duty": pwm_median,
            "cutoff_active_fit": active_fit,
            "cutoff_measurement_floor_hz": cutoff["aggregate"]["measured_floor_hz"],
            "cutoff_floor_case_count": cutoff["aggregate"]["floor_case_count"],
            "resonance_onset_normalized": resonance_onset,
            "lfo_raw_expected_measured_hz": lfo_points,
            "filter_envelope_decay_halfway_seconds": filter_decay,
            "voice_aggregate": voice,
        },
        "plots": [harmonics_plot, pwm_plot, filter_plot, lfo_plot, envelope_plot],
        "limitations": ["Software-emulation evidence is not Rev2 fidelity evidence.",
                        "Mono audio capture cannot estimate filter phase.",
                        "Low cutoff measurements have a spectral-resolution floor.",
                        "No physical voice identity is inferred from this software run."],
    }
    stem = "rev2-synth-app-preflight-v1" if not failures else "rev2-synth-app-preflight-r3-audit-v1"
    REPORTS.mkdir(parents=True, exist_ok=True)
    (REPORTS / f"{stem}.json").write_text(json.dumps(result, indent=2, allow_nan=False) + "\n")
    markdown = [f"# Rev2 synth-app preflight — {'passed' if not failures else 'not passed'}", "",
                "Source: **synth-app software emulation, not Prophet Rev2 hardware**.", "",
                f"{result['total_cases']} cases across {len(PROTOCOLS)} protocols; all doctor, capture, checksum, "
                "extraction, and scientific checks are included.", "",
                f"App SHA-256: `{provenance['app_binary_sha256']}`; adapter revision {target['adapter_revision']}; "
                f"96 kHz, `{provenance['oscillator_engine']}` oscillator, `{provenance['filter_model']}` filter.", "",
                f"Osc 2 MIDI-60 second harmonic: saw {harmonics['saw'][60][0]:.1f} dB; "
                f"triangle {harmonics['triangle'][60][0]:.1f} dB; pulse {harmonics['pulse50'][60][0]:.1f} dB.",
                f"Maximum static pitch error: {max_pitch_error:.2f} cents. Resonance onset: {resonance_onset}.",
                f"LFO measured range: {lfo_points[0][2]:.3f}–{lfo_points[-1][2]:.1f} Hz.", "",
                "The cutoff low end is limited by spectral resolution; the active-range fit and "
                "measured floor are in the JSON. Filter phase is null because capture is mono.", "",
                "## Plots", ""]
    markdown += [f"![{Path(path).stem}](../{Path(path).relative_to('plans/analog-osc/research/')})" for path in result["plots"]]
    if failures:
        markdown += ["", "## Failed checks", ""] + [f"- {failure}" for failure in failures]
    (REPORTS / f"{stem}.md").write_text("\n".join(markdown) + "\n")
    print(json.dumps({"gate": result["scientific_gate"], "cases": result["total_cases"],
                      "failures": failures, "report": stem}, indent=2))
    raise SystemExit(bool(failures))


if __name__ == "__main__":
    main()
