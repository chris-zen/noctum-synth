#!/usr/bin/env python3
"""Plan 13 Branch A: nonlinear-phase BLEP/BLAMP basis functions.

Implements Pekonen & Holters (DAFx-12), "Nonlinear-Phase Basis Functions in
Quasi-Bandlimited Oscillator Algorithms": an analog prototype lowpass is
decomposed into first-order sections via partial fraction expansion, then
sampled with a modified impulse invariance transform that supports arbitrary
sub-sample offsets. The recursive sections are offset-independent; only short
excitation bursts depend on the fractional edge offset.

Basis functions provided:
  - BLIT  (impulse):  h(m, d) = sum_k c_k z_k^d z_k^m,        c_k = r_k
  - BLEP  (step):     g(m, d) = 1 + sum_k c_k z_k^d z_k^m,    c_k = r_k / s_k
  - BLAMP (ramp):     residual = sum_k c_k z_k^d z_k^m - delta, c_k = r_k / s_k^2
    where delta = sum_k r_k / s_k^2 is the DC group delay in seconds.

The renderer keeps the naive waveform and schedules causal corrections at the
fractional edge time. Overlapping events add into the shared excitation input
of one parallel section bank (the filters are LTI), so no event is discarded.
"""

from __future__ import annotations

import argparse
import json
import math
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

import numpy as np
from scipy import signal as sps

REPO_ROOT = Path(__file__).resolve().parents[4]
SAMPLE_RATE_HZ = 48_000.0
WARMUP_SAMPLES = 4096


# ---------------------------------------------------------------------------
# Basis design
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class BasisDesign:
    """Parallel-section description of one nonlinear-phase basis."""

    prototype: str
    order: int
    cutoff_ratio: float  # fraction of Nyquist
    sample_rate_hz: float
    # real first-order sections
    real_poles: np.ndarray  # z_k = exp(s_k T), real
    real_residues: np.ndarray  # basis residues c_k (per basis kind)
    # complex conjugate pairs
    complex_poles: np.ndarray  # one representative pole per pair
    complex_residues: np.ndarray
    # analog poles/residues kept for diagnostics
    analog_poles: np.ndarray
    analog_residues: np.ndarray
    dc_group_delay_s: float  # delta = sum r_k / s_k^2 (BLAMP constant)
    tail_samples_120db: int

    @property
    def section_count(self) -> int:
        return int(self.real_poles.size + self.complex_poles.size)


def analog_prototype(kind: str, order: int, cutoff_hz: float, ripple_db: float = 1.0, stopband_db: float = 60.0):
    """Return (numerator, denominator) of a unity-DC-gain analog lowpass."""
    omega_c = 2.0 * math.pi * cutoff_hz
    if kind == "butterworth":
        b, a = sps.butter(order, omega_c, analog=True)
    elif kind == "bessel":
        b, a = sps.bessel(order, omega_c, analog=True, norm="phase")
    elif kind == "elliptic":
        z, p, k = sps.ellipap(order, ripple_db, stopband_db)
        z = z * omega_c
        p = p * omega_c
        k = k * omega_c ** (len(p) - len(z))
        b, a = sps.zpk2tf(z, p, k)
    else:
        raise ValueError(f"unknown prototype {kind!r}")
    gain = np.polyval(a, 0.0) / np.polyval(b, 0.0)
    return b * gain, a


def design_basis(
    prototype: str,
    order: int,
    cutoff_ratio: float,
    sample_rate_hz: float,
    basis: str,
    ripple_db: float = 1.0,
    stopband_db: float = 60.0,
) -> BasisDesign:
    """Design one basis: analog prototype -> residues/poles -> z-domain sections.

    ``basis`` selects the residue scaling: 'blit' (r_k), 'blep' (r_k / s_k),
    or 'blamp' (r_k / s_k^2).
    """
    cutoff_hz = cutoff_ratio * sample_rate_hz / 2.0
    b, a = analog_prototype(prototype, order, cutoff_hz, ripple_db, stopband_db)
    residues, poles, _ = sps.residue(b, a)

    if basis == "blit":
        c = residues
    elif basis == "blep":
        c = residues / poles
    elif basis == "blamp":
        c = residues / poles**2
    else:
        raise ValueError(f"unknown basis {basis!r}")

    real_mask = np.abs(poles.imag) < 1.0e-9
    real_poles_s = poles[real_mask].real
    real_residues_c = c[real_mask].real

    complex_poles_s = poles[~real_mask]
    complex_residues_c = c[~real_mask]
    # keep one pole per conjugate pair (positive imaginary part)
    keep = complex_poles_s.imag > 0
    complex_poles_s = complex_poles_s[keep]
    complex_residues_c = complex_residues_c[keep]

    period = 1.0 / sample_rate_hz
    z_real = np.exp(real_poles_s * period)
    z_complex = np.exp(complex_poles_s * period)

    delta = float(np.sum(residues / poles**2).real)
    pole_magnitude_max = max(
        [float(np.max(np.abs(z_real))) if z_real.size else 0.0]
        + [float(np.max(np.abs(z_complex))) if z_complex.size else 0.0]
    )
    if pole_magnitude_max <= 0.0 or pole_magnitude_max >= 1.0:
        tail = 0 if pole_magnitude_max <= 0.0 else 10**9
    else:
        tail = int(math.ceil(-120.0 / (20.0 * math.log10(pole_magnitude_max))))

    return BasisDesign(
        prototype=prototype,
        order=order,
        cutoff_ratio=cutoff_ratio,
        sample_rate_hz=sample_rate_hz,
        real_poles=z_real,
        real_residues=real_residues_c,
        complex_poles=z_complex,
        complex_residues=complex_residues_c,
        analog_poles=poles,
        analog_residues=residues,
        dc_group_delay_s=delta,
        tail_samples_120db=tail,
    )


