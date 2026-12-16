#!/usr/bin/env python3
"""Summarise a bench-factory-banks log from its per-case lines. usage: factory-summary.py <log>"""
import re, sys
from collections import defaultdict

pat = re.compile(r'FACTORY raw bank=(\d+) program=(\d+) scenario=(\S+) avg=(\d+) p95=(\d+) p99=(\d+) max=(\d+) .*?overruns=(\d+)')
rows = [m.groups() for m in map(pat.search, open(sys.argv[1], errors='replace')) if m]
cases = [(int(b), int(p), s, int(a), int(q), int(r), int(mx), int(o)) for b, p, s, a, q, r, mx, o in rows]
print(f'{len(cases)} cases, {len({(c[0], c[1]) for c in cases})} programs, overrun blocks: {sum(c[7] for c in cases)}\n')
print('| Scenario | worst max | worst p99 | programs max > 75 % | max > 80 % | p99 > 75 % |')
print('|---|--:|--:|--:|--:|--:|')
by = defaultdict(list)
for c in cases:
    by[c[2]].append(c)
for name, group in list(by.items()) + [('**any**', cases)]:
    over = lambda i, limit: len({(c[0], c[1]) for c in group if c[i] > limit})
    print(f'| {name} | {max(c[6] for c in group) / 3200:.0f} % | {max(c[5] for c in group) / 3200:.0f} % '
          f'| {over(6, 240000)} | {over(6, 256000)} | {over(5, 240000)} |')
print('\nSlowest:', ', '.join(f'bank {c[0]} program {c[1]} {c[2]} {c[6] / 3200:.0f} %' for c in sorted(cases, key=lambda c: -c[6])[:5]))
