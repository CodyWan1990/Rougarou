#!/usr/bin/env bash
set -euo pipefail

config_dir="${XDG_CONFIG_HOME:-$HOME/.config}/alacritty"
config_file="$config_dir/alacritty.toml"
theme_file="$config_dir/themes/rougarou.toml"

if [ -f "$config_file" ]; then
    tmp_file="$(mktemp "${config_file}.tmp.XXXXXX")"
    trap 'rm -f "$tmp_file"' EXIT
    # Only its own entry goes: others may be in the same list. What held nothing else goes with it.
    sed -Ez -e 's#(^|\n)\[general\]\nimport = \["[^"]*rougarou\.toml"\]\n\n#\1#' \
        -e 's#(^|\n)import = \["[^"]*rougarou\.toml"\]\n#\1#' \
        -e 's#,?\s*"[^"]*rougarou\.toml"##' "$config_file" >"$tmp_file"
    if ! cmp -s "$config_file" "$tmp_file"; then
        cat "$tmp_file" >"$config_file"
    fi
fi

rm -f -- "$theme_file"