# ---------------------------------------------------------------------------
# Excitation signals
# ---------------------------------------------------------------------------


def excitation_exact(design: BasisDesign, d: np.ndarray) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """Exact excitation values as functions of offset d in [0, 1).

    Returns (u_real, u_c0, u_c1): first-order burst values, and the two-sample
    second-order burst values, each shaped (n_sections, len(d)).
    """
    d = np.asarray(d, dtype=np.float64)
    z_r = design.real_poles[:, None]
    c_r = design.real_residues[:, None]
    u_real = c_r * np.power(z_r, d[None, :])

    z_c = design.complex_poles[:, None]
    c_c = design.complex_residues[:, None]
    u_c0 = 2.0 * np.real(c_c * np.power(z_c, d[None, :]))
    u_c1 = -2.0 * np.real(c_c * np.power(z_c, d[None, :] - 1.0)) * np.abs(z_c) ** 2
    return u_real, u_c0, u_c1


def fit_excitation_polynomials(design: BasisDesign, order: int, grid: int = 4097) -> dict[str, Any]:
    """Least-squares polynomial fit of every excitation signal over d in [0, 1)."""
    d = np.linspace(0.0, 1.0, grid, endpoint=False)
    u_real, u_c0, u_c1 = excitation_exact(design, d)
    basis_matrix = np.stack([d**power for power in range(order + 1)], axis=1)

    def fit(values: np.ndarray) -> np.ndarray:
        coefficients, *_ = np.linalg.lstsq(basis_matrix, values.T, rcond=None)
        return coefficients  # shape (order+1, n_sections), ascending powers

    coeffs_real = fit(u_real)
    coeffs_c0 = fit(u_c0)
    coeffs_c1 = fit(u_c1)

    fitted_real = basis_matrix @ coeffs_real
    fitted_c0 = basis_matrix @ coeffs_c0
    fitted_c1 = basis_matrix @ coeffs_c1
    worst = max(
        float(np.max(np.abs(fitted_real - u_real.T))) if u_real.size else 0.0,
        float(np.max(np.abs(fitted_c0 - u_c0.T))) if u_c0.size else 0.0,
        float(np.max(np.abs(fitted_c1 - u_c1.T))) if u_c1.size else 0.0,
    )
    return {
        "polynomial_order": order,
        "real": coeffs_real.T.copy(),  # (n_sections, order+1)
        "complex0": coeffs_c0.T.copy(),
        "complex1": coeffs_c1.T.copy(),
        "max_abs_fit_error": worst,
    }


def excitation_polynomial(fit: dict[str, Any], d: float) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    powers = np.asarray([d**power for power in range(fit["polynomial_order"] + 1)])
    return (
        fit["real"] @ powers,
        fit["complex0"] @ powers,
        fit["complex1"] @ powers,
    )


# ---------------------------------------------------------------------------
# Renderer
# ---------------------------------------------------------------------------


@dataclass
class EdgeEvent:
    sample_index: int  # n_p: first sample at/after the edge
    offset: float  # d in [0, 1): n_p - edge_time (samples)
    jump: float  # step size (BLEP) or slope change per sample (BLAMP)


