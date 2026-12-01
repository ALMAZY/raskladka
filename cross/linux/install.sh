#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Installs Raskladka for the current user (no sudo):
#   ~/.local/bin/raskladka, the GNOME Shell extension, autostart entry.
# Usage: ./install.sh [path/to/raskladka]   (default: the binary next to this script,
#        or cross/target/release/raskladka when run from the source tree)
set -euo pipefail
cd "$(dirname "$0")"
BIN="${1:-}"
if [[ -z "$BIN" ]]; then
  for c in ./raskladka ../target/release/raskladka; do
    [[ -x "$c" ]] && BIN="$c" && break
  done
fi
if [[ -z "$BIN" || ! -x "$BIN" ]]; then
  echo "Не найден исполняемый файл raskladka. Соберите: cargo build --release -p raskladka-linux" >&2
  exit 1
fi

mkdir -p ~/.local/bin
install -m 755 "$BIN" ~/.local/bin/raskladka

UUID=raskladka@raskladka.github.io
EXT=~/.local/share/gnome-shell/extensions/$UUID
mkdir -p "$EXT"
cp gnome-extension/$UUID/extension.js gnome-extension/$UUID/metadata.json "$EXT/"
# Enable it now (takes effect at the next login on Wayland).
CUR=$(gsettings get org.gnome.shell enabled-extensions 2>/dev/null || echo "@as []")
if [[ "$CUR" != *"$UUID"* ]]; then
  if [[ "$CUR" == "@as []" || "$CUR" == "[]" ]]; then NEW="['$UUID']"; else NEW="${CUR%]}, '$UUID']"; fi
  gsettings set org.gnome.shell enabled-extensions "$NEW" || true
fi
gnome-extensions enable "$UUID" 2>/dev/null || true

mkdir -p ~/.config/autostart
cat > ~/.config/autostart/raskladka.desktop <<DESKTOP
[Desktop Entry]
Type=Application
Name=Raskladka
Comment=EN/RU keyboard layout switcher
Exec=$HOME/.local/bin/raskladka
X-GNOME-Autostart-enabled=true
NoDisplay=true
DESKTOP

echo "Установлено: ~/.local/bin/raskladka, расширение $UUID, автозапуск."
if ! id -nG | grep -qw input || [[ ! -w /dev/uinput ]]; then
  echo
  echo "Ещё один шаг (один раз, нужен пароль): sudo ./setup-permissions.sh"
fi
echo "Затем выйдите из системы и войдите снова: GNOME на Wayland видит новое расширение только после нового входа."
echo "Проверка после входа: gnome-extensions info $UUID  (State: ACTIVE)"
