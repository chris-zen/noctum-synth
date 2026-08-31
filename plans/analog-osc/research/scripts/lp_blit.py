#!/usr/bin/env python3
"""Plan 13 Branch B: LP-BLIT oscillator using the Hammerich pulse.

Implements Kraft & Zoelzer (DAFx-17), "LP-BLIT: Bandlimited Impulse Train
Synthesis of Lowpass-Filtered Waveforms". The ideal sinc pulse of classic BLIT
is replaced by the Hammerich pulse, whose spectrum is controlled by two
independent parameters: a cutoff frequency (expressed as a number of harmonics
N_h before roll-off) and a stop-band roll-off alpha.

    h_H(n) = alpha * sin(Omega_c * n) / sinh(alpha * Omega_c * n)
    H_H(f) = (1 / (4 f_c)) * (1 - tanh((|f| - f_c) / (4 alpha f_c)))

Standard waveforms are produced by leaky integration (Brandt's second-order
zero-DC integrator):
    saw      = leaky_int(unipolar impulse train)
    square   = leaky_int(bipolar / odd-harmonic impulse train)
    triangle = leaky_int(square)

The prototype explicitly measures the integrator's low-frequency gain and droop
so they are not confused with a fitted analog output stage.
"""

from __future__ import annotations

import argparse
import json
import math
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import numpy as np

REPO_ROOT = Path(__file__).resolve().parents[4]
SAMPLE_RATE_HZ = 48_000.0
WARMUP_SAMPLES = 4096
# stop-band attenuation required at Nyquist for the alias-safety constraint
ALIAS_FLOOR_DB = 60.0
MAX_IMPULSES = 192


# ---------------------------------------------------------------------------
# Hammerich pulse
# ---------------------------------------------------------------------------


def hammerich_pulse(t: np.ndarray, omega_c: float, alpha: float) -> np.ndarray:
    """Sample the Hammerich pulse at (possibly fractional) offsets ``t``."""
    t = np.asarray(t, dtype=np.float64)
    x = alpha * omega_c * t
    out = np.empty_like(t)
    near_zero = np.abs(x) < 1.0e-4
    safe_x = np.where(near_zero, 1.0, x)
    out[~near_zero] = alpha * np.sin(omega_c * t[~near_zero]) / np.sinh(safe_x[~near_zero])
    # Taylor limit around zero: h(0) = 1, curvature from series expansion
    wt = omega_c * t[near_zero]
    out[near_zero] = 1.0 - wt * wt / 6.0 * (1.0 + alpha * alpha)
    return out


def hammerich_magnitude(f: np.ndarray, f_c: float, alpha: float) -> np.ndarray:
    """Continuous-time magnitude response of the Hammerich pulse."""
    f = np.asarray(f, dtype=np.float64)
    return (1.0 / (4.0 * f_c)) * (1.0 - np.tanh((np.abs(f) - f_c) / (4.0 * alpha * f_c)))


def _tail_argument(floor_db: float) -> float:
    """Solve 1 - tanh(x) <= 2*epsilon for x, where epsilon is the amplitude floor."""
    epsilon = 10.0 ** (-floor_db / 20.0)
    return math.atanh(max(min(1.0 - 2.0 * epsilon, 1.0 - 1.0e-12), -1.0 + 1.0e-12))


def safe_harmonic_limit(sample_rate_hz: float, alpha: float, floor_db: float = ALIAS_FLOOR_DB) -> float:
    """Largest cutoff (Hz) whose Nyquist tail stays below ``floor_db`` for a given alpha."""
    nyquist = sample_rate_hz / 2.0
    x = _tail_argument(floor_db)
    # x = (nyquist - f_c) / (4 alpha f_c)  ->  f_c = nyquist / (1 + 4 alpha x)
    return nyquist / (1.0 + 4.0 * alpha * x)


def safe_alpha_limit(cutoff_hz: float, sample_rate_hz: float, floor_db: float = ALIAS_FLOOR_DB) -> float:
    """Largest roll-off alpha that keeps the Nyquist tail below the floor at a cutoff."""
    nyquist = sample_rate_hz / 2.0
    x = _tail_argument(floor_db)
    # x = (nyquist - f_c) / (4 alpha f_c)  ->  alpha = (nyquist/f_c - 1) / (4 x)
    if cutoff_hz <= 0.0:
        return float("inf")
    return (nyquist / cutoff_hz - 1.0) / (4.0 * x)


@dataclass(frozen=True)
class LpBlitParameters:
    frequency_hz: float
    harmonics: float  # N_h (effective, possibly clamped)
    alpha: float
    cutoff_hz: float  # N_h * f0 after clamping
    clamped: bool


MIN_ALPHA = 0.05


