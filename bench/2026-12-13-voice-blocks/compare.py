#!/usr/bin/env python3
"""Compare factory-bank or bench-dsp logs of two layouts: compare.py <old> <new> [<old> <new>]"""
import re, statistics, sys

RAW = re.compile(r"FACTORY raw bank=(\d+) program=(\d+) scenario=(\S+) avg=(\d+) .*? max=(\d+) .*?overruns=(\d+)")
MODE = re.compile(r"FACTORY mode bank=(\d+) program=(\d+) mode=(\d+)")
DSP = re.compile(r"benchmark (.+?) raw_avg=(\d+).*?raw_max=(\d+).*?raw_overruns=(\d+)")
STEADY = ("layer-a-steady", "layer-b-steady")
pc = lambda cycles: f"{cycles / 3200:.1f}"

def read(path):
    return open(path, errors="replace").read()

def factory(path):
    return {(int(m[1]), int(m[2]), m[3]): (int(m[4]), int(m[5]), int(m[6])) for m in RAW.finditer(read(path))}

def dsp(path):
    return {m[1]: (int(m[2]), int(m[3]), int(m[4])) for m in DSP.finditer(read(path))}

# Raw lines number banks and programs from 1, mode lines from 0.
modes = {}
for path in sys.argv[1:]:
    for m in MODE.finditer(read(path)):
        modes[(int(m[1]) + 1, int(m[2]) + 1)] = int(m[3])

for old, new in zip(sys.argv[1::2], sys.argv[2::2]):
    print(f"\n== {old} -> {new}")
    if factory(old):
        a, b = factory(old), factory(new)
        keys = [k for k in a if k in b]
        groups = {
            "steady, Normal programs": [k for k in keys if k[2] in STEADY and modes.get(k[:2]) == 0],
            "steady, Stack/Split programs": [k for k in keys if k[2] in STEADY and modes.get(k[:2], 0) != 0],
            "all scenarios": keys,
        }
        print("programs by mode:", {n: list(modes.values()).count(n) for n in (0, 1, 2)})
        print("| factory bank | before typical | after typical | change | before worst | after worst | overruns |")
        for name, ks in groups.items():
            ta, tb = (statistics.median(d[k][0] for k in ks) for d in (a, b))
            change = statistics.median(b[k][0] / a[k][0] - 1 for k in ks)
            wa, wb = (max(d[k][1] for k in ks) for d in (a, b))
            oa, ob = (sum(d[k][2] for k in ks) for d in (a, b))
            print(f"| {name} | {pc(ta)} | {pc(tb)} | {100 * change:+.0f}% | {pc(wa)} | {pc(wb)} | {oa}/{ob} |")
        for label, d in (("before", a), ("after", b)):
            k = max(keys, key=lambda k: d[k][1])
            print(f"worst {label}: bank {k[0]} program {k[1]} {k[2]} {pc(d[k][1])}%")
    else:
        a, b = dsp(old), dsp(new)
        for case in ("idle", "one-note-default", "U1-001-one-note", "U1-001-four-notes", "four-note-saw-reverb",
                     "representative-worst-case-off", "control-burst-routes-8"):
            if case in a and case in b:
                print(f"| {case} | {pc(a[case][0])} | {pc(b[case][0])} | {100 * (b[case][0] / a[case][0] - 1):+.0f}% | {pc(a[case][1])} | {pc(b[case][1])} |")
        keys = [k for k in a if k in b]
        print(f"cases={len(keys)} median change {100 * statistics.median(b[k][0] / a[k][0] - 1 for k in keys):+.1f}% worst max {pc(max(a[k][1] for k in keys))} -> {pc(max(b[k][1] for k in keys))} overruns {sum(a[k][2] for k in keys)}/{sum(b[k][2] for k in keys)}")
