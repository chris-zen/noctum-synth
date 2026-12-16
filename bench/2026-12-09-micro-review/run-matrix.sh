#!/usr/bin/env bash
# usage: run-matrix.sh <label> <rounds> <config...>  (alternates order every other round)
set -u
label=$1 rounds=$2; shift 2
fwd=("$@"); rev=(); for ((i=${#fwd[@]}-1; i>=0; i--)); do rev+=("${fwd[i]}"); done
mkdir -p "$label/logs"
for ((r=1; r<=rounds; r++)); do
  if ((r % 2 == 0)); then order=("${rev[@]}"); else order=("${fwd[@]}"); fi
  for c in "${order[@]}"; do ./run-elf.py "$label/elf/bench-dsp-$c.elf" "$label/logs/$c-r$r.log" 900; done
done
