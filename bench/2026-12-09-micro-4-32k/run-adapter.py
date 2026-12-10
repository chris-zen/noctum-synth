#!/usr/bin/env python3
"""Runs a bench-dsp ELF until its rate-adapter line, then stops. usage: run-adapter.py <elf>"""
import subprocess, sys
proc = subprocess.Popen(["probe-rs", "run", "--chip", "STM32H750IB", sys.argv[1]],
                        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1)
for line in proc.stdout:
    if "rate-adapter" in line or "panicked" in line:
        print(line.split(" (bench")[0].strip())
        break
proc.terminate()
proc.wait(10)
