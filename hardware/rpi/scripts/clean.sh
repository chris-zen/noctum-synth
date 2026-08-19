#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
RPI_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

if [[ $# -lt 1 ]]; then
	echo "usage: $0 <zero-dev|zero-prod|zero2-dev|zero2-prod|rpi3-dev|rpi3-prod|rpi4-dev|rpi4-prod>" >&2
	exit 1
fi

make -C "${RPI_DIR}" clean PLATFORM="$1"
