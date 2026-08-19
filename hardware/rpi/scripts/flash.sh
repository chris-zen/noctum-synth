#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
RPI_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

PLATFORM="${PLATFORM:-}"
DEVICE="${DEVICE:-}"

usage() {
	echo "usage: PLATFORM=<cfg> DEVICE=<block-device> $0" >&2
	echo "  PLATFORM  one of: zero-dev zero-prod zero2-dev zero2-prod rpi3-dev rpi3-prod rpi4-dev rpi4-prod" >&2
	echo "  DEVICE    whole-disk device, e.g. /dev/rdisk4 or /dev/sdX" >&2
	echo "            (partitions like /dev/disk4s1 or /dev/sdX1 are rejected)" >&2
	exit 1
}

is_whole_disk_device() {
	local dev="$1"
	case "$(uname -s)" in
		Darwin)
			[[ "${dev}" =~ ^/dev/r?disk[0-9]+$ ]]
			;;
		Linux)
			[[ "${dev}" =~ ^/dev/sd[a-z]+$ ]] \
				|| [[ "${dev}" =~ ^/dev/mmcblk[0-9]+$ ]] \
				|| [[ "${dev}" =~ ^/dev/nvme[0-9]+n[0-9]+$ ]]
			;;
		*)
			return 1
			;;
	esac
}

[[ -n "${PLATFORM}" && -n "${DEVICE}" ]] || usage

case "${PLATFORM}" in
	zero-dev|zero-prod|zero2-dev|zero2-prod|rpi3-dev|rpi3-prod|rpi4-dev|rpi4-prod) ;;
	*)
		echo "error: unknown PLATFORM=${PLATFORM}" >&2
		usage
		;;
esac

IMAGE="${RPI_DIR}/images/${PLATFORM}/sdcard.img"
if [[ ! -f "${IMAGE}" ]]; then
	echo "error: missing image: ${IMAGE}" >&2
	echo "Build it first with: make -C ${RPI_DIR} ${PLATFORM}" >&2
	exit 1
fi

if [[ ! -e "${DEVICE}" ]]; then
	echo "error: DEVICE does not exist: ${DEVICE}" >&2
	exit 1
fi

if ! is_whole_disk_device "${DEVICE}"; then
	echo "error: DEVICE must be a whole-disk node, not a partition or regular file: ${DEVICE}" >&2
	exit 1
fi

case "${DEVICE}" in
	/dev/disk0|/dev/rdisk0|/dev/sda|/dev/nvme0n1|/dev/mmcblk0)
		echo "error: refusing to flash likely system disk: ${DEVICE}" >&2
		exit 1
		;;
esac

SIZE="$(wc -c < "${IMAGE}" | tr -d ' ')"
echo "About to write ${IMAGE}"
echo "  size:   ${SIZE} bytes"
echo "  device: ${DEVICE}"
echo
echo "This will DESTROY all data on ${DEVICE}."
printf "Type the device path to confirm: "
read -r CONFIRM
if [[ "${CONFIRM}" != "${DEVICE}" ]]; then
	echo "Aborted (confirmation did not match)." >&2
	exit 1
fi

SUDO=()
if [[ "$(id -u)" -ne 0 ]]; then
	if ! command -v sudo >/dev/null 2>&1; then
		echo "error: flashing requires root (sudo not found)" >&2
		exit 1
	fi
	SUDO=(sudo)
fi

if command -v diskutil >/dev/null 2>&1; then
	# Prefer /dev/diskN for diskutil; rdiskN is for dd.
	UNMOUNT_DEV="${DEVICE/\/dev\/rdisk/\/dev\/disk}"
	diskutil unmountDisk "${UNMOUNT_DEV}" 2>/dev/null || true
fi

# bs=4m works on macOS BSD dd and GNU dd; status=progress is GNU-only.
DD_ARGS=(if="${IMAGE}" of="${DEVICE}" bs=4m)
if [[ "$(uname -s)" == "Linux" ]]; then
	DD_ARGS+=(status=progress)
fi

echo "Writing image..."
"${SUDO[@]}" dd "${DD_ARGS[@]}"
"${SUDO[@]}" sync
echo "Done."
