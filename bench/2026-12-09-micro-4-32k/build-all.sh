#!/usr/bin/env bash
# Builds the divisor sweep ELFs (production bench-dsp) and the 32 kHz stage profile.
set -eu
cd "$(dirname "$0")"
export CARGO_TARGET_DIR=$PWD/../../hardware/daisy/target-m432k
for d in 8 16 32 64; do ./build-bench.sh sweep micro-4-32k $d; done
for d in 16 32 64; do ./build-bench.sh sweep micro-4-36k $d; done
for d in 8 16; do ./build-bench.sh sweep micro-4 $d; done
./build-bench.sh sweep micro-4-32k 16 audio-profiling
