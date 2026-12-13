export RUST_MIN_STACK ?= 16777216

FEATURES_wide4 = wide-4,filter-all,serde,engine-analog-rev2
FEATURES_wide4-fast = wide-4,filter-all,serde,fast-math,engine-analog-rev2
FEATURES_wide1 = wide-1,filter-all,serde,engine-analog-rev2
FEATURES_wide1-fast = wide-1,filter-all,serde,fast-math,engine-analog-rev2
FEATURES_wide8 = wide-8,filter-all,serde,engine-analog-rev2
FEATURES_wide8-fast = wide-8,filter-all,serde,fast-math,engine-analog-rev2
# The Daisy instruments, as their profiles in hardware/daisy/Makefile, without
# `voice-packs-*`: the tests need more voices than the small instruments have.
FEATURES_micro-1 = fast-math,wide-1,voice-block-1,filter-ota-lite,engine-analog-rev2,reverb-fdn8
FEATURES_micro-4 = fast-math,wide-2,voice-block-2,downsampling,filter-ota-lite,engine-analog-rev2,reverb-fdn8
FEATURES_micro-6 = fast-math,wide-3,voice-block-3,downsampling,filter-ota-lite,engine-analog-fast,reverb-fdn4
FEATURES_polyblep = wide-4,filter-all,serde,oscillator-polyblep,engine-analog-rev2
FEATURES_engine-all = wide-4,filter-all,serde,engine-all

MATRIX = wide4 wide4-fast wide1 wide1-fast wide8 wide8-fast micro-1 micro-4 micro-6 polyblep engine-all

.PHONY: test test-matrix $(MATRIX)

test:
	cargo test -p synth-prophet

test-matrix: $(MATRIX)

$(MATRIX):
	cargo test -p synth-prophet --lib --tests --no-default-features --features "$(FEATURES_$@)"
