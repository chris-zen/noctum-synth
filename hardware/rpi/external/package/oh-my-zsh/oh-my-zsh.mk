################################################################################
#
# oh-my-zsh — trimmed framework for Noctum Mini dev images
#
################################################################################

OH_MY_ZSH_VERSION = 3eb5d364df1ca4b7f04140a0016a8699e129d4d4
OH_MY_ZSH_SITE = https://github.com/ohmyzsh/ohmyzsh/archive
OH_MY_ZSH_SOURCE = $(OH_MY_ZSH_VERSION).tar.gz
OH_MY_ZSH_LICENSE = MIT
OH_MY_ZSH_LICENSE_FILES = LICENSE.txt
OH_MY_ZSH_DEPENDENCIES = zsh

define OH_MY_ZSH_INSTALL_TARGET_CMDS
	$(INSTALL) -d -m 0755 $(TARGET_DIR)/usr/share/oh-my-zsh
	$(INSTALL) -d -m 0755 $(TARGET_DIR)/usr/share/oh-my-zsh/lib
	$(INSTALL) -d -m 0755 $(TARGET_DIR)/usr/share/oh-my-zsh/tools
	$(INSTALL) -d -m 0755 $(TARGET_DIR)/usr/share/oh-my-zsh/themes
	$(INSTALL) -d -m 0755 $(TARGET_DIR)/usr/share/oh-my-zsh/custom/plugins
	$(INSTALL) -d -m 0755 $(TARGET_DIR)/usr/share/oh-my-zsh/custom/themes
	$(INSTALL) -d -m 0755 $(TARGET_DIR)/usr/share/oh-my-zsh/plugins
	$(INSTALL) -m 0644 $(@D)/oh-my-zsh.sh $(TARGET_DIR)/usr/share/oh-my-zsh/oh-my-zsh.sh
	$(INSTALL) -m 0644 $(@D)/LICENSE.txt $(TARGET_DIR)/usr/share/oh-my-zsh/LICENSE.txt
	cp -a $(@D)/lib/. $(TARGET_DIR)/usr/share/oh-my-zsh/lib/
	cp -a $(@D)/tools/. $(TARGET_DIR)/usr/share/oh-my-zsh/tools/
	$(INSTALL) -m 0644 $(@D)/themes/risto.zsh-theme \
		$(TARGET_DIR)/usr/share/oh-my-zsh/themes/risto.zsh-theme
endef

$(eval $(generic-package))
