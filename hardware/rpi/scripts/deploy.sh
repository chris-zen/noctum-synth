#!/usr/bin/env bash
# Cross-build noctum (+ benches) and copy to a running board over SSH (no reflash).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
RPI_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
# Board folder holding images/, local/ and external/configs/ (set by its Makefile).
BOARD_ROOT="${BOARD_ROOT:-${RPI_DIR}}"
BOARD_DOCKER="/work/hardware/$(basename "${BOARD_ROOT}")"
DOCKER_RUN="${RPI_DIR}/scripts/docker-run.sh"

PLATFORM="${PLATFORM:-zero2-dev}"
HOST="${HOST:-192.168.42.1}"
SSH_USER="${SSH_USER:-root}"
SKIP_BUILD="${SKIP_BUILD:-0}"
RESTART_SERVICE="${RESTART_SERVICE:-1}"
USE_SDK="${USE_SDK:-}"
BINS=(noctum bench-dsp bench-factory-banks)
SDK_HOST="${BOARD_ROOT}/local/sdk/${PLATFORM}"
SDK_DOCKER="${BOARD_DOCKER}/local/sdk/${PLATFORM}"
CARGO_OUT_HOST="${BOARD_ROOT}/local/cargo-deploy/${PLATFORM}"
CARGO_OUT_DOCKER="${BOARD_DOCKER}/local/cargo-deploy/${PLATFORM}"

usage() {
	echo "usage: PLATFORM=<cfg> HOST=<ip> $0" >&2
	echo "  PLATFORM   zero2-dev (default), rpi4-dev, rpi3-dev, or zero-dev" >&2
	echo "  HOST       board address (default 192.168.42.1)" >&2
	echo "  SSH_USER   ssh user (default root)" >&2
	echo "  SKIP_BUILD=1  scp existing binaries only" >&2
	echo "  USE_SDK=1     force SDK cargo build (needs local/sdk/<platform>)" >&2
	echo "  RESTART_SERVICE=0  do not restart S99noctum after copy" >&2
	exit 1
}

if ! [[ -f "${BOARD_ROOT}/external/configs/noctum_${PLATFORM//-/_}_defconfig" ]]; then
	echo "error: unknown PLATFORM=${PLATFORM}" >&2
	usage
fi
if [[ "${PLATFORM}" == *-prod ]]; then
	echo "error: deploy is for dev images (SSH); got PLATFORM=${PLATFORM}" >&2
	exit 1
fi

OUTPUT="/output/${PLATFORM}"
BUILDROOT_DIR="/work/hardware/rpi/buildroot"
EXTERNAL_DIR="${BR2_EXTERNAL_DIRS:-/work/hardware/rpi/external}"
SSH_OPTS=(-o StrictHostKeyChecking=accept-new)

if [[ -z "${USE_SDK}" && -f "${SDK_HOST}/environment-setup" ]]; then
	USE_SDK=1
fi
USE_SDK="${USE_SDK:-0}"

RUST_CPU_FLAGS=""
case "${PLATFORM}" in
	opizero2w-dev|opizero2w-prod)
		RUST_TARGET=aarch64-unknown-linux-gnu
		CARGO_FEATURES="--no-default-features --features perf-opizero2w"
		RUST_CPU_FLAGS="-C target-cpu=cortex-a53"
		;;
	rpi4-dev|rpi4-prod)
		RUST_TARGET=aarch64-unknown-linux-gnu
		CARGO_FEATURES="--no-default-features --features perf-rpi4"
		;;
	zero2-dev|zero2-prod|rpi3-dev|rpi3-prod)
		RUST_TARGET=aarch64-unknown-linux-gnu
		CARGO_FEATURES="--no-default-features --features perf-zero2"
		;;
	*)
		RUST_TARGET=arm-unknown-linux-gnueabihf
		CARGO_FEATURES="--no-default-features --features perf-zero"
		;;
esac
TRIPLE_ENV="$(printf '%s' "${RUST_TARGET}" | tr 'a-z-' 'A-Z_')"

TMPDIR_LOCAL="$(mktemp -d)"
cleanup() { rm -rf "${TMPDIR_LOCAL}"; }
trap cleanup EXIT

