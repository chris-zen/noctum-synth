FROM debian:bookworm-20250203-slim

LABEL description="Buildroot host environment for hardware/orange-pi (Linux only; required on macOS)"

ENV DEBIAN_FRONTEND=noninteractive \
    LC_ALL=C.UTF-8 \
    LANG=C.UTF-8 \
    RUSTUP_HOME=/opt/rust/rustup \
    CARGO_HOME=/opt/rust/cargo \
    PATH=/opt/rust/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
        bc \
        bison \
        build-essential \
        bzip2 \
        ca-certificates \
        cmake \
        cpio \
        curl \
        file \
        flex \
        gawk \
        git \
        libncurses-dev \
        locales \
        patch \
        perl \
        pkg-config \
        python3 \
        rsync \
        unzip \
        wget \
        xz-utils \
 && sed -i 's/# \(en_US.UTF-8\)/\1/' /etc/locale.gen \
 && locale-gen \
 && curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
        | sh -s -- -y --default-toolchain 1.93.0 --profile minimal --component rustfmt \
 && /opt/rust/cargo/bin/rustup target add \
        arm-unknown-linux-gnueabihf \
        aarch64-unknown-linux-gnu \
 && apt-get clean \
 && rm -rf /var/lib/apt/lists/*

WORKDIR /work/hardware/rpi
