#!/usr/bin/env python3
"""Audio-task cost from live profile windows. usage: live-summary.py <log> [...]"""
import re, statistics, sys
for log in sys.argv[1:]:
    text = open(log, errors="replace").read()
    prof = [(int(a), int(m), int(o)) for o, a, m in re.findall(r"PERF profile blocks=\d+ over_budget=(\d+) avg_cycles=(\d+) max_cycles=(\d+)", text)]
    drain = [int(c) for c in re.findall(r"PERF stages worst=false controls=(\d+)", text)]
    drain_worst = [int(c) for c in re.findall(r"PERF stages worst=true controls=(\d+)", text)]
    print(f"{log}: windows={len(prof)} median_avg={statistics.median(p[0] for p in prof):.0f} max={max(p[1] for p in prof)} over_budget={sum(p[2] for p in prof)} "
          f"control_drain_median={statistics.median(drain):.0f} control_drain_worst_block_max={max(drain_worst)}")
