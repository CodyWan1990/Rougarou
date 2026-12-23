#!/bin/sh
set -eu
root=${1:?expected package staging directory}
bin="$root/usr/lib/rougarou-preview"
data="$root/usr/share/rougarou-preview"
install -Dm755 target/release/rougarou "$bin/rougarou"
install -d "$data" "$root/usr/bin"
ln -s ../lib/rougarou-preview/rougarou "$root/usr/bin/rougarou"
ln -s rougarou "$root/usr/bin/rougarou-preview"
cp -R assets/shell/. "$data/"
install -Dm644 assets/shell/rougarou.svg "$root/usr/share/icons/hicolor/scalable/apps/rougarou-preview.svg"
install -Dm644 README.md "$root/usr/share/doc/rougarou-preview/README.md"
install -Dm644 EXAMPLE.toml "$root/usr/share/doc/rougarou-preview/EXAMPLE.toml"
install -Dm644 LICENSE "$root/usr/share/licenses/rougarou-preview/LICENSE"
cp -R LICENSES THIRD_PARTY_LICENSES.html docs/SHELL-CREDITS.md "$root/usr/share/licenses/rougarou-preview/"
