#!/usr/bin/env python3
"""Per-divisor % of budget for selected bench-dsp cases. usage: table.py <dir> <prefix>"""
import re, sys
from pathlib import Path
d, prefix = sys.argv[1], sys.argv[2]
cases = ["U1-001-four-notes", "representative-worst-case-off", "Reverb", "control-burst-params-8"]
print("| divisor | dsp/control Hz | " + " | ".join(f"{c} avg / max %" for c in cases) + " |")
print("|--:|--:|" + "--:|" * len(cases))
for div in (1, 2, 4, 8, 16, 32, 64):
    t = Path(d, "logs", f"{prefix}-d{div}-r1.log").read_text(errors="replace")
    cfg = re.search(r"dsp_hz=(\d+) control_hz=(\d+)", t)
    row = []
    for c in cases:
        m = re.search(rf"benchmark {re.escape(c)} raw_avg=(\d+) .*?raw_max=(\d+) .*?raw_overruns=(\d+)", t)
        row.append(f"{int(m[1])/3200:.0f} / {int(m[2])/3200:.0f}" + (f" ({m[3]} over)" if int(m[3]) else ""))
    print(f"| {div} | {cfg[1]}/{cfg[2]} | " + " | ".join(row) + " |")
