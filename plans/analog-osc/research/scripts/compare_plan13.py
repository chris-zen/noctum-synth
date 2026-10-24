#!/usr/bin/env python3
"""Plan 13 unified comparison: nonlinear-phase BLEP vs LP-BLIT vs baselines.

Renders every candidate and the production-equivalent PolyBLEP / table-BLEP
baselines on identical coherent cases, then reports alias metrics and the
magnitude/phase error of the legal harmonics against an ideal bandlimited
reference. All methods are level- and phase-aligned before shape comparison so
a causal (nonlinear-phase) edge is not mistaken for extra error.
"""

from __future__ import annotations

import argparse
import importlib.util
import json
import sys
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent


def _load(name: str):
    spec = importlib.util.spec_from_file_location(name, HERE / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    assert spec.loader is not None
    # register before exec so @dataclass can resolve the module namespace
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


NLP = _load("nonlinear_phase_basis")
LP = _load("lp_blit")

FS = NLP.SAMPLE_RATE_HZ
WARMUP = 8192
TAIL = 512


def render_method(
    method: str,
    waveform: str,
    frequency_hz: float,
    periods: int = 64,
    *,
    sample_rate_hz: float = FS,
    n_samples: int | None = None,
    preserve_physical_bandwidth: bool = False,
):
    """Return (samples, f0) for one method on a coherent steady-state window."""
    if n_samples is None:
        n, f0 = NLP.coherent_render_length(frequency_hz, sample_rate_hz, periods=periods)
    else:
        n, f0 = n_samples, frequency_hz
    rate_scale = sample_rate_hz / FS

    if method == "polyblep":
        return NLP.render_polyblep(waveform, f0, n, sample_rate_hz), f0
    if method.startswith("polyblep-postfilter"):
        parts = method.split(":")
        order = int(parts[1]) if len(parts) > 1 else 4
        cutoff_harmonics = float(parts[2]) if len(parts) > 2 else 16.0
        cutoff_hz = min(cutoff_harmonics * f0, sample_rate_hz * 0.49)
        sos = NLP.sps.butter(order, cutoff_hz, fs=sample_rate_hz, output="sos")
        source = NLP.render_polyblep(waveform, f0, n * 2, sample_rate_hz)
        return NLP.sps.sosfilt(sos, source)[n:], f0
    if method.startswith("linear-phase"):
        if waveform == "triangle":
            raise ValueError("linear-phase BLEP has no triangle BLAMP")
        parts = method.split(":")
        half = int(parts[1]) if len(parts) > 1 else 16
        cutoff = float(parts[2]) if len(parts) > 2 else 0.99
        if preserve_physical_bandwidth:
            half = max(1, int(round(half * rate_scale)))
            cutoff /= rate_scale
        return NLP.render_linear_phase_blep(waveform, f0, n, sample_rate_hz, 0.5, half, cutoff), f0
    if method.startswith("min-phase-table"):
        parts = method.split(":")
        half = int(parts[1]) if len(parts) > 1 else 16
        cutoff = float(parts[2]) if len(parts) > 2 else 0.99
        if preserve_physical_bandwidth:
            half = max(1, int(round(half * rate_scale)))
            cutoff /= rate_scale
        return NLP.render_minimum_phase_blep(waveform, f0, n, sample_rate_hz, 0.5, half, cutoff), f0

    if method.startswith("nlp:"):
        parts = method.split(":")
        prototype, order, cutoff, basis = parts[1], int(parts[2]), float(parts[3]), parts[4]
        poly = int(parts[5]) if len(parts) > 5 and parts[5] != "exact" else None
        if (basis == "blep" and waveform == "triangle") or (basis == "blamp" and waveform != "triangle"):
            raise ValueError(f"{basis} basis does not support {waveform}")
        if preserve_physical_bandwidth:
            cutoff /= rate_scale
        design = NLP.design_basis(prototype, order, cutoff, sample_rate_hz, basis)
        osc = NLP.NonlinearPhaseOscillator(design, basis, sample_rate_hz, poly)
        osc.set_frequency(f0)
        # One coherent window is both ample tail warmup and an exact integer
        # number of periods, so the measured window restarts at phase zero.
        osc.render(waveform, n)
        return osc.render(waveform, n + TAIL)[:n], f0

    if method.startswith("lpblit"):
        parts = method.split(":")
        harmonics = float(parts[1]) if len(parts) > 1 else 16.0
        alpha = float(parts[2]) if len(parts) > 2 else 0.8
        osc = LP.LpBlitOscillator(sample_rate_hz, harmonics=harmonics, alpha=alpha)
        osc.set_frequency(f0)
        osc.render(waveform, n)
        return osc.render(waveform, n + int(round(TAIL * rate_scale)))[:n], f0

    raise ValueError(f"unknown method {method!r}")


def best_phase_alignment(candidate: np.ndarray, reference: np.ndarray) -> tuple[float, np.ndarray]:
    """Align candidate to reference by whole-cycle cross-correlation.

    Causal (nonlinear-phase) methods shift edges relative to the zero-phase ideal
    reference; aligning before the shape metric keeps that shift from reading as
    error. Returns (shift_cycles, aligned_candidate).
    """
    n = candidate.size
    c = candidate - np.mean(candidate)
    r = reference - np.mean(reference)
    corr = np.fft.irfft(np.fft.rfft(c) * np.conj(np.fft.rfft(r)), n=n)
    lag = int(np.argmax(np.abs(corr)))
    if lag > n // 2:
        lag -= n
    aligned = np.roll(c, -lag)
    return lag / max(n, 1), aligned


def shape_nrmse(candidate: np.ndarray, reference: np.ndarray) -> tuple[float, float]:
    _, aligned = best_phase_alignment(candidate, reference)
    ref = reference - np.mean(reference)
    gain = float(np.dot(ref, aligned) / max(float(np.dot(ref, ref)), 1.0e-30))
    error = aligned - gain * ref
    nrmse = float(np.sqrt(np.mean(error**2)) / max(float(np.sqrt(np.mean(ref**2))), 1.0e-12))
    return nrmse, gain


def oversampled_residual(method: str, waveform: str, samples: np.ndarray, f0: float, factor: int = 8) -> dict[str, float]:
    """Compare a base-rate render with a physically matched oversampled render.

    Unlike off-harmonic-bin counting, this residual observes aliases that fold
    onto legal harmonic bins. The reference preserves physical cutoff/latency,
    brickwall-filters at the base Nyquist frequency, then decimates.
    """
    high, _ = render_method(
        method,
        waveform,
        f0,
        sample_rate_hz=FS * factor,
        n_samples=samples.size * factor,
        preserve_physical_bandwidth=True,
    )
    spectrum = np.fft.fft(high)
    normalized_frequency = np.fft.fftfreq(high.size)
    spectrum[np.abs(normalized_frequency) >= 0.5 / factor] = 0.0
    reference = np.fft.ifft(spectrum).real[::factor]
    candidate = samples - np.mean(samples)
    reference -= np.mean(reference)
    residual = candidate - reference
    reference_rms = max(float(np.sqrt(np.mean(reference**2))), 1.0e-15)
    residual_spectrum = np.abs(np.fft.rfft(residual))
    reference_spectrum = np.abs(np.fft.rfft(reference))
    return {
        "oversampled_residual_db": float(20.0 * np.log10(max(float(np.sqrt(np.mean(residual**2))), 1.0e-15) / reference_rms)),
        "worst_residual_component_db": float(20.0 * np.log10(max(float(np.max(residual_spectrum[1:])), 1.0e-15) / max(float(np.max(reference_spectrum[1:])), 1.0e-15))),
    }


def compare(methods, waveforms, frequencies, periods=64):
    results = []
    for waveform in waveforms:
        for nominal in frequencies:
            n, f0 = NLP.coherent_render_length(nominal, FS, periods=periods)
            reference = NLP.ideal_bandlimited_reference(waveform, f0, n, FS)
            for method in methods:
                try:
                    samples, _ = render_method(method, waveform, nominal, periods)
                except Exception as error:  # record unsupported combos explicitly
                    results.append({"method": method, "waveform": waveform, "frequency_hz": nominal, "error": str(error)})
                    continue
                periodic_leakage = NLP.harmonic_alias_metrics(samples, f0, FS)
                residual = oversampled_residual(method, waveform, samples, f0)
                harm = NLP.harmonic_error_metrics(samples, reference, f0, FS)
                nrmse, gain = shape_nrmse(samples, reference)
                results.append(
                    {
                        "method": method,
                        "waveform": waveform,
                        "frequency_hz": round(f0, 3),
                        "oversampled_residual_db": residual["oversampled_residual_db"],
                        "worst_residual_component_db": residual["worst_residual_component_db"],
                        "periodic_leakage_db": periodic_leakage["integrated_alias_db"],
                        "harmonic_magnitude_error_db": harm["harmonic_magnitude_error_db"],
                        "harmonic_phase_error_deg": harm["harmonic_phase_error_deg"],
                        "aligned_shape_nrmse": nrmse,
                        "level_gain": gain,
                        "peak": float(np.max(np.abs(samples))),
                    }
                )
    return {
        "metric_revision": 2,
        "sample_rate_hz": FS,
        "periods": periods,
        "oversample_factor": 8,
        "residual_method": "physically bandwidth-matched 8x render, base-Nyquist brickwall, decimate, unaligned RMS residual",
        "periodic_leakage_warning": "off-harmonic coherent-bin energy is not an alias metric",
        "cases": results,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=None)
    parser.add_argument("--waveforms", default="saw,pulse,triangle")
    options = parser.parse_args()

    methods = [
        "polyblep",
        "polyblep-postfilter:4:16",
        "linear-phase:16:0.99",
        "min-phase-table:16:0.99",
        "nlp:butterworth:5:0.75:blep",
        "nlp:elliptic:5:0.75:blep",
        "nlp:elliptic:5:0.75:blamp",
        "lpblit:16:0.8",
    ]
    waveforms = [w for w in options.waveforms.split(",") if w]
    result = compare(methods, waveforms, [110.0, 220.0, 440.0, 880.0])
    text = json.dumps(result, indent=2)
    if options.output:
        options.output.parent.mkdir(parents=True, exist_ok=True)
        options.output.write_text(text + "\n", encoding="utf-8")
        print(options.output)
    else:
        print(text)


if __name__ == "__main__":
    main()
