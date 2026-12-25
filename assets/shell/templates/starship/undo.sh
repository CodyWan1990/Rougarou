#!/usr/bin/env bash
set -euo pipefail

palette_file="${XDG_CACHE_HOME:-$HOME/.cache}/rougarou/starship-palette.toml"
marker_begin="# >>> ROUGAROU STARSHIP PALETTE >>>"
marker_end="# <<< ROUGAROU STARSHIP PALETTE <<<"

own="${XDG_CONFIG_HOME:-$HOME/.config}/rougarou/starship.toml"

# Older versions put the palette into the user's own file.
config_file="${STARSHIP_CONFIG:-${XDG_CONFIG_HOME:-$HOME/.config}/starship.toml}"
if [ -f "$config_file" ] && grep -qF -e "$marker_begin" -e 'palette = "rougarou"' "$config_file"; then
    tmp_file="$(mktemp "${config_file}.tmp.XXXXXX")"
    trap 'rm -f "$tmp_file"' EXIT
    awk -v begin="$marker_begin" -v end="$marker_end" '
        $0 == begin { in_block = 1; next }
        in_block && $0 == end { in_block = 0; next }
        in_block { next }
        /^[[:space:]]*palette[[:space:]]*=[[:space:]]*"rougarou"/ { next }
        { print }
    ' "$config_file" >"$tmp_file"
    if ! cmp -s "$config_file" "$tmp_file"; then
        cat "$tmp_file" >"$config_file"
    fi
fi

rm -f -- "$palette_file"

# Shells that are still open look there, so from now on they find the user's.
if [ -f "$own" ] && [ ! -L "$own" ]; then
    rm -f -- "$own"
    ln -s "$config_file" "$own"
fi
