TARGET = thumbv7em-none-eabihf
# Empty: each model's production divisor (firmware/src/model.rs).
BENCH_CONTROL_DIVISOR ?=
HOST_TARGET := $(shell rustc -vV | sed -n 's/^host: //p')

REPO_ROOT := $(abspath ../..)
FACTORY_SYX := $(REPO_ROOT)/Prophet-Rev2-Factory-Programs/Rev2_Programs_v1.0.syx
FACTORY_ZLIB := target/factory-bank.zlib

# ── Models ──────────────────────────────────────────
# Each set names its reverb (reverb-fdn4, -fdn8, -fdn16, -plate, -hall,
# -spring or -convolution; none is the Schroeder). FDN 8 costs what the
# Schroeder does; Micro 6 runs one per layer and takes FDN 4, at half the cost.
# The Pass Through sweeps keep the Schroeder.
# Micro 4 — 4 voices, half-rate DSP, Analog OTA Lite
FEATURES_micro-4 = fast-math,wide-4,voice-block-4,downsampling,filter-ota-lite,engine-analog-rev2,reverb-fdn8,screen

# Micro 4 rendering at 32 kHz (3:2 to 48 kHz) and 36 kHz (4:3) on the fast
# oscillator, to trade control rate for bandwidth
# (bench/2026-12-09-micro-4-32k/RESULTS.md). -analog: the same on the analog
# Rev2 oscillator.
FEATURES_micro-4-32k = fast-math,wide-4,voice-block-4,downsampling-3-2,filter-ota-lite,engine-analog-fast,reverb-fdn8
FEATURES_micro-4-36k = fast-math,wide-4,voice-block-4,downsampling-4-3,filter-ota-lite,engine-analog-fast,reverb-fdn8
FEATURES_micro-4-32k-analog = fast-math,wide-4,voice-block-4,downsampling-3-2,filter-ota-lite,engine-analog-rev2,reverb-fdn8
FEATURES_micro-4-36k-analog = fast-math,wide-4,voice-block-4,downsampling-4-3,filter-ota-lite,engine-analog-rev2,reverb-fdn8

# Micro 4 with the other reverbs, to compare by ear
FEATURES_micro-4-schroeder = fast-math,wide-4,voice-block-4,downsampling,filter-ota-lite,engine-analog-rev2
FEATURES_micro-4-fdn4 = fast-math,wide-4,voice-block-4,downsampling,filter-ota-lite,engine-analog-rev2,reverb-fdn4

# Micro 4 with the other filter models, for cost comparison only
FEATURES_micro-4-ota = fast-math,wide-4,voice-block-4,downsampling,filter-ota-cascade,engine-analog-rev2,reverb-fdn8
FEATURES_micro-4-ladder = fast-math,wide-4,voice-block-4,downsampling,filter-transistor-ladder,engine-analog-rev2,reverb-fdn8
FEATURES_micro-4-svf = fast-math,wide-4,voice-block-4,downsampling,filter-state-variable,engine-analog-rev2,reverb-fdn8

# Micro 6 — 6 voices (scalar lanes, six voice blocks), half-rate DSP, OTA Lite,
# cost-reduced oscillator, control divisor 16. Stack and Split programs play as
# two layers of three voices, each with its own effect. Six scalar blocks are
# cheaper than two 4-lane ones. Peaks at 97 % of the block budget.
FEATURES_micro-6 = fast-math,wide-1,voice-block-1,voice-packs-6,layers-2,downsampling,filter-ota-lite,engine-analog-fast,reverb-fdn4,screen
# One selected layer with all six voices, like the other Micros. Peaks at 86 %.
FEATURES_micro-6-single = fast-math,wide-1,voice-block-1,voice-packs-6,downsampling,filter-ota-lite,engine-analog-fast,reverb-fdn4,screen
# micro-6-single with the Rev2 analog oscillator, for comparison.
FEATURES_micro-6-analog = fast-math,wide-1,voice-block-1,voice-packs-6,downsampling,filter-ota-lite,engine-analog-rev2,reverb-fdn4

# Micro 1 — 1 voice, full-rate DSP, Transistor Ladder
# Probe for a 3-voice model at 48 kHz: Micro 4's 4-lane block without downsampling.
FEATURES_micro-3-probe = fast-math,wide-4,voice-block-4,filter-ota-lite,engine-analog-rev2,reverb-fdn8
# Micro 3 — 3 voices (scalar lanes, three voice blocks), 32 kHz DSP (3:2 to
# 48 kHz), fast oscillator, Analog OTA Lite (plans/micro-3/RESULTS.md).
FEATURES_micro-3 = fast-math,wide-1,voice-block-1,voice-packs-3,downsampling-3-2,filter-ota-lite,engine-analog-fast,reverb-fdn8,screen
# For comparison only: Micro 3 at 48 kHz, and both rates on the analog oscillator
FEATURES_micro-3-48k = fast-math,wide-1,voice-block-1,voice-packs-3,filter-ota-lite,engine-analog-fast,reverb-fdn8
FEATURES_micro-3-analog = fast-math,wide-1,voice-block-1,voice-packs-3,downsampling-3-2,filter-ota-lite,engine-analog-rev2,reverb-fdn8
FEATURES_micro-3-48k-analog = fast-math,wide-1,voice-block-1,voice-packs-3,filter-ota-lite,engine-analog-rev2,reverb-fdn8
FEATURES_micro-1 = fast-math,wide-1,voice-block-1,filter-transistor-ladder,engine-analog-rev2,reverb-fdn8,screen

