# Rougarou

A Wayland desktop in Rust: a staged port of [paw2](https://github.com/CodyWan1990/paw2) and paw2-shell. One executable runs the compositor, the desktop shell and the command-line client. Log in to it from the login screen, or run it in a window inside another desktop. Keep the original desktop installed as a fallback. **It does not lock by itself when idle yet.**

## Try a nested session

Use a Rust 2024 toolchain and the Smithay dependencies listed in the package recipes. The shell links to Pango, Cairo, librsvg, GIO, GdkPixbuf, libsystemd and xkbcommon. It uses Wayland layer surfaces with shared-memory buffers. The compositor retains its GLES renderer.

Run these commands from this directory in an existing graphical session. A temporary profile keeps the compositor from loading your normal autostart list. The private shell configuration roots override any existing Rougarou shell profile.

```sh
cargo test --locked --no-fail-fast
cargo build --locked --release
profile=$(mktemp -d)
XDG_CONFIG_HOME="$profile" XDG_STATE_HOME="$profile" \
ROUGAROU_CONFIG_HOME="$profile" ROUGAROU_STATE_HOME="$profile" \
GSETTINGS_BACKEND=memory ./target/release/rougarou --nested
```

For a screenshot without the clipboard, run `cargo run --locked --release -- --capture-preview` from this directory. The preview saves one private `rougarou-preview-<pid>.png` in the current directory five seconds after rendering starts. It captures all visible content inside the nested desktop. Existing files are never replaced.

Use the magnifier in the bar to search installed applications. Try `/win`, `/pan`, `/pinned`, `/settings`, `/wall`, `/session`, `/emo smile` or `/calc 12 * (7 + 3)`. Selecting an emoji or calculation copies it to the Wayland clipboard. Type `/` to browse providers. Type to filter, use the arrow keys and press Enter. Scroll with the wheel, or use Page Up and Page Down. Escape closes the panel.

In the full launcher, use **Recent**, **Pinned**, **All**, **Categories** and **Providers** above the results. Views with no available items are hidden. Hover over an icon to see its label. The toolbar buttons switch between list and grid and change the sort order. Right-click an application or press **Shift+Enter** for its menu, with its own actions and pinning. The power button lists the session actions. The simple layout keeps search at the top and places pinned apps first.

**Settings → Launcher** controls layout, pins, toolbar shortcuts and history. With **Track Usage** enabled (the default), application and wallpaper activations update `usage_counts.json` and `recently_used.json` in the shell state directory. Disabling frequency sorting still records launches. Disable **Track Usage** to stop reading and recording history. Use the temporary profile above to keep these files separate from your daily session.

Select a workspace number to switch. The dock combines pins and matching running apps. Clicking an app cycles through its windows, or minimizes its only focused window. Right-click a dock app for its pin, windows and extra actions. Right-click a tray icon for its menu. Rest the pointer on a widget or dock app for a tooltip. `rougarou msg window-switcher` lists all windows. A user-writable build receives blank titles and app IDs by design. Those windows have numbered buttons and cannot be matched to pins.

Select the clock for a monthly calendar. Use the wheel, arrow keys or Page Up and Page Down to change months. Home returns to today. This view has no event sync.

The **Control Center** button at the left of the default bar opens Home with the wallpaper, system readings, media, calendar and shortcut cards. Select a sidebar entry, use the switcher below the title or press Tab and Shift+Tab to change pages. Right-click a Wi-Fi, Bluetooth, audio or notification shortcut to open its page. Drag a level slider and release to apply it. Small outputs retain the compact grid.

Open **Settings → Panels** to change the Control Center’s sidebar modes, panel width, shortcut labels, session button, hidden tabs and shortcut order. The settings use the original `[control_center]` keys. The wide Home view displays up to six supported shortcuts. An empty list hides them.

The default bar shows selected readings. The bar hides readings when space is limited. Wi-Fi and Bluetooth switches use optional `nmcli` and `bluetoothctl` tools. **Even in a nested preview, these switches affect the host and can disconnect devices.** Status reports radio power only.

The sound panel reads speaker and microphone levels with `wpctl` and the default backlight with `brightnessctl`. An unavailable reading appears as a dash. Control changes trigger a brief level indicator after a successful readback. The preview supports `[system.monitor] enabled`, `[osd] hide_delay_ms` and the volume and brightness flags in `[osd.kinds]`.

Open a terminal *inside* the preview to use the following commands. A terminal on the host targets the host session.

```sh
./target/release/rougarou msg status
./target/release/rougarou msg panel-toggle launcher
./target/release/rougarou msg settings-open
./target/release/rougarou msg panel-open control-center
./target/release/rougarou msg wifi-status
./target/release/rougarou msg bluetooth-status
./target/release/rougarou msg panel-open control-center calendar
./target/release/rougarou msg panel-open sound
./target/release/rougarou msg volume-osd 50%
./target/release/rougarou msg color-scheme-set builtin Nord
./target/release/rougarou msg notification-show "Rougarou" "Shell ready"
./target/release/rougarou msg panel-open notifications
./target/release/rougarou msg workspace-alert-add 2
./target/release/rougarou msg theme-list
./target/release/rougarou msg panel-open themes
./target/release/rougarou msg keyboard-backlight-osd 50%
printf 'first\nsecond\n' | ./target/release/rougarou dmenu -p Choose
```

The display-only `volume-osd 50%` example leaves the actual volume unchanged. Sound, backlight, media and power commands use optional system utilities. These can change the host's hardware state even inside the nested session. Volume, microphone and monitor brightness commands acknowledge process creation. Keyboard backlight and power profile changes check the resulting state before replying. Missing utilities return an error. Applications launched from the preview can also use the host session bus.

## Screenshots and annotation

Inside the preview, run `rougarou msg screenshot-region`. Every monitor freezes. Click a window or a monitor, or drag over an area. Drag inside the selection to move it and its handles to resize it. The arrow keys move it by one pixel, with Shift by ten. A right click starts over and **Esc** cancels. A selection stays on one monitor.

The toolbar beside the selection has move (**V**), pen (**P**), arrow (**A**), rectangle (**R**) and highlighter (**M**), five colours (**1** to **5**) and undo (**Ctrl+Z**). **Enter** or **Ctrl+C** copies, **Ctrl+S** saves a PNG in `~/Pictures/Screenshots`, **Shift+Enter** does both and **Ctrl+O** saves and opens it. Settings › Screenshots changes the folder and the file names, and can ask for a name before saving. A command set to receive the picture gets the PNG on its input, and the path in `ROUGAROU_SCREENSHOT_PATH` if it was saved. A saved file goes to your real home directory even with a temporary settings profile.

`screenshot-window` opens the tool with the focused window selected, `screenshot-fullscreen` with the monitor under the pointer, and `screenshot-annotate` with that monitor and the pen. Bind them in Settings › Keyboard & Shortcuts.

Use `rougarou msg annotate` for a transparent drawing overlay. Press **F** to freeze the screens and copy or save the result. The nested compositor exposes whole-output capture to clients within that session. As with the direct compositor, only run trusted applications in it.

## Desktop settings

Use the gear in the bar or Control Center or run `rougarou msg settings-open` inside the desktop. Settings opens as an ordinary managed window with the original’s size, so a scrolling or tiling layout places it like any other. Drag its header to move it when it floats.

The sidebar lists the original’s pages: Theme & Colors, Wallpaper, Effects, the bar, Dock, Desktop, Launcher, Panels, Windows & Workspaces, Displays, Keyboard & Shortcuts, Notifications, Power & Session, Lock & Privacy, Screenshots, Calendar & Location and System. Type anywhere to search all of them. **Advanced** shows the less common settings and **Overridden** only those you changed. A changed setting has an **Override** badge and a **Reset** button. Escape closes a popup or clears the search before it closes the window. Hardware changes can outlast the session.

Pages open by name: `appearance` (also `themes`), `wallpaper` (also `wallpapers`), `effects`, `bar`, `dock`, `desktop`, `launcher`, `panels`, `rougarou`, `rougarou-displays`, `rougarou-shortcuts` (also `shortcuts`), `notifications`, `power`, `security`, `screenshot`, `calendar` and `system`. Names of sections such as `control-center`, `osd`, `templates`, `location`, `services` and `hooks` open the page they are on. `settings-open-widget [bar] <widget>` opens the settings of one bar widget, for example `settings-open-widget clock`. The commands `settings-toggle` and `settings-close` apply to this window. The `status` response reports its presence in `settings` and the active quick panel in `panel`.

**Floating layout**: drag a window to a side, a corner or the top of the screen to snap it, or use the `swap_*` bindings. `rougarou msg rougarou-layout floating` switches to it.

**When you're away** (Settings › Power & Session): lock, switch the screens off, sleep or run a command. Locking after 10 minutes is on from the start.

**Default apps** (Settings › Default Apps) are kept in `mimeapps.list` and `xdg-terminals.list`, which other programs read too. `rougarou msg launch-default terminal` starts one, for a shortcut; `browser`, `files`, `mail` and the others work the same way.

The **Text editor** picker also finds Vim, Vi, Neovim, Nano, Helix and Micro on your PATH. Choosing a terminal editor without a desktop entry registers it for plain text in your account. Run `rougarou msg launch-default text` to open it in your chosen terminal.

**Settings are cards, a tab for each group.** Point at one, or move to it with Tab, to read what it does. `rougarou msg settings-open "dock shape"` opens a page at a group.

**Hooks** (Settings › System) run your commands when something happens, each for at most 10 seconds. What happened is in variables: `ROUGAROU_WALLPAPER_PATH` and `ROUGAROU_WALLPAPER_CONNECTOR`, `ROUGAROU_THEME_MODE`, `ROUGAROU_POWER_PROFILE` (both also with `_PREVIOUS`), `ROUGAROU_BATTERY_STATE` and `ROUGAROU_BATTERY_PERCENT`.

**Many settings are saved but have no effect yet.** Settings marks them "Not working yet". The largest groups are online calendars and reminders, app templates, system monitor thresholds and poll intervals, desktop widgets, and palettes taken from the wallpaper or a custom source. The **In-Panel Navigation** keys in Keyboard & Shortcuts have no effect yet either, but carry no mark. **Interface scale** applies to the Settings window only.

Shell changes go to `$XDG_STATE_HOME/rougarou/settings.toml` (normally under `~/.local/state`). Compositor edits write the affected configuration groups to `$XDG_CONFIG_HOME/rougarou/config.d/shell.toml`. These generated files can override earlier settings in the same groups. They preserve unrelated values but rewrite formatting and comments. Keep a backup before using your daily profile.

### Keyboard & Shortcuts

Open **Settings → Keyboard & Shortcuts** or run `rougarou msg settings-open rougarou-shortcuts` inside the desktop. Search by action or key combination. Select a shortcut to record a new combination in its place, or the empty field below it to add another. The close button beside a shortcut removes it, and **Reset** restores the action’s defaults. Escape cancels recording. **The session quit shortcut remains active during recording.** To bind a program, record a combination in the commands list, then type the command or pick an application.

Saving validates the configuration and rewrites the bindings section in `$XDG_CONFIG_HOME/rougarou/config.d/keybinds.toml` (normally under `~/.config`). The file owns the complete set of bindings. It does not retain comments or formatting. The base `config.toml` and other drop-ins stay untouched. **Nested sessions share the host profile unless you use the temporary profile above.** New app and shell bindings reference the running executable’s absolute path. Reassign them if you move the binary.


- **Appearance** lists saved presets from `themes.json` in the shell state directory plus bundled palettes. A preset needs a builtin palette and, if specified, an available image. Applying one in the Themes panel records it in that file, as the original does.
- **Launcher**: Settings › Launcher sets the character and word that ask for each kind of result (`/calc`, `/emo`, …), which kinds also show in a plain search, hidden panels, and extra actions of applications. A calculation or emoji is pasted into the window you came from. `20 usd to eur` converts money with the daily rates of the European Central Bank, which are fetched when you first ask for a conversion and at most every 12 hours. **Offline Mode** stops that, the weather and cover art downloads.
- **Starting applications**: a custom command goes around the program where it says `$CMD`, or before it. Applications can also run as systemd services of their own.
- **Themes panel** (`panel-open themes`, `panel-open themes wallpapers`): click a theme to use it, or try other colors under **Colors**. **Save this look** keeps the colors and the wallpaper of that monitor as a theme; a name that exists updates that theme and adds the picture to it. Point at a theme to rename or delete it. Themes do not remember light or dark mode.
- **Wallpaper panel**: `panel-open wallpaper`. In the Wallpaper panel, stars keep favourites at the front together with the look in use. Choices are saved to `settings.toml`. One picture covers every monitor.
- **Wallpapers** searches image files in the light or dark directory specified under `[wallpaper]`, falling back to `directory`, the current image’s folder or `~/Pictures`. Use `directory_light` and `directory_dark` to separate the two modes. PNG uses Cairo. Other formats depend on installed GdkPixbuf loaders. The animation switch controls wallpaper fades and panel transitions.
- **Notifications** shows the 50 most recent shell and IPC messages in memory. Do Not Disturb suppresses popups while keeping history. The optional D-Bus notification service only starts in supervised direct sessions. Nested mode leaves the host service alone.
- **Top bar** controls visibility, placement, widget lists and styles, reserved space, layer and auto-hide. Move the pointer to the configured edge to reveal a hidden bar. Smart mode hides it on occupied workspaces. The shell uses `[bar.default]` or, if absent, `[bar.main]`. Workspace alerts use the displayed numbers starting at 1 and clear when you return.
- **Control Center** attaches to the bar and reads its data through `busctl` (players, battery, power profiles), `pactl` (devices and applications), `nmcli`, `bluetoothctl`, `brightnessctl` and `pw-record` (the audio visualizer). A tab says so when its tool is missing. Hardware and playback changes also affect the host in nested mode.
- **Weather** uses `curl` and stays off until `[weather] enabled` is set and a location is known. The forecast and address lookup come from open-meteo.com. `auto_locate` asks ipapi.co for a location based on the public IP address.
- **Screen Time** counts focused applications only while `[shell] screen_time_enabled` is set.
- **Keyboard backlight** commands affect all detected keyboard LEDs.

## Lock screen

Lock with **Super+Alt+L** if it is bound to `rougarou msg session lock`, from the session menu, with `loginctl lock-session`, or by letting the system sleep (`[lockscreen] lock_before_suspend`). The compositor shows nothing but the lock screen until the password is accepted, also while the shell restarts after a crash. **Escape** clears the field.

Passwords go to the `login` PAM service. Test yours without locking anything:

```sh
bash -c 'read -rsp "Password: " p; echo; printf %s "$p" | rougarou check-password && echo accepted'
```

If you are ever stuck, log in on another console (**Ctrl+Alt+F3**) and run `loginctl unlock-session` with the number `loginctl` lists for the desktop.

## Settings folders and paw2

| What | Where |
| --- | --- |
| Compositor | `~/.config/rougarou/config.toml` and `config.d/` |
| Shell | `~/.config/rougarou/shell/` |
| Saved changes and history | `~/.local/state/rougarou/` |

The first start copies the settings of paw2 and paw2-shell into these folders and changes the names of commands, widgets and pages in the copies. The originals are only read. A folder that already exists is left alone; delete it to import again. Clipboard and notification history stay behind. From then on, changes in one desktop do not reach the other.

Programs find the control socket in `ROUGAROU_SOCKET`, and also in `PAW2_SOCKET`. App themes are written as `rougarou` files next to those of paw2-shell.

## Compatibility

- `rougarou --session` starts a direct session. `rougarou compositor` excludes the built-in shell. Both accept `--nested [COMMAND ...]`. The desktop supervises its foreground shell child and retries three times after rapid failures. See `src/main.rs:51` and `src/main.rs:642`.
- The compositor retains its existing configuration and drop-ins. The shell reads sorted TOML files under the shell config directory and applies state overrides last. It watches for edits and keeps the last working settings on parse failure. See `src/shell/settings.rs:188` and `src/shell/mod.rs:210`.
- Use `rougarou config validate [PATH]` for TOML syntax and the supported subset of settings. Unknown legacy keys remain untouched. Use `rougarou config export merged` for combined values or `full` to include supported defaults. Generate completions with `rougarou completions bash`, `fish` or `zsh`. **System** supports manual sunrise and sunset or a local calculation from coordinates for night light and automatic color mode. Gamma control depends on backend support.
- Clipboard history works without setup: the compositor gives the shell process it starts access to the clipboard. Other programs still need a root-installed build and an entry under `[security] clipboard_clients`; keep that list as short as it is. History stays in memory, ends with the shell, and skips entries marked by password managers.
- See [port status](docs/PORT.md) for the legacy command and test inventory. Keep the original shell for features marked pending.

## Packages

The two recipes use the same local source archive. From this directory run the following to prepare it.

```sh
tar --transform='s,^,rougarou-0.1.0/,' -czf packaging/arch/rougarou-0.1.0.tar.gz \
  Cargo.toml Cargo.lock src tests assets LICENSE LICENSES THIRD_PARTY_LICENSES.html \
  README.md EXAMPLE.toml docs tools/port-audit.py tools/names.py packaging
```

For Arch run `(cd packaging/arch && makepkg -s)`. For Fedora run `rpmbuild -bb --define "_sourcedir $PWD/packaging/arch" packaging/fedora/rougarou.spec` with the listed build requirements installed. Both require Cargo dependency access or a populated cache.

The package adds **Rougarou** to the session list of the login screen, which starts `rougarou --session`. Without that option `rougarou` opens in a window when it is run inside another desktop. The current desktop can stay installed.
