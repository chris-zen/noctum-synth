################################################################################
#
# orangepi-firmware — UWE5622 Wi-Fi firmware for the Orange Pi Zero 2W
#
################################################################################

ORANGEPI_FIRMWARE_VERSION = dc163b0ed2e0272d9ee31977a0e0a04884f0ae61
ORANGEPI_FIRMWARE_SITE = $(call github,orangepi-xunlong,firmware,$(ORANGEPI_FIRMWARE_VERSION))
# Vendor blobs; the repository states no licence.
ORANGEPI_FIRMWARE_LICENSE = Proprietary
ORANGEPI_FIRMWARE_REDISTRIBUTE = NO

# The driver reads these from /lib/firmware.
ORANGEPI_FIRMWARE_FILES = wcnmodem.bin wifi_2355b001_1ant.ini

define ORANGEPI_FIRMWARE_INSTALL_TARGET_CMDS
	$(foreach f,$(ORANGEPI_FIRMWARE_FILES),\
		$(INSTALL) -D -m 0644 $(@D)/$(f) $(TARGET_DIR)/lib/firmware/$(f)
	)
endef

$(eval $(generic-package))
