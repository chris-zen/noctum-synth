"""Audit the local Rev2 synth-app rehearsal and render compact scientific plots.

The WAV projects remain local under target/; this emits only small report data
and SVG figures suitable for review in the research tree.
"""

from __future__ import annotations

import json
import math
from collections import defaultdict
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
import numpy as np
from scipy.io import wavfile


REPO = Path(__file__).resolve().parents[4]
RUN = REPO / "target/analog-osc/captures/rev2-emulation-v1-adapter4-diagnostics-20260924"
RESEARCH = REPO / "plans/analog-osc/research"
PLOTS = RESEARCH / "plots"
REPORTS = RESEARCH / "reports"
PROTOCOLS = [
    "chain-loopback-v1", "oscillator-static-v1", "control-law-pitch-v1",
    "oscillator-pwm-static-v1", "control-law-cutoff-v1",
    "control-law-resonance-v1", "filter-frf-v1", "amp-env-shape-v1",
    "filter-env-shape-v1", "lfo-rate-law-v1", "level-nonlinearity-v1",
    "drift-longform-v1", "voice-variation-v1",
]


def read_json(path: Path):
    return json.loads(path.read_text())


def suite(protocol: str):
    return read_json(RUN / protocol / "derived" / f"{protocol}-summary-v1.json")


def setting(case, key):
    return next((item[key] for item in case["settings"] if key in item), None)


def finite_walk(value, prefix=""):
    failures = []
    if isinstance(value, float) and not math.isfinite(value):
        failures.append(prefix)
    elif isinstance(value, dict):
        for key, child in value.items():
            failures += finite_walk(child, f"{prefix}.{key}")
    elif isinstance(value, list):
        for index, child in enumerate(value):
            failures += finite_walk(child, f"{prefix}[{index}]")
    return failures


def harmonic_levels(waveform: str, note=60, count=10):
    wav = RUN / "oscillator-static-v1/audio/oscillator-static-v1/osc1" / waveform / f"midi-{note:03}.wav"
    sample_rate, signal = wavfile.read(wav)
    signal = np.asarray(signal, dtype=np.float64)
    middle = len(signal) // 2
    signal = signal[middle - sample_rate:middle + sample_rate]
    signal -= signal.mean()
    spectrum = np.abs(np.fft.rfft(signal * np.hanning(len(signal))))
    frequencies = np.fft.rfftfreq(len(signal), 1 / sample_rate)
    fundamental = 440 * 2 ** ((note - 69) / 12)
    strengths = []
    for harmonic in range(1, count + 1):
        center = harmonic * fundamental
        bins = (frequencies > center - 2) & (frequencies < center + 2)
        strengths.append(float(spectrum[bins].max()))
    return [round(20 * math.log10(max(value / strengths[0], 1e-8)), 2) for value in strengths]


def expected_lfo_hz(raw):
    nrpn = round(raw * 150 / 255)
    return 0.022 * (500 / 0.022) ** (nrpn / 150)


