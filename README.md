# Paw2 DE preview

This is a staged Rust port. One executable runs the compositor, the desktop shell and the command-line client. The current release target is a nested development session. Keep the original desktop installed for daily use. **This shell has no lock screen or idle lock.**

## Try a nested session

Use a Rust 2024 toolchain and the Smithay dependencies listed in the package recipes. The shell links to Pango, Cairo, librsvg, GIO and xkbcommon. It uses Wayland layer surfaces with shared-memory buffers. The compositor retains its GLES renderer.

Run these commands from this directory in an existing graphical session. A temporary profile keeps the compositor from loading your normal autostart list. The private shell configuration roots override any existing Paw2 shell profile.

```sh
cargo test --locked --no-fail-fast
cargo build --locked --release
profile=$(mktemp -d)
XDG_CONFIG_HOME="$profile" XDG_STATE_HOME="$profile" \
PAW2_SHELL_CONFIG_HOME="$profile" PAW2_SHELL_STATE_HOME="$profile" \
GSETTINGS_BACKEND=memory ./target/release/paw2 --nested
```

For a screenshot without the clipboard, run `cargo run --locked --release -- --capture-preview` from this directory. The preview saves one private `paw2-preview-<pid>.png` in the current directory five seconds after rendering starts. It captures all visible content inside the nested desktop. Existing files are never replaced.

Select **PAW** or **Apps** to search installed applications. Type to filter, use the arrow keys and press Enter. Hover to select a row or use the wheel, Page Up and Page Down to change pages. Escape closes the panel. Select a workspace number to switch. The dock combines pins and matching running apps. Clicking an app cycles through its windows, or minimizes its only focused window. **Windows** lists all windows. A user-writable build receives blank titles and app IDs by design. Those windows have numbered buttons and cannot be matched to pins. The dock shows up to 16 app buttons. Use **Windows** for the full list.

Select the clock for a monthly calendar. Use the wheel, arrow keys or Page Up and Page Down to change months. Home returns to today. This view has no event sync.

**Controls** shows CPU and memory use, plus battery charge or uptime. The bar hides readings when space is limited. Wi-Fi and Bluetooth switches use optional `nmcli` and `bluetoothctl` tools. **Even in a nested preview, these switches affect the host and can disconnect devices.** Status reports radio power only.

The sound panel reads speaker and microphone levels with `wpctl` and the default backlight with `brightnessctl`. An unavailable reading appears as a dash. Control changes trigger a brief level indicator after a successful readback. The preview supports `[system.monitor] enabled`, `[osd] hide_delay_ms` and the volume and brightness flags in `[osd.kinds]`.

Open a terminal *inside* the preview to use the following commands. A terminal on the host targets the host session.

```sh
./target/release/paw2 msg status
./target/release/paw2 msg panel-toggle launcher
./target/release/paw2 msg settings-open
./target/release/paw2 msg panel-open control-center
./target/release/paw2 msg wifi-status
./target/release/paw2 msg bluetooth-status
./target/release/paw2 msg panel-open control-center calendar
./target/release/paw2 msg panel-open sound
./target/release/paw2 msg volume-osd 50%
./target/release/paw2 msg color-scheme-set builtin Nord
./target/release/paw2 msg notification-show "Paw2" "Shell ready"
printf 'first\nsecond\n' | ./target/release/paw2 dmenu -p Choose
```

The display-only `volume-osd 50%` example leaves the actual volume unchanged. Sound, backlight, media and power commands use optional system utilities. These can change the host's hardware state even inside the nested session. The shell acknowledges process creation, not completion. Missing utilities return an error. Applications launched from the preview can also use the host session bus.

## Compatibility

- `paw2` starts a direct session. `paw2 compositor` excludes the built-in shell. Both accept `--nested [COMMAND ...]`. The desktop supervises its foreground shell child and retries three times after rapid failures. See `src/main.rs:48` and `src/main.rs:633`.
- The compositor retains its existing configuration and drop-ins. The shell reads sorted TOML files under the shell config directory and applies state overrides last. It watches for edits and keeps the last working settings on parse failure. See `src/shell/settings.rs:55` and `src/shell/mod.rs:151`.
- Use `paw2 config validate [PATH]` for TOML syntax and the supported subset of settings. Unknown legacy keys remain untouched. Settings panel changes are temporary. The shell uses PNG wallpapers, light and dark colors, and named presets. Automatic color mode currently uses dark colors.
- Keep existing clipboard allowlists unchanged. This preview has no clipboard history service. Never grant the whole executable extra access simply to restore the old shell path.
- See [port status](docs/PORT.md) for the legacy command and test inventory. Keep the original shell for features marked pending.

## Preview packages

The two recipes use the same local source archive. From this directory run the following to prepare it.

```sh
tar --transform='s,^,paw2-de-preview-1.1.0/,' -czf packaging/arch/paw2-de-preview-1.1.0.tar.gz \
  Cargo.toml Cargo.lock src tests assets LICENSE LICENSES THIRD_PARTY_LICENSES.html \
  README.md EXAMPLE.toml docs packaging/install-preview.sh
```

For Arch run `(cd packaging/arch && makepkg -s)`. For Fedora run `rpmbuild -bb --define "_sourcedir $PWD/packaging/arch" packaging/fedora/paw2-de-preview.spec` with the listed build requirements installed. Both require Cargo dependency access or a populated cache.

The preview package installs one executable under `/usr/lib/paw2-de-preview`, a private compatibility symlink and the public `paw2-preview` symlink. Running `paw2-preview` with no arguments defaults to nested mode. Session metadata stays unregistered until parity. Closing the nested window returns to the original desktop. No configuration migration or uninstall of the current desktop is required.
