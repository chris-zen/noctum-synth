TARGET = thumbv7em-none-eabihf
# Empty: each model's production divisor (firmware/src/model.rs).
BENCH_CONTROL_DIVISOR ?=
HOST_TARGET := $(shell rustc -vV | sed -n 's/^host: //p')

REPO_ROOT := $(abspath ../..)
FACTORY_SYX := $(REPO_ROOT)/reference/prophet-rev2/factory-programs/Rev2_Programs_v1.0.syx
FACTORY_ZLIB := target/factory-bank.zlib

# ── Profiles ────────────────────────────────────────
# A profile is one FEATURES_<name> line, and `make <name>` builds it and runs it
# on the board. These four are the instruments. To try another mix of features,
# pass your own line, without editing this file:
#
#   make my-synth FEATURES_my-synth=fast-math,wide-1,...
#
# The features and how they combine are in docs/dev/src/platforms/daisy.md.

# 1 voice, DSP at 48 kHz.
FEATURES_micro-1 = fast-math,wide-1,voice-block-1,voice-packs-1,filter-ota-lite,engine-analog,reverb-fdn8,screen
# 3 voices, DSP at 32 kHz.
FEATURES_micro-3 = fast-math,wide-3,voice-block-3,voice-packs-1,downsampling-3-2,filter-ota-lite,engine-analog-fast,reverb-fdn8,screen
# 4 voices, DSP at 24 kHz, two layers of 2 voices.
FEATURES_micro-4 = fast-math,wide-2,voice-block-2,voice-packs-2,layers-2,downsampling,filter-ota-lite,engine-analog,reverb-fdn8,screen
# 6 voices, DSP at 24 kHz, two layers of 3 voices.
FEATURES_micro-6 = fast-math,wide-3,voice-block-3,voice-packs-2,layers-2,downsampling,filter-ota-lite,engine-analog-fast,reverb-fdn4,screen

# Selkie (firmware/src/selkie), an instrument of its own with its own binary.
# Its name keeps it out of the profiles, which are Hesper firmware.
SELKIE_FEATURES ?= fast-math,wide-1,voice-block-1,voice-packs-1,filter-ota-lite,engine-analog,reverb-fdn8,selkie,screen

# `make selkie SELKIE_STORAGE=write` builds it so that it stores user patches in
# the QSPI flash, in a region of its own. Otherwise it only reads them.
SELKIE_STORAGE ?= read

# Every FEATURES_* variable, including one given on the command line.
PROFILES := $(sort $(patsubst FEATURES_%,%,$(filter FEATURES_%,$(.VARIABLES))))

# ── Targets ─────────────────────────────────────────
# Do not list pattern-stem targets (build-micro-4, …) in .PHONY: Make 4.4+
# treats those as empty explicit rules and skips the pattern recipes.
.PHONY: help factory-banks-flash flash-dump clean
.PHONY: selkie build-selkie check-selkie run-selkie layout-selkie self-test-selkie test-selkie

help:
	@echo "Profiles: $(PROFILES)"
	@echo "  make <profile>                      build, flash with a probe and run"
	@echo "  make build-<profile>                build only"
	@echo "  make check-<profile>                check only"
	@echo "  make image-<profile>                files for a DFU upload"
	@echo "  make layout-<profile>               what is in fast memory"
	@echo "  make bench-dsp-<profile>            time the DSP test cases"
	@echo "  make bench-dsp-profile-<profile>    the same, timing each DSP stage"
	@echo "  make bench-selkie-<profile>        time the Selkie engine"
	@echo "  make bench-factory-banks-<profile>  time the factory programs"
	@echo "  make flash-dump                     copy the QSPI flash to a new file in flash-dumps/"
	@echo "Selkie, which runs from RAM and only reads the flash:"
	@echo "  make selkie                        build, load with a probe and run"
	@echo "  make selkie SELKIE_STORAGE=write  the same, and it may store patches in flash"
	@echo "  make build-selkie, check-selkie, layout-selkie"
	@echo "  make self-test-selkie              run on the board and check itself, silently"
	@echo "  make test-selkie                   tests on the computer"