# The same models on the cost-reduced oscillator copy (plans/osc-opt), for comparison
FEATURES_micro-4-fast = fast-math,wide-4,voice-block-4,downsampling,filter-ota-lite,engine-analog-fast,reverb-fdn8
FEATURES_micro-3-probe-fast = fast-math,wide-4,voice-block-4,filter-ota-lite,engine-analog-fast,reverb-fdn8
FEATURES_micro-1-fast = fast-math,wide-1,voice-block-1,filter-transistor-ladder,engine-analog-fast,reverb-fdn8

# Pass Through factory-bank voice sweep (24 kHz DSP / 48 kHz out)
FEATURES_pass-1 = fast-math,wide-1,voice-block-1,downsampling,filter-pass-through,engine-analog-rev2
FEATURES_pass-2 = fast-math,wide-1,voice-block-1,downsampling,filter-pass-through,voice-packs-2,engine-analog-rev2
FEATURES_pass-4 = fast-math,wide-4,voice-block-4,downsampling,filter-pass-through,engine-analog-rev2

# ── Targets ─────────────────────────────────────────
# Do not list pattern-stem targets (build-micro-4, …) in .PHONY: Make 4.4+
# treats those as empty explicit rules and skips the pattern recipes.
.PHONY: factory-banks-flash clean

MODELS = micro-4 micro-4-schroeder micro-4-fdn4 micro-4-32k micro-4-36k micro-4-32k-analog micro-4-36k-analog micro-4-ota micro-4-ladder micro-4-svf micro-3 micro-3-48k micro-3-analog micro-3-48k-analog micro-1 micro-3-probe micro-4-fast micro-3-probe-fast micro-1-fast micro-6 micro-6-single micro-6-analog
PASS_MODELS = pass-1 pass-2 pass-4

define model_rules
.PHONY: build-$(1) check-$(1) run-$(1) bench-dsp-$(1) bench-dsp-profile-$(1) bench-factory-banks-$(1)

build-$(1):
	cargo build --release -p noctum-micro \
		--no-default-features \
		--features "$(FEATURES_$(1))" \
		--target $(TARGET)

check-$(1):
	cargo check --release -p noctum-micro \
		--no-default-features \
		--features "$(FEATURES_$(1))" \
		--target $(TARGET)

run-$(1):
	cargo run --release -p noctum-micro \
		--no-default-features \
		--features "$(FEATURES_$(1))"

bench-dsp-$(1):
	NOCTUM_BENCH_CONTROL_DIVISOR="$(BENCH_CONTROL_DIVISOR)" \
	cargo run --release -p noctum-micro \
		--no-default-features \
		--features "$(FEATURES_$(1))" \
		--bin bench-dsp

bench-dsp-profile-$(1):
	NOCTUM_BENCH_CONTROL_DIVISOR="$(BENCH_CONTROL_DIVISOR)" \
	cargo run --release -p noctum-micro \
		--no-default-features \
		--features "$(FEATURES_$(1)),audio-profiling" \
		--bin bench-dsp

bench-factory-banks-$(1):
	cargo run --release -p noctum-micro \
		--no-default-features \
		--features "$(FEATURES_$(1)),audio-profiling,bench-factory-banks" \
		--bin bench-factory-banks
endef

define pass_model_rules
.PHONY: check-$(1) bench-factory-banks-$(1)

check-$(1):
	cargo check --release -p noctum-micro \
		--no-default-features \
		--features "$(FEATURES_$(1))" \
		--target $(TARGET)

bench-factory-banks-$(1):
	cargo run --release -p noctum-micro \
		--no-default-features \
		--features "$(FEATURES_$(1)),audio-profiling,bench-factory-banks" \
		--bin bench-factory-banks
endef

$(foreach m,$(MODELS),$(eval $(call model_rules,$(m))))
$(foreach m,$(PASS_MODELS),$(eval $(call pass_model_rules,$(m))))

$(FACTORY_ZLIB): $(FACTORY_SYX)
	mkdir -p $(dir $@)
	cargo run --release -p tools-host --target $(HOST_TARGET) \
		--bin factory-banks-compress -- $(FACTORY_SYX) $@

factory-banks-flash: $(FACTORY_ZLIB)
	cargo run --release -p tools-micro \
		--features flash \
		--bin factory-banks-flash

clean:
	rm -f $(FACTORY_ZLIB)
