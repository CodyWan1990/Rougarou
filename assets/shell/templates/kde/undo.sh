#!/usr/bin/env bash
set -euo pipefail

schemes="${XDG_DATA_HOME:-$HOME/.local/share}/color-schemes"
if [ -f "$schemes/rougarou.before" ] && command -v plasma-apply-colorscheme >/dev/null; then
    name="$(cat "$schemes/rougarou.before")"
    plasma-apply-colorscheme "${name:-BreezeLight}" >/dev/null 2>&1 || true
fi
rm -f -- "$schemes/rougarou.colors" "$schemes/rougarou.before"
