#!/usr/bin/env bash
# Runs the d8 stage profile of the 48 kHz probe, then the factory benches, in sequence.
set -u
cd "$(dirname "$0")"
mkdir -p sweep/logs factory-fix/factory
./run-elf.py sweep/elf/bench-dsp-micro-3-probe-d8-audio-profiling.elf sweep/logs/profile-micro-3-probe-d8.log 900
for c in micro-4-d4 micro-4-d8 micro-1-d2; do
  ./run-elf.py factory-fix/elf/bench-factory-banks-$c-audio-profiling-bench-factory-banks.elf factory-fix/factory/$c.log 5400
done
