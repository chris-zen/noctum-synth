#!/usr/bin/env bash
# Build/deploy benches, stop synth on the board, run a bench over SSH with live output.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
RPI_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

PLATFORM="${PLATFORM:-zero2-dev}"
HOST="${HOST:-192.168.42.1}"
SSH_USER="${SSH_USER:-root}"
SKIP_BUILD="${SKIP_BUILD:-0}"
RESTART="${RESTART:-1}"
NOCTUM_PERIOD_FRAMES="${NOCTUM_PERIOD_FRAMES:-512}"
BENCH="${BENCH:?BENCH=dsp|factory|torture required}"
SYSEX="${SYSEX:-}"
REMOTE_SYSEX="${REMOTE_SYSEX:-/data/Rev2_Programs_v1.0.syx}"
SSH_OPTS=(-o StrictHostKeyChecking=accept-new)

case "${BENCH}" in
	dsp|factory|torture) ;;
	*)
		echo "error: BENCH must be dsp, factory or torture" >&2
		exit 1
		;;
esac

if [[ "${BENCH}" == "factory" && -z "${SYSEX}" ]]; then
	echo "error: factory bench requires SYSEX=/path/to/Rev2_Programs_v1.0.syx" >&2
	exit 1
fi

PLATFORM="${PLATFORM}" HOST="${HOST}" SSH_USER="${SSH_USER}" \
	SKIP_BUILD="${SKIP_BUILD}" RESTART_SERVICE=0 \
	"${RPI_DIR}/scripts/deploy.sh"

if [[ -n "${SYSEX}" ]]; then
	echo "Copying SysEx to ${SSH_USER}@${HOST}:${REMOTE_SYSEX} ..."
	ssh "${SSH_OPTS[@]}" "${SSH_USER}@${HOST}" "mkdir -p /data /data/logs"
	scp "${SSH_OPTS[@]}" "${SYSEX}" "${SSH_USER}@${HOST}:${REMOTE_SYSEX}"
fi

echo "Stopping S99noctum..."
ssh "${SSH_OPTS[@]}" "${SSH_USER}@${HOST}" "/etc/init.d/S99noctum stop || true"

REMOTE_CMD=
case "${BENCH}" in
	dsp)
		REMOTE_CMD="mkdir -p /data/logs; export NOCTUM_PERIOD_FRAMES=${NOCTUM_PERIOD_FRAMES}; /usr/bin/bench-dsp 2>&1 | tee /data/logs/bench-dsp.txt"
		;;
	torture)
		REMOTE_CMD="mkdir -p /data/logs; export NOCTUM_PERIOD_FRAMES=${NOCTUM_PERIOD_FRAMES}; /usr/bin/bench-torture ${TORTURE_ARGS} 2>&1 | tee /data/logs/bench-torture.txt"
		;;
	factory)
		REMOTE_CMD="mkdir -p /data/logs; export NOCTUM_PERIOD_FRAMES=${NOCTUM_PERIOD_FRAMES}; /usr/bin/bench-factory-banks '${REMOTE_SYSEX}' 2>&1 | tee /data/logs/bench-factory.txt"
		;;
esac

echo "Running remote ${BENCH} bench (period=${NOCTUM_PERIOD_FRAMES})..."
set +e
ssh -t "${SSH_OPTS[@]}" "${SSH_USER}@${HOST}" "${REMOTE_CMD}"
status=$?
set -e

if [[ "${RESTART}" == "1" ]]; then
	echo "Restarting S99noctum..."
	ssh "${SSH_OPTS[@]}" "${SSH_USER}@${HOST}" "/etc/init.d/S99noctum start || true"
fi

exit "${status}"
