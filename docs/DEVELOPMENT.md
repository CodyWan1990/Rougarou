# Developing Rougarou

[Back to the README](../README.md) · [Using Rougarou](USING.md) · [Configuration](CONFIGURATION.md) · [What works](STATUS.md)

Rougarou grew out of paw2 and paw2-shell, its parent project, and is now developed on its own. One executable runs the compositor, the desktop shell and the command-line client.

- [Building](#building)
- [Building with Nix](#building-with-nix)
- [Trying it in a window](#trying-it-in-a-window)
- [Commands to try](#commands-to-try)
- [How it runs](#how-it-runs)
- [Packages](#packages)
- [Releasing](#releasing)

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

## Building with Nix

From the repository root, `nix build` builds the desktop, `nix flake check` builds it and runs the workspace tests, and `nix develop` opens a shell with the Rust toolchain and build dependencies.

To try the packaged desktop in a window from your existing graphical session, use a temporary profile.

```sh
profile=$(mktemp -d)
XDG_CONFIG_HOME="$profile" XDG_STATE_HOME="$profile" \
ROUGAROU_CONFIG_HOME="$profile" ROUGAROU_STATE_HOME="$profile" \
GSETTINGS_BACKEND=memory nix run . -- --nested
```

For a NixOS login session, add this repository as a flake input, import `inputs.rougarou.nixosModules.default`, and set `programs.rougarou.enable = true;` in your system configuration. Select Rougarou at your existing display manager after rebuilding.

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

A new profile opens the welcome screen. Press Escape, or run `rougarou msg panel-close` inside, to skip it.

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

Most people on Fedora [install it from COPR](../README.md#install-on-fedora). To build a package from what is in your folder, run these from the root of the repository. The first command needs `cargo` and the internet, to download every crate.

```sh
sudo dnf install cargo rpm-build dnf5-plugins
sh packaging/fedora/srpm.sh ~/rpmbuild/SRPMS
sudo dnf builddep packaging/fedora/rougarou.spec
rpmbuild --rebuild ~/rpmbuild/SRPMS/rougarou-*.src.rpm
```

For Arch:

```sh
git ls-files -co --exclude-standard -z | tar --null -T - \
  --transform='s,^,rougarou-0.2.0alpha5.2/,S' -czf packaging/arch/rougarou-0.2.0alpha5.2.tar.gz
(cd packaging/arch && makepkg -s)
```

The package adds **Rougarou** to the session list of the login screen, which starts `rougarou --session`. Without that option `rougarou` opens in a window when it is run inside another desktop. The current desktop can stay installed.

## Releasing

A tag on GitHub makes COPR build the package, run the tests and publish it. If either fails, nothing is published.

1. Raise the version in three places: `0.2.0-alpha.5.2` in `Cargo.toml`, `0.2.0~alpha5.2` in the Fedora recipe and `0.2.0alpha5.2` in the Arch one (also in the commands above). Run `cargo check` to bring `Cargo.lock` along. `rpm` sorts alpha, beta and the finished `0.2.0` in that order. A smaller update in between is `0.2.0-alpha.1.2`, which comes after alpha 1 and before alpha 2.
2. Run `cargo test --locked` and `sh packaging/fedora/srpm.sh /tmp/srpm`, which stops when the versions differ.
3. Give the version at the top of `CHANGELOG.md` its date. Commit, then `git tag v0.2.0-alpha.5.2` and push the commit and the tag.
4. When COPR is done, attach its packages to a release on GitHub. COPR deletes old versions after 14 days, and these are how people go back. Do it once for each version of Fedora:

```sh
dnf download rougarou --refresh --arch=x86_64 --releasever=45 --destdir=release
gh release create v0.2.0-alpha.5.2 release/*.rpm --prerelease --notes "What is new, from CHANGELOG.md"
```
