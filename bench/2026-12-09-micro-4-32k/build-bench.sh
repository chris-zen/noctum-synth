#!/usr/bin/env bash
# Build one benchmark ELF and archive it with its hash.
# usage: [BIN=bench-dsp] build-bench.sh <label> <model> <divisor|""> [extra-features]
# An empty divisor builds the model's production divisor.
set -euo pipefail
label=$1 model=$2 divisor=$3 extra=${4:-}
bin=${BIN:-bench-dsp}
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
features=$(sed -n "s/^FEATURES_$model = //p" "$repo/hardware/daisy/Makefile")
[ -n "$extra" ] && features="$features,$extra"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$repo/hardware/daisy/target-$label}
cd "$repo/hardware/daisy"
NOCTUM_BENCH_CONTROL_DIVISOR=$divisor cargo build --release -q -p noctum-micro \
  --no-default-features --features "$features" --bin "$bin"
out="$here/$label/elf"; mkdir -p "$out"
elf="$out/$bin-$model-d${divisor:-model}${extra:+-${extra//,/-}}.elf"
cp "$CARGO_TARGET_DIR/thumbv7em-none-eabihf/release/$bin" "$elf"
shasum -a 256 "$elf"