class SectionBank:
    """Parallel first/second-order recursive sections sharing one input."""

    def __init__(self, design: BasisDesign):
        self.z_real = design.real_poles.astype(np.float64)
        self.c_real = design.real_residues.astype(np.float64)
        self.z_complex = design.complex_poles.astype(np.complex128)
        self.c_complex = design.complex_residues.astype(np.complex128)
        self.a1 = 2.0 * self.z_complex.real
        self.a2 = -(np.abs(self.z_complex) ** 2)
        self.state_real = np.zeros(self.z_real.size)
        self.state_c1 = np.zeros(self.z_complex.size)
        self.state_c2 = np.zeros(self.z_complex.size)
        self.pending0_real = np.zeros(self.z_real.size)
        self.pending0_c = np.zeros(self.z_complex.size)
        self.pending1_c = np.zeros(self.z_complex.size)

    def reset(self) -> None:
        self.state_real[:] = 0.0
        self.state_c1[:] = 0.0
        self.state_c2[:] = 0.0
        self.pending0_real[:] = 0.0
        self.pending0_c[:] = 0.0
        self.pending1_c[:] = 0.0

    def add_event(self, jump: float, d: float, polynomial_fit: dict[str, Any] | None) -> None:
        if polynomial_fit is None:
            u_real, u_c0, u_c1 = excitation_exact(self._design_view(), np.asarray([d]))
            u_real = u_real[:, 0]
            u_c0 = u_c0[:, 0]
            u_c1 = u_c1[:, 0]
        else:
            u_real, u_c0, u_c1 = excitation_polynomial(polynomial_fit, d)
        self.pending0_real += jump * u_real
        self.pending0_c += jump * u_c0
        self.pending1_c += jump * u_c1

    def _design_view(self) -> BasisDesign:
        return BasisDesign(
            prototype="",
            order=0,
            cutoff_ratio=0.0,
            sample_rate_hz=0.0,
            real_poles=self.z_real,
            real_residues=self.c_real,
            complex_poles=self.z_complex,
            complex_residues=self.c_complex,
            analog_poles=np.empty(0),
            analog_residues=np.empty(0),
            dc_group_delay_s=0.0,
            tail_samples_120db=0,
        )

    def advance(self) -> float:
        u0_real = self.pending0_real
        self.pending0_real = np.zeros_like(self.pending0_real)
        self.state_real = self.z_real * self.state_real + u0_real

        u0_c = self.pending0_c
        u1_c = self.pending1_c
        self.pending0_c = np.zeros_like(self.pending0_c)
        self.pending1_c = np.zeros_like(self.pending1_c)
        new_state = self.a1 * self.state_c1 + self.a2 * self.state_c2 + u0_c
        # schedule the second burst sample into the next input
        self.pending0_c += u1_c
        self.state_c2 = self.state_c1
        self.state_c1 = new_state

        return float(np.sum(self.state_real) + np.sum(self.state_c1))


class NonlinearPhaseOscillator:
    """Naive waveform + causal nonlinear-phase correction at fractional edges."""

    def __init__(
        self,
        design: BasisDesign,
        basis: str,
        sample_rate_hz: float = SAMPLE_RATE_HZ,
        polynomial_order: int | None = None,
    ):
        self.design = design
        self.basis = basis
        self.sample_rate_hz = sample_rate_hz
        self.bank = SectionBank(design)
        self.blamp_dc = 0.0
        self.polynomial_fit = (
            fit_excitation_polynomials(design, polynomial_order) if polynomial_order is not None else None
        )
        self.phase = 0.0
        self.frequency_hz = 220.0
        self.width = 0.5

    def reset(self, phase: float = 0.0) -> None:
        self.phase = phase % 1.0
        self.bank.reset()
        self.blamp_dc = 0.0

    def set_frequency(self, frequency_hz: float) -> None:
        self.frequency_hz = frequency_hz

    def _schedule(self, d: float, jump: float) -> None:
        """Schedule a causal correction whose first sample is the next one.

        ``jump`` is the step size for BLEP or the per-sample slope change for
        BLAMP. d in [0, 1) is the offset from the edge to that next sample.
        """
        amplitude = jump
        if self.basis == "blamp":
            # ramp residual is driven by slope change per second
            amplitude = jump * self.sample_rate_hz
            self.blamp_dc += -amplitude * self.design.dc_group_delay_s
        self.bank.add_event(amplitude, d, self.polynomial_fit)

    def render(self, waveform: str, n_samples: int, width: float = 0.5) -> np.ndarray:
        dt = self.frequency_hz / self.sample_rate_hz
        self.width = min(max(width, 0.001), 0.999)
        output = np.empty(n_samples, dtype=np.float64)
        phase = self.phase

        for n in range(n_samples):
            correction = self.bank.advance()
            if waveform == "saw":
                naive = 2.0 * phase - 1.0
            elif waveform == "pulse":
                naive = 1.0 if phase < self.width else -1.0
            elif waveform == "triangle":
                naive = 1.0 - 4.0 * abs(phase - 0.5)
            else:
                raise ValueError(f"unknown waveform {waveform!r}")

            value = naive + correction
            if self.basis == "blamp":
                value += self.blamp_dc
            output[n] = value

            # Edges between sample n and n+1 are scheduled now; their first
            # corrected sample is n+1, when advance() consumes the burst.
            # Offset d is the time from the edge to that first sample.
            next_phase = phase + dt
            if next_phase >= 1.0:
                wrapped_phase = next_phase - 1.0
                d_wrap = wrapped_phase / dt if dt > 0 else 0.0
                if waveform == "saw":
                    self._schedule(d_wrap, -2.0)
                elif waveform == "pulse":
                    self._schedule(d_wrap, 2.0)  # rising at wrap
                    if wrapped_phase >= self.width:
                        self._schedule((wrapped_phase - self.width) / dt, -2.0)
                    elif phase < self.width:
                        # falling edge occurred before the wrap in this step
                        self._schedule(1.0 - (self.width - phase) / dt, -2.0)
                else:  # triangle
                    self._schedule(d_wrap, 8.0 * dt)
                    if wrapped_phase >= 0.5:
                        self._schedule((wrapped_phase - 0.5) / dt, -8.0 * dt)
                    elif phase < 0.5:
                        self._schedule(1.0 - (0.5 - phase) / dt, -8.0 * dt)
                next_phase = wrapped_phase
            else:
                if waveform == "pulse" and phase < self.width <= next_phase:
                    self._schedule(1.0 - (self.width - phase) / dt, -2.0)
                elif waveform == "triangle" and phase < 0.5 <= next_phase:
                    self._schedule(1.0 - (0.5 - phase) / dt, -8.0 * dt)

            phase = next_phase

        self.phase = phase
        return output