def resolve_parameters(
    frequency_hz: float,
    harmonics: float,
    alpha: float,
    sample_rate_hz: float,
    floor_db: float = ALIAS_FLOOR_DB,
) -> LpBlitParameters:
    """Co-limit N_h and alpha so aliases at Nyquist stay below the floor.

    Follows Kraft & Zoelzer: both parameters are checked against the current
    fundamental. The strategy preserves as many harmonics as possible by first
    relaxing the roll-off alpha, and only reduces the harmonic count if even the
    minimum alpha cannot meet the floor.
    """
    nyquist = sample_rate_hz / 2.0
    max_cutoff = nyquist * 0.99
    alpha = max(alpha, MIN_ALPHA)

    cutoff = min(harmonics * frequency_hz, max_cutoff)
    clamped = cutoff < harmonics * frequency_hz - 1.0e-9

    # Relax alpha to keep this cutoff safe; tighten never helps aliasing here.
    alpha_safe = safe_alpha_limit(cutoff, sample_rate_hz, floor_db)
    if alpha > alpha_safe:
        alpha = max(alpha_safe, MIN_ALPHA)
        clamped = True

    # If the minimum alpha still cannot meet the floor, reduce the cutoff.
    min_alpha_limit = safe_harmonic_limit(sample_rate_hz, MIN_ALPHA, floor_db)
    if cutoff > min_alpha_limit:
        cutoff = min_alpha_limit
        alpha = MIN_ALPHA
        clamped = True

    return LpBlitParameters(
        frequency_hz=frequency_hz,
        harmonics=cutoff / frequency_hz,
        alpha=alpha,
        cutoff_hz=cutoff,
        clamped=clamped,
    )


# ---------------------------------------------------------------------------
# Leaky integrator (Brandt, second order, zero DC gain)
# ---------------------------------------------------------------------------


class LeakyIntegrator:
    """H(z) = gain * (1 - z^-1) / (1 - 2 g z^-1 + g^2 z^-2), g = e^{-2 pi fcI / fs}.

    Gain calibration: with a unit-area impulse train, gain 2.0 reproduces the
    +/-1 classical waveforms (the derivative of a +/-1 saw is a +2/T0 ramp plus
    weight-2 impulses). The DAFX-17 paper prints pi*(gamma+1)/2, which does not
    match this chain; the discrepancy is recorded in the plan 13 report.
    """

    def __init__(self, sample_rate_hz: float, integrator_cutoff_hz: float = 10.0, gain: float | None = None):
        self.gamma = math.exp(-2.0 * math.pi * integrator_cutoff_hz / sample_rate_hz)
        self.gain = 2.0 if gain is None else gain
        self.y1 = 0.0
        self.y2 = 0.0
        self.x1 = 0.0

    def reset(self) -> None:
        self.y1 = self.y2 = self.x1 = 0.0

    def process(self, x: float) -> float:
        g = self.gamma
        y = self.gain * (x - self.x1) + 2.0 * g * self.y1 - g * g * self.y2
        self.x1 = x
        self.y2 = self.y1
        self.y1 = y
        return y

    def process_block(self, block: np.ndarray) -> np.ndarray:
        out = np.empty_like(block)
        for i, sample in enumerate(block):
            out[i] = self.process(sample)
        return out


# ---------------------------------------------------------------------------
# Renderer
# ---------------------------------------------------------------------------


