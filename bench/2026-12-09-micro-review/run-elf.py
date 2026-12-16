#!/usr/bin/env python3
"""Run an archived bench ELF on the Daisy; save the defmt log; stop at completion.

usage: run-elf.py <elf> <log> [timeout_s]
"""
import subprocess, sys, time

elf, log = sys.argv[1], sys.argv[2]
limit = float(sys.argv[3]) if len(sys.argv) > 3 else 900
done_markers = ("benchmark complete", "panicked", "ERROR")
proc = subprocess.Popen(["probe-rs", "run", "--chip", "STM32H750IB", elf],
                        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1)
start = time.time()
ok = False
with open(log, "w") as out:
    for line in proc.stdout:
        out.write(line)
        if "benchmark complete" in line:
            ok = True
            break
        if "panicked" in line or time.time() - start > limit:
            break
proc.terminate()
try:
    proc.wait(10)
except subprocess.TimeoutExpired:
    proc.kill()
print(f"{'ok' if ok else 'INCOMPLETE'} {time.time()-start:.0f}s {log}")
sys.exit(0 if ok else 1)
