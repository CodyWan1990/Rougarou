<div align="center">

<img src="packaging/rougarou-512.png" width="180" alt="Rougarou icon: a snarling black wolf with glowing blue eyes">

# Rougarou

</div>

> **rou·ga·rou** &nbsp;·&nbsp; /ˈruː.ɡə.ruː/ &nbsp;·&nbsp; *ROO-guh-roo* &nbsp;·&nbsp; *noun*
>
> **1.** *(Louisiana folklore)* A shapeshifter with a human body and the head of a wolf or dog, said to prowl the swamps after dark.
>
> **2.** *(computing)* A Wayland desktop for Linux. Also prowls after dark, mostly because the default theme is dark.
>
> *Origin:* Louisiana French, a variant of French *loup-garou*, "werewolf".

Rougarou is a whole desktop in one Rust program: the part that manages your windows, plus the bar, dock, launcher, settings and lock screen around them.

> [!WARNING]
> **Rougarou is alpha software.** Expect bugs, missing pieces and changes that break your settings. Keep another desktop installed, and see [what doesn't work yet](#before-you-howl).

> [!NOTE]
> **Most of the code was written by AI**: OpenAI's Codex, Anthropic's Claude and Google's Antigravity. A human, CodyWan, decided what to build, directed the work and tested it. Keep that in mind before you trust it with something important.

**[Install on Fedora](#install-on-fedora)** · **[Bazzite](#install-on-bazzite)** · **[NixOS](#install-on-nixos)** · **[Arch](#install-on-arch)** · **[Take a look](#take-a-look)** · **[First keys](#first-night-out)** · **[Roadmap](#roadmap)** · **[Docs](#docs)**

![The Rougarou desktop with two terminals stacked beside the wolf wallpaper](docs/images/desktop.webp)

## What's in the den

- **Four desktops to start from.** A short walkthrough on the first login: bare bones like dwm, familiar like KDE, softly riced, or the full moon. Each one explains itself, and you can switch later.
- **Five ways to arrange windows.** Scrolling, dwindle, master-stack, monocle or plain floating windows that snap to the edges.
- **Apps that come when called.** Turn any app into a scratchpad that slides in when you press a key. They sit on a shelf in the overview, next to all your workspaces. Drag a window there to put it away.
- **A keyboard you can see.** The shortcuts page draws your keyboard and lights up every key that does something. Click a key to change it.
- **A launcher that does more than launch.** Type `/calc`, `/emo`, `/win` or `/wall` for sums, emoji, open windows and wallpapers. It converts currencies too.
- **Screenshots without a second app.** Freeze the screen, pick a window or drag an area, scribble on it, then copy or save.
- **Themes you can try on.** Point at a palette, a wallpaper or a saved look, and see it on a small copy of your own monitors before you click. Take colors from a picture, make your own, and share them with your terminal and other apps.
- **One look for everything.** Pick one of eight styles for the bar, and the launcher, dock, menus and Settings follow it.
- **Profiles for how it works.** Save your key binds, window rules, startup apps and more as one plain file, switch between them, and keep them in git.
- **Settings for nearly everything.** All in one searchable window, with a reset button on whatever you changed. The finer ones stay out of the way until you turn on **Advanced**.

## Take a look

[![Keyboard & Shortcuts page with the bound keys lit up](docs/images/keybinds.webp)](docs/images/keybinds.webp)

**Keyboard & Shortcuts.** Blue keys move windows, lavender ones switch workspaces, teal ones open apps and panels.

<table>
<tr>
<td width="50%" valign="top"><a href="docs/images/themes.webp"><img src="docs/images/themes.webp" alt="Themes and Wallpaper page trying on a palette: a preview of the desktop above a grid of cards painted in their own colors"></a><br><b>Themes.</b> Try everything on before you click.</td>
<td width="50%" valign="top"><a href="docs/images/screenshot-tool.webp"><img src="docs/images/screenshot-tool.webp" alt="Screenshot tool with an arrow drawn on the selection"></a><br><b>Screenshot tool.</b> Pick, draw, copy. Please don't poke the wolf in the eye.</td>
</tr>
<tr>
<td width="50%" valign="top"><a href="docs/images/launcher.webp"><img src="docs/images/launcher.webp" alt="Launcher listing its search providers"></a><br><b>Launcher.</b> Type <code>/</code> to see what else it can search.</td>
<td width="50%" valign="top"><a href="docs/images/control-center.webp"><img src="docs/images/control-center.webp" alt="Control Center home page"></a><br><b>Control Center.</b> Network, sound, media, notifications and the calendar in one panel.</td>
</tr>
<tr>
<td width="50%" valign="top"><a href="docs/images/overview.webp"><img src="docs/images/overview.webp" alt="Overview with a workspace in the middle and a shelf of scratchpads at the right"></a><br><b>Overview.</b> Every workspace, and a shelf for the apps you want on call.</td>
<td width="50%" valign="top"><a href="docs/images/widgets.webp"><img src="docs/images/widgets.webp" alt="Settings of the clock widget, with its formats to click on"></a><br><b>Widgets.</b> Each one has its own panel. Click what you like the look of.</td>
</tr>
</table>

## Install on Fedora

Rougarou comes from [COPR](https://copr.fedorainfracloud.org), where Fedora users share packages. The commands are the same in bash and fish.

```sh
sudo dnf copr enable codywankenobi/rougarou
sudo dnf install rougarou kitty
```

**Then log out, choose Rougarou on the login screen and log in.** Your current desktop stays installed, and you can go back to it the same way.

**Updates** come with the rest of your system, from **Settings → System → Software updates** or with `sudo dnf upgrade`. Log out and back in after one to use it.

**If an update breaks something,** go back to an older version. If you can't get into the desktop, **Ctrl + Alt + F3** opens a text login. Take the package for your Fedora version from the [releases](https://github.com/CodyWan1990/Rougarou/releases), then:

```sh
sudo dnf downgrade ./rougarou-*.rpm
```

Until a fixed version is out, update the rest with `sudo dnf upgrade --exclude=rougarou`. The button in Settings would bring the broken one back.

**To remove it,** first put back the settings of apps that Rougarou colored, such as Kitty or GTK. Uninstalling can't do that for you.

```sh
rougarou theme --restore
sudo dnf remove rougarou
sudo dnf copr remove codywankenobi/rougarou
```

Your Rougarou settings stay in `~/.config/rougarou` and `~/.local/state/rougarou`.

For source builds, or trying Rougarou in a window, see [Development](docs/DEVELOPMENT.md).

## Install on Bazzite

Bazzite adds the same package on top of its system image with `rpm-ostree`:

```sh
sudo dnf5 copr enable codywankenobi/rougarou
rpm-ostree install rougarou kitty
systemctl reboot
```

**Then choose Rougarou on the login screen and log in.** Your current desktop stays installed. This was tested on the regular desktop image, `bazzite:stable`, in a virtual machine. Other Fedora Atomic desktops, such as Silverblue and Kinoite, should work the same way but are untested.

**Updates** come with the system, from **Settings → System → Software updates** or with `rpm-ostree upgrade`. Reboot after one to use it. Bazzite [advises against adding packages](https://docs.bazzite.gg/Installing_and_Managing_Software/rpm-ostree/) when there is another way, because they can block system updates. If that happens, remove Rougarou, update, and install it again.

**If an update breaks something,** `rpm-ostree rollback` and a reboot take the whole system back to how it was before the last change. The next update can bring the broken version back.

**To remove it:**

```sh
rougarou theme --restore
rpm-ostree uninstall rougarou
sudo dnf5 copr disable codywankenobi/rougarou
systemctl reboot
```

## Install on NixOS

The repository is a flake with a NixOS module. Add both marked lines to your system's `flake.nix`, with your own hostname in place of `my-pc`:

```nix
{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  inputs.rougarou.url = "github:CodyWan1990/Rougarou"; # add this

  outputs = { nixpkgs, rougarou, ... }: {
    nixosConfigurations.my-pc = nixpkgs.lib.nixosSystem {
      modules = [
        ./configuration.nix
        rougarou.nixosModules.default # and this
      ];
    };
  };
}
```

Then turn it on in `configuration.nix`, with a terminal to go with it:

```nix
programs.rougarou.enable = true;
environment.systemPackages = [ pkgs.kitty ];
```

Rebuild from the folder with your `flake.nix`. Nix compiles Rougarou on your computer, so the first time takes a while.

```sh
sudo nixos-rebuild switch --flake .#my-pc
```

**Then log out, choose Rougarou on the login screen and log in.** The module adds Rougarou to the login screen you already have. It does not set one up.

**To update,** run `nix flake update rougarou` in that folder and rebuild. This follows the `main` branch, which can be newer than the last release. Settings can't update NixOS for you.

**If an update breaks something,** `sudo nixos-rebuild switch --rollback` goes back to the system you had before, or choose an older one in the boot menu.

**To remove it,** run `rougarou theme --restore`, take those lines out again and rebuild.

To build it or try it in a window without installing, see [Building with Nix](docs/DEVELOPMENT.md#building-with-nix).

## Install on Arch

There is no AUR package. You build Rougarou from source with `makepkg`, and `pacman` installs it like any other package:

```sh
sudo pacman -S --needed base-devel git kitty
git clone https://github.com/CodyWan1990/Rougarou.git
cd Rougarou/packaging/arch
makepkg -si
```

It also runs the tests, so it takes a while. Run it as yourself, not with `sudo`. This was tested on CachyOS, which is based on Arch, in a virtual machine.

**Then log out, choose Rougarou on the login screen and log in.** Your current desktop stays installed. Sound, network, Bluetooth and some other controls need packages you may not have yet. `pacman -Qi rougarou` lists them under **Optional Deps**.

**To update,** build it again from the same folder. This follows the `main` branch, which can be newer than the last release. `pacman -Syu` and the button in Settings update the rest of your system, but not Rougarou.

```sh
git pull
makepkg -sif
```

If Rougarou stops starting after a system update, build it again the same way.

**To remove it:**

```sh
rougarou theme --restore
sudo pacman -Rs rougarou
```

## First night out

The welcome screen opens on a new install and takes you through four steps: a style, how its windows work, colors and a last look. Skip it if you like. `rougarou msg welcome` brings it back.

These keys work from the start, too. **Super** is the Windows key.

| Press | To |
| --- | --- |
| **Super + Enter** | Open a terminal (kitty) |
| **Super + D** | Open the launcher |
| **Super + I** | Open Settings |
| **Print** | Take a screenshot: pick a window or drag an area |
| **Shift + Print** | Take a screenshot of the window in front |
| **Super + Print** | Take a screenshot of the whole monitor |
| **Super + arrows** or **H J K L** | Move the focus to another window |
| **Super + Shift + arrows** or **H J K L** | Move the window itself |
| **Super + 1 … 9** | Go to a workspace |
| **Super + Shift + 1 … 9** | Send the window to a workspace |
| **Super + M** | Maximize the window, or put it back. The bar stays in view. |
| **Super + Q** | Close the window |
| **Super + Shift + Escape** | Leave the desktop |

Change any of them in **Settings → Keyboard & Shortcuts**. The lock screen has no key yet, so that is a good first one to add. If you moved over from paw2 or already had a config, your own keys are kept and these are not added.

## Before you howl

This is an alpha, so some of it is still missing:

- Some settings are saved but do nothing yet. The Settings window marks them "Not active yet".
- Fingerprint login and HDR are not there yet.
- [What works](docs/STATUS.md) has the long list.

### Found a bug?

[Open an issue](https://github.com/CodyWan1990/Rougarou/issues) and say what you did, what happened, and what you have: Fedora version, graphics card and number of monitors. Right after it happens, save the log too. Where it is depends on your login screen:

| Login screen | Log |
| --- | --- |
| GDM (GNOME) | `journalctl -b \| grep -i rougarou` |
| SDDM (KDE) | `~/.local/share/sddm/wayland-session.log` |
| LightDM | `~/.xsession-errors` |

Read through the log before you post it, since it can mention your files and apps. If the desktop freezes, **Ctrl + Alt + F3** opens a text login where you can get at it.

### Want to help?

Alpha 5 is the precursor to the beta, so right now it's all about finding what is broken:

- **Yes, please:** bugs, breakage and concerns as [issues](https://github.com/CodyWan1990/Rougarou/issues), and pull requests with fixes.
- **Also yes:** ways to install Rougarou on other distributions. Please include any problems you ran into on that distribution. [Development](docs/DEVELOPMENT.md#packages) shows how the Fedora and Arch packages are made.
- **Not yet:** feature requests, and pull requests that add features. Please save them for the beta.

Thank you for any input. It all helps.

## Roadmap

Where the wolf is headed next, in no particular order:

- **More distros.** Fedora is the main one today, and Arch has a basic package recipe. Others come next.
- **A fuller calendar.** The built-in one keeps your own events on this computer and reminds you of them. Online accounts (Google, iCloud, Outlook, CalDAV), syncing, invitations and several calendars come later.
- **Refining what's here.** Fixing bugs, smoothing rough edges and finishing the settings that do nothing yet.
- **NVIDIA testing.** Rougarou has not been tested on NVIDIA graphics cards, because I don't own one. It may work, or it may not start at all. If you have one and try it, please [tell me how it went](https://github.com/CodyWan1990/Rougarou/issues), good or bad.

## Docs

| Read this | For |
| --- | --- |
| [Using Rougarou](docs/USING.md) | The launcher, panels, screenshots, scratchpads, themes, locking, and what to do if you're locked out |
| [Configuration](docs/CONFIGURATION.md) | Config files, monitors, hooks and moving over from paw2 |
| [EXAMPLE.toml](EXAMPLE.toml) | Every window manager option, with its default |
| [Development](docs/DEVELOPMENT.md) | Building, testing, running it in a window, and packaging |
| [What works](docs/STATUS.md) | What is there, and what isn't yet |
| [Changelog](CHANGELOG.md) | What is new in each version |

## Thanks

- [Noctalia](https://github.com/noctalia-dev/noctalia), whose shell is where the look and much of the design come from.
- [paw2](https://github.com/CodyWan1990/paw2) and paw2-shell, Rougarou's parent project. Rougarou began as a rewrite of them and now goes its own way.
- [Smithay](https://github.com/Smithay/smithay), the Rust library underneath the window manager.
- [Revenant](https://github.com/CodyWan1990/Revenant), which lent its screenshot tool.

The [credits](docs/SHELL-CREDITS.md) name everyone else. Rougarou is released under the [MIT license](LICENSE).
