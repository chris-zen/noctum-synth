import importlib.util
import math
import sys
import unittest
from pathlib import Path

import numpy as np


SCRIPT = Path(__file__).with_name("lp_blit.py")
SPEC = importlib.util.spec_from_file_location("lp_blit", SCRIPT)
LP = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
sys.modules[SPEC.name] = LP
SPEC.loader.exec_module(LP)


FS = 48_000.0
TAIL_MARGIN = 256  # pulses clipped at the render end are outside steady state


def steady_render(oscillator, waveform: str, frequency_hz: float, periods: int = 64) -> tuple[np.ndarray, float]:
    """Render warmup + coherent window + tail margin; return the coherent slice."""
    oscillator.render(waveform, LP.WARMUP_SAMPLES)
    n, f0 = LP.coherent_render_length(frequency_hz, FS, periods=periods)
    oscillator.set_frequency(f0)
    full = oscillator.render(waveform, n + TAIL_MARGIN)
    return full[:n], f0


class HammerichPulseTests(unittest.TestCase):
    def test_pulse_peak_is_unity_at_origin(self):
        value = LP.hammerich_pulse(np.asarray([0.0]), 0.5, 0.8)
        self.assertAlmostEqual(float(value[0]), 1.0, places=9)

    def test_pulse_is_even_and_decays(self):
        t = np.linspace(0.0, 40.0, 401)
        values = LP.hammerich_pulse(t, 0.5, 0.8)
        mirrored = LP.hammerich_pulse(-t, 0.5, 0.8)
        np.testing.assert_allclose(values, mirrored, atol=1.0e-12)
        envelope = np.abs(values[80:])
        self.assertLess(float(np.max(envelope)), 0.05)

    def test_small_alpha_approaches_sinc(self):
        t = np.linspace(-20.0, 20.0, 401)
        t = t[t != 0.0]
        omega_c = 0.5
        hammerich = LP.hammerich_pulse(t, omega_c, 1.0e-3)
        sinc = np.sin(omega_c * t) / (omega_c * t)
        np.testing.assert_allclose(hammerich, sinc, rtol=2.0e-3, atol=2.0e-3)

    def test_magnitude_response_is_lowpass(self):
        f = np.linspace(0.0, 4000.0, 4001)
        magnitude = LP.hammerich_magnitude(f, 1000.0, 0.5)
        self.assertGreater(float(magnitude[0]), float(magnitude[2000]))
        self.assertGreater(float(magnitude[2000]), float(magnitude[4000]))


class ParameterSafetyTests(unittest.TestCase):
    def test_cutoff_is_clamped_below_nyquist(self):
        params = LP.resolve_parameters(4000.0, 100.0, 0.5, FS)
        self.assertLess(params.cutoff_hz, FS / 2.0)
        self.assertTrue(params.clamped)

    def test_high_roll_off_is_limited_by_alias_floor(self):
        relaxed = LP.resolve_parameters(220.0, 20.0, 0.2, FS)
        steep = LP.resolve_parameters(220.0, 20.0, 5.0, FS)
        # steep roll-off keeps more energy near cutoff, so its Nyquist tail is
        # only acceptable if the cutoff is reduced
        self.assertLessEqual(steep.cutoff_hz, relaxed.cutoff_hz)

    def test_safe_limit_decreases_with_roll_off(self):
        low = LP.safe_harmonic_limit(FS, 0.2)
        high = LP.safe_harmonic_limit(FS, 3.0)
        self.assertGreater(low, high)

    def test_high_pitch_preserves_harmonics_by_relaxing_alpha(self):
        params = LP.resolve_parameters(1760.0, 16.0, 0.8, FS)
        self.assertGreater(params.harmonics, 4.0)
        self.assertLess(params.alpha, 0.8)


class WaveformTests(unittest.TestCase):
    def test_saw_has_flat_harmonics_below_cutoff(self):
        oscillator = LP.LpBlitOscillator(FS, harmonics=24.0, alpha=0.5)
        oscillator.set_frequency(220.0)
        samples, f0 = steady_render(oscillator, "saw", 220.0)
        spectrum = np.abs(np.fft.rfft(samples - np.mean(samples)))
        fundamental = int(round(f0 * samples.size / FS))
        # saw harmonics fall as 1/k
        for k in (2, 3, 4):
            ratio = spectrum[k * fundamental] / spectrum[fundamental]
            self.assertAlmostEqual(ratio, 1.0 / k, delta=0.02)

    def test_square_contains_only_odd_harmonics(self):
        oscillator = LP.LpBlitOscillator(FS, harmonics=24.0, alpha=0.5)
        oscillator.set_frequency(220.0)
        samples, f0 = steady_render(oscillator, "square", 220.0)
        spectrum = np.abs(np.fft.rfft(samples - np.mean(samples)))
        fundamental = int(round(f0 * samples.size / FS))
        self.assertLess(float(spectrum[2 * fundamental]), 1.0e-3 * float(spectrum[fundamental]))
        self.assertGreater(float(spectrum[3 * fundamental]), 0.2 * float(spectrum[fundamental]))

    def test_triangle_falls_as_inverse_square(self):
        oscillator = LP.LpBlitOscillator(FS, harmonics=24.0, alpha=0.5)
        oscillator.set_frequency(220.0)
        samples, f0 = steady_render(oscillator, "triangle", 220.0)
        spectrum = np.abs(np.fft.rfft(samples - np.mean(samples)))
        fundamental = int(round(f0 * samples.size / FS))
        self.assertAlmostEqual(spectrum[3 * fundamental] / spectrum[fundamental], 1.0 / 9.0, delta=0.02)

    def test_aliasing_stays_below_floor_at_high_pitch(self):
        oscillator = LP.LpBlitOscillator(FS, harmonics=16.0, alpha=0.8)
        oscillator.set_frequency(1760.0)
        samples, f0 = steady_render(oscillator, "saw", 1760.0)
        metrics = LP.harmonic_alias_metrics(samples, f0, FS)
        self.assertLess(metrics["integrated_alias_db"], -40.0)

    def test_output_is_bounded_after_frequency_jump(self):
        oscillator = LP.LpBlitOscillator(FS, harmonics=16.0, alpha=0.8)
        oscillator.set_frequency(110.0)
        oscillator.render("saw", 2000)
        oscillator.set_frequency(1760.0)
        samples = oscillator.render("saw", 2000)
        self.assertTrue(np.isfinite(samples).all())
        self.assertLess(float(np.max(np.abs(samples))), 2.0)


class IntegratorTests(unittest.TestCase):
    def test_integrator_blocks_dc(self):
        # A higher leak cutoff settles within the test window; the zero-DC-gain
        # property is what is under test, not the slow 10 Hz pole's settling time.
        integrator = LP.LeakyIntegrator(FS, 50.0)
        out = integrator.process_block(np.ones(8192))
        self.assertLess(abs(float(out[-1])), 1.0e-3)

    def test_integrator_gain_matches_ideal_saw(self):
        oscillator = LP.LpBlitOscillator(FS, harmonics=40.0, alpha=0.3)
        oscillator.set_frequency(220.0)
        samples, f0 = steady_render(oscillator, "saw", 220.0, periods=128)
        spectrum = np.abs(np.fft.rfft(samples - np.mean(samples)))
        fundamental = int(round(f0 * samples.size / FS))
        measured = 2.0 * spectrum[fundamental] / samples.size
        self.assertAlmostEqual(measured, 2.0 / math.pi, delta=0.02)


if __name__ == "__main__":
    unittest.main()
