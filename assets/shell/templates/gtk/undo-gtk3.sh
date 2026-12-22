#!/usr/bin/env bash
set -euo pipefail

config_dir="${XDG_CONFIG_HOME:-$HOME/.config}/gtk-3.0"
config_file="$config_dir/gtk.css"
theme_file="$config_dir/paw2-shell.css"

if [ -f "$config_file" ]; then
    tmp_file="$(mktemp "${config_file}.tmp.XXXXXX")"
    trap 'rm -f "$tmp_file"' EXIT
    awk '!/^[[:space:]]*@import[[:space:]]+url\("paw2-shell\.css"\);[[:space:]]*$/' "$config_file" >"$tmp_file"
    if ! cmp -s "$config_file" "$tmp_file"; then
        cat "$tmp_file" >"$config_file"
    fi
fi

rm -f -- "$theme_file"

# Theme shims from apply.sh: only remove files that carry its marker.
data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
for name in adw-gtk3 adw-gtk3-dark; do
    shim_dir="$data_home/themes/$name/gtk-3.0"
    for file in gtk.css gtk-dark.css; do
        if [ -f "$shim_dir/$file" ] && grep -q 'paw2-shell gtk3 shim' "$shim_dir/$file"; then
            rm -f -- "$shim_dir/$file"
        fi
    done
    rmdir --ignore-fail-on-non-empty -- "$shim_dir" "$data_home/themes/$name" 2>/dev/null || true
done
