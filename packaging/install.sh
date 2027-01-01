#!/bin/sh
set -eu
root=${1:?expected package staging directory}
share="$root/usr/share"
binary=${2:-target/release/rougarou}
install -Dm755 "$binary" "$root/usr/bin/rougarou"
install -d "$share/rougarou" "$share/licenses/rougarou"
cp -R assets/shell/. "$share/rougarou/"
install -Dm644 packaging/rougarou.desktop "$share/wayland-sessions/rougarou.desktop"
install -Dm644 packaging/rougarou-portals.conf "$share/xdg-desktop-portal/rougarou-portals.conf"
install -Dm644 packaging/rougarou-portal-wlr.conf "$root/etc/xdg/xdg-desktop-portal-wlr/Rougarou"
install -Dm644 packaging/rougarou-session.target "$root/usr/lib/systemd/user/rougarou-session.target"
install -Dm644 packaging/rougarou-512.png "$share/icons/hicolor/512x512/apps/rougarou.png"
install -Dm644 assets/shell/rougarou.png "$share/icons/hicolor/128x128/apps/rougarou.png"
install -Dm644 packaging/rougarou-512.png "$share/doc/rougarou/packaging/rougarou-512.png"
cp -R README.md EXAMPLE.toml LICENSE LICENSES THIRD_PARTY_LICENSES.html docs "$share/doc/rougarou/"
cp -R LICENSE LICENSES THIRD_PARTY_LICENSES.html docs/SHELL-CREDITS.md "$share/licenses/rougarou/"