def local_upper_sideband(raw):
    wav = RUN / "lfo-rate-law-v1/audio/lfo-rate-law-v1" / f"raw-{raw:03}.wav"
    sample_rate, signal = wavfile.read(wav)
    signal = np.asarray(signal, dtype=np.float64)
    signal = signal[len(signal) // 3:2 * len(signal) // 3]
    spectrum = np.abs(np.fft.rfft(signal * np.hanning(len(signal))))
    frequencies = np.fft.rfftfreq(len(signal), 1 / sample_rate)
    carrier = 440 * 2 ** ((60 - 69) / 12)
    predicted = carrier + expected_lfo_hz(raw)
    bins = np.flatnonzero((frequencies > predicted - 10) & (frequencies < predicted + 10))
    peak = bins[np.argmax(spectrum[bins])]
    carrier_bins = np.flatnonzero((frequencies > carrier - 5) & (frequencies < carrier + 5))
    carrier_peak = carrier_bins[np.argmax(spectrum[carrier_bins])]
    return {
        "observed_upper_sideband_hz": round(float(frequencies[peak]), 2),
        "offset_from_carrier_hz": round(float(frequencies[peak] - frequencies[carrier_peak]), 2),
        "relative_db": round(float(20 * np.log10(spectrum[peak] / spectrum[carrier_peak])), 1),
        "search_center_hz": round(predicted, 2),
    }


def save_figure(name):
    plt.tight_layout()
    plt.savefig(PLOTS / f"rev2-preflight-{name}-v1.svg", format="svg", bbox_inches="tight")
    plt.savefig(RUN / f"plot-preview-{name}.png", dpi=140, bbox_inches="tight")
    plt.close()


def main():
    PLOTS.mkdir(parents=True, exist_ok=True)
    REPORTS.mkdir(parents=True, exist_ok=True)
    projects = {name: read_json(RUN / name / "project.json") for name in PROTOCOLS}
    states = {name: read_json(RUN / name / "state.json") for name in PROTOCOLS}
    doctors = {name: read_json(RUN / name / "doctor.json") for name in PROTOCOLS}
    extracted = {name: suite(name) for name in PROTOCOLS if name != "oscillator-static-v1"}
    static = {
        wave: read_json(RUN / "oscillator-static-v1/derived" / f"{wave}-summary-v1.json")
        for wave in ("saw", "triangle", "pulse50")
    }
    counts = {name: len(projects[name]["cases"]) for name in PROTOCOLS}
    complete = {
        name: sum(entry["status"] == "complete" for entry in states[name]["cases"].values())
        for name in PROTOCOLS
    }
    finite_failures = {
        name: finite_walk(summary) for name, summary in extracted.items()
    }
    finite_failures.update({name: finite_walk(summary) for name, summary in static.items()})

    harmonics = {wave: harmonic_levels(wave) for wave in static}
    harmonic_spot_checks = {
        str(note): {wave: harmonic_levels(wave, note, 5) for wave in static}
        for note in (48, 60, 72)
    }
    oscillator_two_case_count = sum(
        case["tags"]["oscillator"] == "two"
        for case in projects["oscillator-static-v1"]["cases"]
    )
    all_static_pitches = [pitch for summary in static.values() for pitch in summary["pitches"]]
    static_max_pitch_cents = max(abs(pitch["pitch_error_cents"]) for pitch in all_static_pitches)
    pitch_fit = extracted["control-law-pitch-v1"]["aggregate"]

    pwm_cases = extracted["oscillator-pwm-static-v1"]["cases"]
    pwm_groups = defaultdict(list)
    for case in pwm_cases:
        pwm_groups[round(case["analysis"]["requested_duty"], 2)].append(case["analysis"]["duty_above_midpoint"])
    pwm_medians = {str(key): round(float(np.median(values)), 4) for key, values in sorted(pwm_groups.items())}

    cutoff = extracted["control-law-cutoff-v1"]
    cutoff_points = [(float(setting(case, "filter_cutoff_normalized")), case["analysis"]["frequency_hz"])
                     for case in cutoff["cases"]]
    cutoff_monotonic = all(b[1] >= a[1] for a, b in zip(cutoff_points, cutoff_points[1:]))
    resonance = extracted["control-law-resonance-v1"]
    audible = [case for case in resonance["cases"] if case["rms_dbfs"] is not None
               and case["rms_dbfs"] > -80 and case["analysis"]["self_oscillating"]]
    audible_onset = float(setting(audible[0], "filter_resonance")) if audible else None

    frf = extracted["filter-frf-v1"]
    pole_counts = defaultdict(int)
    for case in frf["cases"]:
        if case["case_id"].endswith("/reference"):
            continue
        pole_counts[setting(case, "filter_poles")] += 1
    frf_phase_null = all(case["analysis"]["phase_response"] is None for case in frf["cases"])

    amp = extracted["amp-env-shape-v1"]
    attack = [(int(case["case_id"].rsplit("-", 1)[1]), case["analysis"]["attack_10_to_90_secs"])
              for case in amp["cases"] if "/attack-" in case["case_id"]]
    release = [(int(case["case_id"].rsplit("-", 1)[1]), case["analysis"]["release_90_to_10_secs"])
               for case in amp["cases"] if "/release-" in case["case_id"]]
    filter_env = extracted["filter-env-shape-v1"]
    baseline = filter_env["cases"][0]["analysis"]["end_frequency_hz"]
    decay_midpoints = []
    for case in filter_env["cases"][1:]:
        trajectory = case["analysis"]["trajectory"]
        start = trajectory[0]["frequency_hz"]
        threshold = baseline + (start - baseline) / 2
        crossing = next((point["time_secs"] for point in trajectory if point["frequency_hz"] <= threshold), None)
        decay_midpoints.append((int(case["case_id"].rsplit("-", 1)[1]), crossing))

    lfo = extracted["lfo-rate-law-v1"]
    lfo_points = [(int(case["case_id"].rsplit("-", 1)[1]), case["analysis"]["rate_hz"])
                  for case in lfo["cases"]]
    sidebands = {str(raw): local_upper_sideband(raw) for raw in (224, 255)}
    level = extracted["level-nonlinearity-v1"]
    level_groups = defaultdict(list)
    for case in level["cases"]:
        level_groups[float(setting(case, "oscillator_mix"))].append(
            (float(setting(case, "program_level")), case["rms_dbfs"]))
    level_monotonic = all(all(right[1] > left[1] for left, right in zip(sorted(points), sorted(points)[1:]))
                          for points in level_groups.values())

    drift = extracted["drift-longform-v1"]
    drift_std = {case["case_id"].rsplit("-", 1)[1]: case["analysis"]["drift_std_cents"]
                 for case in drift["cases"]}
    voice = extracted["voice-variation-v1"]
    voices = defaultdict(list)
    for case in voice["cases"]:
        voices[case["midi_note"]].append(case["analysis"]["mean_frequency_hz"])
    voice_std_cents = {}
    for note, frequencies in sorted(voices.items()):
        values = np.asarray(frequencies)
        voice_std_cents[str(note)] = round(float(np.std(1200 * np.log2(values / values.mean()))), 4)

    plt.figure(figsize=(7.0, 3.7))
    for wave, label in (("saw", "Saw"), ("triangle", "Triangle"), ("pulse50", "Pulse 50%")):
        plt.plot(range(1, 11), harmonics[wave], marker="o", label=label)
    plt.xlabel("Harmonic number")
    plt.ylabel("Relative level (dB)")
    plt.title("Matched MIDI 60 oscillator harmonics")
    plt.ylim(-125, 5)
    plt.xticks(range(1, 11))
    plt.grid(alpha=0.25)
    plt.legend()
    save_figure("harmonics")

    plt.figure(figsize=(6.3, 3.7))
    for duty, values in sorted(pwm_groups.items()):
        plt.scatter([duty] * len(values), values, alpha=0.35, s=24, color="tab:blue")
    plt.plot([float(key) for key in pwm_medians], list(pwm_medians.values()), marker="o", label="Median")
    plt.plot([0, 1], [0, 1], linestyle="--", color="0.55", label="Requested = measured")
    plt.xlabel("Requested duty")
    plt.ylabel("Measured duty above midpoint")
    plt.title("PWM across six pitches")
    plt.xlim(0, 1)
    plt.ylim(0, 1)
    plt.grid(alpha=0.25)
    plt.legend()
    save_figure("pwm")

    fig, axes = plt.subplots(1, 2, figsize=(9.5, 3.7))
    axes[0].plot(*zip(*cutoff_points), marker="o")
    axes[0].set(yscale="log", xlabel="Normalized cutoff", ylabel="Measured self-oscillation (Hz)",
                title="Cutoff law (low end is spectrum-limited)")
    axes[0].grid(alpha=0.25)
    resonance_x = [float(setting(case, "filter_resonance")) for case in resonance["cases"]]
    resonance_y = [max(case["rms_dbfs"], -120) for case in resonance["cases"]]
    axes[1].plot(resonance_x, resonance_y, marker="o")
    axes[1].axhline(-80, linestyle="--", color="0.55", label="Audibility screen")
    axes[1].set(xlabel="Normalized resonance", ylabel="RMS (dBFS; floor clipped at −120)",
                title="Resonance onset: silence must be rejected")
    axes[1].grid(alpha=0.25)
    axes[1].legend()
    save_figure("filter-control")

    fig, axes = plt.subplots(1, 2, figsize=(9.5, 3.7))
    for poles in ("two", "four"):
        case = next(case for case in frf["cases"] if f"f1-{2 if poles == 'two' else 4}p-c40-r0" in case["case_id"])
        response = case["analysis"]["magnitude_response"]
        x = [item["frequency_hz"] for item in response if item["magnitude_db"] is not None]
        y = [item["magnitude_db"] for item in response if item["magnitude_db"] is not None]
        axes[0].plot(x, y, label=f"{2 if poles == 'two' else 4}-pole")
    axes[0].set(xscale="log", xlabel="Frequency (Hz)", ylabel="Relative magnitude (dB)",
                title="Filter response, cutoff 40%, resonance 0")
    axes[0].grid(alpha=0.25)
    axes[0].legend()
    axes[1].plot([x for x, y in attack], [y for x, y in attack], marker="o", label="Attack 10–90%")
    axes[1].plot([x for x, y in release if y is not None], [y for x, y in release if y is not None],
                 marker="s", label="Release 90–10%")
    axes[1].set(xlabel="Envelope control (%)", ylabel="Measured time (s)", title="Amplifier envelope")
    axes[1].grid(alpha=0.25)
    axes[1].legend()
    save_figure("filter-envelope")

    plt.figure(figsize=(7.0, 3.7))
    raw = [point[0] for point in lfo_points]
    measured = [point[1] if point[1] is not None else np.nan for point in lfo_points]
    plt.plot(raw, [expected_lfo_hz(x) for x in raw], linestyle="--", label="Decoder target")
    plt.plot(raw, measured, marker="o", label="Current trajectory extractor")
    plt.scatter([224, 255], [sidebands[str(x)]["offset_from_carrier_hz"] for x in (224, 255)],
                marker="x", s=70, label="Upper-sideband check")
    plt.axhline(46.875, color="0.55", linestyle=":", label="Trajectory Nyquist")
    plt.xlabel("Protocol raw step (0–255)")
    plt.ylabel("Rate (Hz)")
    plt.yscale("log")
    plt.ylim(0.02, 800)
    plt.title("LFO rate: extractor aliases above 46.9 Hz")
    plt.grid(alpha=0.25)
    plt.legend()
    save_figure("lfo-rate")

    fig, axes = plt.subplots(1, 2, figsize=(9.5, 3.7))
    for mix, points in sorted(level_groups.items()):
        points = sorted(points)
        axes[0].plot([x for x, y in points], [y for x, y in points], marker="o", label=f"Mix {mix:g}")
    axes[0].set(xlabel="Program level", ylabel="RMS (dBFS)", title="Level sweep by oscillator mix")
    axes[0].grid(alpha=0.25)
    axes[0].legend()
    axes[1].bar([str(note) for note in sorted(voices)], [voice_std_cents[str(note)] for note in sorted(voices)])
    axes[1].set(xlabel="MIDI note", ylabel="Within-pitch SD (cents)",
                title="Voice repeats: analyze each pitch separately")
    axes[1].grid(axis="y", alpha=0.25)
    save_figure("level-voice")

    result = {
        "schema_id": "rev2-synth-app-preflight-audit-v1",
        "source_label": "rev2-emulation-v1; software emulation, not hardware",
        "overall_scientific_gate": "not_passed",
        "project_root": str(RUN.relative_to(REPO)),
        "provenance": projects["oscillator-static-v1"]["emulator_provenance"],
        "adapter_revision": projects["oscillator-static-v1"]["target"]["adapter_revision"],
        "mapping_fingerprint": projects["oscillator-static-v1"]["target"]["mapping_fingerprint"],
        "coverage": {"expected_cases": sum(counts.values()), "complete_cases": sum(complete.values()),
                     "cases_by_protocol": counts, "all_doctors_passed": all(d["ok"] for d in doctors.values()),
                     "all_cases_complete": counts == complete,
                     "oscillator_two_static_cases": oscillator_two_case_count,
                     "all_derived_case_matrices_match": all(len(extracted[p]["cases"]) == counts[p]
                                                            for p in extracted) and
                         sum(len(value["pitches"]) for value in static.values()) == counts["oscillator-static-v1"] - 1,
                     "nonfinite_values": {key: value for key, value in finite_failures.items() if value}},
        "measurements": {
            "matched_midi_60_harmonics_relative_db": harmonics,
            "matched_harmonics_relative_db_at_midi_48_60_72": harmonic_spot_checks,
            "static_max_absolute_pitch_error_cents": static_max_pitch_cents,
            "pitch_fit": pitch_fit,
            "pwm_median_duty": pwm_medians,
            "cutoff_monotonic_nondecreasing": cutoff_monotonic,
            "cutoff_frequency_hz": cutoff_points,
            "cutoff_fit": cutoff["aggregate"],
            "resonance_reported_onset_normalized": resonance["aggregate"]["self_oscillation_onset_normalized"],
            "resonance_first_audible_onset_normalized": audible_onset,
            "frf_pole_case_counts": dict(pole_counts),
            "frf_phase_all_null": frf_phase_null,
            "amplifier_attack_10_to_90_seconds": attack,
            "amplifier_release_90_to_10_seconds": release,
            "filter_envelope_decay_halfway_seconds": decay_midpoints,
            "lfo_current_extracted_rate_hz": lfo_points,
            "lfo_high_rate_upper_sidebands": sidebands,
            "program_level_monotonic_within_each_mix": level_monotonic,
            "drift_std_cents_by_slop": drift_std,
            "voice_current_aggregate": voice["aggregate"],
            "voice_within_pitch_std_cents": voice_std_cents,
        },
        "blockers": [
            "LFO trajectory extractor undersamples rates above 46.875 Hz; raw 224/255 reported rates alias despite visible high-rate sidebands, and raw 0/32 are unresolvable in 8 s.",
            "Resonance onset is falsely reported at zero because near-silent numerical residue is classified as self-oscillation.",
            "Voice-variation aggregate mixes three pitches before converting to cents, making its 1972.7-cent standard deviation and period residuals meaningless.",
            "Cutoff law has an 8-case 23.4375 Hz measurement floor and a 1044-cent global-fit residual; the current low-end and fitted law are not useful without a better spectral estimator.",
            "The static protocol has zero Oscillator 2 cases, so the planned three-pitch Oscillator 2 spot check remains unperformed.",
            "The running synth-app executable hash was not recorded; source commit is dirty and cannot by itself exactly reproduce the binary.",
        ],
    }
    path = REPORTS / "rev2-synth-app-preflight-audit-v1.json"
    path.write_text(json.dumps(result, indent=2, allow_nan=False) + "\n")
    print(json.dumps({"gate": result["overall_scientific_gate"], "cases": result["coverage"]["complete_cases"],
                      "harmonics": harmonics, "pwm": pwm_medians, "resonance_audible_onset": audible_onset,
                      "lfo_sidebands": sidebands, "voice_within_pitch_std_cents": voice_std_cents,
                      "filter_envelope_decay_halfway_seconds": decay_midpoints}, indent=2))


if __name__ == "__main__":
    main()
