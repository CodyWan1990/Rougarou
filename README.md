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
> **Rougarou is pre-alpha.** Expect bugs, missing pieces and changes that break your settings. Keep another desktop installed, and see [what doesn't work yet](#before-you-howl).

> [!NOTE]
> **Most of the code was written by AI**: OpenAI's Codex, Anthropic's Claude and Google's Antigravity. A human, CodyWan, decided what to build, directed the work and tested it. Keep that in mind before you trust it with something important.

**[Install on Fedora](#install-on-fedora)** · **[Take a look](#take-a-look)** · **[First keys](#first-night-out)** · **[Roadmap](#roadmap)** · **[Docs](#docs)**

![The Rougarou desktop with two terminals stacked beside the wolf wallpaper](docs/images/desktop.webp)

## What's in the den

- **Five ways to arrange windows.** Scrolling, dwindle, master-stack, monocle or plain floating windows that snap to the edges.
- **Apps that come when called.** Turn any app into a scratchpad that slides in when you press a key. They sit on a shelf in the overview, next to all your workspaces. Drag a window there to put it away.
- **A keyboard you can see.** The shortcuts page draws your keyboard and lights up every key that does something. Click a key to change it.
- **A launcher that does more than launch.** Type `/calc`, `/emo`, `/win` or `/wall` for sums, emoji, open windows and wallpapers. It converts currencies too.
- **Screenshots without a second app.** Freeze the screen, pick a window or drag an area, scribble on it, then copy or save.
- **Themes you can try on.** Point at a palette, a wallpaper or a saved look, and see it on a small copy of your own monitors before you click. Take colors from a picture, make your own, and share them with your terminal and other apps.
- **Settings for nearly everything.** All in one searchable window, with a reset button on whatever you changed.

## Take a look

[![Keyboard & Shortcuts page with the bound keys lit up](docs/images/keybinds.webp)](docs/images/keybinds.webp)

**Keyboard & Shortcuts.** Blue keys move windows, purple ones switch workspaces, green ones open apps and panels.

<table>
<tr>
<td width="50%" valign="top"><a href="docs/images/themes.webp"><img src="docs/images/themes.webp" alt="Themes and Wallpaper page with a preview of the desktop above a grid of color palettes"></a><br><b>Themes.</b> Try everything on before you click.</td>
<td width="50%" valign="top"><a href="docs/images/screenshot-tool.webp"><img src="docs/images/screenshot-tool.webp" alt="Screenshot tool with an arrow drawn on the selection"></a><br><b>Screenshot tool.</b> Pick, draw, copy. Please don't poke the wolf in the eye.</td>
</tr>
<tr>
<td width="50%" valign="top"><a href="docs/images/launcher.webp"><img src="docs/images/launcher.webp" alt="Launcher listing its search providers"></a><br><b>Launcher.</b> Type <code>/</code> to see what else it can search.</td>
<td width="50%" valign="top"><a href="docs/images/control-center.webp"><img src="docs/images/control-center.webp" alt="Control Center home page"></a><br><b>Control Center.</b> Network, sound, media, notifications and the calendar in one panel.</td>
</tr>
<tr>
<td colspan="2" valign="top"><a href="docs/images/overview.webp"><img src="docs/images/overview.webp" alt="Overview with a workspace in the middle and a shelf of scratchpads at the right"></a><br><b>Overview.</b> Every workspace, and a shelf for the apps you want on call.</td>
</tr>
</table>

## Install on Fedora

There is no ready-made download yet, so you build the package yourself. The commands are the same in bash and fish.

**1. Get the tools and the source**

```sh
sudo dnf install git rpm-build dnf5-plugins
git clone https://github.com/CodyWan1990/Rougarou.git
cd Rougarou
```

**2. Install what it needs to build**

```sh
sudo dnf builddep packaging/fedora/rougarou.spec
```

**3. Build the package.** This compiles everything and runs the tests, so it takes a few minutes.

```sh
mkdir -p ~/rpmbuild/SOURCES
git archive --prefix=rougarou-0.1.0/ -o ~/rpmbuild/SOURCES/rougarou-0.1.0.tar.gz HEAD
rpmbuild -bb packaging/fedora/rougarou.spec
```

**4. Install it**

```sh
sudo dnf install ~/rpmbuild/RPMS/x86_64/rougarou-0.1.0-*.rpm kitty
```

**5. Log out, choose Rougarou on the login screen and log in.** Your current desktop stays installed, and you can go back to it the same way.

**To remove it,** first put back the settings of apps that Rougarou colored, such as Kitty or GTK. Uninstalling can't do that for you.

```sh
rougarou theme --restore
sudo dnf remove rougarou
```

Your Rougarou settings stay in `~/.config/rougarou` and `~/.local/state/rougarou`.

On Arch, or just want to try it in a window first? See [Development](docs/DEVELOPMENT.md).

## First night out

These keys work from the start on a new install. **Super** is the Windows key.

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
| **Super + M** | Maximize the window, or put it back. The bar and dock stay in view. |
| **Super + Q** | Close the window |
| **Super + Shift + Escape** | Leave the desktop |

Change any of them in **Settings → Keyboard & Shortcuts**. The lock screen has no key yet, so that is a good first one to add. If you moved over from paw2 or already had a config, your own keys are kept and these are not added.

## Before you howl

This is a pre-alpha, so some of it is still missing:

- Some settings are saved but do nothing yet. The Settings window marks most of them "Not active yet".
- Fingerprint login, calendar accounts and desktop widgets are not there yet.
- [What works](docs/STATUS.md) has the long list.

### Found a bug?

[Open an issue](https://github.com/CodyWan1990/Rougarou/issues) and say what you did, what happened, and what you have: Fedora version, graphics card and number of monitors. Right after it happens, save the log too. Where it is depends on your login screen:

| Login screen | Log |
| --- | --- |
| GDM (GNOME) | `journalctl -b \| grep -i rougarou` |
| SDDM (KDE) | `~/.local/share/sddm/wayland-session.log` |
| LightDM | `~/.xsession-errors` |

Read through the log before you post it, since it can mention your files and apps. If the desktop freezes, **Ctrl + Alt + F3** opens a text login where you can get at it.

## Roadmap

Where the wolf is headed next, in no particular order:

- **More distros.** Fedora is the main one today, and Arch has a basic package recipe. Others come next.
- **A Nix flake**, for NixOS and anyone using Nix.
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

## Thanks

- [Noctalia](https://github.com/noctalia-dev/noctalia), whose shell is where the look and much of the design come from.
- [paw2](https://github.com/CodyWan1990/paw2) and paw2-shell, Rougarou's parent project. Rougarou began as a rewrite of them and now goes its own way.
- [Smithay](https://github.com/Smithay/smithay), the Rust library underneath the window manager.
- [Revenant](https://github.com/CodyWan1990/Revenant), which lent its screenshot tool.

The [credits](docs/SHELL-CREDITS.md) name everyone else. Rougarou is released under the [MIT license](LICENSE).
