# Rules shared by hardware/rpi and hardware/orange-pi. The including Makefile
# sets BOARD_ROOT and CONFIGS (plus BR2_EXTERNAL_DIRS if it has its own external
# tree) and defines `help`.
RPI_DIR := $(abspath $(dir $(lastword $(MAKEFILE_LIST))))
BUILDROOT_DIR := /work/hardware/rpi/buildroot
BR2_EXTERNAL_DIRS ?= /work/hardware/rpi/external
OUTPUT_BASE := /output
IMAGES_DIR := /work/hardware/$(notdir $(BOARD_ROOT))/images
DOCKER_RUN := $(RPI_DIR)/scripts/docker-run.sh
# A board folder with its own Dockerfile sets these before including this file.
IMAGE_NAME ?= noctum-rpi-buildroot:2024.02.9-rust1.93
OUTPUT_VOLUME ?= noctum-rpi-buildroot-output
RPI_BUILD_IMAGE ?= $(IMAGE_NAME)
RPI_BUILD_VOLUME ?= $(OUTPUT_VOLUME)

# The scripts use these to find the Dockerfile, images, SDKs and defconfigs.
export BOARD_ROOT BR2_EXTERNAL_DIRS RPI_BUILD_IMAGE RPI_BUILD_VOLUME

.DEFAULT_GOAL := help

.PHONY: help docker-image $(CONFIGS) menuconfig clean sdk sdk-extract flash deploy \
	bench-dsp bench-factory bench-torture ensure-ssh-host-keys

docker-image:
	docker build -t $(RPI_BUILD_IMAGE) -f $(BOARD_ROOT)/Dockerfile $(BOARD_ROOT)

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
		BR2_EXTERNAL=$(BR2_EXTERNAL_DIRS) \
		noctum_$(subst -,_,$(1))_defconfig
	$(DOCKER_RUN) make -C $(BUILDROOT_DIR) \
		O=$(OUTPUT_BASE)/$(1) \
		BR2_EXTERNAL=$(BR2_EXTERNAL_DIRS)
	$(DOCKER_RUN) sh -c 'mkdir -p $(IMAGES_DIR)/$(1) && cp -a $(OUTPUT_BASE)/$(1)/images/. $(IMAGES_DIR)/$(1)/'
endef

$(foreach c,$(CONFIGS),$(eval $(call CONFIG_RULE,$(c))))

menuconfig:
	@test -n "$(PLATFORM)" || { echo "usage: make menuconfig PLATFORM=<cfg>" >&2; exit 1; }
	$(DOCKER_RUN) make -C $(BUILDROOT_DIR) \
		O=$(OUTPUT_BASE)/$(PLATFORM) \
		BR2_EXTERNAL=$(BR2_EXTERNAL_DIRS) \
		menuconfig

clean:
	@test -n "$(PLATFORM)" || { echo "usage: make clean PLATFORM=<cfg>" >&2; exit 1; }
	$(DOCKER_RUN) make -C $(BUILDROOT_DIR) \
		O=$(OUTPUT_BASE)/$(PLATFORM) \
		BR2_EXTERNAL=$(BR2_EXTERNAL_DIRS) \
		clean
	rm -rf $(BOARD_ROOT)/images/$(PLATFORM)

sdk:
	@test -n "$(PLATFORM)" || { echo "usage: make sdk PLATFORM=<cfg>" >&2; exit 1; }
	$(DOCKER_RUN) make -C $(BUILDROOT_DIR) \
		O=$(OUTPUT_BASE)/$(PLATFORM) \
		BR2_EXTERNAL=$(BR2_EXTERNAL_DIRS) \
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
		NOCTUM_PERIOD_FRAMES=$(or $(NOCTUM_PERIOD_FRAMES),512) RESTART=$(or $(RESTART),1) \
		BENCH=dsp $(RPI_DIR)/scripts/bench-remote.sh

bench-torture:
	@test -n "$(PLATFORM)" || { echo "usage: make bench-torture PLATFORM=<cfg> HOST=192.168.42.1 [TORTURE_ARGS='sweep']" >&2; exit 1; }
	PLATFORM=$(PLATFORM) HOST=$(or $(HOST),192.168.42.1) SKIP_BUILD=$(SKIP_BUILD) \
		NOCTUM_PERIOD_FRAMES=$(or $(NOCTUM_PERIOD_FRAMES),512) RESTART=$(or $(RESTART),1) \
		TORTURE_ARGS='$(TORTURE_ARGS)' BENCH=torture $(RPI_DIR)/scripts/bench-remote.sh

bench-factory:
	@test -n "$(PLATFORM)" || { echo "usage: make bench-factory PLATFORM=<cfg> HOST=192.168.42.1 SYSEX=..." >&2; exit 1; }
	@test -n "$(SYSEX)" || { echo "usage: make bench-factory PLATFORM=<cfg> HOST=192.168.42.1 SYSEX=/path/to.syx" >&2; exit 1; }
	PLATFORM=$(PLATFORM) HOST=$(or $(HOST),192.168.42.1) SKIP_BUILD=$(SKIP_BUILD) \
		NOCTUM_PERIOD_FRAMES=$(or $(NOCTUM_PERIOD_FRAMES),512) RESTART=$(or $(RESTART),1) \
		SYSEX=$(SYSEX) BENCH=factory $(RPI_DIR)/scripts/bench-remote.sh