class LpBlitOscillator:
    """LP-BLIT source generator with saw/square/triangle via leaky integration."""

    def __init__(
        self,
        sample_rate_hz: float = SAMPLE_RATE_HZ,
        harmonics: float = 16.0,
        alpha: float = 0.5,
        integrator_cutoff_hz: float = 10.0,
        pulse_floor_db: float = 120.0,
        integrator_gain: float | None = None,
    ):
        self.sample_rate_hz = sample_rate_hz
        self.requested_harmonics = harmonics
        self.alpha = alpha
        self.pulse_floor_db = pulse_floor_db
        self.frequency_hz = 220.0
        self.integrator = LeakyIntegrator(sample_rate_hz, integrator_cutoff_hz, integrator_gain)
        self.integrator2 = LeakyIntegrator(sample_rate_hz, integrator_cutoff_hz, integrator_gain)
        self._train_phase = 0.0  # fractional impulse-grid phase, in spacing units
        self.params = resolve_parameters(self.frequency_hz, harmonics, alpha, sample_rate_hz)

    def reset(self) -> None:
        self._train_phase = 0.0
        self.integrator.reset()
        self.integrator2.reset()

    def set_frequency(self, frequency_hz: float) -> None:
        # The integrator delays already hold the last two output samples, so the
        # waveform stays continuous across a pitch change. The zero-mean input
        # (DC removed analytically) prevents the slow leaky pole from ringing on
        # the pitch-dependent train mean.
        self.frequency_hz = frequency_hz
        self.params = resolve_parameters(frequency_hz, self.requested_harmonics, self.alpha, self.sample_rate_hz)
        # The triangle's second integration accumulates over a half-period, so its
        # gain must scale with pitch to keep the waveform at unit amplitude. With
        # unit-weight impulses and first-integrator gain 2.0, the second gain that
        # yields the ideal triangle fundamental 8/pi^2 is 4*f0/fs.
        self.integrator2.gain = 4.0 * frequency_hz / self.sample_rate_hz

    def set_harmonics(self, harmonics: float) -> None:
        self.requested_harmonics = harmonics
        self.params = resolve_parameters(self.frequency_hz, harmonics, self.alpha, self.sample_rate_hz)

    def set_alpha(self, alpha: float) -> None:
        self.alpha = alpha
        self.params = resolve_parameters(self.frequency_hz, self.requested_harmonics, alpha, self.sample_rate_hz)

    def _pulse_half_length(self) -> float:
        """Truncation half-length (samples) where the pulse envelope hits the floor."""
        omega_c = 2.0 * math.pi * self.params.cutoff_hz / self.sample_rate_hz
        decay = self.pulse_floor_db * math.log(10.0) / 20.0
        half = decay / (self.params.alpha * omega_c)
        phase_increment = self.frequency_hz / self.sample_rate_hz
        pool_half = (MAX_IMPULSES - 8.0) / (4.0 * max(phase_increment, 1.0e-12))
        return min(max(half, 4.0), 4096.0, max(pool_half, 4.0))

    @staticmethod
    def _taper(t: np.ndarray, half: float) -> np.ndarray:
        edge = np.abs(t) / half
        taper_start = 0.75
        return np.where(
            edge <= taper_start,
            1.0,
            0.5 * (1.0 + np.cos(math.pi * (edge - taper_start) / (1.0 - taper_start))),
        )

    def _pulse_area(self) -> float:
        """Windowed area of one pulse, used to normalize impulse weight globally.

        Normalizing by a single constant (rather than per pulse) keeps the impulses
        unit-weight without introducing fractional-position amplitude modulation.
        """
        omega_c = 2.0 * math.pi * self.params.cutoff_hz / self.sample_rate_hz
        return math.pi / omega_c * math.tanh(math.pi / (2.0 * self.params.alpha))

    def _impulse_train(self, n_samples: int, bipolar: bool, width: float = 0.5) -> np.ndarray:
        """Sum windowed Hammerich pulses for every impulse in the window.

        Unipolar (saw) places one impulse per period. Bipolar (square/triangle)
        places alternating-sign impulses at twice the rate (spacing T0/2), which
        is the derivative structure of a rectangular wave and yields only odd
        harmonics after integration.

        Impulse positions are derived from a running cycle phase so the train is
        phase-continuous across render calls; without this the impulse grid would
        restart at every buffer and the leaky integrator would see a discontinuity.
        """
        fs = self.sample_rate_hz
        period = fs / self.frequency_hz
        omega_c = 2.0 * math.pi * self.params.cutoff_hz / fs
        half = self._pulse_half_length()
        span = int(math.ceil(half))
        phase0 = self._train_phase  # cycle phase at the window start

        out = np.zeros(n_samples, dtype=np.float64)
        # impulse centers at x_l = l*spacing - phase0*period (see derivation:
        # unipolar hits phase 0, bipolar hits phase 0 and 0.5).
        offset = phase0 * period
        # Global unit-weight normalization: divide every pulse by one constant
        # pulse area. Per-pulse normalization (each pulse by its own windowed
        # area) modulates the train at the impulse-grid beat frequency because
        # the windowed area depends on the fractional center; the leaky
        # integrator's large near-DC gain then amplifies that modulation into
        # sub-harmonic artifacts. A single constant avoids it.
        area = self._pulse_area()
        inv_area = 1.0 / area if abs(area) > 1.0e-12 else 0.0

        def add_train(phase_offset: float, sign: float) -> None:
            center_offset = offset - phase_offset * period
            first = int(math.floor((0 - span + center_offset) / period))
            last = int(math.ceil((n_samples + span + center_offset) / period))
            for cycle in range(first, last + 1):
                center = cycle * period - center_offset
                lo = max(int(math.ceil(center - half)), 0)
                hi = min(int(math.floor(center + half)), n_samples - 1)
                if hi < lo:
                    continue
                idx = np.arange(lo, hi + 1)
                t = idx - center
                pulse = hammerich_pulse(t, omega_c, self.params.alpha)
                out[lo : hi + 1] += sign * pulse * self._taper(t, half) * inv_area

        add_train(0.0, 1.0)
        if bipolar:
            add_train(width, -1.0)

        # advance the cycle phase by the number of samples rendered
        self._train_phase = (phase0 + n_samples / period) % 1.0
        return out

    def render(self, waveform: str, n_samples: int, width: float = 0.5) -> np.ndarray:
        if waveform == "saw":
            train = self._impulse_train(n_samples, bipolar=False)
            # The unit-area train's mean is f0/fs. That DC integrates to an
            # unbounded ramp that is not part of the periodic sawtooth, and the
            # slow leaky pole amplifies any DC into a large low-frequency
            # transient. Remove it before integration: harmonics k>=1 are
            # untouched, the input stays zero-mean, and the output DC is zero.
            train -= self.frequency_hz / self.sample_rate_hz
            return self.integrator.process_block(train)
        if waveform in ("square", "pulse"):
            train = self._impulse_train(n_samples, bipolar=True, width=width)
            return self.integrator.process_block(train)
        if waveform == "triangle":
            train = self._impulse_train(n_samples, bipolar=True, width=0.5)
            square = self.integrator.process_block(train)
            return self.integrator2.process_block(square)
        raise ValueError(f"unknown waveform {waveform!r}")


