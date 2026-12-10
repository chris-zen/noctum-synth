#!/usr/bin/env python3
"""Compare bench-dsp logs of two labels: raw timing and the stage profile.

usage: summarize.py <base label> <candidate label> [kind=prod|prof]
Reads <label>/logs/<config>-<kind>-r<n>.log. Raw: median raw_avg and max raw_max
over runs. Profile (prof logs): median of each case's oscillator stage and its
control/waveform/mix parts, and the unattributed rest.
"""
import re, statistics, sys
from collections import defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
RAW = re.compile(r"benchmark (\S+) raw_avg=(\d+) .*?raw_max=(\d+) .*?raw_overruns=(\d+)")
CASE = re.compile(r"profiled case=(\S+) ")
STAGE = re.compile(r"stage avg env_mod=(\d+) osc=(\d+) filter=(\d+) amp_pan=(\d+) effects=(\d+) output=(\d+)")
OSC = re.compile(r"oscillator avg control=(\d+) waveform=(\d+) mix=(\d+)")

def load(label, kind):
    raw = defaultdict(lambda: defaultdict(list))
    prof = defaultdict(lambda: defaultdict(list))
    for log in sorted((HERE / label / "logs").glob(f"*-{kind}-r*.log")):
        config = log.stem.rsplit(f"-{kind}-r", 1)[0]
        text = log.read_text(errors="replace")
        for m in RAW.finditer(text):
            raw[config][m[1]].append((int(m[2]), int(m[3]), int(m[4])))
        case = None
        stage = None
        for line in text.splitlines():
            if m := CASE.search(line):
                case = m[1]
            elif case and (m := STAGE.search(line)):
                stage = [int(x) for x in m.groups()]
            elif case and stage and (m := OSC.search(line)):
                c, w, x = (int(v) for v in m.groups())
                prof[config][case].append(stage + [c, w, x])
                case = stage = None
    return raw, prof

def med(values):
    return statistics.median(values)

base, cand = sys.argv[1], sys.argv[2]
kind = sys.argv[3] if len(sys.argv) > 3 else "prod"
(braw, bprof), (craw, cprof) = load(base, kind), load(cand, kind)
for config in sorted(braw):
    print(f"\n### {config} ({kind}): raw block cycles, budget 320,000\n")
    print(f"| case | {base} avg | {cand} avg | Δ avg | {base} max | {cand} max | runs |")
    print("|---|--:|--:|--:|--:|--:|--:|")
    for case, runs in braw[config].items():
        other = craw.get(config, {}).get(case)
        if not other:
            continue
        a, b = med(r[0] for r in runs), med(r[0] for r in other)
        print(f"| {case} | {a:.0f} | {b:.0f} | {b - a:+.0f} ({100 * (b - a) / a:+.1f}%) "
              f"| {max(r[1] for r in runs)} | {max(r[1] for r in other)} | {len(runs)}/{len(other)} |")
    if kind != "prof":
        continue
    print(f"\n### {config}: oscillator stage (profiled, avg cycles per block)\n")
    print(f"| case | {base} osc | {cand} osc | Δ osc | control | waveform | mix | rest |")
    print("|---|--:|--:|--:|--:|--:|--:|--:|")
    for case, runs in bprof[config].items():
        other = cprof.get(config, {}).get(case)
        if not other:
            continue
        def parts(rs):
            osc = med(r[1] for r in rs)
            c, w, x = (med(r[i] for r in rs) for i in (6, 7, 8))
            return osc, c, w, x, osc - w - x
        o1, c1, w1, x1, r1 = parts(runs)
        o2, c2, w2, x2, r2 = parts(other)
        print(f"| {case} | {o1:.0f} | {o2:.0f} | {o2 - o1:+.0f} ({100 * (o2 - o1) / o1:+.0f}%) "
              f"| {c1:.0f}→{c2:.0f} | {w1:.0f}→{w2:.0f} | {x1:.0f}→{x2:.0f} | {r1:.0f}→{r2:.0f} |")