# ---------------------------------------------------------------------------
# Baselines
# ---------------------------------------------------------------------------


def polyblep_residual(t: float, dt: float) -> float:
    """One-sided 4-point 4th-order B-spline polyBLEP residual (mirrors blep.rs)."""
    if dt <= 0.0 or t >= 2.0 * dt:
        return 0.0
    x = t / dt
    y = (2.0 - x) ** 4
    if t < dt:
        y -= 4.0 * (1.0 - x) ** 4
    return y / 12.0


def render_polyblep(waveform: str, frequency_hz: float, n_samples: int, sample_rate_hz: float, width: float = 0.5) -> np.ndarray:
    dt = frequency_hz / sample_rate_hz
    output = np.empty(n_samples, dtype=np.float64)
    phase = 0.0
    for n in range(n_samples):
        if waveform == "saw":
            naive = 2.0 * phase - 1.0
            correction = polyblep_residual(phase, dt) - polyblep_residual(1.0 - phase, dt)
            output[n] = naive + correction
        elif waveform == "pulse":
            edge = 1.0 - width
            if phase < edge:
                naive = -1.0
                shifted = phase + width
            else:
                naive = 1.0
                shifted = phase - edge
            correction = polyblep_residual(phase, dt) - polyblep_residual(1.0 - phase, dt)
            correction -= polyblep_residual(shifted, dt) - polyblep_residual(1.0 - shifted, dt)
            output[n] = naive + correction
        elif waveform == "triangle":
            naive = 1.0 - 4.0 * abs(phase - 0.5)
            # mirrors analogOscillator::polyblamp2_triangle
            correction = 8.0 * polyblamp2_corner(phase, dt) - 8.0 * polyblamp2_corner((phase + 0.5) % 1.0, dt)
            output[n] = naive + correction
        else:
            raise ValueError(waveform)
        phase += dt
        if phase >= 1.0:
            phase -= 1.0
    return output


def polyblamp2_corner(phase_from_corner: float, dt: float) -> float:
    """Production polyBLAMP corner residual (mirrors polyblamp2_corner_lane)."""
    if phase_from_corner < dt:
        distance = phase_from_corner
    elif phase_from_corner > 1.0 - dt:
        distance = 1.0 - phase_from_corner
    else:
        return 0.0
    t = 1.0 - distance / dt
    return t * t * t * dt / 3.0


def dense_step_table(impulse: np.ndarray, support_start: float, table_per_sample: int = 512) -> tuple[np.ndarray, np.ndarray]:
    """Dense fractional-step table (linear interpolation of the cumulative impulse)."""
    step = np.cumsum(impulse)
    step = np.concatenate([[0.0], step / step[-1]])
    sample_positions = np.arange(len(step)) + support_start
    steps = table_per_sample * (len(step) - 1) + 1
    t_dense = np.linspace(sample_positions[0], sample_positions[-1], steps)
    dense = np.interp(t_dense, sample_positions, step)
    return t_dense, dense


