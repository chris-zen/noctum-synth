#!/usr/bin/env bash
# Build the noctum-micro firmware from a source tree and archive the ELF.
# usage: build-firmware.sh <label> <source-repo> <model> [extra-features]
set -euo pipefail
label=$1 src=$2 model=$3 extra=${4:-}
here=$(cd "$(dirname "$0")" && pwd)
features=$(sed -n "s/^FEATURES_$model = //p" "$src/hardware/daisy/Makefile")
[ -n "$extra" ] && features="$features,$extra"
export CARGO_TARGET_DIR=$src/hardware/daisy/target-fw-$label
cd "$src/hardware/daisy"
cargo build --release -q -p noctum-micro --no-default-features --features "$features" --bin noctum-micro
mkdir -p "$here/$label/elf"
elf="$here/$label/elf/firmware-$model${extra:+-$extra}.elf"
cp "$CARGO_TARGET_DIR/thumbv7em-none-eabihf/release/noctum-micro" "$elf"
shasum -a 256 "$elf"