OBJCOPY ?= arm-none-eabi-objcopy
FIRMWARE_ELF = target/$(TARGET)/release/noctum-micro

# Panic messages hold the path of their source file. Without the folders above
# the repository and above each crate, the Micro 6 image is several KB smaller,
# and its size does not depend on where the repository is.
CRATES_DIR := $(wildcard $(or $(CARGO_HOME),$(HOME)/.cargo)/registry/src/*)
SHORT_PATHS = $(foreach dir,$(REPO_ROOT) $(CRATES_DIR),"--remap-path-prefix=$(dir)/=",)
FIRMWARE_CARGO = cargo --config 'target.$(TARGET).rustflags=[$(SHORT_PATHS)]'

# Fails when code landed in the wrong memory
# (firmware/tools-host/src/bin/check-layout.rs).
CHECK_LAYOUT = cargo run --quiet --release -p tools-host --target $(HOST_TARGET) \
	--bin check-layout -- $(FIRMWARE_ELF) firmware/memory-bootloader-sram.x
screen_flag = $(if $(findstring screen,$(FEATURES_$(1))),--screen)

define profile_rules
.PHONY: $(1) build-$(1) check-$(1) run-$(1) image-$(1) layout-$(1) bench-dsp-$(1) bench-dsp-profile-$(1) bench-selkie-$(1) bench-factory-banks-$(1)

$(1): run-$(1)

# The two files of a bootloader install, in target/image/$(1): the image the
# bootloader runs, and the code that runs from D2 SRAM, which the firmware
# reads from QSPI flash.
image-$(1): build-$(1)
	mkdir -p target/image/$(1)
	$(OBJCOPY) -O binary --remove-section=.d2 $(FIRMWARE_ELF) target/image/$(1)/noctum-micro.bin
	$(OBJCOPY) -O binary --only-section=.d2 $(FIRMWARE_ELF) target/image/$(1)/noctum-micro-d2.bin
	cargo run --release -p tools-host --target $(HOST_TARGET) --bin seal-image -- \
		target/image/$(1)/noctum-micro.bin target/image/$(1)/noctum-micro-d2.bin
	@echo "Flash both, in the bootloader's DFU mode:"
	@echo "  dfu-util -a 0 -s 0x90500000 -D target/image/$(1)/noctum-micro-d2.bin -d ,0483:df11"
	@echo "  dfu-util -a 0 -s 0x90040000:leave -D target/image/$(1)/noctum-micro.bin -d ,0483:df11"

build-$(1):
	$(FIRMWARE_CARGO) build --release -p noctum-micro \
		--no-default-features \
		--features "$(FEATURES_$(1))" \
		--target $(TARGET)
	$$(CHECK_LAYOUT) $(call screen_flag,$(1))

# How full ITCM is, and what the code in it calls outside it.
layout-$(1): build-$(1)
	$$(CHECK_LAYOUT) $(call screen_flag,$(1)) --calls

check-$(1):
	$(FIRMWARE_CARGO) check --release -p noctum-micro \
		--no-default-features \
		--features "$(FEATURES_$(1))" \
		--target $(TARGET)

run-$(1): build-$(1)
	$(FIRMWARE_CARGO) run --release -p noctum-micro \
		--no-default-features \
		--features "$(FEATURES_$(1))"

bench-dsp-$(1):
	NOCTUM_BENCH_CONTROL_DIVISOR="$(BENCH_CONTROL_DIVISOR)" \
	$(FIRMWARE_CARGO) run --release -p noctum-micro \
		--no-default-features \
		--features "$(FEATURES_$(1))" \
		--bin bench-dsp

bench-dsp-profile-$(1):
	NOCTUM_BENCH_CONTROL_DIVISOR="$(BENCH_CONTROL_DIVISOR)" \
	$(FIRMWARE_CARGO) run --release -p noctum-micro \
		--no-default-features \
		--features "$(FEATURES_$(1)),audio-profiling" \
		--bin bench-dsp

bench-selkie-$(1):
	cargo run --release -p noctum-micro \
		--no-default-features \
		--features "$(FEATURES_$(1)),bench-selkie" \
		--bin bench-selkie

bench-factory-banks-$(1):
	$(FIRMWARE_CARGO) run --release -p noctum-micro \
		--no-default-features \
		--features "$(FEATURES_$(1)),audio-profiling,bench-factory-banks" \
		--bin bench-factory-banks
endef

$(foreach p,$(PROFILES),$(eval $(call profile_rules,$(p))))

# ── Selkie ─────────────────────────────────────────
# There is no image target: the bootloader's place in QSPI flash is Hesper
# firmware's. Every run goes through the layout check, which fails if anything
# would be loaded outside RAM, or if anything that writes to the flash is linked
# without SELKIE_STORAGE=write.
ifeq ($(SELKIE_STORAGE),write)
SELKIE_ALL_FEATURES = $(SELKIE_FEATURES),selkie-storage-write
SELKIE_WRITES = --writes-flash
else ifeq ($(SELKIE_STORAGE),read)
SELKIE_ALL_FEATURES = $(SELKIE_FEATURES)
else
$(error SELKIE_STORAGE is read or write)
endif
SELKIE_ELF = target/$(TARGET)/release/selkie-micro
SELKIE_CARGO = --release -p noctum-micro --bin selkie-micro \
	--no-default-features --target $(TARGET)
SELKIE_LAYOUT = cargo run --quiet --release -p tools-host --target $(HOST_TARGET) \
	--bin check-layout -- $(SELKIE_ELF) firmware/memory-bootloader-sram.x --standalone \
	$(if $(findstring screen,$(SELKIE_FEATURES)),--screen)

selkie: run-selkie

build-selkie:
	$(FIRMWARE_CARGO) build $(SELKIE_CARGO) --features "$(SELKIE_ALL_FEATURES)"
	$(SELKIE_LAYOUT) $(SELKIE_WRITES)

check-selkie:
	$(FIRMWARE_CARGO) check $(SELKIE_CARGO) --features "$(SELKIE_ALL_FEATURES)"

run-selkie: build-selkie
	$(FIRMWARE_CARGO) run $(SELKIE_CARGO) --features "$(SELKIE_ALL_FEATURES)"

layout-selkie: build-selkie
	$(SELKIE_LAYOUT) $(SELKIE_WRITES) --calls

# Never writes to the flash, whatever SELKIE_STORAGE is.
self-test-selkie:
	$(FIRMWARE_CARGO) build $(SELKIE_CARGO) --features "$(SELKIE_FEATURES),selkie-self-test"
	$(SELKIE_LAYOUT)
	$(FIRMWARE_CARGO) run $(SELKIE_CARGO) --features "$(SELKIE_FEATURES),selkie-self-test"

test-selkie:
	cargo test -p noctum-micro --lib --target $(HOST_TARGET) \
		--no-default-features --features "$(SELKIE_FEATURES)" selkie

$(FACTORY_ZLIB): $(FACTORY_SYX)
	mkdir -p $(dir $@)
	cargo run --release -p tools-host --target $(HOST_TARGET) \
		--bin factory-banks-compress -- $(FACTORY_SYX) $@

factory-banks-flash: $(FACTORY_ZLIB)
	cargo run --release -p tools-micro \
		--features flash \
		--bin factory-banks-flash

# All 8 MiB of the QSPI flash as a file, by way of the SDRAM. It only reads. The
# word behind them is their checksum. The file is named after that, so that no copy
# takes the place of an earlier one, and is outside what `cargo clean` deletes.
FLASH_DUMPS ?= flash-dumps

flash-dump:
	cargo run --release -p tools-micro --bin flash-dump
	probe-rs read --chip STM32H750IB --format binary --output target/flash-dump.raw b32 0xC0000000 2097153
	cargo run --quiet --release -p tools-host --target $(HOST_TARGET) \
		--bin keep-flash-dump -- target/flash-dump.raw $(FLASH_DUMPS)

clean:
	rm -f $(FACTORY_ZLIB)
