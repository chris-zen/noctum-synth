export RUST_MIN_STACK ?= 16777216

# The build shapes that it can be built in: SIMD width, math and the size of patterns.
FEATURES_wide4 = wide-4,large-patterns,serde
FEATURES_wide4-fast = wide-4,fast-math,large-patterns,serde
FEATURES_wide1-fast = wide-1,fast-math

MATRIX = wide4 wide4-fast wide1-fast

.PHONY: test test-matrix $(MATRIX)

test:
	cargo test -p noctum-talos

test-matrix: $(MATRIX)

$(MATRIX):
	cargo test -p noctum-talos --lib --tests --no-default-features --features "$(FEATURES_$@)"
