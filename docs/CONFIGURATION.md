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

**Many settings are saved but have no effect yet.** Settings marks them "Not working yet". The largest groups are online calendars and reminders, app templates, system monitor thresholds and poll intervals, desktop widgets, and palettes taken from the wallpaper or a custom source. The **In-Panel Navigation** keys in Keyboard & Shortcuts have no effect yet either, but carry no mark. **Interface scale** applies to the Settings window only.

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
```

Each connector may appear once, only one monitor may take the startup focus, and the scale must be positive. `EXAMPLE.toml` lists the values for `transform` and `vrr`. Position, VRR and startup focus need a restart of the session.

## Shortcuts file

Saving validates the configuration and rewrites the bindings section in `$XDG_CONFIG_HOME/rougarou/config.d/keybinds.toml` (normally under `~/.config`). The file owns the complete set of bindings. It does not retain comments or formatting. The base `config.toml` and other drop-ins stay untouched. New app and shell bindings reference the running executable’s absolute path. Reassign them if you move the binary.

## Settings pages by name

Pages open by name: `appearance` (also `themes`), `wallpaper` (also `wallpapers`), `effects`, `bar`, `dock`, `desktop`, `launcher`, `panels`, `rougarou`, `rougarou-displays`, `rougarou-shortcuts` (also `shortcuts`), `notifications`, `power`, `security`, `screenshot`, `calendar` and `system`. Names of sections such as `control-center`, `osd`, `templates`, `location`, `services` and `hooks` open the page they are on. `settings-open-widget [bar] <widget>` opens the settings of one bar widget, for example `settings-open-widget clock`. The commands `settings-toggle` and `settings-close` apply to this window. The `status` response reports its presence in `settings` and the active quick panel in `panel`.

## Hooks

Hooks (Settings › System) run your commands when something happens, each for at most 10 seconds. What happened is in variables: `ROUGAROU_WALLPAPER_PATH` and `ROUGAROU_WALLPAPER_CONNECTOR`, `ROUGAROU_THEME_MODE`, `ROUGAROU_POWER_PROFILE` (both also with `_PREVIOUS`), `ROUGAROU_BATTERY_STATE` and `ROUGAROU_BATTERY_PERCENT`.

## Clipboard access

Clipboard history works without setup: the compositor gives the shell process it starts access to the clipboard. Other programs still need a root-installed build and an entry under `[security] clipboard_clients`; keep that list as short as it is. History stays in memory, ends with the shell, and skips entries marked by password managers.

## Checking your configuration

Use `rougarou config validate [PATH]` for TOML syntax and the supported subset of settings. Unknown legacy keys remain untouched. Use `rougarou config export merged` for combined values or `full` to include supported defaults. Generate completions with `rougarou completions bash`, `fish` or `zsh`.

Settings › System supports manual sunrise and sunset or a local calculation from coordinates for night light and automatic color mode. Gamma control depends on backend support.

## Coming from paw2

The first start copies the settings of paw2 and paw2-shell into these folders and changes the names of commands, widgets and pages in the copies. The originals are only read. A folder that already exists is left alone; delete it to import again. Clipboard and notification history stay behind. From then on, changes in one desktop do not reach the other.

Programs find the control socket in `ROUGAROU_SOCKET`, and also in `PAW2_SOCKET`. App themes are written as `rougarou` files next to those of paw2-shell.
