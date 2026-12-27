export RUST_MIN_STACK ?= 16777216

# Release only: the tests render a lot of audio. The build shapes are those the
# engine can be built in (SIMD width, voice block, filter models, math).
FEATURES_wide4 = wide-4,filter-all,serde
FEATURES_wide4-fast = wide-4,filter-all,serde,fast-math
FEATURES_wide1 = wide-1,filter-all,serde
FEATURES_wide8 = wide-8,filter-all,serde
# The Daisy shape, as the micro-1 profile in hardware/daisy/Makefile.
FEATURES_micro-1 = fast-math,wide-1,voice-block-1,filter-ota-lite,serde

MATRIX = wide4 wide4-fast wide1 wide8 micro-1

.PHONY: test test-matrix $(MATRIX)

test:
	cargo test --release -p synth-chimera

test-matrix: $(MATRIX)

$(MATRIX):
	cargo test --release -p synth-chimera --lib --tests --no-default-features --features "$(FEATURES_$@)"
