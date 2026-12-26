#!/usr/bin/env bash
set -euo pipefail

config_dir="${XDG_CONFIG_HOME:-$HOME/.config}"
config_file="$config_dir/foot/foot.ini"

# foot expands ~ in include paths; keep it tilde'd so the path stays portable.
if [[ "$config_dir" == "$HOME"/* ]]; then
    include_dir="~/${config_dir#"$HOME"/}"
else
    include_dir="$config_dir"
fi
include_line="include=$include_dir/foot/themes/rougarou"

mkdir -p "$(dirname "$config_file")"

write_if_changed() {
    local target="$1" tmp="$2"
    if [ ! -e "$target" ] && [ ! -L "$target" ]; then
        mv "$tmp" "$target"
        return
    fi
    if ! cmp -s "$target" "$tmp"; then
        cat "$tmp" >"$target"
    fi
    rm -f "$tmp"
}

# foot loads only the first foot.ini it finds, so a new user file would hide one in XDG_CONFIG_DIRS.
find_system_config() {
    local dir dirs
    IFS=: read -ra dirs <<<"${XDG_CONFIG_DIRS:-/etc/xdg}"
    for dir in "${dirs[@]}"; do
        if [ -n "$dir" ] && [ -f "$dir/foot/foot.ini" ]; then
            printf '%s\n' "$dir/foot/foot.ini"
            return 0
        fi
    done
    return 1
}

if [ ! -f "$config_file" ]; then
    if system_config="$(find_system_config)"; then
        echo "Warning: not creating $config_file because it would hide $system_config; add '$include_line' under [main] in your foot config to apply the rougarou theme" >&2
        exit 0
    fi
    cat >"$config_file" <<EOF
[main]
$include_line
EOF
elif ! grep -q 'include.*rougarou' "$config_file"; then
    tmp_file="$(mktemp "${config_file}.tmp.XXXXXX")"
    trap 'rm -f "$tmp_file"' EXIT

    # After the user's own includes, so that these colors win and theirs stay for when it is turned off.
    # Lines above the first section belong to [main].
    awk -v line="$include_line" '
        NR == FNR {
            if (/^[[:space:]]*\[/) { main = /^[[:space:]]*\[main\]/; if (main && !at) at = FNR }
            else if ((main || !seen) && /^[[:space:]]*include[[:space:]]*=/) at = FNR
            if (/^[[:space:]]*\[/) seen = 1
            next
        }
        FNR == 1 && !at { print "[main]\n" line "\n" }
        { print }
        FNR == at { print line }
    ' "$config_file" "$config_file" >"$tmp_file"
    # An empty file has no line to go by.
    [ -s "$tmp_file" ] || printf '[main]\n%s\n' "$include_line" >"$tmp_file"

    trap - EXIT
    write_if_changed "$config_file" "$tmp_file"
fi