def linear_phase_impulse(half_width: int, cutoff_ratio: float, window: str = "blackmanharris") -> np.ndarray:
    numtaps = 2 * half_width + 1
    # firwin cutoff is normalized to Nyquist; cutoff_ratio is a fraction of Nyquist
    return sps.firwin(numtaps, cutoff_ratio, window=window)


def minimum_phase_impulse(half_width: int, cutoff_ratio: float, window: str = "blackmanharris") -> np.ndarray:
    """Minimum-phase transform of the linear-phase windowed-sinc BLIT (Brandt)."""
    impulse = linear_phase_impulse(half_width, cutoff_ratio, window)
    n_fft = 1 << int(math.ceil(math.log2(16 * impulse.size)))
    return sps.minimum_phase(impulse, method="hilbert", n_fft=n_fft)


def render_linear_phase_blep(
    waveform: str,
    frequency_hz: float,
    n_samples: int,
    sample_rate_hz: float,
    width: float = 0.5,
    half_width: int = 16,
    cutoff_ratio: float = 0.99,
) -> np.ndarray:
    impulse = linear_phase_impulse(half_width, cutoff_ratio)
    table_t, table_step = dense_step_table(impulse, -half_width)
    dt = frequency_hz / sample_rate_hz
    events: list[tuple[int, float, float]] = []
    phase = 0.0
    naive = np.empty(n_samples, dtype=np.float64)
    for n in range(n_samples):
        next_phase = phase + dt
        if waveform == "saw":
            naive[n] = 2.0 * phase - 1.0
            if next_phase >= 1.0:
                wrapped = next_phase - 1.0
                events.append((n + 1, wrapped / dt, -2.0))
                next_phase = wrapped
        elif waveform == "pulse":
            naive[n] = 1.0 if phase < width else -1.0
            if next_phase >= 1.0:
                wrapped = next_phase - 1.0
                events.append((n + 1, wrapped / dt, 2.0))
                next_phase = wrapped
            if phase < width <= phase + dt:
                d = 1.0 - (width - phase) / dt
                events.append((n + 1, d, -2.0))
        elif waveform == "triangle":
            naive[n] = 1.0 - 4.0 * abs(phase - 0.5)
        else:
            raise ValueError(waveform)
        phase = next_phase

    output = naive.copy()
    index = np.arange(n_samples, dtype=np.float64)
    for n_p, d, jump in events:
        t = index - (n_p - d)
        step = np.interp(t, table_t, table_step, left=0.0, right=1.0)
        ideal = np.where(t >= 0.0, 1.0, 0.0)
        correction = np.where((t > table_t[0]) & (t < table_t[-1]), step - ideal, 0.0)
        output += jump * correction
    return output


def render_minimum_phase_blep(
    waveform: str,
    frequency_hz: float,
    n_samples: int,
    sample_rate_hz: float,
    width: float = 0.5,
    half_width: int = 16,
    cutoff_ratio: float = 0.99,
) -> np.ndarray:
    impulse = minimum_phase_impulse(half_width, cutoff_ratio)
    table_t, table_step = dense_step_table(impulse, 0.0)
    dt = frequency_hz / sample_rate_hz
    events: list[tuple[int, float, float]] = []
    phase = 0.0
    naive = np.empty(n_samples, dtype=np.float64)
    for n in range(n_samples):
        next_phase = phase + dt
        if waveform == "saw":
            naive[n] = 2.0 * phase - 1.0
            if next_phase >= 1.0:
                wrapped = next_phase - 1.0
                events.append((n + 1, wrapped / dt, -2.0))
                next_phase = wrapped
        elif waveform == "pulse":
            naive[n] = 1.0 if phase < width else -1.0
            if next_phase >= 1.0:
                wrapped = next_phase - 1.0
                events.append((n + 1, wrapped / dt, 2.0))
                next_phase = wrapped
            if phase < width <= phase + dt:
                d = 1.0 - (width - phase) / dt
                events.append((n + 1, d, -2.0))
        else:
            raise ValueError(waveform)
        phase = next_phase

    output = naive.copy()
    index = np.arange(n_samples, dtype=np.float64)
    for n_p, d, jump in events:
        t = index - (n_p - d)
        step = np.interp(t, table_t, table_step, left=0.0, right=1.0)
        ideal = np.where(t >= 0.0, 1.0, 0.0)
        correction = np.where((t > table_t[0]) & (t < table_t[-1]), step - ideal, 0.0)
        output += jump * correction
    return output


