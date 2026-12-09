#!/usr/bin/env bash
# Build one bench-dsp ELF for the oscillator work into its own target directory.
# usage: build.sh <label> <model> <prod|prof> [divisor]
#   model: a FEATURES_<model> entry of hardware/daisy/Makefile (micro-4, micro-4-fast, ...)
#   divisor: empty = the model's production divisor
# Prints the ELF path and its sha256. ELFs go to $OSC_ELF_DIR (default: ./elf, not committed).
set -euo pipefail
label=$1 model=$2 kind=$3 divisor=${4:-}
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../.." && pwd)
features=$(sed -n "s/^FEATURES_$model = //p" "$repo/hardware/daisy/Makefile")
[ -n "$features" ] || { echo "unknown model $model" >&2; exit 1; }
[ "$kind" = prof ] && features="$features,audio-profiling"
export CARGO_TARGET_DIR="$repo/target/osc-bench/$model-$kind"
cd "$repo/hardware/daisy"
NOCTUM_BENCH_CONTROL_DIVISOR=$divisor cargo build --release -q -p noctum-micro \
  --no-default-features --features "$features" --bin bench-dsp
out=${OSC_ELF_DIR:-$here/elf}; mkdir -p "$out"
elf="$out/$label-$model-$kind-d${divisor:-model}.elf"
cp "$CARGO_TARGET_DIR/thumbv7em-none-eabihf/release/bench-dsp" "$elf"
shasum -a 256 "$elf" | tee -a "$here/elf-sha256.txt"
