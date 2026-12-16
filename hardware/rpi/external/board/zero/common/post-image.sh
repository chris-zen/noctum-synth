#!/bin/bash
set -euo pipefail

BINARIES_DIR="${1:?BINARIES_DIR required}"
PLATFORM="${2:-zero2}"
ENV="${3:-dev}"

BOARD_COMMON="$(cd "$(dirname "$0")" && pwd)"
BOARD_DIR="${BOARD_COMMON}/../${PLATFORM}"

if [[ ! -d "${BOARD_DIR}" ]]; then
	echo "error: unknown PLATFORM=${PLATFORM} (expected board dir ${BOARD_DIR})" >&2
	exit 1
fi

install -D -m 0644 "${BOARD_DIR}/config.txt" "${BINARIES_DIR}/rpi-firmware/config.txt"
install -D -m 0644 "${BOARD_DIR}/cmdline.txt" "${BINARIES_DIR}/rpi-firmware/cmdline.txt"

GENIMAGE_CFG="${BINARIES_DIR}/genimage.cfg"
GENIMAGE_TMP="${BUILD_DIR}/genimage.tmp"

FILES=()
for i in "${BINARIES_DIR}"/*.dtb "${BINARIES_DIR}"/rpi-firmware/*; do
	FILES+=( "${i#"${BINARIES_DIR}"/}" )
done

KERNEL="$(sed -n 's/^kernel=//p' "${BINARIES_DIR}/rpi-firmware/config.txt")"
FILES+=( "${KERNEL}" )

BOOT_FILES="$(printf '\\t\\t\\t"%s",\\n' "${FILES[@]}")"
sed "s|#BOOT_FILES#|${BOOT_FILES}|" "${BOARD_COMMON}/genimage.cfg.in" \
	> "${GENIMAGE_CFG}"

trap 'rm -rf "${ROOTPATH_TMP}"' EXIT
ROOTPATH_TMP="$(mktemp -d)"
rm -rf "${GENIMAGE_TMP}"

genimage \
	--rootpath "${ROOTPATH_TMP}" \
	--tmppath "${GENIMAGE_TMP}" \
	--inputpath "${BINARIES_DIR}" \
	--outputpath "${BINARIES_DIR}" \
	--config "${GENIMAGE_CFG}"
