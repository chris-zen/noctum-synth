#!/bin/sh
set -eu

ENV="${1:-dev}"
GADGET_NAME=noctum
CFG=/sys/kernel/config/usb_gadget/${GADGET_NAME}
PRODUCT="Noctum Mini"
MANUFACTURER="Noctum"
MIDI_ID="NoctumMini"

PLATFORM=zero2
if [ -f /etc/noctum-env ]; then
	# shellcheck disable=SC1091
	. /etc/noctum-env
	PLATFORM="${NOCTUM_PLATFORM:-zero2}"
fi

case "${PLATFORM}" in
rpi3)
	echo "configure-gadget: skipped on ${PLATFORM} (no USB OTG gadget)"
	exit 0
	;;
esac

SERIAL="$(sed -n 's/^Serial[ \t]*:[[:space:]]*//p' /proc/cpuinfo | head -n1 | tr -cd '0-9a-fA-F')"
if [ "${#SERIAL}" -lt 6 ] && [ -r /proc/device-tree/serial-number ]; then
	# Mainline arm64 has no Serial line in cpuinfo; U-Boot puts it in the DT.
	SERIAL="$(tr -cd '0-9a-fA-F' < /proc/device-tree/serial-number)"
fi
if [ "${#SERIAL}" -lt 6 ]; then
	SERIAL="0000000000000000"
fi
SUFFIX="$(printf '%s' "${SERIAL}" | tail -c 6)"
MAC1="$(printf '%s' "${SUFFIX}" | cut -c1-2)"
MAC2="$(printf '%s' "${SUFFIX}" | cut -c3-4)"
MAC3="$(printf '%s' "${SUFFIX}" | cut -c5-6)"

modprobe libcomposite 2>/dev/null || true
modprobe usb_f_midi 2>/dev/null || true
modprobe usb_f_uac2 2>/dev/null || true
modprobe usb_f_ecm 2>/dev/null || true

if ! grep -q ' /sys/kernel/config ' /proc/mounts 2>/dev/null; then
	mount -t configfs none /sys/kernel/config
fi

if [ ! -d /sys/kernel/config/usb_gadget ]; then
	echo "configure-gadget: usb_gadget ConfigFS missing" >&2
	exit 1
fi

if [ -d "${CFG}" ]; then
	echo "" > "${CFG}/UDC" 2>/dev/null || true
	if [ -d "${CFG}/configs/c.1" ]; then
		for link in "${CFG}/configs/c.1/"*; do
			[ -e "${link}" ] || [ -L "${link}" ] || continue
			case "${link}" in
			*/strings) continue ;;
			esac
			rm -f "${link}" 2>/dev/null || true
		done
		rmdir "${CFG}/configs/c.1/strings/"* 2>/dev/null || true
		rmdir "${CFG}/configs/c.1/strings" 2>/dev/null || true
		rmdir "${CFG}/configs/c.1" 2>/dev/null || true
		rmdir "${CFG}/configs" 2>/dev/null || true
	fi
	if [ -d "${CFG}/functions" ]; then
		for func in "${CFG}/functions/"*; do
			[ -d "${func}" ] || continue
			rmdir "${func}" 2>/dev/null || true
		done
		rmdir "${CFG}/functions" 2>/dev/null || true
	fi
	rmdir "${CFG}/strings/"* 2>/dev/null || true
	rmdir "${CFG}/strings" 2>/dev/null || true
	rmdir "${CFG}" 2>/dev/null || true
fi

mkdir -p "${CFG}"
cd "${CFG}"

echo 0x1d50 > idVendor
echo 0x6090 > idProduct
echo 0x0100 > bcdDevice
echo 0x0200 > bcdUSB

mkdir -p strings/0x409
printf '%s' "${SERIAL}" > strings/0x409/serialnumber
printf '%s' "${MANUFACTURER}" > strings/0x409/manufacturer
printf '%s' "${PRODUCT}" > strings/0x409/product

mkdir -p configs/c.1/strings/0x409
printf '%s' "${PRODUCT}" > configs/c.1/strings/0x409/configuration
echo 250 > configs/c.1/MaxPower

mkdir -p functions/midi.0
printf '%s' "${MIDI_ID}" > functions/midi.0/id
echo 1 > functions/midi.0/in_ports
echo 1 > functions/midi.0/out_ports

mkdir -p functions/uac2.0
printf '%s' "${PRODUCT}" > functions/uac2.0/function_name
# ALSA Playback on gadget → USB-IN → host capture (synth output = 2 inputs on Mac)
echo 0 > functions/uac2.0/c_chmask
echo 0x3 > functions/uac2.0/p_chmask
echo 48000 > functions/uac2.0/p_srate
echo 3 > functions/uac2.0/p_ssize
case "${PLATFORM}" in
opizero2w)
	# H618 MUSB has 4 IN endpoints; MIDI, audio and Ethernet use all of them,
	# so leave out the UAC2 mute/volume controls and their interrupt endpoint.
	echo 0 > functions/uac2.0/p_mute_present
	echo 0 > functions/uac2.0/p_volume_present
	;;
esac

ln -s functions/midi.0 configs/c.1/
ln -s functions/uac2.0 configs/c.1/

if [ "${ENV}" = "dev" ]; then
	mkdir -p functions/ecm.0
	echo "02:11:22:${MAC1}:${MAC2}:${MAC3}" > functions/ecm.0/host_addr
	echo "02:22:33:${MAC1}:${MAC2}:${MAC3}" > functions/ecm.0/dev_addr
	ln -s functions/ecm.0 configs/c.1/
fi

UDC=""
i=0
while [ "$i" -lt 50 ]; do
	for candidate in /sys/class/udc/*; do
		if [ -e "${candidate}" ]; then
			UDC="$(basename "${candidate}")"
			break
		fi
	done
	if [ -n "${UDC}" ]; then
		break
	fi
	i=$((i + 1))
	sleep 0.1
done

if [ -z "${UDC}" ]; then
	echo "configure-gadget: no UDC found in /sys/class/udc" >&2
	exit 1
fi

echo "${UDC}" > UDC

i=0
while [ "$i" -lt 50 ]; do
	BOUND="$(cat UDC 2>/dev/null || true)"
	if [ "${BOUND}" = "${UDC}" ]; then
		echo "configure-gadget: bound to ${UDC} (${PRODUCT})"
		exit 0
	fi
	i=$((i + 1))
	sleep 0.1
done

echo "configure-gadget: failed to bind UDC ${UDC}" >&2
exit 1
