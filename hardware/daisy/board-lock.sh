#!/usr/bin/env bash
# Runs one command while holding the Daisy board (ST-Link) for this machine.
# Several sessions share one board: wrap every probe-rs run, flash, bench or
# live MIDI/audio run in this so they never overlap.
#   usage: hardware/daisy/board-lock.sh <command> [args...]
# The lock is a directory; a stale one (holder PID gone) is taken over.
set -u
lock=${DAISY_BOARD_LOCK:-$HOME/.cache/daisy-board.lock}
mkdir -p "$(dirname "$lock")"
while ! mkdir "$lock" 2>/dev/null; do
  holder=$(cat "$lock/pid" 2>/dev/null || true)
  if [ -n "$holder" ] && ! kill -0 "$holder" 2>/dev/null; then
    rm -rf "$lock"; continue
  fi
  sleep 5
done
echo $$ > "$lock/pid"
trap 'rm -rf "$lock"' EXIT INT TERM
"$@"
