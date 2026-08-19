RPI_DIR := $(abspath $(dir $(lastword $(MAKEFILE_LIST))))
BUILDROOT_DIR := /work/hardware/rpi/buildroot
EXTERNAL_DIR := /work/hardware/rpi/external
OUTPUT_BASE := /output
IMAGES_DIR := /work/hardware/rpi/images
DOCKER_RUN := $(RPI_DIR)/scripts/docker-run.sh
IMAGE_NAME := analog-synth-rpi-buildroot:2024.02.9-rust1.93

CONFIGS := zero-dev zero-prod zero2-dev zero2-prod rpi3-dev rpi3-prod rpi4-dev rpi4-prod

.DEFAULT_GOAL := help

.PHONY: help docker-image $(CONFIGS) menuconfig clean sdk sdk-extract flash deploy \
	bench-dsp bench-factory ensure-ssh-host-keys

help:
	@echo "Noctum Raspberry Pi Buildroot images"
	@echo
	@echo "Image builds REQUIRE Docker. Do not run Buildroot natively on macOS."
	@echo
	@echo "Targets:"
	@echo "  make zero2-dev | zero2-prod   # AArch64 Zero 2 W"
	@echo "  make rpi4-dev | rpi4-prod     # AArch64 Pi 4 (USB-C gadget + desktop DSP)"
	@echo "  make rpi3-dev | rpi3-prod     # AArch64 Pi 3 (Ethernet/Wi-Fi SSH)"
	@echo "  make zero-dev | zero-prod     # legacy Zero W (too slow for RT)"
	@echo "  make menuconfig PLATFORM=<cfg>"
	@echo "  make clean PLATFORM=<cfg>"
	@echo "  make sdk PLATFORM=<cfg>"
	@echo "  make sdk-extract PLATFORM=<cfg>"
	@echo "  make flash PLATFORM=<cfg> DEVICE=/dev/..."
	@echo "  make deploy PLATFORM=<cfg> HOST=..."
	@echo "  make bench-dsp PLATFORM=<cfg> HOST=..."
	@echo "  make bench-factory PLATFORM=<cfg> HOST=... SYSEX=/path/to.syx"
	@echo "  make docker-image"
	@echo "  make ensure-ssh-host-keys"
	@echo
	@echo "Configs: $(CONFIGS)  (default deploy/bench PLATFORM=zero2-dev)"
	@echo "Docker image: $(IMAGE_NAME)"
	@echo "Build output volume: analog-synth-rpi-buildroot-output (/output)"
	@echo "Exported images: hardware/rpi/images/<cfg>/sdcard.img"
	@echo "Dev SSH host keys (gitignored): hardware/rpi/local/ssh-host-keys/"
	@echo "SDK extract (gitignored): hardware/rpi/local/sdk/<cfg>/"

docker-image:
	docker build -t $(IMAGE_NAME) -f $(RPI_DIR)/Dockerfile $(RPI_DIR)

ensure-ssh-host-keys:
	$(RPI_DIR)/scripts/ensure-ssh-host-keys.sh

define CONFIG_RULE
$(1): ensure-ssh-host-keys
	@test -d $(RPI_DIR)/buildroot || { \
		echo "error: Buildroot submodule missing; run: git submodule update --init hardware/rpi/buildroot" >&2; \
		exit 1; \
	}
	$(DOCKER_RUN) make -C $(BUILDROOT_DIR) \
		O=$(OUTPUT_BASE)/$(1) \
		BR2_EXTERNAL=$(EXTERNAL_DIR) \
		synth_$(subst -,_,$(1))_defconfig
	$(DOCKER_RUN) make -C $(BUILDROOT_DIR) \
		O=$(OUTPUT_BASE)/$(1) \
		BR2_EXTERNAL=$(EXTERNAL_DIR)
	$(DOCKER_RUN) sh -c 'mkdir -p $(IMAGES_DIR)/$(1) && cp -a $(OUTPUT_BASE)/$(1)/images/. $(IMAGES_DIR)/$(1)/'
endef

$(foreach c,$(CONFIGS),$(eval $(call CONFIG_RULE,$(c))))

