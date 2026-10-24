import importlib.util
import math
import sys
import unittest
from pathlib import Path

import numpy as np


SCRIPT = Path(__file__).with_name("nonlinear_phase_basis.py")
SPEC = importlib.util.spec_from_file_location("nonlinear_phase_basis", SCRIPT)
NLP = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
sys.modules[SPEC.name] = NLP
SPEC.loader.exec_module(NLP)


FS = 48_000.0


def make_oscillator(prototype: str, order: int, basis: str, frequency_hz: float, cutoff: float = 0.75, **kwargs):
    design = NLP.design_basis(prototype, order, cutoff, FS, basis, **kwargs)
    oscillator = NLP.NonlinearPhaseOscillator(design, basis, FS)
    oscillator.set_frequency(frequency_hz)
    return oscillator, design


class DesignTests(unittest.TestCase):
    def test_prototypes_have_unity_dc_gain_and_stable_poles(self):
        for prototype, order in (("butterworth", 3), ("butterworth", 5), ("bessel", 4), ("elliptic", 5)):
            design = NLP.design_basis(prototype, order, 0.75, FS, "blep", ripple_db=1.0, stopband_db=81.0)
            poles = design.analog_poles
            residues = design.analog_residues
            dc_gain = float(np.sum(residues / -poles).real)
            self.assertAlmostEqual(dc_gain, 1.0, places=8, msg=prototype)
            self.assertTrue(np.all(poles.real < 0.0), msg=prototype)
            magnitudes = np.concatenate([np.abs(design.real_poles), np.abs(design.complex_poles)])
            self.assertLess(float(np.max(magnitudes)), 1.0, msg=prototype)

    def test_blep_residues_sum_to_negative_one(self):
        # g(inf) = 1 + sum(r_k/s_k) must equal 1 for a unit step; each kept
        # complex pole represents its conjugate pair, so count it twice.
        for prototype, order in (("butterworth", 5), ("elliptic", 5)):
            design = NLP.design_basis(prototype, order, 0.75, FS, "blep", stopband_db=81.0)
            total = float(np.sum(design.real_residues) + 2.0 * np.sum(design.complex_residues).real)
            self.assertAlmostEqual(total, -1.0, places=8, msg=prototype)

    def test_dc_group_delay_is_positive(self):
        design = NLP.design_basis("butterworth", 5, 0.75, FS, "blep")
        self.assertGreater(design.dc_group_delay_s, 0.0)


class ExcitationTests(unittest.TestCase):
    def test_excitation_is_continuous_in_offset(self):
        design = NLP.design_basis("elliptic", 5, 0.75, FS, "blep", stopband_db=81.0)
        d = np.asarray([0.3, 0.3 + 1.0e-6])
        u_real, u_c0, u_c1 = NLP.excitation_exact(design, d)
        for values in (u_real, u_c0, u_c1):
            if values.size:
                self.assertLess(float(np.max(np.abs(values[:, 1] - values[:, 0]))), 1.0e-4)

    def test_third_order_polynomial_approximates_exact_excitation(self):
        design = NLP.design_basis("elliptic", 5, 0.75, FS, "blep", stopband_db=81.0)
        fit = NLP.fit_excitation_polynomials(design, 3)
        self.assertLess(fit["max_abs_fit_error"], 5.0e-3)

    def test_polynomial_render_matches_exact_render(self):
        n, f0 = NLP.coherent_render_length(440.0, FS, periods=16)
        design = NLP.design_basis("butterworth", 5, 0.75, FS, "blep")
        exact = NLP.NonlinearPhaseOscillator(design, "blep", FS)
        exact.set_frequency(f0)
        poly = NLP.NonlinearPhaseOscillator(design, "blep", FS, polynomial_order=3)
        poly.set_frequency(f0)
        difference = exact.render("saw", n) - poly.render("saw", n)
        self.assertLess(float(np.max(np.abs(difference))), 2.0e-3)