build_with_sdk() {
	if [[ ! -f "${SDK_HOST}/environment-setup" ]]; then
		echo "error: SDK missing at ${SDK_HOST}; run: make -C ${BOARD_ROOT} sdk-extract PLATFORM=${PLATFORM}" >&2
		exit 1
	fi
	echo "Building firmware with SDK (${SDK_HOST})..."
	mkdir -p "${CARGO_OUT_HOST}"
	"${DOCKER_RUN}" sh -c "
set -euo pipefail
# shellcheck disable=SC1091
. '${SDK_DOCKER}/environment-setup'
TARGET_CC=\$(command -v \"\${CROSS_COMPILE}gcc\")
SYSROOT=
for candidate in '${SDK_DOCKER}'/*/sysroot; do
	if [ -d \"\$candidate\" ]; then
		SYSROOT=\$candidate
		break
	fi
done
test -n \"\$SYSROOT\"
test -x \"\$TARGET_CC\"
export PATH=/opt/rust/cargo/bin:\$PATH
export CARGO_HOME=/opt/rust/cargo
export RUSTUP_HOME=/opt/rust/rustup
export PKG_CONFIG_ALLOW_CROSS=1
export PKG_CONFIG_PATH=\${SYSROOT}/usr/lib/pkgconfig
export PKG_CONFIG_SYSROOT_DIR=\${SYSROOT}
export CARGO_TARGET_${TRIPLE_ENV}_LINKER=\${TARGET_CC}
export CARGO_TARGET_${TRIPLE_ENV}_RUSTFLAGS=\"-C link-arg=--sysroot=\${SYSROOT} ${RUST_CPU_FLAGS}\"
cd /work/hardware/rpi
cargo build --release ${CARGO_FEATURES} \
	--manifest-path firmware/Cargo.toml \
	--target ${RUST_TARGET} \
	--target-dir '${CARGO_OUT_DOCKER}/cargo-target'
for bin in ${BINS[*]}; do
	install -m 0755 '${CARGO_OUT_DOCKER}/cargo-target/${RUST_TARGET}/release/'\$bin '${CARGO_OUT_DOCKER}/'\$bin
done
"
	for bin in "${BINS[@]}"; do
		cp "${CARGO_OUT_HOST}/${bin}" "${TMPDIR_LOCAL}/${bin}"
		chmod +x "${TMPDIR_LOCAL}/${bin}"
	done
}

build_with_buildroot() {
	echo "Building noctum for ${PLATFORM} via Buildroot package..."
	"${DOCKER_RUN}" make -C "${BUILDROOT_DIR}" \
		O="${OUTPUT}" \
		BR2_EXTERNAL="${EXTERNAL_DIR}" \
		noctum-dirclean noctum
	for bin in "${BINS[@]}"; do
		"${DOCKER_RUN}" sh -c "test -x ${OUTPUT}/target/usr/bin/${bin} && cat ${OUTPUT}/target/usr/bin/${bin}" \
			> "${TMPDIR_LOCAL}/${bin}"
		chmod +x "${TMPDIR_LOCAL}/${bin}"
	done
}

fetch_existing() {
	if [[ "${USE_SDK}" == "1" && -x "${CARGO_OUT_HOST}/noctum" ]]; then
		for bin in "${BINS[@]}"; do
			cp "${CARGO_OUT_HOST}/${bin}" "${TMPDIR_LOCAL}/${bin}"
			chmod +x "${TMPDIR_LOCAL}/${bin}"
		done
		return
	fi
	for bin in "${BINS[@]}"; do
		echo "Fetching ${bin} from Buildroot target..."
		"${DOCKER_RUN}" sh -c "test -x ${OUTPUT}/target/usr/bin/${bin} && cat ${OUTPUT}/target/usr/bin/${bin}" \
			> "${TMPDIR_LOCAL}/${bin}"
		chmod +x "${TMPDIR_LOCAL}/${bin}"
	done
}

if [[ "${SKIP_BUILD}" == "1" ]]; then
	fetch_existing
elif [[ "${USE_SDK}" == "1" ]]; then
	build_with_sdk
else
	build_with_buildroot
fi

for bin in "${BINS[@]}"; do
	echo "Copying ${bin} to ${SSH_USER}@${HOST}:/usr/bin/${bin} ..."
	scp "${SSH_OPTS[@]}" "${TMPDIR_LOCAL}/${bin}" "${SSH_USER}@${HOST}:/tmp/${bin}.new"
	ssh "${SSH_OPTS[@]}" "${SSH_USER}@${HOST}" \
		"chmod 755 '/tmp/${bin}.new' && mv '/tmp/${bin}.new' '/usr/bin/${bin}'"
done

if [[ "${RESTART_SERVICE}" == "1" ]]; then
	ssh "${SSH_OPTS[@]}" "${SSH_USER}@${HOST}" \
		"/etc/init.d/S99noctum stop; /etc/init.d/S99noctum start"
	echo "Deployed and restarted S99noctum."
else
	echo "Deployed (service not restarted)."
fi
