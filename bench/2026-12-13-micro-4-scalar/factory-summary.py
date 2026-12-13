#!/usr/bin/env python3
"""Compare two bench-factory-banks logs: factory-summary.py <4-lane> <scalar>."""
import re, statistics, sys

RAW = re.compile(r"FACTORY raw bank=(\d+) program=(\d+) scenario=(\S+) avg=(\d+) .*? max=(\d+) .*?overruns=(\d+)")
APPLY = re.compile(r"FACTORY apply bank=(\d+) program=(\d+) cycles=(\d+)")

def load(path):
    text = open(path, errors="replace").read()
    raw = {(m[1], m[2], m[3]): (int(m[4]), int(m[5]), int(m[6])) for m in RAW.finditer(text)}
    return raw, [int(m[3]) for m in APPLY.finditer(text)]

(a, apply_a), (b, apply_b) = load(sys.argv[1]), load(sys.argv[2])
keys = [k for k in a if k in b]
pc = lambda cycles: f"{cycles / 3200:.1f}"
print("| scenario | 4-lane typical | scalar typical | change | 4-lane worst | scalar worst | >= 85 % (4-lane/scalar) | overruns |")
print("| --- | --- | --- | --- | --- | --- | --- | --- |")
for scenario in dict.fromkeys(k[2] for k in keys):
    ks = [k for k in keys if k[2] == scenario]
    ta, tb = (statistics.median(d[k][0] for k in ks) for d in (a, b))
    wa, wb = (max(d[k][1] for k in ks) for d in (a, b))
    ha, hb = (sum(d[k][1] >= 272_000 for k in ks) for d in (a, b))
    oa, ob = (sum(d[k][2] for k in ks) for d in (a, b))
    change = statistics.median(b[k][0] / a[k][0] - 1 for k in ks)
    print(f"| {scenario} | {pc(ta)} | {pc(tb)} | {100 * change:+.0f}% | {pc(wa)} | {pc(wb)} | {ha}/{hb} | {oa}/{ob} |")
for name, d in (("4-lane", a), ("scalar", b)):
    k = max(keys, key=lambda k: d[k][1])
    print(f"\nWorst block, {name}: bank {k[0]} program {k[1]}, {k[2]}, {pc(d[k][1])} %.")
print(f"\nProgram change with notes held (engine work, median / max): 4-lane {pc(statistics.median(apply_a))} / {pc(max(apply_a))} %, scalar {pc(statistics.median(apply_b))} / {pc(max(apply_b))} %.")
print(f"\nCases compared: {len(keys)} of 4096 (the last three of the last program were lost from the log).")