# ---------------------------------------------------------------------------
# Ideal bandlimited reference and metrics
# ---------------------------------------------------------------------------


def ideal_bandlimited_reference(
    waveform: str,
    frequency_hz: float,
    n_samples: int,
    sample_rate_hz: float,
    width: float = 0.5,
    phase_offset: float = 0.0,
) -> np.ndarray:
    """Oversample the naive waveform, lowpass at Nyquist, resample exactly."""
    oversample = 256
    period_samples = sample_rate_hz / frequency_hz
    total = int(math.ceil(n_samples / period_samples)) + 2
    m = int(total * period_samples * oversample)
    phase = (np.arange(m) / (oversample * period_samples) + phase_offset) % 1.0
    if waveform == "saw":
        dense = 2.0 * phase - 1.0
    elif waveform == "pulse":
        dense = np.where(phase < width, 1.0, -1.0)
    elif waveform == "triangle":
        dense = 1.0 - 4.0 * np.abs(phase - 0.5)
    else:
        raise ValueError(waveform)
    spectrum = np.fft.rfft(dense)
    freqs = np.fft.rfftfreq(m, d=1.0 / (sample_rate_hz * oversample))
    spectrum[freqs >= sample_rate_hz / 2.0] = 0.0
    filtered = np.fft.irfft(spectrum, n=m)
    positions = np.arange(n_samples) * oversample
    return np.interp(positions, np.arange(m), filtered)


def harmonic_alias_metrics(samples: np.ndarray, frequency_hz: float, sample_rate_hz: float) -> dict[str, float]:
    """FFT-based split of harmonic vs aliased energy.

    Uses a render length that is an exact multiple of the period so harmonics
    land on bins; caller should ensure n_samples = k * period_samples.
    """
    n = samples.size
    spectrum = np.fft.rfft(samples - np.mean(samples))
    magnitudes = np.abs(spectrum)
    bin_hz = sample_rate_hz / n
    fundamental_bin = frequency_hz / bin_hz
    nearest = int(round(fundamental_bin))
    if nearest < 1 or abs(fundamental_bin - nearest) > 1.0e-6:
        raise ValueError("render length must contain an integer number of periods")
    harmonic_bins = set()
    k = nearest
    nyquist_bin = n // 2
    while k <= nyquist_bin:
        harmonic_bins.add(k)
        k += nearest
    total_power = float(np.sum(magnitudes**2))
    harmonic_power = sum(float(magnitudes[b] ** 2) for b in harmonic_bins)
    alias_power = total_power - harmonic_power
    harmonic_bins_sorted = sorted(harmonic_bins)
    alias_bins = [b for b in range(1, nyquist_bin + 1) if b not in harmonic_bins]
    worst_alias = float(np.max(magnitudes[alias_bins])) if alias_bins else 0.0
    reference = max(math.sqrt(harmonic_power), 1.0e-12)
    return {
        "integrated_alias_db": float(10.0 * math.log10(max(alias_power, 1.0e-30) / max(harmonic_power, 1.0e-30))),
        "worst_alias_component_db": float(20.0 * math.log10(max(worst_alias, 1.0e-15) / reference)),
        "harmonic_count": len(harmonic_bins_sorted),
        "fundamental_bin": nearest,
    }


def coherent_render_length(frequency_hz: float, sample_rate_hz: float, periods: int = 64) -> tuple[int, float]:
    """Choose n so an integer number of periods fits; adjust frequency to match."""
    period_samples = sample_rate_hz / frequency_hz
    n = int(round(periods * period_samples))
    adjusted = sample_rate_hz * periods / n
    return n, adjusted


def harmonic_error_metrics(samples: np.ndarray, reference: np.ndarray, frequency_hz: float, sample_rate_hz: float) -> dict[str, float]:
    """Magnitude/phase error of the candidate's legal harmonics vs the ideal.

    Only harmonics with meaningful ideal energy are counted, so nulls in the
    reference spectrum do not dominate the error.
    """
    n = samples.size
    candidate = np.fft.rfft(samples - np.mean(samples))
    ideal = np.fft.rfft(reference - np.mean(reference))
    bin_hz = sample_rate_hz / n
    fundamental_bin = int(round(frequency_hz / bin_hz))
    magnitudes = np.abs(ideal)
    threshold = 1.0e-3 * float(np.max(magnitudes))
    magnitude_errors = []
    phase_errors = []
    fundamental_phase = np.angle(candidate[fundamental_bin]) - np.angle(ideal[fundamental_bin])
    k = fundamental_bin
    while k <= n // 2:
        if magnitudes[k] > threshold:
            magnitude_errors.append(abs(np.abs(candidate[k]) - magnitudes[k]) / magnitudes[k])
            harmonic_number = k // fundamental_bin
            # Remove arbitrary oscillator phase origin and pure time delay;
            # retain only relative (nonlinear) harmonic phase.
            angle = np.angle(candidate[k]) - np.angle(ideal[k]) - harmonic_number * fundamental_phase
            phase_errors.append(abs(math.atan2(math.sin(angle), math.cos(angle))))
        k += fundamental_bin
    return {
        "harmonic_magnitude_error_db": float(20.0 * math.log10(max(np.mean(magnitude_errors), 1.0e-12)))
        if magnitude_errors
        else 0.0,
        "harmonic_phase_error_deg": float(math.degrees(np.mean(phase_errors))) if phase_errors else 0.0,
        "measured_harmonics": len(magnitude_errors),
    }


