#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# One-time system setup for Raskladka (run with sudo):
#   - load the uinput module now and at every boot
#   - let the "input" group use /dev/uinput (udev rule)
#   - add the user to the "input" group (read keyboards)
# Log out and back in afterwards.
set -euo pipefail
cd "$(dirname "$0")"
if [[ $EUID -ne 0 ]]; then
  echo "Запустите через sudo: sudo $0" >&2
  exit 1
fi
TARGET_USER="${SUDO_USER:-}"
if [[ -z "$TARGET_USER" || "$TARGET_USER" == root ]]; then
  echo "Не понимаю, для какого пользователя: запустите как 'sudo $0' из своей учётной записи." >&2
  exit 1
fi
modprobe uinput
echo uinput > /etc/modules-load.d/raskladka-uinput.conf
install -m 644 70-raskladka-uinput.rules /etc/udev/rules.d/70-raskladka-uinput.rules
udevadm control --reload
udevadm trigger --subsystem-match=misc --sysname-match=uinput || true
usermod -aG input "$TARGET_USER"
echo "Готово. Пользователь $TARGET_USER добавлен в группу input."
echo "Выйдите из системы и войдите снова, чтобы группа заработала."
