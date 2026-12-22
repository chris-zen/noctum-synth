#!/usr/bin/env bash
# Host control-divisor null at each DSP rate (reference: divisor 1 at the same rate).
set -eu
cd "$(dirname "$0")/../.."
syx=${1:-reference/prophet-rev2/factory-programs/Rev2_Programs_v1.0.syx}
out=bench/2026-12-09-micro-4-32k/${OUT:-null}
mkdir -p $out
run() { cargo run --release -q -p synth-tools --features "synth-prophet/$1" --bin control_divisor_null -- "$syx" ota-lite "${@:3}" > $out/$2.txt; }
run downsampling-3-2 null-32k 8 16 32 64
run downsampling-4-3 null-36k 8 16 32 64
run downsampling null-24k 8 16
