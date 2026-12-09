#!/usr/bin/env bash
# usage: build.sh <model> <divisor> [bin] [extra-features]
set -euo pipefail
model=$1 div=$2 bin=${3:-bench-dsp} extra=${4:-}
repo=$(cd "$(dirname "$0")/../.." && pwd)
features=$(sed -n "s/^FEATURES_$model = //p" "$repo/hardware/daisy/Makefile")
[ -n "$extra" ] && features="$features,$extra"
export CARGO_TARGET_DIR=$repo/hardware/daisy/target
cd "$repo/hardware/daisy"
NOCTUM_BENCH_CONTROL_DIVISOR=$div cargo build --release -q -p noctum-micro --no-default-features --features "$features" --bin "$bin"
cp target/thumbv7em-none-eabihf/release/$bin "$repo/plans/micro-6/elf/$bin-$model-d$div${extra:+-${extra//,/-}}.elf"
