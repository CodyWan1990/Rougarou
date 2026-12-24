#!/usr/bin/env bash
set -euo pipefail

palette_file="${XDG_CACHE_HOME:-$HOME/.cache}/rougarou/starship-palette.toml"
marker_begin="# >>> ROUGAROU STARSHIP PALETTE >>>"
marker_end="# <<< ROUGAROU STARSHIP PALETTE <<<"

config_file="${STARSHIP_CONFIG:-${XDG_CONFIG_HOME:-$HOME/.config}/starship.toml}"

if [ ! -f "$palette_file" ]; then
    echo "Error: Starship palette file not found at $palette_file" >&2
    exit 1
fi

mkdir -p "$(dirname "$config_file")"

tmp_file="$(mktemp "${config_file}.tmp.XXXXXX")"
cleanup() {
    rm -f "$tmp_file"
}
trap cleanup EXIT

# Build the desired starship.toml into a temp file (never sed -i the live path).
# ! -f covers a missing path and a dangling symlink (write-through creates the target).
if [ ! -f "$config_file" ]; then
    {
        echo 'palette = "rougarou"'
        echo ""
        echo "$marker_begin"
        cat "$palette_file"
        echo "$marker_end"
    } >"$tmp_file"
else
    # Strip the previous rougarou palette block and any palette= line, keep the rest.
    body_file="$(mktemp "${config_file}.body.XXXXXX")"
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
    ' "$config_file" >"$body_file"

    # Drop trailing blank lines so the leading newline below does not accumulate.
    sed -i -e :a -e '/^\n*$/{$d;N;ba}' "$body_file"

    {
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

# Only touch the live path when content actually changes. Write through a symlink
# instead of replacing it with a regular file via mv/sed -i.
if [ ! -e "$config_file" ] && [ ! -L "$config_file" ]; then
    mv "$tmp_file" "$config_file"
    trap - EXIT
elif ! cmp -s "$config_file" "$tmp_file"; then
    cat "$tmp_file" >"$config_file"
fi
