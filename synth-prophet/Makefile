export RUST_MIN_STACK ?= 16777216

FEATURES_wide4 = wide-4,filter-all,serde,engine-analog-rev2
FEATURES_wide4-fast = wide-4,filter-all,serde,fast-math,engine-analog-rev2
FEATURES_wide1 = wide-1,filter-all,serde,engine-analog-rev2
FEATURES_wide1-fast = wide-1,filter-all,serde,fast-math,engine-analog-rev2
FEATURES_wide8 = wide-8,filter-all,serde,engine-analog-rev2
FEATURES_wide8-fast = wide-8,filter-all,serde,fast-math,engine-analog-rev2
FEATURES_daisy-micro-4 = wide-4,voice-block-4,downsampling,filter-ota-lite,engine-analog-rev2
FEATURES_daisy-micro-1 = wide-1,voice-block-1,filter-transistor-ladder,engine-analog-rev2
FEATURES_polyblep = wide-4,filter-all,serde,oscillator-polyblep,engine-analog-rev2
FEATURES_engine-all = wide-4,filter-all,serde,engine-all

MATRIX = wide4 wide4-fast wide1 wide1-fast wide8 wide8-fast daisy-micro-4 daisy-micro-1 polyblep engine-all

.PHONY: test test-matrix $(MATRIX)

test:
	cargo test -p synth-prophet

test-matrix: $(MATRIX)

$(MATRIX):
	cargo test -p synth-prophet --lib --tests --no-default-features --features "$(FEATURES_$@)"
