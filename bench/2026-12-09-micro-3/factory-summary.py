#!/usr/bin/env python3
"""Worst factory block per log, from the per-case `FACTORY raw` lines (the RTT
summary lines are sometimes dropped).  usage: factory-summary.py <log> ..."""
import re, sys
from pathlib import Path
RAW = re.compile(r"FACTORY raw bank=(\d+) program=(\d+) scenario=(\S+) avg=(\d+) .*?max=(\d+) max_permille=(\d+)")
ADA = re.compile(r"adaptive-budget max=(\d+) max_permille=(\d+)")
print("| config | cases | worst max % | worst case | 2nd distinct program | steady worst % | adaptive max % |")
print("|---|--:|--:|---|---|--:|--:|")
for path in sys.argv[1:]:
    text = Path(path).read_text(errors="replace")
    rows = [(int(m[5]), m[1], m[2], m[3], int(m[4])) for m in RAW.finditer(text)]
    rows.sort(reverse=True)
    worst = rows[0]
    second = next(r for r in rows if (r[1], r[2]) != (worst[1], worst[2]))
    steady = max(r[0] for r in rows if r[3] == "layer-a-steady")
    ada = ADA.search(text)
    pct = lambda c: f"{c / 3200:.1f}"
    print(f"| {Path(path).stem} | {len(rows)} | {pct(worst[0])} | {worst[1]}-{worst[2]} {worst[3]} | {second[1]}-{second[2]} {second[3]} {pct(second[0])} | {pct(steady)} | {pct(int(ada[1])) if ada else 'n/a'} |")