menuconfig:
	@test -n "$(PLATFORM)" || { echo "usage: make menuconfig PLATFORM=<cfg>" >&2; exit 1; }
	$(DOCKER_RUN) make -C $(BUILDROOT_DIR) \
		O=$(OUTPUT_BASE)/$(PLATFORM) \
		BR2_EXTERNAL=$(EXTERNAL_DIR) \
		menuconfig

clean:
	@test -n "$(PLATFORM)" || { echo "usage: make clean PLATFORM=<cfg>" >&2; exit 1; }
	$(DOCKER_RUN) make -C $(BUILDROOT_DIR) \
		O=$(OUTPUT_BASE)/$(PLATFORM) \
		BR2_EXTERNAL=$(EXTERNAL_DIR) \
		clean
	rm -rf $(RPI_DIR)/images/$(PLATFORM)

sdk:
	@test -n "$(PLATFORM)" || { echo "usage: make sdk PLATFORM=<cfg>" >&2; exit 1; }
	$(DOCKER_RUN) make -C $(BUILDROOT_DIR) \
		O=$(OUTPUT_BASE)/$(PLATFORM) \
		BR2_EXTERNAL=$(EXTERNAL_DIR) \
		sdk
	$(DOCKER_RUN) sh -c 'mkdir -p $(IMAGES_DIR)/$(PLATFORM) && cp -a $(OUTPUT_BASE)/$(PLATFORM)/images/. $(IMAGES_DIR)/$(PLATFORM)/'

sdk-extract:
	@test -n "$(PLATFORM)" || { echo "usage: make sdk-extract PLATFORM=<cfg>" >&2; exit 1; }
	PLATFORM=$(PLATFORM) FORCE_BUILD=$(FORCE_BUILD) $(RPI_DIR)/scripts/sdk.sh

flash:
	@test -n "$(PLATFORM)" || { echo "usage: make flash PLATFORM=<cfg> DEVICE=/dev/..." >&2; exit 1; }
	@test -n "$(DEVICE)" || { echo "usage: make flash PLATFORM=<cfg> DEVICE=/dev/..." >&2; exit 1; }
	PLATFORM=$(PLATFORM) DEVICE=$(DEVICE) $(RPI_DIR)/scripts/flash.sh

deploy:
	@test -n "$(PLATFORM)" || { echo "usage: make deploy PLATFORM=<cfg> HOST=192.168.42.1" >&2; exit 1; }
	PLATFORM=$(PLATFORM) HOST=$(or $(HOST),192.168.42.1) SKIP_BUILD=$(SKIP_BUILD) \
		$(RPI_DIR)/scripts/deploy.sh

bench-dsp:
	@test -n "$(PLATFORM)" || { echo "usage: make bench-dsp PLATFORM=<cfg> HOST=192.168.42.1" >&2; exit 1; }
	PLATFORM=$(PLATFORM) HOST=$(or $(HOST),192.168.42.1) SKIP_BUILD=$(SKIP_BUILD) \
		SYNTH_PERIOD_FRAMES=$(or $(SYNTH_PERIOD_FRAMES),512) RESTART=$(or $(RESTART),1) \
		BENCH=dsp $(RPI_DIR)/scripts/bench-remote.sh

bench-factory:
	@test -n "$(PLATFORM)" || { echo "usage: make bench-factory PLATFORM=<cfg> HOST=192.168.42.1 SYSEX=..." >&2; exit 1; }
	@test -n "$(SYSEX)" || { echo "usage: make bench-factory PLATFORM=<cfg> HOST=192.168.42.1 SYSEX=/path/to.syx" >&2; exit 1; }
	PLATFORM=$(PLATFORM) HOST=$(or $(HOST),192.168.42.1) SKIP_BUILD=$(SKIP_BUILD) \
		SYNTH_PERIOD_FRAMES=$(or $(SYNTH_PERIOD_FRAMES),512) RESTART=$(or $(RESTART),1) \
		SYSEX=$(SYSEX) BENCH=factory $(RPI_DIR)/scripts/bench-remote.sh