def shape_metrics(candidate: np.ndarray, reference: np.ndarray) -> dict[str, float]:
    cand = candidate - np.mean(candidate)
    ref = reference - np.mean(reference)
    gain = float(np.dot(ref, cand) / max(float(np.dot(ref, ref)), 1.0e-30))
    error = cand / max(gain, 1.0e-12) - ref
    nrmse = float(np.sqrt(np.mean(error**2)) / max(float(np.sqrt(np.mean(ref**2))), 1.0e-12))
    correlation = float(np.corrcoef(cand, ref)[0, 1])
    return {"nrmse": nrmse, "correlation": correlation, "gain": gain}


def edge_ring_metrics(samples: np.ndarray, reference: np.ndarray, edge_sample: int, window: int = 24) -> dict[str, float]:
    lo = max(edge_sample - window, 0)
    hi = min(edge_sample + window, samples.size)
    cand = samples[lo:hi] - np.mean(samples)
    ref = reference[lo:hi] - np.mean(reference)
    gain = float(np.dot(ref, cand) / max(float(np.dot(ref, ref)), 1.0e-30))
    residual = cand / max(gain, 1.0e-12) - ref
    pre = residual[:window] if edge_sample - lo >= window else residual[: max(edge_sample - lo, 0)]
    post = residual[window:] if edge_sample - lo >= window else residual[max(edge_sample - lo, 0) :]
    return {
        "pre_ring_rms": float(np.sqrt(np.mean(pre**2))) if pre.size else 0.0,
        "post_ring_rms": float(np.sqrt(np.mean(post**2))) if post.size else 0.0,
        "max_abs_residual": float(np.max(np.abs(residual))) if residual.size else 0.0,
    }


# ---------------------------------------------------------------------------
# Comparison driver
# ---------------------------------------------------------------------------


def render_method(
    method: str, waveform: str, frequency_hz: float, n_samples: int, sample_rate_hz: float, width: float = 0.5
) -> np.ndarray:
    if method == "polyblep":
        return render_polyblep(waveform, frequency_hz, n_samples, sample_rate_hz, width)
    if method.startswith("linear-phase"):
        parts = method.split(":")
        half = int(parts[1]) if len(parts) > 1 else 16
        cutoff = float(parts[2]) if len(parts) > 2 else 0.99
        return render_linear_phase_blep(waveform, frequency_hz, n_samples, sample_rate_hz, width, half, cutoff)
    if method.startswith("min-phase-table"):
        parts = method.split(":")
        half = int(parts[1]) if len(parts) > 1 else 16
        cutoff = float(parts[2]) if len(parts) > 2 else 0.99
        return render_minimum_phase_blep(waveform, frequency_hz, n_samples, sample_rate_hz, width, half, cutoff)
    if method.startswith("nlp:"):
        parts = method.split(":")
        prototype, order, cutoff, basis = parts[1], int(parts[2]), float(parts[3]), parts[4]
        polynomial_order = int(parts[5]) if len(parts) > 5 and parts[5] != "exact" else None
        design = design_basis(prototype, order, cutoff, sample_rate_hz, basis)
        oscillator = NonlinearPhaseOscillator(design, basis, sample_rate_hz, polynomial_order)
        oscillator.set_frequency(frequency_hz)
        oscillator.render(waveform, WARMUP_SAMPLES, width)  # flush startup transient
        return oscillator.render(waveform, n_samples, width)
    raise ValueError(f"unknown method {method!r}")


