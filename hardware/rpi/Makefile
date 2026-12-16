BOARD_ROOT := $(abspath $(dir $(lastword $(MAKEFILE_LIST))))
CONFIGS := zero-dev zero-prod zero2-dev zero2-prod rpi3-dev rpi3-prod rpi4-dev rpi4-prod

include $(BOARD_ROOT)/common.mk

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
	@echo "Build output volume: noctum-rpi-buildroot-output (/output)"
	@echo "Exported images: hardware/rpi/images/<cfg>/sdcard.img"
	@echo "Dev SSH host keys (gitignored): hardware/rpi/local/ssh-host-keys/"
	@echo "SDK extract (gitignored): hardware/rpi/local/sdk/<cfg>/"