# ---------------------------------------------------------------------------
# Metrics helpers (shared conventions with nonlinear_phase_basis)
# ---------------------------------------------------------------------------


def coherent_render_length(frequency_hz: float, sample_rate_hz: float, periods: int = 64) -> tuple[int, float]:
    period_samples = sample_rate_hz / frequency_hz
    n = int(round(periods * period_samples))
    adjusted = sample_rate_hz * periods / n
    return n, adjusted


def harmonic_alias_metrics(samples: np.ndarray, frequency_hz: float, sample_rate_hz: float) -> dict[str, float]:
    n = samples.size
    spectrum = np.fft.rfft(samples - np.mean(samples))
    magnitudes = np.abs(spectrum)
    bin_hz = sample_rate_hz / n
    fundamental_bin = frequency_hz / bin_hz
    nearest = int(round(fundamental_bin))
    if nearest < 1 or abs(fundamental_bin - nearest) > 1.0e-6:
        raise ValueError("render length must contain an integer number of periods")
    harmonic_bins = set(range(nearest, n // 2 + 1, nearest))
    total_power = float(np.sum(magnitudes**2))
    harmonic_power = sum(float(magnitudes[b] ** 2) for b in harmonic_bins)
    alias_power = total_power - harmonic_power
    alias_bins = [b for b in range(1, n // 2 + 1) if b not in harmonic_bins]
    worst_alias = float(np.max(magnitudes[alias_bins])) if alias_bins else 0.0
    reference = max(math.sqrt(harmonic_power), 1.0e-12)
    return {
        "integrated_alias_db": float(10.0 * math.log10(max(alias_power, 1.0e-30) / max(harmonic_power, 1.0e-30))),
        "worst_alias_component_db": float(20.0 * math.log10(max(worst_alias, 1.0e-15) / reference)),
        "harmonic_count": len(harmonic_bins),
    }


def integrator_characterization(sample_rate_hz: float = SAMPLE_RATE_HZ) -> dict[str, Any]:
    """Measure the leaky integrator's gain and droop versus frequency.

    Drives the integrator with bandlimited impulse trains at several pitches and
    compares the resulting saw harmonic amplitudes with the ideal 2/(pi k).
    Reports the per-harmonic gain error so droop is quantified, not hidden.
    """
    results = []
    for frequency_hz in (55.0, 110.0, 220.0):
        n, f0 = coherent_render_length(frequency_hz, sample_rate_hz, periods=128)
        oscillator = LpBlitOscillator(sample_rate_hz, harmonics=40.0, alpha=0.3)
        oscillator.set_frequency(f0)
        oscillator.render("saw", WARMUP_SAMPLES)
        samples = oscillator.render("saw", n)
        spectrum = np.abs(np.fft.rfft(samples - np.mean(samples)))
        fundamental = int(round(f0 * n / sample_rate_hz))
        gains = {}
        for k in (1, 2, 3, 5, 8):
            ideal = 2.0 / (math.pi * k)
            measured = 2.0 * spectrum[k * fundamental] / n
            gains[f"h{k}_gain_error_db"] = float(20.0 * math.log10(max(measured, 1.0e-12) / ideal))
        results.append({"frequency_hz": f0, **gains})
    return {"integrator_characterization": results}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mode", choices=("characterize", "compare"), default="characterize")
    parser.add_argument("--output", type=Path, default=None)
    options = parser.parse_args()

    if options.mode == "characterize":
        result = integrator_characterization()
        text = json.dumps(result, indent=2)
        if options.output:
            options.output.parent.mkdir(parents=True, exist_ok=True)
            options.output.write_text(text + "\n", encoding="utf-8")
            print(options.output)
        else:
            print(text)
        return


if __name__ == "__main__":
    main()