def compare(methods: list[str], waveforms: list[str], frequencies: list[float], sample_rate_hz: float = SAMPLE_RATE_HZ) -> dict[str, Any]:
    results = []
    for waveform in waveforms:
        for nominal in frequencies:
            n, frequency_hz = coherent_render_length(nominal, sample_rate_hz, periods=64)
            for method in methods:
                samples = render_method(method, waveform, frequency_hz, n, sample_rate_hz)
                phase_offset = (
                    (WARMUP_SAMPLES * frequency_hz / sample_rate_hz) % 1.0 if method.startswith("nlp:") else 0.0
                )
                reference = ideal_bandlimited_reference(
                    waveform, frequency_hz, n, sample_rate_hz, phase_offset=phase_offset
                )
                entry: dict[str, Any] = {
                    "method": method,
                    "waveform": waveform,
                    "frequency_hz": frequency_hz,
                    **harmonic_alias_metrics(samples, frequency_hz, sample_rate_hz),
                    **harmonic_error_metrics(samples, reference, frequency_hz, sample_rate_hz),
                }
                results.append(entry)
    return {"sample_rate_hz": sample_rate_hz, "cases": results}


def _f(value: float) -> str:
    return f"{float(value):.10e}"


def _rust_section_block(name: str, design: BasisDesign) -> str:
    lines = [f"pub(crate) const {name}_REAL_POLES: &[f32] = &["]
    lines += [f"    {_f(v)}," for v in design.real_poles]
    lines.append("];")
    lines.append(f"pub(crate) const {name}_REAL_RESIDUES: &[f32] = &[")
    lines += [f"    {_f(v)}," for v in design.real_residues]
    lines.append("];")
    lines.append(f"pub(crate) const {name}_COMPLEX_POLES: &[[f32; 2]] = &[")
    lines += [f"    [{_f(p.real)}, {_f(p.imag)}]," for p in design.complex_poles]
    lines.append("];")
    lines.append(f"pub(crate) const {name}_COMPLEX_RESIDUES: &[[f32; 2]] = &[")
    lines += [f"    [{_f(r.real)}, {_f(r.imag)}]," for r in design.complex_residues]
    lines.append("];")
    return "\n".join(lines)


def emit_rust(output: Path) -> None:
    """Write the nonlinear-phase section tables consumed by the Rust kernel.

    The digital poles are sample-rate independent for a fixed cutoff fraction of
    Nyquist (z_k = exp(s_k/fs) with s_k proportional to fs), so one table serves
    every sample rate.
    """
    designs = {
        "NLP_ELLIPTIC5": design_basis("elliptic", 5, 0.75, SAMPLE_RATE_HZ, "blep", ripple_db=1.0, stopband_db=81.0),
        "NLP_BUTTER5": design_basis("butterworth", 5, 0.75, SAMPLE_RATE_HZ, "blep"),
    }
    parts = [
        "// Generated by plans/analog-osc/research/scripts/nonlinear_phase_basis.py",
        "// --mode emit-rust. Do not edit by hand.",
        "// BLEP-basis parallel first/second-order sections (impulse invariance).",
        "",
    ]
    for index, (name, design) in enumerate(designs.items()):
        parts.append(_rust_section_block(name, design))
        if index + 1 < len(designs):
            parts.append("")
    output.write_text("\n".join(parts) + "\n", encoding="utf-8")
    print(output)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mode", choices=("design", "compare", "emit-rust"), default="compare")
    parser.add_argument("--output", type=Path, default=None)
    options = parser.parse_args()

    if options.mode == "emit-rust":
        emit_rust(
            options.output
            or REPO_ROOT / "synth-research/src/nonlinear_phase_table.rs"
        )
        return

    if options.mode == "design":
        design = design_basis("elliptic", 5, 0.75, SAMPLE_RATE_HZ, "blep", ripple_db=1.0, stopband_db=81.0)
        fit = fit_excitation_polynomials(design, 3)
        print(json.dumps({"tail_samples_120db": design.tail_samples_120db, "max_abs_fit_error": fit["max_abs_fit_error"]}, indent=2))
        return

    methods = [
        "polyblep",
        "linear-phase:16:0.75",
        "min-phase-table:16:0.75",
        "nlp:butterworth:3:0.75:blep",
        "nlp:butterworth:5:0.75:blep",
        "nlp:butterworth:5:0.75:blep:3",
        "nlp:bessel:4:0.75:blep",
        "nlp:elliptic:5:0.75:blep",
    ]
    result = compare(methods, ["saw", "pulse"], [55.0, 220.0, 880.0, 1760.0])
    text = json.dumps(result, indent=2)
    if options.output:
        options.output.parent.mkdir(parents=True, exist_ok=True)
        options.output.write_text(text + "\n", encoding="utf-8")
        print(options.output)
    else:
        print(text)


if __name__ == "__main__":
    main()