class RendererTests(unittest.TestCase):
    def test_correction_is_causal(self):
        oscillator, _ = make_oscillator("butterworth", 5, "blep", 220.0)
        samples = oscillator.render("saw", 400)
        period = FS / 220.0
        first_edge = int(math.floor(period))
        # before the first edge the output must equal the naive ramp exactly
        naive = 2.0 * (np.arange(first_edge) * 220.0 / FS) - 1.0
        np.testing.assert_allclose(samples[:first_edge], naive, atol=1.0e-12)

    def test_saw_settles_to_naive_ramp(self):
        oscillator, _ = make_oscillator("butterworth", 5, "blep", 220.0)
        samples = oscillator.render("saw", int(FS / 220.0) * 8)
        period = int(round(FS / 220.0))
        tail = samples[7 * period + 60 : 7 * period + 120]
        phase = (np.arange(7 * period + 60, 7 * period + 120) * 220.0 / FS) % 1.0
        naive = 2.0 * phase - 1.0
        self.assertLess(float(np.max(np.abs(tail - naive))), 1.0e-4)

    def test_pulse_dc_matches_width(self):
        for width in (0.2, 0.5, 0.8):
            oscillator, _ = make_oscillator("butterworth", 5, "blep", 220.0)
            samples = oscillator.render("pulse", int(FS / 220.0) * 16, width=width)
            self.assertAlmostEqual(float(np.mean(samples)), 2.0 * width - 1.0, delta=5.0e-3)

    def test_triangle_harmonic_ratios_are_exact(self):
        n, f0 = NLP.coherent_render_length(220.0, FS, periods=32)
        oscillator, _ = make_oscillator("butterworth", 5, "blamp", f0)
        oscillator.render("triangle", 4096)  # flush startup transient
        samples = oscillator.render("triangle", n)
        spectrum = np.abs(np.fft.rfft(samples - np.mean(samples)))
        fundamental = int(round(f0 * n / FS))
        self.assertAlmostEqual(spectrum[3 * fundamental] / spectrum[fundamental], 1.0 / 9.0, places=3)
        self.assertAlmostEqual(spectrum[5 * fundamental] / spectrum[fundamental], 1.0 / 25.0, places=4)
        self.assertAlmostEqual(float(spectrum[2 * fundamental]), 0.0, delta=1.0e-4 * spectrum[fundamental])

    def test_saw_aliasing_is_suppressed_relative_to_naive(self):
        n, f0 = NLP.coherent_render_length(880.0, FS, periods=64)
        oscillator, _ = make_oscillator("butterworth", 5, "blep", f0)
        warmup = 4096
        oscillator.render("saw", warmup)  # flush startup transient
        corrected = oscillator.render("saw", n)
        phase_start = (warmup * f0 / FS) % 1.0
        naive = 2.0 * ((phase_start + np.arange(n) * f0 / FS) % 1.0) - 1.0
        corrected_metrics = NLP.harmonic_alias_metrics(corrected, f0, FS)
        naive_metrics = NLP.harmonic_alias_metrics(naive, f0, FS)
        self.assertLess(corrected_metrics["integrated_alias_db"], naive_metrics["integrated_alias_db"] - 10.0)
        self.assertLess(corrected_metrics["integrated_alias_db"], -20.0)

    def test_frequency_change_does_not_leave_unbounded_state(self):
        oscillator, _ = make_oscillator("butterworth", 5, "blep", 220.0)
        samples = oscillator.render("saw", 1000)
        oscillator.set_frequency(1760.0)
        samples = oscillator.render("saw", 2000)
        self.assertTrue(np.isfinite(samples).all())
        self.assertLess(float(np.max(np.abs(samples))), 2.0)


class BaselineTests(unittest.TestCase):
    def test_minimum_phase_table_is_causal_and_bounded(self):
        impulse = NLP.minimum_phase_impulse(16, 0.99)
        table_t, table_step = NLP.dense_step_table(impulse, 0.0)
        self.assertEqual(table_t[0], 0.0)
        # windowed BLEP steps ring; near-brickwall cutoffs overshoot up to ~18%
        self.assertGreaterEqual(float(np.min(np.diff(table_step))), -1.0e-3)
        self.assertAlmostEqual(float(table_step[0]), 0.0, places=9)
        self.assertAlmostEqual(float(table_step[-1]), 1.0, places=9)
        self.assertLess(float(np.max(table_step)), 1.25)

    def test_linear_and_minimum_phase_tables_share_dc_behavior(self):
        linear_t, linear_step = NLP.dense_step_table(NLP.linear_phase_impulse(16, 0.99), -16)
        minimum_t, minimum_step = NLP.dense_step_table(NLP.minimum_phase_impulse(16, 0.99), 0.0)
        self.assertAlmostEqual(float(linear_step[-1]), 1.0, places=9)
        self.assertAlmostEqual(float(minimum_step[-1]), 1.0, places=9)
        # linear phase starts before the edge; minimum phase starts at the edge
        self.assertLess(linear_t[0], 0.0)
        self.assertEqual(minimum_t[0], 0.0)

    def test_polyblep_triangle_matches_production_corner_law(self):
        dt = 440.0 / FS
        self.assertEqual(NLP.polyblamp2_corner(0.5, dt), 0.0)
        self.assertAlmostEqual(NLP.polyblamp2_corner(0.0, dt), dt / 3.0, places=12)
        self.assertAlmostEqual(NLP.polyblamp2_corner(1.0 - dt / 2.0, dt), dt / 24.0, places=12)


if __name__ == "__main__":
    unittest.main()
