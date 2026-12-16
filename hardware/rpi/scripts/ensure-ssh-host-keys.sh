#!/usr/bin/env bash
# Generate stable SSH host keys for dev images (gitignored local cache).
# Reuses existing keys so reflashes keep the same host identity.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
RPI_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
KEY_CACHE="${RPI_DIR}/local/ssh-host-keys"

mkdir -p "${KEY_CACHE}"

gen_key() {
	local type="$1"
	local extra=()
	local priv="${KEY_CACHE}/ssh_host_${type}_key"

	if [[ -f "${priv}" && -f "${priv}.pub" ]]; then
		return 0
	fi

	case "${type}" in
		ed25519) ;;
		ecdsa) extra=(-b 256) ;;
		rsa) extra=(-b 3072) ;;
		*)
			echo "error: unsupported key type: ${type}" >&2
			exit 1
			;;
	esac

	echo "Generating ${type} SSH host key in ${KEY_CACHE}"
	# macOS bash 3.2 treats an empty array as unbound under set -u.
	ssh-keygen -t "${type}" ${extra[@]+"${extra[@]}"} -f "${priv}" -N '' -C 'noctum-mini-dev'
	chmod 600 "${priv}"
	chmod 644 "${priv}.pub"
}

gen_key ed25519
gen_key ecdsa
gen_key rsa
