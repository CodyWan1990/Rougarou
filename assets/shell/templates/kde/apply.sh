#!/usr/bin/env bash
set -euo pipefail

if ! command -v plasma-apply-colorscheme >/dev/null; then
    echo "Warning: Choose the colors “Rougarou” in KDE's System Settings once." >&2
    exit 0
fi

# What was on before goes next to the theme file, for undo.sh.
before="${XDG_DATA_HOME:-$HOME/.local/share}/color-schemes/rougarou.before"
if [ ! -f "$before" ]; then
    { kreadconfig6 --file kdeglobals --group General --key ColorScheme 2>/dev/null || true; } >"$before"
fi

# Plasma ignores a scheme that is already on, even if its colors changed.
plasma-apply-colorscheme BreezeLight >/dev/null 2>&1 || true
plasma-apply-colorscheme rougarou >/dev/null
