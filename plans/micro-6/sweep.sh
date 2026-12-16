#!/usr/bin/env bash
# Runs every bench-dsp ELF in elf/ on the board, one board-lock hold each.
set -u
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$here/logs"
for elf in "$here"/elf/bench-dsp-*.elf; do
  log="$here/logs/$(basename "$elf" .elf).log"
  "$here/../../hardware/daisy/board-lock.sh" python3 "$here/run-elf.py" "$elf" "$log" 120
done
