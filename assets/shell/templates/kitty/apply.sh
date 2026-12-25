#!/usr/bin/env bash
set -euo pipefail

# Kitty windows of Rougarou read this folder. It loads the user's kitty.conf, then the colors.
theirs="${KITTY_CONFIG_DIRECTORY:-${XDG_CONFIG_HOME:-$HOME/.config}/kitty}"
own="${XDG_CONFIG_HOME:-$HOME/.config}/rougarou/kitty"

# kitty loads only the first kitty.conf it finds, and one for the whole system is the last it tries.
base="$theirs/kitty.conf"
if [ ! -f "$base" ]; then
    IFS=: read -ra dirs <<<"${XDG_CONFIG_DIRS:-/etc/xdg}"
    for dir in "${dirs[@]}"; do
        if [ -n "$dir" ] && [ -f "$dir/kitty/kitty.conf" ]; then
            base="$dir/kitty/kitty.conf"
            break
        fi
    done
fi

mkdir -p "$own"
# Scripts, sessions and the like, which kitty looks for beside its config.
find "$own" -maxdepth 1 -type l -delete
shopt -s nullglob dotglob
for file in "$theirs"/*; do
    case "${file##*/}" in
        # The colors kitty picks for dark and light by itself would win over these.
        kitty.conf | rougarou.conf | *.auto.conf) ;;
        *) [ -e "$own/${file##*/}" ] || ln -s "$file" "$own/" ;;
    esac
done

{
    echo "# Made by Rougarou for the windows it opens. Edit $theirs/kitty.conf instead."
    if [ -f "$base" ]; then echo "include $base"; fi
    echo "include rougarou.conf"
} >"$own/kitty.conf"

# Reload all running Kitty instances.
pkill -USR1 -x kitty >/dev/null 2>&1 || true
