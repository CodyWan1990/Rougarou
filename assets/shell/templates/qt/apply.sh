#!/usr/bin/env bash
set -euo pipefail

# qt5ct/qt6ct reload running apps when their config folder changes, but the colours live one level down in
# colors/, which that watch does not see. Touching each config file makes running Qt apps re-read the palette.
config_home="${XDG_CONFIG_HOME:-$HOME/.config}"
for conf in "$config_home/qt5ct/qt5ct.conf" "$config_home/qt6ct/qt6ct.conf"; do
    [ -f "$conf" ] && touch -- "$conf"
done
exit 0
