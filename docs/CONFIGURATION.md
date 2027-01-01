# Configuring Rougarou

[Back to the README](../README.md) · [Using Rougarou](USING.md) · [Development](DEVELOPMENT.md)

You can change nearly everything in the Settings window. This page is for people who edit files, or want to know which file a change went to. [EXAMPLE.toml](../EXAMPLE.toml) lists every compositor option with its default.

- [Where settings live](#where-settings-live)
- [Drop-in files](#drop-in-files)
- [Monitors](#monitors)
- [Shortcuts file](#shortcuts-file)
- [Settings pages by name](#settings-pages-by-name)
- [Hooks](#hooks)
- [Clipboard access](#clipboard-access)
- [Checking your configuration](#checking-your-configuration)
- [Coming from paw2](#coming-from-paw2)

## Where settings live

| What | Where |
| --- | --- |
| Compositor | `~/.config/rougarou/config.toml` and `config.d/` |
| Shell | `~/.config/rougarou/shell/` |
| Saved changes and history | `~/.local/state/rougarou/` |

Shell changes go to `$XDG_STATE_HOME/rougarou/settings.toml` (normally under `~/.local/state`). Compositor edits write the affected configuration groups to `$XDG_CONFIG_HOME/rougarou/config.d/shell.toml`. These generated files can override earlier settings in the same groups. They preserve unrelated values but rewrite formatting and comments. Keep a backup before using your daily profile.

The compositor retains its existing configuration and drop-ins. The shell reads sorted TOML files under the shell config directory and applies state overrides last. It watches for edits and keeps the last working settings on parse failure.

**Many settings are saved but have no effect yet.** Settings marks them "Not active yet", also in the options of bar widgets. **Interface scale** applies to the Settings window only.

## Drop-in files

Files in `~/.config/rougarou/config.d/*.toml` apply over `config.toml` in filename order, **one whole section at a time**. A drop-in that names `[appearance]` replaces all of `[appearance]`; options it leaves out go back to their defaults, not to the values in `config.toml`. Lists are replaced too, never added to.

A nested table counts as its parent section. A drop-in with only this in it therefore takes over all of `[bindings]`:

```toml
[bindings.workspace]
next = ["Super+Page_Down"]
```

The other shortcuts in `config.toml` stop applying, and only the built-in ones remain. To add a few shortcuts, put them in `config.toml` or use the Settings window.

## Monitors

Monitors are found automatically and placed from left to right. Add an entry only to fix something about one of them, or use Settings › Displays:

```toml
[[monitors]]
connector = "DP-1"
focus_at_startup = true
resolution = [2560, 1440]
refresh = 120.0
position = [0, 0]
scale = 1.0
transform = "normal"
vrr = "automatic"
# Shows what another monitor shows, with black bars where the shapes differ.
# mirror = "DP-2"
# color_profile = "/home/me/.local/share/icc/monitor.icc"
```

Each connector may appear once, only one monitor may take the startup focus, and the scale must be positive. `EXAMPLE.toml` lists the values for `transform` and `vrr`. Position, VRR and startup focus need a restart of the session. Settings calls `focus_at_startup` **Primary monitor** and shows that monitor in its previews, unless you pick another above the picture.

## Window rules

`[window_rules]` says where the windows of an app open: `firefox = "2"`, `mpv = "DP-2 fullscreen"`. `EXAMPLE.toml` lists every word. `[session] restore_apps = true` starts the apps of the last session again.

## Shortcuts file

Saving validates the configuration and rewrites the bindings section in `$XDG_CONFIG_HOME/rougarou/config.d/keybinds.toml` (normally under `~/.config`). The file owns the complete set of bindings. It does not retain comments or formatting. The base `config.toml` and other drop-ins stay untouched. New app and shell bindings reference the running executable’s absolute path. Reassign them if you move the binary.

## Profiles

A profile is `$XDG_CONFIG_HOME/rougarou/profiles/NAME.toml`. Shell settings are at the top level, the compositor's under `[rougarou.…]`. You can write one by hand, but **Update** and `profile-save` replace the whole file, comments included. A profile that is a symbolic link is written through it, so Stow setups keep working.

Using one works like this:

- Shell settings go to `settings.toml`, the keys to `config.d/keybinds.toml`, and the other compositor sections to `config.d/shell.toml`. All of it is checked first, the way your own files are, and a profile that fails changes nothing. As in your own files, some mistakes inside a widget, such as a click that is not text, are not noticed.
- Your own files are never edited. What a profile does not mention goes back to what they say, or to the default.
- A section it wrote wins over the same one in `config.toml`, also when you edit that later. To go back to `config.toml`, delete the section from `config.d/shell.toml`, or delete `config.d/keybinds.toml` for the keys.
- `bindings`, `window_rules`, `scratchpads`, `autostart` and `session` are replaced whole.
- Looks, monitors, the location, `[security]`, `[backend]`, the lock screen's empty password and reading the clipboard from commands are never saved, and are ignored if a profile has them. Widgets you made stay, also if the profile doesn't know them.

## Settings pages by name

Pages open by name: `appearance` (also `themes`, and `wallpaper` or `templates` for those tabs of it), `effects`, `bar`, `dock`, `desktop`, `launcher`, `panels`, `rougarou`, `scratchpads`, `rougarou-displays`, `rougarou-shortcuts` (also `shortcuts`), `notifications`, `power`, `security`, `screenshot`, `calendar`, `services` (audio and media), `system` (the clock, formats, users, printers and updates), `monitoring` and `profiles`. Names of sections such as `control-center`, `osd`, `location` and `hooks` open the page they are on. `settings-open-widget [bar] <widget>` opens the settings of one bar widget, for example `settings-open-widget clock`. The commands `settings-toggle` and `settings-close` apply to this window. The `status` response reports its presence in `settings` and the active quick panel in `panel`.

## Themes and looks

The page [Themes & Wallpaper](USING.md#themes-and-wallpaper) writes these for you.

```toml
[theme]
source = "builtin"             # builtin, custom (your own) or wallpaper
builtin = "Nord"
custom_palette = "My theme"    # a file in ~/.config/rougarou/shell/palettes/, without .json
wallpaper_scheme = "balanced"  # balanced, vivid or muted
wallpaper_monitor = "DP-1"     # whose picture gives the colors; leave it out for the main one
mode = "dark"                  # dark, light or auto
apps = ["kitty", "gtk"]        # apps that get the colors; rougarou theme --list-templates lists them
focus_ring_color = ""          # a role such as "primary", or "#rrggbb"; empty follows the theme, or config.toml if it sets one
sync_color_scheme = false      # tell GTK apps and browsers about dark and light
```

Saved looks are in `~/.local/state/rougarou/themes.json`. `rougarou msg theme-apply NAME`, `color-scheme-set builtin|custom|wallpaper NAME` and `wallpaper-set PATH` change the look from a script, and are saved like a click on the page.

`[theme.templates]` from paw2-shell is ignored, so an update never starts to change your apps.

Kitty, Starship and WezTerm get a config of Rougarou's own: `kitty/`, `starship.toml` and `wezterm.lua` in `~/.config/rougarou/`. They are made from yours and are overwritten, so don't edit them. Yours are found through `KITTY_CONFIG_DIRECTORY`, `STARSHIP_CONFIG` and `WEZTERM_CONFIG_FILE` if the session has them, and otherwise in `~/.config`. For WezTerm, `~/.wezterm.lua` comes first, as it does for WezTerm itself. Rougarou points these variables at its own files for the programs it launches. If your shell sets one of them itself, that wins and the app keeps your own colors.

## Hooks

Hooks (Settings › Monitoring & Hooks) run your commands when something happens, each for at most 10 seconds. What happened is in variables: `ROUGAROU_WALLPAPER_PATH` and `ROUGAROU_WALLPAPER_CONNECTOR`, `ROUGAROU_THEME_MODE`, `ROUGAROU_POWER_PROFILE` (both also with `_PREVIOUS`), `ROUGAROU_BATTERY_STATE` and `ROUGAROU_BATTERY_PERCENT`.

## Clipboard access

Clipboard history works without setup: the compositor gives the shell process it starts access to the clipboard. Other programs still need a root-installed build and an entry under `[security] clipboard_clients`; keep that list as short as it is. History stays in memory, ends with the shell, and skips entries marked by password managers.

`rougarou msg clipboard-text` prints the text that was copied last. It is off, because any program you run could use it. Turn it on with `[shell] clipboard_read_command = true` if a script of yours needs it.

## Checking your configuration

Use `rougarou config validate [PATH]` for TOML syntax and the supported subset of settings. Unknown legacy keys remain untouched. Use `rougarou config export merged` for combined values or `full` to include supported defaults. Generate completions with `rougarou completions bash`, `fish` or `zsh`.

Night light is in Settings › Displays. Settings › Calendar & Location takes sunrise and sunset by hand, or calculates them from coordinates, for night light and automatic color mode. Gamma control depends on backend support.

## Coming from paw2

The first start copies the settings of paw2 and paw2-shell into these folders and changes the names of commands, widgets and pages in the copies. The originals are only read. A folder that already exists is left alone; delete it to import again. Clipboard and notification history stay behind. From then on, changes in one desktop do not reach the other.

Programs find the control socket in `ROUGAROU_SOCKET`, and also in `PAW2_SOCKET`. App themes are written as `rougarou` files next to those of paw2-shell.
