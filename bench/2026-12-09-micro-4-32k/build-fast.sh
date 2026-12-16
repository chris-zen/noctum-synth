#!/usr/bin/env bash
# Builds the fast-oscillator sweep (bench-dsp) and factory ELFs.
set -eu
cd "$(dirname "$0")"
export CARGO_TARGET_DIR=$PWD/../../hardware/daisy/target-m432k
for d in 8 16 32 64; do ./build-bench.sh sweep-fast micro-4-32k $d; done
for d in 16 32 64; do ./build-bench.sh sweep-fast micro-4-36k $d; done
for d in 8 16; do ./build-bench.sh sweep-fast micro-4-fast $d; done
./build-bench.sh sweep-fast micro-4-32k 16 audio-profiling
for d in 8 16 32 64; do BIN=bench-factory-banks ./build-bench.sh factory-fast micro-4-32k $d audio-profiling,bench-factory-banks; done
for d in 16 32 64; do BIN=bench-factory-banks ./build-bench.sh factory-fast micro-4-36k $d audio-profiling,bench-factory-banks; done
BIN=bench-factory-banks ./build-bench.sh factory-fast micro-4-fast 8 audio-profiling,bench-factory-banks
