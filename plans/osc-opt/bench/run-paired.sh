#!/usr/bin/env bash
# Run baseline and candidate bench-dsp ELFs on the Daisy, alternating, for each
# configuration, each run under the shared board lock.
# usage: run-paired.sh <base label> <candidate label> <runs> <prod|prof> [config ...]
#   configs default to: micro-4 micro-3-probe micro-1
# ELF names: elf/<label>-<model>-<kind>-d<divisor>.elf, model = config (+ "-fast" for
# a candidate built on engine-analog-fast). Logs: <label>/logs/<config>-<kind>-r<n>.log
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../.." && pwd)
base=$1 cand=$2 runs=$3 kind=$4; shift 4
configs=${*:-micro-4 micro-3-probe micro-1}
elf_for() { # label config
  ls "$here"/elf/"$1"-"$2"-"$kind"-d*.elf "$here"/elf/"$1"-"$2"-fast-"$kind"-d*.elf 2>/dev/null | head -1
}
for r in $(seq 1 "$runs"); do
  for config in $configs; do
    for label in "$base" "$cand"; do
      elf=$(elf_for "$label" "$config")
      [ -n "$elf" ] || { echo "no ELF for $label $config" >&2; continue; }
      mkdir -p "$here/$label/logs"
      "$repo/hardware/daisy/board-lock.sh" python3 "$here/run-elf.py" "$elf" \
        "$here/$label/logs/$config-$kind-r$r.log" 900
    done
  done
done
