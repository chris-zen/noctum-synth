export RUST_MIN_STACK ?= 16777216

# The generic parts only: the build shapes (SIMD width, voice block, filter
# models, math, oscillator method). The instruments' own matrix is in
# noctum-hesper/Makefile.
FEATURES_wide4 = wide-4,filter-all,serde
FEATURES_wide4-fast = wide-4,filter-all,serde,fast-math
FEATURES_wide1 = wide-1,filter-all,serde
FEATURES_wide1-fast = wide-1,filter-all,serde,fast-math
FEATURES_wide8 = wide-8,filter-all,serde
FEATURES_wide8-fast = wide-8,filter-all,serde,fast-math
# The Daisy instruments, as their profiles in hardware/daisy/Makefile, without
# `voice-packs-*`: the tests need more voices than the small instruments have.
FEATURES_micro-1 = fast-math,wide-1,voice-block-1,filter-ota-lite
FEATURES_micro-4 = fast-math,wide-2,voice-block-2,downsampling,filter-ota-lite
FEATURES_micro-6 = fast-math,wide-3,voice-block-3,downsampling,filter-ota-lite
# One voice filter model in a program that also has the OTA Lite filter resonator.
FEATURES_two-filters = wide-4,filter-ota-cascade,filter-ota-lite,filter-oversampling,serde
FEATURES_polyblep = wide-4,filter-all,serde,oscillator-polyblep
FEATURES_measured-oscillator = wide-4,filter-all,serde,measured-oscillator

MATRIX = wide4 wide4-fast wide1 wide1-fast wide8 wide8-fast micro-1 micro-4 micro-6 two-filters polyblep measured-oscillator

.PHONY: test test-matrix $(MATRIX)

test:
	cargo test -p noctum-core

test-matrix: $(MATRIX)

$(MATRIX):
	cargo test -p noctum-core --lib --tests --no-default-features --features "$(FEATURES_$@)"
