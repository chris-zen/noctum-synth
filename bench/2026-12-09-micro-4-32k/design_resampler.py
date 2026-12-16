#!/usr/bin/env python3
"""Designs the 3:2 and 4:3 upsampler tables in synth-core/src/dsp/rational_upsampler.rs
and compares them with the 2:1 half-band in synth-core/src/dsp/upsampler.rs.

usage: design_resampler.py [--tables]   (--tables prints the Rust tables)
"""
import sys
import numpy as np
from scipy import signal

OUT = 48000.0


def design(L, fin, fp, fst, per):
    """Parks-McClellan low-pass at L*fin, gain L; per taps per polyphase branch."""
    fs = L * fin
    return signal.remez(per * L, [0, fp, fst, fs / 2], [L, 0], weight=[1, 30], fs=fs)


def tables(h, L, name):
    print(f"const {name}: [[f32; {len(h) // L}]; {L}] = [")
    for t in range(L):
        print("    [")
        for c in h[t::L]:
            print(f"        {np.format_float_positional(np.float32(c), unique=True)},")
        print("    ],")
    print("];")


def halfband():
    p = [-0.0033323432, 0.03440029, -0.13803995, 0.606972,
         0.606972, -0.13803995, 0.03440029, -0.0033323432]
    h = np.zeros(15)
    h[0::2] = p
    h[7] = 1.0
    return h


def analyse(label, h, L, fin, macs):
    h = h.astype(np.float32).astype(np.float64)
    fs = L * fin
    n = np.arange(len(h))
    gain = lambda f: abs(np.sum(h * np.exp(-2j * np.pi * f / fs * n))) / L
    db = lambda x: 20 * np.log10(max(x, 1e-12))
    grid = np.arange(0, fin / 2, 10.0)
    g = np.array([db(gain(f)) for f in grid])
    def edge(level):
        return grid[np.argmax(g < level)] / 1000
    def ripple(top):
        sel = g[grid <= top]
        return f"{sel.min():+.2f}/{sel.max():+.2f}"
    def image_floor(top):
        # Worst image (relative to the tone) of any tone up to `top`, folded into 0..24 kHz.
        worst = -999
        for f in np.arange(20, top + 1, 20):
            for k in range(1, L):
                for s in (-1, 1):
                    worst = max(worst, db(gain(k * fin + s * f)) - db(gain(f)))
        return worst
    delay = (len(h) - 1) / 2 / fs * 1000
    print(f"| {label} | {fin/1000:g} kHz | {len(h)} | {macs} | {ripple(8000)} | {ripple(12000) if fin > 24000 else 'n/a'} "
          f"| {edge(-1):.1f} | {edge(-3):.1f} | {image_floor(5000):.0f} | {image_floor(8000):.0f} | {image_floor(min(12000, fin/2-2000)):.0f} | {delay:.3f} |")


if __name__ == "__main__":
    three = design(3, 32000, 13500, 18500, 24)
    four = design(4, 36000, 15500, 20500, 24)
    if "--tables" in sys.argv:
        tables(three, 3, "THREE_TO_TWO")
        tables(four, 4, "FOUR_TO_THREE")
        sys.exit()
    print("| ratio | DSP rate | taps | MACs / stereo out frame | ripple ≤8 kHz dB | ripple ≤12 kHz dB | −1 dB kHz | −3 dB kHz "
          "| worst image ≤5 kHz dB | ≤8 kHz | ≤12 kHz (≤10 for 2:1) | delay ms |")
    print("|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|")
    analyse("2:1 half-band", halfband(), 2, 24000, 7)
    analyse("3:2 polyphase", three, 3, 32000, 48)
    analyse("4:3 polyphase", four, 4, 36000, 48)
