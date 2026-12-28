################################################################################
#
# synth — Noctum Mini userspace synth (noctum-core + ALSA)
#
################################################################################

NOCTUM_VERSION = 0.1.0
NOCTUM_SITE = $(BR2_EXTERNAL_NOCTUM_PATH)/package/noctum
NOCTUM_SITE_METHOD = local
NOCTUM_LICENSE = MIT
NOCTUM_DEPENDENCIES = alsa-lib

# Buildroot's rust-bin is too old for edition 2024 / noctum-core. The Docker
# image provides rustup (see hardware/rpi/Dockerfile) with the toolchain pinned
# by hardware/rpi/rust-toolchain.toml.
NOCTUM_CARGO = /opt/rust/cargo/bin/cargo
NOCTUM_MANIFEST = $(BR2_EXTERNAL_NOCTUM_PATH)/../firmware/Cargo.toml
NOCTUM_TARGET_DIR = $(@D)/cargo-target

NOCTUM_RUST_TARGET = aarch64-unknown-linux-gnu
NOCTUM_CARGO_FEATURES = --no-default-features \
	--features $(call qstrip,$(BR2_PACKAGE_NOCTUM_FEATURES))

ifneq ($(BR2_EXTERNAL_NOCTUM_OPI_PATH),)
NOCTUM_RUST_CPU_FLAGS = -C target-cpu=cortex-a53
endif

NOCTUM_TRIPLE_ENV = $(call UPPERCASE,$(subst -,_,$(NOCTUM_RUST_TARGET)))

NOCTUM_CARGO_ENV = \
	PATH=/opt/rust/cargo/bin:$(HOST_DIR)/bin:$(PATH) \
	CARGO_HOME=/opt/rust/cargo \
	RUSTUP_HOME=/opt/rust/rustup \
	PKG_CONFIG_ALLOW_CROSS=1 \
	PKG_CONFIG_PATH=$(STAGING_DIR)/usr/lib/pkgconfig \
	PKG_CONFIG_SYSROOT_DIR=$(STAGING_DIR) \
	CARGO_TARGET_$(NOCTUM_TRIPLE_ENV)_LINKER=$(TARGET_CC) \
	CARGO_TARGET_$(NOCTUM_TRIPLE_ENV)_RUSTFLAGS="-C link-arg=--sysroot=$(STAGING_DIR) $(NOCTUM_RUST_CPU_FLAGS)"

define NOCTUM_BUILD_CMDS
	mkdir -p $(NOCTUM_TARGET_DIR)
	cd $(BR2_EXTERNAL_NOCTUM_PATH)/.. && \
		$(TARGET_MAKE_ENV) $(NOCTUM_CARGO_ENV) \
		$(NOCTUM_CARGO) build \
			--release \
			$(NOCTUM_CARGO_FEATURES) \
			--manifest-path $(NOCTUM_MANIFEST) \
			--target $(NOCTUM_RUST_TARGET) \
			--target-dir $(NOCTUM_TARGET_DIR)
endef

define NOCTUM_INSTALL_TARGET_CMDS
	$(INSTALL) -D -m 0755 \
		$(NOCTUM_TARGET_DIR)/$(NOCTUM_RUST_TARGET)/release/noctum \
		$(TARGET_DIR)/usr/bin/noctum
	$(INSTALL) -D -m 0755 \
		$(NOCTUM_TARGET_DIR)/$(NOCTUM_RUST_TARGET)/release/display-test \
		$(TARGET_DIR)/usr/bin/display-test
	$(INSTALL) -D -m 0755 \
		$(NOCTUM_TARGET_DIR)/$(NOCTUM_RUST_TARGET)/release/splash \
		$(TARGET_DIR)/usr/bin/splash
	$(INSTALL) -D -m 0755 \
		$(NOCTUM_TARGET_DIR)/$(NOCTUM_RUST_TARGET)/release/encoder-test \
		$(TARGET_DIR)/usr/bin/encoder-test
	$(INSTALL) -D -m 0755 \
		$(NOCTUM_TARGET_DIR)/$(NOCTUM_RUST_TARGET)/release/bench-dsp \
		$(TARGET_DIR)/usr/bin/bench-dsp
	$(INSTALL) -D -m 0755 \
		$(NOCTUM_TARGET_DIR)/$(NOCTUM_RUST_TARGET)/release/bench-factory-banks \
		$(TARGET_DIR)/usr/bin/bench-factory-banks
	$(INSTALL) -D -m 0755 \
		$(NOCTUM_TARGET_DIR)/$(NOCTUM_RUST_TARGET)/release/bench-torture \
		$(TARGET_DIR)/usr/bin/bench-torture
endef

$(eval $(generic-package))
