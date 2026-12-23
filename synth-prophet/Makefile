export RUST_MIN_STACK ?= 16777216

# Host shapes render in phases, as the desktop does by default; the Daisy
# shapes render one sample at a time, as the Daisy does.
FEATURES_wide4 = wide-4,filter-all,serde,engine-analog-rev2,render-phases
FEATURES_wide4-fast = wide-4,filter-all,serde,fast-math,engine-analog-rev2,render-phases
FEATURES_wide1 = wide-1,filter-all,serde,engine-analog-rev2,render-phases
FEATURES_wide1-fast = wide-1,filter-all,serde,fast-math,engine-analog-rev2,render-phases
FEATURES_wide8 = wide-8,filter-all,serde,engine-analog-rev2,render-phases
FEATURES_wide8-fast = wide-8,filter-all,serde,fast-math,engine-analog-rev2,render-phases
# The Daisy instruments, as their profiles in hardware/daisy/Makefile, without
# `voice-packs-*`: the tests need more voices than the small instruments have.
FEATURES_micro-1 = fast-math,wide-1,voice-block-1,filter-ota-lite,engine-analog-rev2,reverb-fdn8
FEATURES_micro-4 = fast-math,wide-2,voice-block-2,downsampling,filter-ota-lite,engine-analog-rev2,reverb-fdn8
FEATURES_micro-6 = fast-math,wide-3,voice-block-3,downsampling,filter-ota-lite,engine-analog-fast,reverb-fdn4
FEATURES_polyblep = wide-4,filter-all,serde,oscillator-polyblep,engine-analog-rev2,render-phases
FEATURES_engine-all = wide-4,filter-all,serde,engine-all,render-phases
# The Mini's shape, rendered in phases.
FEATURES_mini = wide-4,voice-block-4,filter-ota-lite,filter-oversampling,engine-analog-rev2,render-phases
# Four-voice blocks with every filter, which the engine regression test needs.
# `reverb-all` matches the golden renders blessed for this shape.
FEATURES_wide4-block4 = wide-4,voice-block-4,filter-all,reverb-all,serde,engine-analog-rev2,render-phases
# A Daisy shape through the phases: two-voice blocks and half-rate rendering.
FEATURES_micro-4-phases = fast-math,wide-2,voice-block-2,downsampling,filter-ota-lite,engine-analog-rev2,reverb-fdn8,render-phases

MATRIX = wide4 wide4-fast wide1 wide1-fast wide8 wide8-fast micro-1 micro-4 micro-6 polyblep engine-all mini wide4-block4 micro-4-phases

.PHONY: test test-matrix $(MATRIX)

test:
	cargo test -p synth-prophet

test-matrix: $(MATRIX)

$(MATRIX):
	cargo test -p synth-prophet --lib --tests --no-default-features --features "$(FEATURES_$@)"
