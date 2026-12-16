#!/bin/sh
set -eu

TARGET_DIR="${1:?TARGET_DIR required}"
PLATFORM="${2:-zero}"
ENV="${3:-dev}"

RPI_DIR="$(CDPATH= cd -- "$(dirname "$0")/../../../.." && pwd)"
KEY_CACHE="${RPI_DIR}/local/ssh-host-keys"

case "${PLATFORM}" in
	zero) HOSTNAME="noctum-zero" ;;
	zero2) HOSTNAME="noctum-zero2" ;;
	rpi3) HOSTNAME="noctum-rpi3" ;;
	rpi4) HOSTNAME="noctum-rpi4" ;;
	*) HOSTNAME="noctum-${PLATFORM}" ;;
esac

mkdir -p "${TARGET_DIR}/boot" "${TARGET_DIR}/data"

printf '%s\n' "${HOSTNAME}" > "${TARGET_DIR}/etc/hostname"
printf 'NOCTUM_ENV=%s\nNOCTUM_PLATFORM=%s\n' "${ENV}" "${PLATFORM}" \
	> "${TARGET_DIR}/etc/noctum-env"
case "${PLATFORM}" in
	zero|zero2)
		printf '%s\n' 'export NOCTUM_AUDIO_OUTPUT=usb' >> "${TARGET_DIR}/etc/noctum-env"
		;;
	rpi3|rpi4)
		printf '%s\n' 'export NOCTUM_AUDIO_OUTPUT=${NOCTUM_AUDIO_OUTPUT:-onboard}' \
			'export NOCTUM_AUDIO_DEVICE=${NOCTUM_AUDIO_DEVICE:-hw:Headphones,0}' \
			>> "${TARGET_DIR}/etc/noctum-env"
		;;
esac
printf 'Noctum %s (%s)\n' "${PLATFORM}" "${ENV}" > "${TARGET_DIR}/etc/issue"

cat > "${TARGET_DIR}/etc/fstab" << 'EOF'
/dev/root       /               ext4    rw,noatime               0 1
/dev/mmcblk0p1  /boot           vfat    defaults,noatime         0 2
/dev/mmcblk0p3  /data           ext4    defaults,noatime         0 2
proc            /proc           proc    defaults                 0 0
devtmpfs        /dev            devtmpfs defaults,size=50%       0 0
devpts          /dev/pts        devpts  defaults,gid=5,mode=620  0 0
tmpfs           /tmp            tmpfs   defaults,nosuid,nodev    0 0
tmpfs           /run            tmpfs   mode=0755,nosuid,nodev   0 0
sysfs           /sys            sysfs   defaults                 0 0
EOF

if [ -e "${TARGET_DIR}/etc/inittab" ]; then
	grep -qE '^tty1::' "${TARGET_DIR}/etc/inittab" || \
		sed -i '/GENERIC_SERIAL/a\
tty1::respawn:/sbin/getty -L  tty1 0 vt100 # HDMI console' "${TARGET_DIR}/etc/inittab"
fi

chmod 755 "${TARGET_DIR}/usr/sbin/configure-gadget.sh" 2>/dev/null || true
chmod 755 "${TARGET_DIR}/etc/init.d/"S* 2>/dev/null || true
if [ -d "${TARGET_DIR}/root/.ssh" ]; then
	chmod 700 "${TARGET_DIR}/root/.ssh"
	chmod 600 "${TARGET_DIR}/root/.ssh/authorized_keys" 2>/dev/null || true
fi

if [ "${ENV}" = "dev" ]; then
	if [ ! -f "${KEY_CACHE}/ssh_host_ed25519_key" ]; then
		echo "post-build: missing SSH host keys in ${KEY_CACHE}" >&2
		echo "post-build: run scripts/ensure-ssh-host-keys.sh before building" >&2
		exit 1
	fi
	mkdir -p "${TARGET_DIR}/etc/ssh"
	cp -a "${KEY_CACHE}/ssh_host_"*_key "${KEY_CACHE}/ssh_host_"*_key.pub \
		"${TARGET_DIR}/etc/ssh/"
	chmod 600 "${TARGET_DIR}/etc/ssh"/ssh_host_*_key
	chmod 644 "${TARGET_DIR}/etc/ssh"/ssh_host_*_key.pub

	if [ -x "${TARGET_DIR}/bin/zsh" ] || [ -x "${TARGET_DIR}/usr/bin/zsh" ]; then
		if [ -f "${TARGET_DIR}/etc/passwd" ]; then
			sed -i 's|^\(root:[^:]*:[^:]*:[^:]*:[^:]*:[^:]*:\).*|\1/bin/zsh|' \
				"${TARGET_DIR}/etc/passwd"
		fi
		if [ -f "${TARGET_DIR}/etc/shells" ]; then
			grep -qx '/bin/zsh' "${TARGET_DIR}/etc/shells" || \
				echo '/bin/zsh' >> "${TARGET_DIR}/etc/shells"
		else
			printf '/bin/sh\n/bin/zsh\n' > "${TARGET_DIR}/etc/shells"
		fi
	fi
fi
