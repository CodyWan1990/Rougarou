# Developing Rougarou

[Back to the README](../README.md) · [Using Rougarou](USING.md) · [Configuration](CONFIGURATION.md) · [What works](STATUS.md)

Rougarou grew out of paw2 and paw2-shell, its parent project, and is now developed on its own. One executable runs the compositor, the desktop shell and the command-line client.

- [Building](#building)
- [Trying it in a window](#trying-it-in-a-window)
- [Commands to try](#commands-to-try)
- [How it runs](#how-it-runs)
- [Packages](#packages)

## Building

Use a Rust 2024 toolchain and the Smithay dependencies listed in the [package recipes](../packaging). The repository is a three-crate workspace that still links into one `rougarou` binary: `crates/rougarou-config` (config, XDG paths, scratchpad geometry, process helpers), `crates/rougarou-shell` (the desktop shell and CLI, without Smithay), and the root `rougarou` compositor crate. The shell links to Pango, Cairo, librsvg, GIO, GdkPixbuf, libsystemd and xkbcommon. It uses Wayland layer surfaces with shared-memory buffers. The compositor retains its GLES renderer.

```sh
cargo test --locked --no-fail-fast
cargo build --locked --release
```

For faster local iteration:

```sh
cargo build --locked --profile release-fast  # optimized local build without LTO / single-CGU
cargo test --locked -p rougarou-shell        # test only the shell crate (skips Smithay)
cargo test --locked -p rougarou-config       # test only config and shortcuts
cargo build --locked --no-default-features   # direct DRM session only (drops winit / --nested)
```

## Trying it in a window

Run these commands in bash from the root of the repository, in an existing graphical session. A temporary profile keeps the compositor from loading your normal autostart list. The private shell configuration roots override any existing Rougarou shell profile.

```sh
profile=$(mktemp -d)
XDG_CONFIG_HOME="$profile" XDG_STATE_HOME="$profile" \
ROUGAROU_CONFIG_HOME="$profile" ROUGAROU_STATE_HOME="$profile" \
GSETTINGS_BACKEND=memory ./target/release/rougarou --nested
```

In fish, use `set profile (mktemp -d)` for the first line and put `env` in front of the variables.

**A nested session still controls your real machine.** Its Wi-Fi, Bluetooth, sound, media and power controls act on the host and can disconnect devices. Saved screenshots go to your real home directory.

For a screenshot without the clipboard, run `cargo run --locked --release -- --capture-preview` from the root of the repository. The preview saves one private `rougarou-preview-<pid>.png` in the current directory five seconds after rendering starts. It captures all visible content inside the nested desktop. Existing files are never replaced.

## Commands to try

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

## How it runs

- `rougarou --session` starts a direct session. `rougarou compositor` excludes the built-in shell. Both accept `--nested [COMMAND ...]`. The desktop supervises its foreground shell child and retries three times after rapid failures. See `src/main.rs`.
- [What works](STATUS.md) lists what is there and what isn't yet.

## Packages

The [README](../README.md#install-on-fedora) has the short version for Fedora. The commands below also cover Arch.

The two recipes use the same local source archive. From the root of the repository run the following to prepare it.

```sh
tar --transform='s,^,rougarou-0.1.0/,' -czf packaging/arch/rougarou-0.1.0.tar.gz \
  Cargo.toml Cargo.lock crates src tests assets LICENSE LICENSES THIRD_PARTY_LICENSES.html \
  README.md EXAMPLE.toml docs packaging
```

For Arch run `(cd packaging/arch && makepkg -s)`. For Fedora run `rpmbuild -bb --define "_sourcedir $PWD/packaging/arch" packaging/fedora/rougarou.spec` with the listed build requirements installed. Both require Cargo dependency access or a populated cache.

The package adds **Rougarou** to the session list of the login screen, which starts `rougarou --session`. Without that option `rougarou` opens in a window when it is run inside another desktop. The current desktop can stay installed.
