#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
RPI_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

if [[ $# -lt 1 ]]; then
	echo "usage: $0 <zero-dev|zero-prod|zero2-dev|zero2-prod|rpi3-dev|rpi3-prod|rpi4-dev|rpi4-prod>" >&2
	exit 1
fi

TARGET="$1"
LOG_DIR="${RPI_DIR}/output/logs"
mkdir -p "${LOG_DIR}"
LOG_FILE="${LOG_DIR}/${TARGET}-$(date +%Y%m%d-%H%M%S).log"

echo "Building ${TARGET} (log: ${LOG_FILE})"
make -C "${RPI_DIR}" "${TARGET}" 2>&1 | tee "${LOG_FILE}"
