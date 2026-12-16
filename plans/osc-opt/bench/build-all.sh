#!/usr/bin/env bash
# Build production and profiling bench-dsp ELFs of one label for the three
# configurations compared in plans/osc-opt: Micro 4 (24 kHz, 4 lanes, d8),
# the 48 kHz 4-lane probe (d8) and Micro 1 (48 kHz, 1 lane, d2).
# usage: build-all.sh <label> <engine suffix: "" for analog Rev2, "-fast"> [prod|prof|both]
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
label=$1 suffix=$2 kinds=${3:-both}
[ "$kinds" = both ] && kinds="prod prof"
for kind in $kinds; do
  "$here/build.sh" "$label" "micro-4$suffix" "$kind" ""
  "$here/build.sh" "$label" "micro-3-probe$suffix" "$kind" 8
  "$here/build.sh" "$label" "micro-1$suffix" "$kind" ""
done
