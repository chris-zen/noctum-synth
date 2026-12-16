#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
RPI_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
# Board folder holding images/, local/ and external/configs/ (set by its Makefile).
BOARD_ROOT="${BOARD_ROOT:-${RPI_DIR}}"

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

if ! [[ -f "${BOARD_ROOT}/external/configs/noctum_${PLATFORM//-/_}_defconfig" ]]; then
	echo "error: unknown PLATFORM=${PLATFORM}" >&2
	usage
fi

IMAGE="${BOARD_ROOT}/images/${PLATFORM}/sdcard.img"
if [[ ! -f "${IMAGE}" ]]; then
	echo "error: missing image: ${IMAGE}" >&2
	echo "Build it first with: make -C ${BOARD_ROOT} ${PLATFORM}" >&2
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

# Show what the device is, so a wrong disk number is easy to spot.
show_device_info() {
	local dev="$1"
	case "$(uname -s)" in
		Darwin)
			local node="/dev/disk${dev##*disk}"
			echo "Target device ${dev}:"
			diskutil info "${node}" | sed -n -E \
				's/^ +(Device \/ Media Name|Protocol|Disk Size|Device Location|Removable Media|Solid State|Virtual|Media Read-Only): +/  \1: /p'
			echo "  Layout:"
			diskutil list "${node}" | sed 's/^/    /'
			;;
		Linux)
			echo "Target device ${dev}:"
			lsblk -o NAME,SIZE,MODEL,TRAN,RM,FSTYPE,LABEL,MOUNTPOINT "${dev}" | sed 's/^/  /'
			;;
	esac
}

# A fixed disk (non-removable, not USB/SD) needs FORCE=1.
looks_removable() {
	local dev="$1"
	case "$(uname -s)" in
		Darwin)
			local node="/dev/disk${dev##*disk}" info
			info="$(diskutil info "${node}")"
			grep -q -E 'Removable Media: +Removable' <<<"${info}" \
				|| grep -q -E 'Protocol: +(USB|Secure Digital)' <<<"${info}"
			;;
		Linux)
			[[ "$(lsblk -dno RM "${dev}" 2>/dev/null | tr -d ' ')" == "1" ]] \
				|| [[ "$(lsblk -dno TRAN "${dev}" 2>/dev/null | tr -d ' ')" == "usb" ]] \
				|| [[ "${dev}" =~ ^/dev/mmcblk ]]
			;;
	esac
}

SIZE="$(wc -c < "${IMAGE}" | tr -d ' ')"
echo "About to write ${IMAGE}"
echo "  size:   ${SIZE} bytes"
echo
show_device_info "${DEVICE}"
echo
if ! looks_removable "${DEVICE}" && [[ "${FORCE:-}" != "1" ]]; then
	echo "error: ${DEVICE} does not look like removable media (SD/USB). Re-run with FORCE=1 if you are sure." >&2
	exit 1
fi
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
	UNMOUNT_DEV="/dev/disk${DEVICE##*disk}"
	if ! diskutil unmountDisk "${UNMOUNT_DEV}"; then
		echo "Normal unmount failed; forcing it (close Finder windows or apps using the card)." >&2
		diskutil unmountDisk force "${UNMOUNT_DEV}" || {
			echo "error: could not unmount ${UNMOUNT_DEV}" >&2
			exit 1
		}
	fi
fi

# bs=4m works on macOS BSD dd and GNU dd.
DD_ARGS=(of="${DEVICE}" bs=4m)

# Ask for the password up front so it isn't hidden behind the progress output.
if [[ ${#SUDO[@]} -gt 0 ]]; then
	"${SUDO[@]}" -v
fi

echo "Writing image..."
if command -v pv >/dev/null 2>&1; then
	pv -s "${SIZE}" "${IMAGE}" | "${SUDO[@]}" dd "${DD_ARGS[@]}"
elif [[ "$(uname -s)" == "Linux" ]]; then
	"${SUDO[@]}" dd if="${IMAGE}" "${DD_ARGS[@]}" status=progress
else
	# BSD dd has no progress option: it prints a status line on SIGINFO.
	DD_LOG="$(mktemp)"
	trap 'rm -f "${DD_LOG}"' EXIT
	"${SUDO[@]}" dd if="${IMAGE}" "${DD_ARGS[@]}" 2>"${DD_LOG}" &
	DD_PID=$!
	START=$(date +%s)
	while kill -0 "${DD_PID}" 2>/dev/null; do
		sleep 1
		"${SUDO[@]}" pkill -INFO -x dd 2>/dev/null || true
		sleep 0.2
		DONE="$(grep -E -o '^[0-9]+ bytes transferred' "${DD_LOG}" | tail -n 1 | cut -d' ' -f1)"
		if [[ -n "${DONE}" ]]; then
			NOW=$(date +%s)
			printf '\r  %3d%%  %d / %d MiB  %d MiB/s ' \
				$((DONE * 100 / SIZE)) $((DONE / 1048576)) $((SIZE / 1048576)) \
				$((DONE / 1048576 / (NOW - START > 0 ? NOW - START : 1)))
		fi
	done
	echo
	wait "${DD_PID}" || {
		cat "${DD_LOG}" >&2
		echo "error: dd failed" >&2
		exit 1
	}
fi
echo "Syncing..."
"${SUDO[@]}" sync

# The OS may auto-mount the freshly written partitions; leave the card unmounted.
if command -v diskutil >/dev/null 2>&1; then
	diskutil unmountDisk "${UNMOUNT_DEV}" >/dev/null 2>&1 \
		|| diskutil unmountDisk force "${UNMOUNT_DEV}" >/dev/null 2>&1 \
		|| { echo "warning: could not unmount ${UNMOUNT_DEV}; eject it before removing the card." >&2; echo "Done."; exit 0; }
else
	for part in "${DEVICE}"?*; do
		[[ -e "${part}" ]] && { "${SUDO[@]}" umount "${part}" 2>/dev/null || true; }
	done
fi
echo "Done. The card is unmounted and can be removed."
