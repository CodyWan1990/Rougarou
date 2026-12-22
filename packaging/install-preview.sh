#!/bin/sh
set -eu
root=${1:?expected package staging directory}
bin="$root/usr/lib/paw2-de-preview"
data="$root/usr/share/paw2-de-preview"
install -Dm755 target/release/paw-MAX "$bin/paw-MAX"
ln -s paw-MAX "$bin/paw2"
ln -s paw-MAX "$bin/paw2-shell"
install -d "$data" "$root/usr/bin"
ln -s ../lib/paw2-de-preview/paw-MAX "$root/usr/bin/paw-MAX"
ln -s paw-MAX "$root/usr/bin/paw2-preview"
cp -R assets/shell/. "$data/"
install -Dm644 assets/shell/paw2.svg "$root/usr/share/icons/hicolor/scalable/apps/paw2-preview.svg"
install -Dm644 README.md "$root/usr/share/doc/paw2-de-preview/README.md"
install -Dm644 EXAMPLE.toml "$root/usr/share/doc/paw2-de-preview/EXAMPLE.toml"
install -Dm644 LICENSE "$root/usr/share/licenses/paw2-de-preview/LICENSE"
cp -R LICENSES THIRD_PARTY_LICENSES.html docs/SHELL-CREDITS.md "$root/usr/share/licenses/paw2-de-preview/"
