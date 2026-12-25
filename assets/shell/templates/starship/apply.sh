#!/usr/bin/env bash
set -euo pipefail

palette_file="${XDG_CACHE_HOME:-$HOME/.cache}/rougarou/starship-palette.toml"
marker_begin="# >>> ROUGAROU STARSHIP PALETTE >>>"
marker_end="# <<< ROUGAROU STARSHIP PALETTE <<<"

# Starship can't load one config from another, so Rougarou keeps a copy with the colors.
theirs="${STARSHIP_CONFIG:-${XDG_CONFIG_HOME:-$HOME/.config}/starship.toml}"
own="${XDG_CONFIG_HOME:-$HOME/.config}/rougarou/starship.toml"

if [ ! -f "$palette_file" ]; then
    echo "Error: Starship palette file not found at $palette_file" >&2
    exit 1
fi

mkdir -p "$(dirname "$own")"

tmp_file="$(mktemp "${own}.tmp.XXXXXX")"
cleanup() {
    rm -f "$tmp_file"
}
trap cleanup EXIT

# Build the desired starship.toml into a temp file (never sed -i the live path).
if [ ! -f "$theirs" ]; then
    {
        echo 'palette = "rougarou"'
        echo ""
        echo "$marker_begin"
        cat "$palette_file"
        echo "$marker_end"
    } >"$tmp_file"
else
    # Strip the previous rougarou palette block and any palette= line, keep the rest.
    body_file="$(mktemp "${own}.body.XXXXXX")"
    cleanup_body() {
        rm -f "$tmp_file" "$body_file"
    }
    trap cleanup_body EXIT

    awk -v begin="$marker_begin" -v end="$marker_end" '
        $0 == begin { in_block = 1; next }
        in_block {
            if ($0 == end) {
                in_block = 0
            }
            next
        }
        /^palette[[:space:]]*=/ { next }
        { print }
    ' "$theirs" >"$body_file"

    # Drop trailing blank lines so the leading newline below does not accumulate.
    sed -i -e :a -e '/^\n*$/{$d;N;ba}' "$body_file"

    {
        echo "# Made by Rougarou for the terminals it opens. Edit $theirs instead."
        if grep -qE '^"\$schema"' "$body_file"; then
            awk '
                /^"\$schema"/ {
                    print
                    if (!inserted) {
                        print "palette = \"rougarou\""
                        inserted = 1
                    }
                    next
                }
                { print }
            ' "$body_file"
        else
            echo 'palette = "rougarou"'
            cat "$body_file"
        fi
        echo ""
        echo "$marker_begin"
        cat "$palette_file"
        echo "$marker_end"
    } >"$tmp_file"

    rm -f "$body_file"
    trap cleanup EXIT
fi

mv "$tmp_file" "$own"
trap - EXIT
