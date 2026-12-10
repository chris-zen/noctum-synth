#!/usr/bin/env bash
# Interleave baseline and candidate runs: A B, then B A, ... per config.
# usage: run-paired.sh <baseline-label> <candidate-label> <rounds> <first-round-number> <config...>
set -u
base=$1 cand=$2 rounds=$3 first=$4; shift 4
for ((r=first; r<first+rounds; r++)); do
  for c in "$@"; do
    if (((r - first) % 2 == 0)); then order=("$base" "$cand"); else order=("$cand" "$base"); fi
    for label in "${order[@]}"; do
      mkdir -p "$label/logs"
      ./run-elf.py "$label/elf/bench-dsp-$c.elf" "$label/logs/$c-r$r.log" 900
    done
  done
done
