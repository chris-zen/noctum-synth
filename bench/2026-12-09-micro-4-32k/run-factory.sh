#!/usr/bin/env bash
# Runs factory-bank bench ELFs, each under the board lock.
# usage: run-factory.sh <model-dN> [...]   e.g. micro-4-32k-d32
set -u
cd "$(dirname "$0")"
mkdir -p ${LABEL:-factory}/logs
for c in "$@"; do
  ../../hardware/daisy/board-lock.sh ./run-elf.py ${LABEL:-factory}/elf/bench-factory-banks-$c-audio-profiling-bench-factory-banks.elf ${LABEL:-factory}/logs/$c.log 5400
done
