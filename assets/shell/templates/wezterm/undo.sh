#!/usr/bin/env bash
set -euo pipefail

theirs="${WEZTERM_CONFIG_FILE:-${XDG_CONFIG_HOME:-$HOME/.config}/wezterm/wezterm.lua}"
own="${XDG_CONFIG_HOME:-$HOME/.config}/rougarou/wezterm.lua"

# Windows that are still open look there until they close, so from now on they find the user's.
if [ -f "$own" ] && [ ! -L "$own" ]; then
    rm -f -- "$own"
    ln -s "$theirs" "$own"
fi
rm -f -- "${XDG_CACHE_HOME:-$HOME/.cache}/rougarou/wezterm/rougarou.toml"

# Older versions put the color scheme into the user's own config.
config_dir="${XDG_CONFIG_HOME:-$HOME/.config}/wezterm"
config_file="$config_dir/wezterm.lua"
theme_file="$config_dir/colors/rougarou.toml"
changed=0

if [ -f "$config_file" ] && grep -qE '^[[:space:]]*config\.color_scheme[[:space:]]*=[[:space:]]*["'"'"']rougarou["'"'"']' "$config_file"; then
    tmp_file="$(mktemp "${config_file}.tmp.XXXXXX")"
    trap 'rm -f "$tmp_file"' EXIT
    awk '!/^[[:space:]]*config\.color_scheme[[:space:]]*=[[:space:]]*["'"'"']rougarou["'"'"']/' "$config_file" >"$tmp_file"
    if ! cmp -s "$config_file" "$tmp_file"; then
        cat "$tmp_file" >"$config_file"
        changed=1
    fi
fi

if [ -e "$theme_file" ] || [ -L "$theme_file" ]; then
    rm -f -- "$theme_file"
    changed=1
fi

if [ "$changed" -eq 1 ] && [ -f "$config_file" ]; then
    touch "$config_file"
fi
