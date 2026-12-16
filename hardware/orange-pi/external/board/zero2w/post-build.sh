#!/bin/sh
set -eu
target_dir="${1:?target rootfs required}"

# Select the H618 DAC even when ALSA enumerates a software loopback card first.
printf '%s\n' 'export NOCTUM_AUDIO_OUTPUT=${NOCTUM_AUDIO_OUTPUT:-onboard}' \
	'export NOCTUM_AUDIO_DEVICE="${NOCTUM_AUDIO_DEVICE:-hw:audiocodec,0}"' \
	>> "$target_dir/etc/noctum-env"

# The setup service runs DNS only for the lifetime of the setup hotspot.
rm -f "$target_dir/etc/init.d/S80dnsmasq"

if [ "${3:-}" = dev ]; then
	printf '\nListenAddress 192.168.42.1\n' >> "$target_dir/etc/ssh/sshd_config"
	install -m 755 "$(dirname "$0")/sshd-usb" "$target_dir/etc/init.d/S50sshd"
fi
