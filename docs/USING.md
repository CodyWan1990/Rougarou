# Using Rougarou

[Back to the README](../README.md) · [Configuration](CONFIGURATION.md) · [Development](DEVELOPMENT.md)

Commands such as `rougarou msg settings-open` run in a terminal inside the desktop.

- [Launcher](#launcher)
- [Den](#den)
- [Bar, dock and calendar](#bar-dock-and-calendar)
- [Control Center](#control-center)
- [Screenshots and drawing](#screenshots-and-drawing)
- [Overview and scratchpads](#overview-and-scratchpads)
- [Themes and wallpaper](#themes-and-wallpaper)
- [Settings window](#settings-window)
- [Notifications](#notifications)
- [Locking and being away](#locking-and-being-away)

## Launcher

![The launcher listing its search providers](images/launcher.webp)

Use the magnifier in the bar to search installed applications. Try `/win`, `/pan`, `/pinned`, `/settings`, `/wall`, `/session`, `/emo smile` or `/calc 12 * (7 + 3)`. Type `/` to browse providers. Type to filter, use the arrow keys and press Enter. Scroll with the wheel, or use Page Up and Page Down. Escape closes the panel.

In the full launcher, use **Recent**, **Pinned**, **All**, **Categories** and **Providers** beside the results. Views with no available items are hidden. The toolbar buttons switch between list and grid and change the sort order. Right-click an application or press **Shift+Enter** for its menu, with its own actions and pinning. **Session** lists the session actions. The simple layout keeps search at the top and places pinned apps first.

Settings › Launcher sets the character and word that ask for each kind of result (`/calc`, `/emo`, …), which kinds also show in a plain search, hidden panels, and extra actions of applications. A calculation or emoji is pasted into the window you came from. `20 usd to eur` converts money with the daily rates of the European Central Bank, which are fetched when you first ask for a conversion and at most every 12 hours. **Offline Mode** stops that, the weather and cover art downloads.

**Starting applications.** A custom command goes around the program where it says `$CMD`, or before it. Applications can also run as systemd services of their own.

**Settings → Launcher** controls layout, pins, toolbar shortcuts and history. With **Track Usage** enabled (the default), application and wallpaper activations update `usage_counts.json` and `recently_used.json` in the shell state directory. Disabling frequency sorting still records launches. Disable **Track Usage** to stop reading and recording history.

## Den

Den is an applications menu that opens from its button in the bar. Add the **Den** widget under **Settings → Bar**. Everything about it is in the settings of that widget, so two of them can be set up differently. `rougarou msg panel-toggle den` opens it too, for a shortcut; put the name of a widget behind it to choose one of several.

It shares favorites, history and search with the launcher. Right-click an application, or press **Shift+Enter**, to add it to the favorites. Recently Used stays empty while **Track Usage** is off in Settings → Launcher. **Tab** goes to the next category. A click on another window closes the menu unless **Stay Open** is on. Buttons that end the session ask first, and go ahead after a minute without an answer.

**Search actions** run a command with what you type after a pattern: `?wolves` searches the web, `!w wolves` Wikipedia, `#ls` opens a man page, `-notes` looks for files in your home folder, `!htop` runs in a terminal. Add your own under **More**. In the command `%s` is the text and `%u` the text for a web address. With a regular expression, `\0` is all that matched and `\1` to `\9` are its groups. `%s` and the groups are quoted already, so do not put quotes around them.

## Bar, dock and calendar

Select a workspace number to switch. The dock combines pins and matching running apps. Clicking an app cycles through its windows, or minimizes its only focused window. Drag a pin along the dock to move it. Right-click a dock app for its pin, windows and extra actions. Right-click a tray icon for its menu. Rest the pointer on a widget or dock app for a tooltip. `rougarou msg window-switcher` lists all windows. A user-writable build receives blank titles and app IDs by design. Those windows have numbered buttons and cannot be matched to pins.

**Settings → Dock → Dock to Bar** moves the dock into the bar, with its pins, open apps and launcher button. It shows up as the **Dock** widget under **Settings → Bar**, where you can drag it to another place; taking it off the bar brings the dock back. With the switch off, add that widget yourself to have both, with the same pins. Its icons follow the bar's height unless you turn that off in the widget and choose a size. Pins are moved by dragging on the dock only. On a monitor whose bar is off, the dock stays a dock.

The **Taskbar** widget lists open and minimized windows, oldest first. Pins are for the dock. In its settings you can show titles, combine the windows of an app into one icon, sort them another way, choose which windows are left out, and set what a click, a click on combined windows and the middle button do. Right-click a window to minimize or close it.

The default bar shows selected readings. The bar hides readings when space is limited. Wi-Fi and Bluetooth switches talk to NetworkManager and BlueZ directly. The network widget names the network you are on and shows a shield while a VPN is up; the Bluetooth widget can name the connected device. Both follow changes as they happen.

Long titles in the media and active window widgets can scroll, always or while you point at them (**Title Scroll**, an advanced setting). The media widget can also fill up as the song plays and turn its album art.

Widgets grouped in **Settings > Bar** share one capsule with its own colors, border and spacing. With **Accordion** on, it shows only its first widget until you point at it.

**Settings → Bar** controls visibility, placement, widget lists and styles, reserved space, layer and auto-hide. Move the pointer to the configured edge to reveal a hidden bar. Smart mode hides it on occupied workspaces. The shell uses `[bar.default]` or, if absent, `[bar.main]`. Workspace alerts use the displayed numbers starting at 1 and clear when you return.

The gear on a widget in **Settings → Bar** opens its own panel, where the choices are drawn with the widget itself, on made-up readings: the clock shows its formats and the time around the world, the system monitor its gauges, the spacer the gap you drag. Click a picture to choose it. Each panel has up to three tabs: **Basics** for what the widget shows, **Look** for its style, colors, icon and sizes, and **More** for what you seldom need, such as when it hides, moving it to another part of the bar and resetting it. Options that do nothing yet are left out. The battery can show the time left or the watts, notifications a count instead of a dot, the keyboard layout a short code, and a spacer a line or a dot. How all widgets look is set once, under **Widget Defaults**: their style, colors, spacing and text, and whether they are drawn or plain icons. A widget follows that until you give it a look of its own. Its panel then says **Has its own look**, and **Follow the bar** takes that back. Styles and colors for one widget, and the finer settings that all widgets share (fonts, capsule, clicks), are advanced settings.

**Settings → Bar → Widget Defaults** sets how all widgets on the bar look: None, Capsule, Tint, Outline, Underline, Raised, Glass or Solid. A widget can have a style of its own in its panel, and **Use for the whole bar** there makes that style the bar’s. Many widgets draw what they show, such as a clock face with the time or a ring with the battery of your headphones. **Picture → Plain Icon** there brings the simple icons back.

The **Audio Visualizer** widget moves with what the speakers play. It listens with `pw-record` while a media player says it is playing, and hides the rest of the time unless **Show When Idle** is on.

**Settings → Bar → Presets** saves the bar under a name: its place, size and widgets, with their settings and what single monitors have of their own. **Use** switches to a saved bar, **Update** replaces it with the bar as it is now, and typing over its name renames it. Pressing **Use** asks again if the bar there is now isn't saved. The preset **Default** is the bar Rougarou starts with. Presets are kept as `[bar_presets.NAME]` in the shell's settings, so **Export config** includes them. A preset holds only the bar. To keep it with colors and wallpaper, save a look with **Include the bar**. `rougarou msg bar-switcher` [switches between them quickly](#switching-quickly).

**Your own button.** Add a **Custom Button** to the bar in **Settings → Bar**. Click it to choose its icon or image, label, tooltip and what each mouse button does, such as starting an app or running a command. Once a left click does something of its own, a middle click opens these settings. Vertical bars leave the label out.

Select the clock for a monthly calendar. Use the wheel, arrow keys or Page Up and Page Down to change months. Home returns to today. See [adding events](#calendar-desktop-icons-and-drives) below.

## Control Center

![Control Center on its Home page](images/control-center.webp)

The **Control Center** button at the left of the default bar opens Home with the wallpaper, system readings, media, calendar and shortcut cards. Select a sidebar entry, use the switcher below the title or press Tab and Shift+Tab to change pages. Right-click a Wi-Fi, Bluetooth, audio or notification shortcut to open its page. Drag a level slider and release to apply it. Small outputs retain the compact grid.

Open **Settings → Panels** to change the Control Center’s sidebar modes, panel width, shortcut labels, session button, hidden tabs and shortcut order. The settings use the original `[control_center]` keys. The wide Home view displays up to six supported shortcuts. An empty list hides them.

It attaches to the bar and reads its data over D-Bus (players, battery, power profiles) and through `pactl` (devices and applications), `nmcli`, `bluetoothctl`, `brightnessctl` and `pw-record` (the audio visualizer). A tab says so when its tool is missing.

The sound panel reads speaker and microphone levels with `wpctl` and the default backlight with `brightnessctl`. An unavailable reading appears as a dash. Control changes trigger a brief level indicator after a successful readback. The indicator follows `[system.monitor] enabled`, `[osd] hide_delay_ms` and the volume and brightness flags in `[osd.kinds]`.

**Weather** uses `curl` and stays off until `[weather] enabled` is set and a location is known. The forecast and address lookup come from open-meteo.com. `auto_locate` asks ipapi.co for a location based on the public IP address.

**Screen Time** counts focused applications only while `[shell] screen_time_enabled` is set.

**Keyboard backlight** commands affect all detected keyboard LEDs.

## Screenshots and drawing

![A selection with an arrow drawn on it and the toolbar below](images/screenshot-tool.webp)

Press **Print**, or run `rougarou msg screenshot-region`. Every monitor freezes. Click a window or a monitor, or drag over an area. Drag inside the selection to move it and its handles to resize it. The arrow keys move it by one pixel, with Shift by ten. A right click starts over and **Esc** cancels. A selection stays on one monitor.

The toolbar beside the selection has move (**V**), pen (**P**), arrow (**A**), rectangle (**R**) and highlighter (**M**), five colours (**1** to **5**) and undo (**Ctrl+Z**). **Enter** or **Ctrl+C** copies, **Ctrl+S** saves a PNG in `~/Pictures/Screenshots`, **Shift+Enter** does both and **Ctrl+O** saves and opens it. Settings › Screenshots changes the folder and the file names, and can ask for a name before saving. A command set to receive the picture gets the PNG on its input, and the path in `ROUGAROU_SCREENSHOT_PATH` if it was saved. A saved file goes to your real home directory even with a temporary settings profile.

`screenshot-window` opens the tool with the focused window selected, `screenshot-fullscreen` with the monitor under the pointer, and `screenshot-annotate` with that monitor and the pen. New installs have **Shift+Print** for the window and **Super+Print** for the monitor. Change them, or add them to an older config, in Settings › Keyboard & Shortcuts.

Use `rougarou msg annotate` for a transparent drawing overlay. Press **F** to freeze the screens and copy or save the result. Every program in the session can capture whole screens, so only run applications you trust.

### Recording the screen

The screenshot tool has a record button, and `rougarou msg record-toggle` starts and stops too, so you can put it on a shortcut. A red dot with the time shows in the bar while it runs. Recordings need `ffmpeg` and go to your Videos folder. Settings › Screenshots has the sound, the frame rate and the folder.

## Overview and scratchpads

![The overview: a workspace in the middle and the scratchpad shelf at the right](images/overview.webp)

The overview shows all your workspaces at once, with your scratchpads on a shelf beside them. A **scratchpad** is an app that slides in over whatever you're doing, and hides again when you press its key.

Open it with `rougarou msg overview-toggle`, or give **Toggle overview** a key in Settings › Keyboard & Shortcuts.

| Do this | To |
|---|---|
| Arrow keys, then **Enter** | Pick a window and go to it. Move past the last one to step onto the shelf. |
| Type | Search windows and scratchpads. **Enter** opens the best match. |
| **Ctrl** + **H J K L** | Move like the arrow keys, because plain letters search |
| Drag a window to another workspace | Move it there. **New workspace** appears while you drag. |
| Drag a window onto the shelf | Put it away for now |
| **Escape** | Clear the search, then close the overview |

### Make an app a scratchpad

1. Open the overview and click **Add an app** on the shelf.
2. Pick an open window or an installed app.
3. Click **Set a key** and press the keys you want.

Click a card to open the scratchpad. Point at it for the pencil (its settings), the cross (close the window) and the bin (stop it being a scratchpad, asks twice).

**Windows you dragged there** are marked **Temporary** and are gone from the shelf once closed. The pin keeps one as a real scratchpad without restarting it. The arrow puts it back on your workspace. There is room for nine.

Only the window a scratchpad starts goes into it. Other windows of the same app stay on your workspaces.

**If a card says "No new window came"**, the app either opened a window Rougarou didn't recognize, or only runs once and showed the window it already had. Click that line and pick the window to use.

### Size, place and the rest

**Settings › Scratchpads** shows the scratchpad on a small copy of your monitor. Drag it to move it, drag its corner to resize it, or click a side of the screen to have it slide in from there. Below are its keys, **Start at login** and **Hide when unfocused**.

If you move or resize the real window with the mouse, it stays that way until you change its size or place in Settings, or press **Reset** there.

The shelf can also go along the left, top or bottom: Settings › Windows & Workspaces › **Scratchpad shelf**, an advanced setting.

## Themes and wallpaper

![Themes & Wallpaper: your desktop on top, and palettes to try on below](images/themes.webp)

Everything about the look is on one page: **Settings › Themes & Wallpaper**. A right-click on the bar button, the launcher, Control Center, and `rougarou msg panel-open themes` or `panel-open wallpaper` all lead there.

Your monitors are at the top, as they stand on your desk. **Point at anything below to try it on. Nothing changes until you click.** The arrow next to **Save this look** takes back the last change. Click a color in the strip beside them to copy its code.

**A picture for each monitor:** click a monitor at the top, then a picture. Click the monitor again to go back to all of them.

| Tab | What you do there |
|---|---|
| **Looks** | Use a saved look. Each card shows its picture and says which colors and mode it has. The dots on a card rename, update or move it. The bin asks twice. |
| **Colors** | Choose a palette, take colors **from your wallpaper** (the cards with a picture icon), or make your own. Each card is painted in its own colors. |
| **Wallpapers** | Browse your folders. The star keeps favorites, together with the colors they had. The gear has the folder, fit and slideshow. Transitions are under **Settings › Animations**. |
| **Apps** | Choose which other apps get the same colors |
| **More** | Fonts, corners, borders, icons and accessibility |

### Saved looks

**Save this look** keeps the colors, the picture on each monitor, and dark, light or auto. Turn on **Include the bar** to keep the bar's place, size and widgets too. A look only changes what it holds, so older ones without a mode leave yours alone.

If a picture of a look is gone, nothing changes and you get a message. Pictures for a monitor that isn't plugged in are kept for when it is.

### Switching quickly

Click the palette button in the bar to see your saved looks as large cards over the screen. `rougarou msg look-switcher` does the same, and `rougarou msg bar-switcher` shows your saved bars, drawn with their real widgets. Give them keys in Settings › Keyboard & Shortcuts, for example **Super+T** and **Super+Shift+T**.

| Do this | To |
|---|---|
| **←** **→**, the wheel, or the same key again | Move through them |
| **Enter**, or a click on a card | Use it |
| Keep **Super** down, press the key again until the right one is in front, let go | Use it without another key |
| **Tab**, **↑** or **↓** | Go from looks to bars and back |
| **Escape**, or a click beside the cards | Leave everything as it is |

If the bar you have now isn't saved, using another one asks first. The undo arrow next to **Save this look** takes back a switch.

### Starting over with a style

On a new install, the welcome screen opens when you log in, until you tick it off. If you skip it, it also stops once you change a setting. It has four steps, and nothing changes before the last one:

1. **Style**: the four styles below, with the idea behind each and what its bar, dock and motion are like. Click the chosen one again to keep the desktop you have.
2. **Windows**: how that style arranges windows, drawn with one, two and three of them, and the keys for it. It shows the keys you have set. The style’s own layout is picked first. Choose another from the list to start every workspace in that one instead.
3. **Colors**: Rougarou’s own first. Everything on the screen shows the ones you pick.
4. **Ready**: a last look at all of it, and the button that applies it.

Use the mouse, or the arrow keys to pick, Enter for the next step, Backspace for the one before, Space for the box and Escape to skip. You can also click the numbers at the top. `rougarou msg welcome` opens it at any time.

**Settings → Danger Zone**, at the bottom of the list, resets to one of the same four, in the colors it comes with. Pick one to see what it replaces and what stays, then say yes twice. **Show the welcome screen when I log in** on the same page brings it back at every login until you turn it off.

| Style | What you get |
|---|---|
| **KISS** | Bare bones, like dwm: a master window and a stack, a plain bar and no animations |
| **Desktop** | Like KDE: floating windows with titlebars, desktop icons, and a panel at the bottom with a menu, pinned apps, taskbar and tray |
| **Rice Me Softly** | Even gaps, round corners, a floating bar and no dock |
| **Full Moon** | Rougarou in full: scrolling tiles, glass widgets, a dock and colors from your wallpaper |

A style replaces what things look like and where they are: the bar and which widgets are on it, the dock, effects, animations, tiling and colors, also where single monitors had their own. What you set up to do something stays: key binds, window rules, scratchpads, startup apps, mouse and touchpad settings, monitors, and what widgets show and do, such as clicks, commands and hidden tray icons. The format of a clock and window titles in the taskbar are looks, so a style sets those. Pinned apps, wallpapers, the interface font and saved bars stay too. A widget that is not on the new bar keeps its settings for when you add it again. If you changed anything before, the welcome screen asks twice too, unless you only pick other colors. The undo arrow next to **Save this look** takes it back until the shell restarts. To keep the bar you have, save it under **Settings → Bar → Presets** first. Windows that are already open stay where they are, and workspaces with a layout you picked keep it.

Rougarou never edits your own files in `~/.config/rougarou/shell/`. What they set for single monitors, or beyond what a style sets, still counts after choosing one.

### Your own colors

**New theme** starts from the colors on screen. The pencil on a card starts from that one. The bundled palettes themselves never change: you edit a copy. A theme has dark and light colors, and text that's hard to read gets a warning with a **Fix** button. Your themes are saved in `~/.config/rougarou/shell/palettes/`.

Colors from your wallpaper come in three styles: **Balanced**, **Vivid** and **Muted**. A new install starts with Vivid. The colors follow when the picture changes. With several monitors, you choose whose picture leads.

### Window colors

The focus ring, the borders of the other windows, titlebars and the overview backdrop follow the theme. **Unfocused window borders** under **Effects**, Windows turns the borders of the other windows off. For a focus ring of your own, choose **Focus ring color** under **More**, Borders. Both are advanced settings. Colors you set in `config.toml` are kept.

### Colors for other apps

**Apps** can color Alacritty, btop, Cava, Emacs, Foot, Ghostty, GTK, Helix, KDE, Kitty, Qt, Starship and WezTerm. Everything is off until you turn it on.

- **Kitty, Starship and WezTerm** keep your own config as it is. Rougarou makes one of its own from it, in `~/.config/rougarou/`, and only what you open in Rougarou uses that. Other desktops show your own colors. Keep editing your own file; changes arrive by themselves, for Kitty when it reloads its config.
- **The other apps** have one config for every desktop, so their colors show everywhere. Rougarou writes a theme file and adds a line to the app's own settings. Before the first change, it copies those settings to `~/.local/state/rougarou/backups/`.
- Turning an app off puts its settings back. If you edited them in the meantime, your edits stay.
- `rougarou theme --restore` turns all of them off at once. Run it before you uninstall Rougarou.
- A link sign means that the settings are a link, for example into a dotfiles folder. The file it leads to is the one that changes.
- Helix and Qt need you to choose the theme `rougarou` in them once.
- A look at the tile tells you whether it worked.

**Sync App Color Scheme** tells GTK apps and browsers whether to be dark or light.

### Where pictures come from

Pictures come from the folder in `[wallpaper]`: `directory_light` or `directory_dark` for the mode you're in, or else `directory`, the folder of the current picture, or `~/Pictures`. Which formats work besides PNG depends on the GdkPixbuf loaders you have installed.

## Calendar, desktop icons and drives

**Calendar.** Open the calendar, choose a day and press the button with the plus. Give the event a title and, if you like, a time such as `14:00-15:30` or `2pm-3pm`. Without a time it takes the whole day. It can repeat every day, week, month or year. Select an event to change or delete it; for a repeating event that counts for every time.

You are reminded 10 minutes before an event, and at 09:00 of what takes the whole day. Change both in Settings › Calendar & Location. Times look like those of your clock unless you choose another format there. Events are saved in `~/.local/state/rougarou/events.json` on this computer only, and are not synced with online calendars yet.

**On the desktop.** Settings › Desktop turns on icons for your desktop folder, and a clock, the weather and today's events. Both start turned off. A downloaded `.desktop` file does not run until you make it executable.

**Drives.** A USB stick shows a message with Open and Eject. The drive button in the bar lists them. If you changed your bar before, add the `drives` and `privacy` widgets to it yourself.

**Who is watching.** The privacy widget appears in the bar while an app uses the microphone, the camera or the screen.

## Settings window

![Keyboard & Shortcuts, with every bound key lit up on a keyboard](images/keybinds.webp)

Use the gear in the bar or Control Center or run `rougarou msg settings-open` inside the desktop. Settings opens as an ordinary managed window, so a scrolling or tiling layout places it like any other. Drag its header to move it when it floats.

The sidebar lists the pages: Themes & Wallpaper, Effects, Animations, the bar, Dock, Desktop, Launcher, Panels, Windows & Workspaces, Scratchpads, Displays, Keyboard & Shortcuts, Notifications, Power & Session, Lock & Privacy, Screenshots, Calendar & Location, Audio & Media, System, Monitoring & Hooks and Profiles. Type anywhere to search all of them. The less common settings are hidden until you turn on **Advanced** at the top of any page. Searching finds them either way, and a page says so when a hidden setting was changed. **Overridden** shows only what you changed. A changed setting has an **Override** badge and a **Reset** button. Escape closes a popup or clears the search before it closes the window. Hardware changes can outlast the session.

The bar sets the look of the rest. What is selected, hovered or switched on in Settings, the Control Center, the launcher, the dock, menus, notifications and the volume display is drawn in the default style of the first bar, even while that bar is off. A style for one monitor only changes the bar there. With advanced settings on, Themes & Wallpaper → **More** → **Highlights** gives any of these a style of its own; **Follow the Bar** takes it back.

**Settings are cards, a tab for each group.** Point at one, or move to it with Tab, to read what it does. `rougarou msg settings-open "dock shape"` opens a page at a group.

### Profiles

A profile holds what your desktop does: key binds, window rules, autostart, scratchpads, input, pinned apps, hooks, idle and lock timing, and what widgets do. How it looks, your monitors and your location are not in it. The format of a clock and window titles in the taskbar count as looks. So you can use one with any theme or style and on any computer.

Under **Settings → Profiles**, give it a name and press **Save my settings**. **Use** lists every change, with what can run programs at the top, and switches when you say yes. **Update** saves your settings over it. **Undo the last change** takes back a switch until the shell restarts, unless you changed the same settings since. Programs in autostart start at the next login.

In a terminal:

```sh
rougarou msg profile-save Work   # also replaces one with this name
rougarou msg profile-list
rougarou msg profile-show Work   # what using it would change
rougarou msg profile-use Work    # switches without asking
```

To keep your profiles in git:

```sh
cd ~/.config/rougarou/profiles
git init
git add .
git commit -m "My settings"
```

After changing settings, save the profile again and commit. After a `git pull`, use it again. Commands are saved the way you wrote them, so check that no password is in one before you share it. [Configuration](CONFIGURATION.md#profiles) has the details.

### Animations

**Settings › Animations** has a tab for each kind, and none of them changes another:

| Tab | What it animates |
|---|---|
| **Workspaces** | Switching slides one workspace out and the next one in. **Horizontal** brings the next one in from the right, **Vertical** from below. |
| **Windows** | Windows that move or open, scratchpads and the overview |
| **Shell** | Panels, menus, notifications, the bar and the dock |
| **Wallpaper** | The effects for changing pictures. With none picked, the picture changes at once. |

How long each takes is an advanced setting.

### Keyboard & Shortcuts

Open **Settings → Keyboard & Shortcuts** or run `rougarou msg settings-open rougarou-shortcuts` inside the desktop. Click a key on the keyboard, or a button or the scroll wheel on the mouse beside it, to set what it does; click Super, Ctrl, Alt or Shift there to switch modifiers. Mouse buttons can only be given **Drag tab group**; the wheel takes any other action, app or command. Search by action or key combination. Select a shortcut to record a new combination in its place, or the empty field below it to add another. The close button beside a shortcut removes it, and **Reset** restores the action’s defaults. Escape cancels recording. **The session quit shortcut remains active during recording.** To bind a program, record a combination in the commands list, then type the command or pick an application.

### Maximizing a window

**Super+M** on a new install, or **Maximize window** in Settings › Keyboard & Shortcuts, fills the screen with a window but leaves the bar in view, and the dock if it reserves space. Press it again to put the window back. The maximize button of an app does the same.

In a tiled layout the other windows hide meanwhile. Moving to one of them, or opening a new one, puts the maximized window back in its place. An app that asks to be maximized while it starts is tiled as usual.

Older configs keep their keys, so there you set one yourself.

### Floating windows

Drag any edge or corner of a floating window to resize it. The pointer turns into an arrow where you can grab, just outside the window or right on its edge. This works in every layout, for dialogs and scratchpads too. A maximized window has to be put back first.

You can move a window partly off the sides or the bottom of the screen. Dropped between two monitors, it moves fully onto the one with the pointer.

### Floating layout

Double-click a titlebar, or use its middle button, to maximize the window and to put it back. Right-click it for a menu with everything you can do with the window, such as floating it or opening another one of the app.

Drag a window to a side, a corner or the top of the screen to snap it, or use the `swap_*` bindings. `rougarou msg rougarou-layout floating` switches to it.

The **Rougarou Layout** button on the bar shows all layouts to pick from. Scroll on it to step through them, or right-click for the one before. It changes the monitor its bar is on.

### Default apps

The choices in Settings › Default Apps are kept in `mimeapps.list` and `xdg-terminals.list`, which other programs read too. `rougarou msg launch-default terminal` starts one, for a shortcut; `browser`, `files`, `mail` and the others work the same way.

The **Text editor** picker also finds Vim, Vi, Neovim, Nano, Helix and Micro on your PATH. Choosing a terminal editor without a desktop entry registers it for plain text in your account. Run `rougarou msg launch-default text` to open it in your chosen terminal.

### System

Settings › System has the clock, printers, users and updates, all in the window itself. Whatever needs an administrator asks for the password in a window of Rougarou's own. Other programs that use polkit get the same window. Turn it off with `[shell] polkit_agent = false` if you run another agent.

- **Printers** are found on the network and by USB, or added by address. Those that need a driver let you choose one. Paper, color and quality are under **Manage**.
- **Updates** cover packages and Flatpak apps. On Fedora, Debian and Ubuntu you see everything that would be updated, added or removed before you say yes. On Fedora, a package source with a new signing key stops the update, so that you can look at the key in a terminal. They go on in the background, and shutting down from Rougarou waits until they are done. What they said is in `~/.local/state/rougarou/update.log`.

## Notifications

**Notifications** shows the 50 most recent shell and IPC messages in memory. Do Not Disturb suppresses popups while keeping history. The optional D-Bus notification service only starts in supervised direct sessions. Nested mode leaves the host service alone.

On a laptop, a warning appears when the battery drops to the **Battery Warning Threshold** in **Settings › Power & Session** (10% by default, 0 turns it off). It shows even with Do Not Disturb on, and goes away when you plug in the charger.

## Locking and being away

Logging out from the lock screen, with its button or the `quit` key, only works when a login screen started the session. A session started from a console would end at that console, where you are still logged in.

**When you're away** (Settings › Power & Session): lock, switch the screens off, sleep or run a command. Locking after 10 minutes is on from the start.

Lock with **Super+Alt+L** if it is bound to `rougarou msg session lock`, from the session menu, with `loginctl lock-session`, or by letting the system sleep (`[lockscreen] lock_before_suspend`). The compositor shows nothing but the lock screen until it is unlocked, also while the shell restarts after a crash. **Escape** clears the field.

Two options in Settings › Lock & Privacy are off from the start:

- **Grace Period**: when the screen locks because you were away, moving the mouse or pressing a key opens it again without a password for that many seconds. Locking it yourself, sleep and a restarted shell always ask for the password.
- **Desktop Capture**: shows your desktop behind the login box instead of the wallpaper. It is always blurred enough that text cannot be read, also with **Blur Intensity** at 0.

Passwords go to the `login` PAM service. Test yours without locking anything:

```sh
bash -c 'read -rsp "Password: " p; echo; printf %s "$p" | rougarou check-password && echo accepted'
```

### If you are locked out

If you are ever stuck, log in on another console (**Ctrl+Alt+F3**) and run `loginctl unlock-session` with the number `loginctl` lists for the desktop.
