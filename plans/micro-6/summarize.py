#!/usr/bin/env python3
"""Summarise bench-dsp logs in logs/ as a markdown table (% of 320,000 cycles)."""
import glob, os, re, sys

here = os.path.dirname(os.path.abspath(__file__))
line = re.compile(r'benchmark (.+?) raw_avg=(\d+) .*?raw_max=(\d+) .*?raw_overruns=(\d+)')
cases = ['idle', 'U1-001-one-note', 'U1-001-four-notes', 'representative-worst-case-off',
         'four-note-route-saturation-reverb', 'control-burst-routes-8']
runs = {}
for path in glob.glob(os.path.join(here, 'logs', 'bench-dsp-*.log')):
    model, div = re.match(r'bench-dsp-(.+)-d(\d+)\.log', os.path.basename(path)).groups()
    data = {}
    for text in open(path, errors='replace'):
        m = line.search(text)
        if m:
            data[m[1]] = (int(m[2]), int(m[3]), int(m[4]))
    runs[(model, int(div))] = data

print('| Model | d | ' + ' | '.join(cases) + ' | worst case (max) | overrun cases |')
print('|---|--:|' + '--:|' * (len(cases) + 2))
for key in sorted(runs):
    data = runs[key]
    cells = []
    for case in cases:
        avg, peak, _ = data.get(case, (0, 0, 0))
        cells.append(f'{avg / 3200:.0f} / {peak / 3200:.0f}' if avg else '-')
    name, (_, peak, _) = max(data.items(), key=lambda kv: kv[1][1])
    over = sum(1 for v in data.values() if v[2])
    print(f'| {key[0]} | {key[1]} | ' + ' | '.join(cells) + f' | {peak / 3200:.0f} {name} | {over} of {len(data)} |')
