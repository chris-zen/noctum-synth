import importlib.util
import sys
import unittest
from pathlib import Path

import numpy as np


SCRIPT = Path(__file__).with_name("compare_plan13.py")
SPEC = importlib.util.spec_from_file_location("compare_plan13", SCRIPT)
COMPARE = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
sys.modules[SPEC.name] = COMPARE
SPEC.loader.exec_module(COMPARE)


class AlignmentTests(unittest.TestCase):
    def test_alignment_removes_known_circular_delay(self):
        reference = np.sin(2.0 * np.pi * np.arange(256) / 32.0)
        candidate = np.roll(reference, 7)
        _, aligned = COMPARE.best_phase_alignment(candidate, reference)
        np.testing.assert_allclose(aligned, reference, atol=1.0e-12)

    def test_phase_metric_removes_arbitrary_pulse_origin(self):
        n, f0 = COMPARE.NLP.coherent_render_length(220.0, COMPARE.FS, periods=16)
        candidate = COMPARE.NLP.render_polyblep("pulse", f0, n, COMPARE.FS)
        reference = COMPARE.NLP.ideal_bandlimited_reference("pulse", f0, n, COMPARE.FS)
        metrics = COMPARE.NLP.harmonic_error_metrics(candidate, reference, f0, COMPARE.FS)
        self.assertLess(metrics["harmonic_phase_error_deg"], 0.01)


class ResidualTests(unittest.TestCase):
    def test_lp_blit_pulse_is_a_supported_comparison_case(self):
        samples, f0 = COMPARE.render_method("lpblit:16:0.8", "pulse", 220.0, periods=8)
        self.assertTrue(np.isfinite(samples).all())
        residual = COMPARE.oversampled_residual("lpblit:16:0.8", "pulse", samples, f0, factor=4)
        self.assertTrue(np.isfinite(residual["oversampled_residual_db"]))

    def test_blep_and_blamp_capabilities_are_not_conflated(self):
        with self.assertRaisesRegex(ValueError, "does not support triangle"):
            COMPARE.render_method("nlp:elliptic:5:0.75:blep", "triangle", 220.0, periods=4)
        samples, _ = COMPARE.render_method("nlp:elliptic:5:0.75:blamp", "triangle", 220.0, periods=4)
        self.assertTrue(np.isfinite(samples).all())


if __name__ == "__main__":
    unittest.main()
