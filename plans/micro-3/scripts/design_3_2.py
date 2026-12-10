#!/usr/bin/env python3
"""Design and check the 32 -> 48 kHz polyphase interpolator (up 3, down 2).

The prototype lowpass runs at 96 kHz (3 x 32 kHz). Each output frame uses one
of three polyphase branches of `taps / 3` coefficients. Prints passband ripple,
image rejection (every image that lands in 0-24 kHz at the output) and group
delay; with --rust prints the coefficient table.

usage: design_3_2.py [--taps N] [--pass HZ] [--stop HZ] [--rust]
"""
import argparse
import numpy as np
from scipy import signal

FS_IN, L, M = 32_000, 3, 2
FS_UP = FS_IN * L
FS_OUT = FS_UP // M


def design(taps, f_pass, f_stop, stop_weight):
    h = signal.remez(taps, [0, f_pass, f_stop, FS_UP / 2], [1, 0],
                     weight=[1, stop_weight], fs=FS_UP)
    return h * (L / h.sum())  # interpolation gain, unity at DC


def evaluate(h, f_pass, f_stop):
    w, H = signal.freqz(h / L, worN=1 << 16, fs=FS_UP)
    mag = 20 * np.log10(np.maximum(np.abs(H), 1e-12))
    band = w <= f_pass
    ripple = mag[band].max() - mag[band].min()
    # Images of 0..f_pass input content sit at k*32k +- f. Those below 48 kHz
    # (the 96 kHz Nyquist) fold into the 48 kHz output; all must be rejected.
    image = (w >= FS_IN - f_pass)
    rejection = -mag[image].max()
    # Rejection of the images of content right up to 16 kHz (worst case).
    full = (w >= FS_IN / 2) & (w <= FS_IN)
    return ripple, rejection, -mag[full].max(), mag[np.searchsorted(w, 16_000)]


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--taps", type=int, default=48)
    p.add_argument("--pass", dest="f_pass", type=float, default=14_000)
    p.add_argument("--stop", dest="f_stop", type=float, default=18_000)
    p.add_argument("--weight", type=float, default=30)
    p.add_argument("--rust", action="store_true")
    p.add_argument("--sweep", action="store_true")
    a = p.parse_args()
    if a.sweep:
        print("| taps | MACs/frame (stereo) | pass | stop | ripple dB | image rejection dB | at 16 kHz dB | latency ms |")
        print("|--:|--:|--:|--:|--:|--:|--:|--:|")
        for taps in (24, 36, 48, 60, 72):
            for fp, fs in ((13_000, 19_000), (14_000, 18_000), (15_000, 17_000)):
                h = design(taps, fp, fs, a.weight)
                r, rej, rej16, at16 = evaluate(h, fp, fs)
                lat = (taps - 1) / 2 / FS_UP * 1e3
                print(f"| {taps} | {2 * taps // L} | {fp/1e3:g}k | {fs/1e3:g}k | {r:.3f} | {rej:.1f} | {at16:.1f} | {lat:.3f} |")
        return
    h = design(a.taps, a.f_pass, a.f_stop, a.weight)
    r, rej, rej16, at16 = evaluate(h, a.f_pass, a.f_stop)
    print(f"taps={a.taps} ripple={r:.3f} dB rejection={rej:.1f} dB at16k={at16:.1f} dB "
          f"latency={(a.taps - 1) / 2 / FS_UP * 1e3:.3f} ms")
    if a.rust:
        # Branch p holds h[p + 3i]; stored newest-first so that branch tap i
        # multiplies the input i frames before the newest one.
        k = a.taps // L
        for ph in range(L):
            coeffs = ", ".join(np.format_float_scientific(np.float32(c), unique=True, exp_digits=2) for c in h[ph::L][:k])
            print(f"    [{coeffs}],")


if __name__ == "__main__":
    main()
