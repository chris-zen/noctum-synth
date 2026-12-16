#!/usr/bin/env python3
"""Boot an ELF for N seconds and print its log without colour codes. usage: boot-log.py <elf> [seconds]"""
import re, select, subprocess, sys, time
p = subprocess.Popen(["probe-rs", "run", "--chip", "STM32H750IB", sys.argv[1]], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
end = time.time() + (float(sys.argv[2]) if len(sys.argv) > 2 else 20); out = []
while time.time() < end:
    if select.select([p.stdout], [], [], 0.5)[0]:
        line = p.stdout.readline()
        if not line: break
        out.append(line)
p.terminate(); p.wait()
print(re.sub(r"\x1b\[[0-9;]*m", "", "".join(out)))
