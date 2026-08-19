################################################################################
#
# synth — Noctum Mini userspace synth (synth-core + ALSA)
#
################################################################################

SYNTH_VERSION = 0.1.0
SYNTH_SITE = $(BR2_EXTERNAL_SYNTH_PATH)/package/synth
SYNTH_SITE_METHOD = local
SYNTH_LICENSE = MIT
SYNTH_DEPENDENCIES = alsa-lib

# Buildroot's rust-bin is too old for edition 2024 / synth-core. The Docker
# image provides rustup (see hardware/rpi/Dockerfile) with the toolchain pinned
# by hardware/rpi/rust-toolchain.toml.
SYNTH_CARGO = /opt/rust/cargo/bin/cargo
SYNTH_MANIFEST = $(BR2_EXTERNAL_SYNTH_PATH)/../firmware/Cargo.toml
SYNTH_TARGET_DIR = $(@D)/cargo-target

ifeq ($(BR2_cortex_a72),y)
SYNTH_RUST_TARGET = aarch64-unknown-linux-gnu
SYNTH_CARGO_FEATURES = --no-default-features --features perf-rpi4
else ifeq ($(BR2_aarch64),y)
SYNTH_RUST_TARGET = aarch64-unknown-linux-gnu
SYNTH_CARGO_FEATURES = --no-default-features --features perf-zero2
else
SYNTH_RUST_TARGET = arm-unknown-linux-gnueabihf
SYNTH_CARGO_FEATURES = --no-default-features --features perf-zero
endif

SYNTH_TRIPLE_ENV = $(call UPPERCASE,$(subst -,_,$(SYNTH_RUST_TARGET)))

SYNTH_CARGO_ENV = \
	PATH=/opt/rust/cargo/bin:$(HOST_DIR)/bin:$(PATH) \
	CARGO_HOME=/opt/rust/cargo \
	RUSTUP_HOME=/opt/rust/rustup \
	PKG_CONFIG_ALLOW_CROSS=1 \
	PKG_CONFIG_PATH=$(STAGING_DIR)/usr/lib/pkgconfig \
	PKG_CONFIG_SYSROOT_DIR=$(STAGING_DIR) \
	CARGO_TARGET_$(SYNTH_TRIPLE_ENV)_LINKER=$(TARGET_CC) \
	CARGO_TARGET_$(SYNTH_TRIPLE_ENV)_RUSTFLAGS="-C link-arg=--sysroot=$(STAGING_DIR)"

define SYNTH_BUILD_CMDS
	mkdir -p $(SYNTH_TARGET_DIR)
	cd $(BR2_EXTERNAL_SYNTH_PATH)/.. && \
		$(TARGET_MAKE_ENV) $(SYNTH_CARGO_ENV) \
		$(SYNTH_CARGO) build \
			--release \
			$(SYNTH_CARGO_FEATURES) \
			--manifest-path $(SYNTH_MANIFEST) \
			--target $(SYNTH_RUST_TARGET) \
			--target-dir $(SYNTH_TARGET_DIR)
endef

define SYNTH_INSTALL_TARGET_CMDS
	$(INSTALL) -D -m 0755 \
		$(SYNTH_TARGET_DIR)/$(SYNTH_RUST_TARGET)/release/synth-rpi \
		$(TARGET_DIR)/usr/bin/synth-rpi
	$(INSTALL) -D -m 0755 \
		$(SYNTH_TARGET_DIR)/$(SYNTH_RUST_TARGET)/release/bench-dsp \
		$(TARGET_DIR)/usr/bin/bench-dsp
	$(INSTALL) -D -m 0755 \
		$(SYNTH_TARGET_DIR)/$(SYNTH_RUST_TARGET)/release/bench-factory-banks \
		$(TARGET_DIR)/usr/bin/bench-factory-banks
endef

$(eval $(generic-package))
