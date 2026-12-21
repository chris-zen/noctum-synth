BOARD_ROOT := $(abspath $(dir $(lastword $(MAKEFILE_LIST))))
CONFIGS := opizero2w-dev opizero2w-prod
IMAGE_NAME := noctum-orangepi-buildroot:2024.02.9-rust1.93
OUTPUT_VOLUME := noctum-orangepi-buildroot-output
# Synth package, rootfs overlays and common board scripts live in the rpi tree.
BR2_EXTERNAL_DIRS := /work/hardware/rpi/external:/work/hardware/orange-pi/external

include $(BOARD_ROOT)/../rpi/common.mk

help:
	@echo "Noctum Orange Pi Buildroot images (builds REQUIRE Docker)"
	@echo
	@echo "  make opizero2w-dev | opizero2w-prod   # Orange Pi Zero 2W (1 GB)"
	@echo "  make menuconfig|clean|sdk|sdk-extract PLATFORM=<cfg>"
	@echo "  make flash PLATFORM=<cfg> DEVICE=/dev/..."
	@echo "  make deploy|bench-dsp PLATFORM=<cfg> HOST=192.168.42.1"
	@echo "  make bench-torture PLATFORM=<cfg> HOST=... [TORTURE_ARGS='torture|sweep|all']"
	@echo "  make bench-factory PLATFORM=<cfg> HOST=... SYSEX=/path/to.syx"
	@echo "  make docker-image"
	@echo
	@echo "Configs: $(CONFIGS)"
	@echo "Docker image: $(IMAGE_NAME)"
	@echo "Build output volume: $(OUTPUT_VOLUME) (/output)"
	@echo "Exported images: hardware/orange-pi/images/<cfg>/sdcard.img"
