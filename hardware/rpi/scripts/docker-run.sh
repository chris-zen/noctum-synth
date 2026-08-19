#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
RPI_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
REPO_ROOT="$(cd "${RPI_DIR}/../.." && pwd)"

IMAGE_NAME="${RPI_BUILD_IMAGE:-analog-synth-rpi-buildroot:2024.02.9-rust1.93}"
VOLUME_NAME="${RPI_BUILD_VOLUME:-analog-synth-rpi-buildroot-output}"
DOCKERFILE="${RPI_DIR}/Dockerfile"

if ! command -v docker >/dev/null 2>&1; then
	echo "error: docker is required to build RPi images (do not run Buildroot on macOS)" >&2
	exit 1
fi

if ! docker image inspect "${IMAGE_NAME}" >/dev/null 2>&1; then
	echo "Building Docker image ${IMAGE_NAME} ..."
	docker build -t "${IMAGE_NAME}" -f "${DOCKERFILE}" "${RPI_DIR}"
fi

if ! docker volume inspect "${VOLUME_NAME}" >/dev/null 2>&1; then
	echo "Creating Docker volume ${VOLUME_NAME} ..."
	docker volume create "${VOLUME_NAME}" >/dev/null
fi

mkdir -p "${RPI_DIR}/dl" "${RPI_DIR}/images"

DOCKER_ARGS=(
	--rm
	-e HOME=/tmp
	-e BR2_DL_DIR=/work/hardware/rpi/dl
	-e RUSTUP_HOME=/opt/rust/rustup
	-e CARGO_HOME=/opt/rust/cargo
	-e PATH=/opt/rust/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
	-v "${REPO_ROOT}:/work"
	-v "${VOLUME_NAME}:/output"
	-w /work/hardware/rpi
)

# Buildroot O= lives on the named Linux volume (/output). Bind-mounting the
# build tree on Docker Desktop for Mac breaks chmod during package extract.

if [[ -t 0 && -t 1 ]]; then
	DOCKER_ARGS+=(-it)
fi

exec docker run "${DOCKER_ARGS[@]}" "${IMAGE_NAME}" "$@"
