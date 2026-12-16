#!/usr/bin/env bash
# Generate (if needed) and extract the Buildroot SDK for fast cargo deploy.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
RPI_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
# Board folder holding images/, local/ and external/configs/ (set by its Makefile).
BOARD_ROOT="${BOARD_ROOT:-${RPI_DIR}}"
DOCKER_RUN="${RPI_DIR}/scripts/docker-run.sh"

PLATFORM="${PLATFORM:-zero2-dev}"
FORCE_BUILD="${FORCE_BUILD:-0}"
IMAGES_HOST="${BOARD_ROOT}/images/${PLATFORM}"
SDK_DEST="${BOARD_ROOT}/local/sdk/${PLATFORM}"

usage() {
	echo "usage: PLATFORM=<cfg> $0" >&2
	echo "  PLATFORM     zero2-dev (default), rpi4-dev, rpi3-dev, zero-dev, …" >&2
	echo "  FORCE_BUILD=1  regenerate SDK even if tarball exists" >&2
	exit 1
}

if ! [[ -f "${BOARD_ROOT}/external/configs/noctum_${PLATFORM//-/_}_defconfig" ]]; then
	echo "error: unknown PLATFORM=${PLATFORM}" >&2
	usage
fi

mkdir -p "${IMAGES_HOST}" "${BOARD_ROOT}/local/sdk"

find_sdk_tarball() {
	find "${IMAGES_HOST}" -maxdepth 1 -type f \( -name '*_sdk-buildroot.tar.gz' -o -name '*sdk*.tar.gz' \) 2>/dev/null | head -n1
}

TARBALL="$(find_sdk_tarball || true)"
if [[ "${FORCE_BUILD}" == "1" || -z "${TARBALL}" ]]; then
	echo "Building Buildroot SDK for ${PLATFORM} (Docker)..."
	make -C "${BOARD_ROOT}" sdk PLATFORM="${PLATFORM}"
	TARBALL="$(find_sdk_tarball || true)"
fi

if [[ -z "${TARBALL}" ]]; then
	echo "error: no SDK tarball under ${IMAGES_HOST}" >&2
	exit 1
fi

echo "Extracting $(basename "${TARBALL}") → ${SDK_DEST}"
rm -rf "${SDK_DEST}"
mkdir -p "${SDK_DEST}"
tar -xzf "${TARBALL}" -C "${SDK_DEST}" --strip-components=1

if [[ -x "${SDK_DEST}/relocate-sdk.sh" ]]; then
	(
		cd "${SDK_DEST}"
		./relocate-sdk.sh
	)
fi

if [[ ! -f "${SDK_DEST}/environment-setup" ]]; then
	echo "error: extracted SDK missing environment-setup at ${SDK_DEST}" >&2
	exit 1
fi

echo "SDK ready: ${SDK_DEST}"
echo "Deploy with: make -C ${BOARD_ROOT} deploy PLATFORM=${PLATFORM} HOST=192.168.42.1"
