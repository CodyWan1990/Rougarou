#!/usr/bin/env bash
set -euo pipefail

theirs="${KITTY_CONFIG_DIRECTORY:-${XDG_CONFIG_HOME:-$HOME/.config}/kitty}"
own="${XDG_CONFIG_HOME:-$HOME/.config}/rougarou/kitty"
changed=0

# What is still open looks there until it closes, so from now on it finds the user's.
if [ -d "$own" ] && [ ! -L "$own" ]; then
    find "$own" -maxdepth 1 -type l -delete
    rm -f -- "$own/kitty.conf" "$own/rougarou.conf"
    if rmdir "$own" 2>/dev/null; then ln -s "$theirs" "$own"; fi
    changed=1
fi

# Older versions put a line into the user's own kitty.conf.
config_dir="${XDG_CONFIG_HOME:-$HOME/.config}/kitty"
config_file="$config_dir/kitty.conf"
theme_file="$config_dir/themes/rougarou.conf"

if [ -f "$config_file" ] && grep -qE '^[[:space:]]*include[[:space:]]+themes/rougarou\.conf[[:space:]]*$' "$config_file"; then
    tmp_file="$(mktemp "${config_file}.tmp.XXXXXX")"
    trap 'rm -f "$tmp_file"' EXIT
    awk '!/^[[:space:]]*include[[:space:]]+themes\/rougarou\.conf[[:space:]]*$/' "$config_file" >"$tmp_file"
    if ! cmp -s "$config_file" "$tmp_file"; then
        cat "$tmp_file" >"$config_file"
        changed=1
    fi
fi

if [ -e "$theme_file" ] || [ -L "$theme_file" ]; then
    rm -f -- "$theme_file"
    changed=1
fi

# A reload signal delivered to a starting process kills it, so signal only when this
# run actually removed the theme.
if [ "$changed" -eq 1 ]; then
    pkill -USR1 -x kitty >/dev/null 2>&1 || true
fi
