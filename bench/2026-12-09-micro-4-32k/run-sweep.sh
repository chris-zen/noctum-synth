#!/usr/bin/env bash
# Runs every sweep ELF once, each under the board lock.
set -u
cd "$(dirname "$0")"
lock=../../hardware/daisy/board-lock.sh
mkdir -p ${LABEL:-sweep}/logs
for elf in ${LABEL:-sweep}/elf/bench-dsp-*.elf; do
  config=$(basename "$elf" .elf); config=${config#bench-dsp-}
  case $config in *audio-profiling*) log=${LABEL:-sweep}/logs/profile-${config%-audio-profiling}.log ;; *) log=${LABEL:-sweep}/logs/$config-r${RUN:-1}.log ;; esac
  [ -s "$log" ] && grep -q "benchmark complete" "$log" && continue
  $lock ./run-elf.py "$elf" "$log" 900
done
