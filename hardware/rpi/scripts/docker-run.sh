#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
RPI_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
REPO_ROOT="$(cd "${RPI_DIR}/../.." && pwd)"

IMAGE_NAME="${RPI_BUILD_IMAGE:-noctum-rpi-buildroot:2024.02.9-rust1.93}"
VOLUME_NAME="${RPI_BUILD_VOLUME:-noctum-rpi-buildroot-output}"
# Set by the board Makefile; hardware/orange-pi has its own Dockerfile.
BOARD_ROOT="${BOARD_ROOT:-${RPI_DIR}}"
DOCKERFILE="${BOARD_ROOT}/Dockerfile"

if ! command -v docker >/dev/null 2>&1; then
	echo "error: docker is required to build images (do not run Buildroot on macOS)" >&2
	exit 1
fi

if ! docker image inspect "${IMAGE_NAME}" >/dev/null 2>&1; then
	echo "Building Docker image ${IMAGE_NAME} ..."
	docker build -t "${IMAGE_NAME}" -f "${DOCKERFILE}" "${BOARD_ROOT}"
fi

if ! docker volume inspect "${VOLUME_NAME}" >/dev/null 2>&1; then
	echo "Creating Docker volume ${VOLUME_NAME} ..."
	docker volume create "${VOLUME_NAME}" >/dev/null
fi

mkdir -p "${RPI_DIR}/dl" "${RPI_DIR}/images"

# noctum-<role>-XXXX: the role comes from NOCTUM_CONTAINER_ROLE, else from the
# command, and XXXX keeps parallel runs apart.
ARGS_TEXT="$*"
if [[ -n "${NOCTUM_CONTAINER_ROLE:-}" ]]; then
	ROLE="${NOCTUM_CONTAINER_ROLE}"
else
	case "${ARGS_TEXT}" in
	*_defconfig*) ROLE="configure" ;;
	*menuconfig*) ROLE="menuconfig" ;;
	*" clean"*) ROLE="clean" ;;
	*"cp -a"*/images/*) ROLE="images" ;;
	*dirclean*|*"make -C"*) ROLE="build" ;;
	"sh -c"*|"bash -c"*) ROLE="task" ;;
	*) ROLE="run" ;;
	esac
fi
CONTAINER_NAME="noctum-${ROLE}-$(printf '%04x' $((RANDOM % 65536)))"

DOCKER_ARGS=(
	--rm
	--name "${CONTAINER_NAME}"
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
