#!/usr/bin/env python3
"""Run firmware on the Daisy, drive MIDI stress scenarios, keep the defmt log.

usage: live-run.py <elf> <log> <scenario[:arg:arg]> [...]
Each scenario's micro-stress result line is written to <log>.stress.
"""
import re
import subprocess
import sys
import threading
import time
from pathlib import Path

elf, log, scenarios = sys.argv[1], sys.argv[2], sys.argv[3:]
stress = Path(__file__).resolve().parents[2] / "target/release/micro-stress"
proc = subprocess.Popen(["probe-rs", "run", "--chip", "STM32H750IB", elf],
                        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1)
lines = []


def pump():
    with open(log, "w") as out:
        for line in proc.stdout:
            line = re.sub(r"\x1b\[[0-9;]*m", "", line)
            out.write(line)
            out.flush()
            lines.append(line)


threading.Thread(target=pump, daemon=True).start()
deadline = time.time() + 40
while time.time() < deadline and not any("USB MIDI connected" in l for l in lines):
    time.sleep(0.5)
time.sleep(4)  # let CoreMIDI and Core Audio publish the device
with open(log + ".stress", "w") as out:
    for scenario in scenarios:
        name, *args = scenario.split(":")
        mark = len(lines)
        result = subprocess.run([str(stress), name, *args], capture_output=True, text=True, timeout=300)
        line = result.stdout.strip() or ("FAILED " + result.stderr.strip()[-300:])
        time.sleep(3)  # at least one profile window after the scenario
        window = lines[mark:]
        drops = sum("queue full" in l or "overflow full" in l for l in window)
        xruns = sum("xrun" in l.lower() for l in window)
        faults = sum("HardFault" in l or "panicked" in l for l in window)
        line += f" queue_full_logs={drops} xrun_logs={xruns} faults={faults}"
        out.write(line + "\n")
        print(line, flush=True)
proc.terminate()
try:
    proc.wait(10)
except subprocess.TimeoutExpired:
    proc.kill()
