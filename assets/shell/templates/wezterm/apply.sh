#!/usr/bin/env bash
set -euo pipefail

# WezTerm windows of Rougarou read this file. It runs the user's config, then sets the colors.
theirs="${WEZTERM_CONFIG_FILE:-${XDG_CONFIG_HOME:-$HOME/.config}/wezterm/wezterm.lua}"
own="${XDG_CONFIG_HOME:-$HOME/.config}/rougarou/wezterm.lua"
colors="${XDG_CACHE_HOME:-$HOME/.cache}/rougarou/wezterm"

quote() { local s="${1//\\/\\\\}"; printf '"%s"' "${s//\"/\\\"}"; }

mkdir -p "$(dirname "$own")"
# Written in place: WezTerm watches the file, and loads it again for new colors.
cat >"$own" <<LUA
-- Made by Rougarou for the windows it opens. Edit your own config instead.
local theirs = $(quote "$theirs")
local colors = $(quote "$colors")
LUA
cat >>"$own" <<'LUA'
local wezterm = require("wezterm")
wezterm.add_to_config_reload_watch_list(theirs)

local config
local file = io.open(theirs)
if file then
    file:close()
    -- What the config expects to find when it is loaded by itself.
    wezterm.config_file, wezterm.config_dir = theirs, theirs:match("^(.*)/")
    -- Not dofile or require: a config may wait for a program it runs.
    config = assert(loadfile(theirs))()
else
    config = wezterm.config_builder()
end

local dirs = { colors }
for _, dir in ipairs(config.color_scheme_dirs or {}) do
    table.insert(dirs, dir)
end
config.color_scheme_dirs = dirs
config.color_scheme = "rougarou"
return config
LUA
