#!/usr/bin/env python3
"""Median raw_avg / max raw_max / overruns per case across repeated logs.

usage: summarize.py <label> [<label> ...]   (reads <label>/logs/<config>-r<n>.log)
With two labels, prints the candidate/baseline change in percent.
"""
import re, statistics, sys
from collections import defaultdict
from pathlib import Path

LINE = re.compile(r"benchmark (\S+) raw_avg=(\d+) .*?raw_max=(\d+) .*?raw_overruns=(\d+)")

def load(label):
    data = defaultdict(lambda: defaultdict(list))
    for log in sorted(Path(label, "logs").glob("*-r*.log")):
        config = log.stem.rsplit("-r", 1)[0]
        for m in LINE.finditer(log.read_text(errors="replace")):
            data[config][m[1]].append((int(m[2]), int(m[3]), int(m[4])))
    return data

def row(runs):
    return (statistics.median(r[0] for r in runs), max(r[1] for r in runs),
            sum(r[2] for r in runs), len(runs))

labels = sys.argv[1:]
sets = [load(l) for l in labels]
for config in sorted(sets[0]):
    print(f"\n## {config}\n")
    if len(sets) == 1:
        print("| case | median avg | % budget | max | overruns | runs |\n|---|--:|--:|--:|--:|--:|")
        for case, runs in sets[0][config].items():
            a, mx, o, n = row(runs)
            print(f"| {case} | {a:.0f} | {a/3200:.1f} | {mx} | {o} | {n} |")
    else:
        print(f"| case | {labels[0]} avg | {labels[1]} avg | Δ avg | {labels[0]} max | {labels[1]} max | overruns |\n|---|--:|--:|--:|--:|--:|--:|")
        for case, runs in sets[0][config].items():
            other = sets[1].get(config, {}).get(case)
            if not other:
                continue
            a, mx, o, _ = row(runs); b, mx2, o2, _ = row(other)
            print(f"| {case} | {a:.0f} | {b:.0f} | {100*(b-a)/a:+.1f}% | {mx} | {mx2} | {o}→{o2} |")
