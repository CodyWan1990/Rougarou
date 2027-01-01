# Changelog

What is new in each version of Rougarou, newest first. [What works, and what doesn't yet](docs/STATUS.md) has the whole picture.

## 0.2.0 alpha 5.2 (2027-01-01)

A small update that fixes Settings with several monitors, fills in some standard things that were missing, and adds a way to install on Nix. Thank you to [PrinceOfDarkness98](https://github.com/PrinceOfDarkness98), who wrote everything under Filled in.

### Filled in

- **Resize with Super and the right mouse button.** Hold them anywhere on a window and drag. It works on tiles, floating windows and scratchpads. Turn on **Super + right-click resize** under **Settings → Mouse, Touch & Pen**. While it is on, Super and a right-click on a titlebar resize the window instead of opening its menu.
- **Scratchpads in the middle of the screen.** Turn on **Center on screen** for a scratchpad. It still slides in from the side you chose.
- **Restart Rougarou without logging out.** Give **Restart Rougarou** a key under **Settings → Keyboard & Shortcuts → Session**. It has none at first. Your open apps close, so save your work.
- **A Nix flake**, with a package and a NixOS module. [Development](docs/DEVELOPMENT.md#building-with-nix) says how to use it.

### Fixed

- **Settings respects your primary monitor.** The pictures of scratchpads, the lock screen, panels, notifications, the bar and the dock showed whichever monitor came first by name, such as a vertical one on the side. They now show the primary one, and with several monitors you can pick another above the picture.
- **Primary monitor**, under **Settings → Displays**, was called **Focus at startup** and hidden among the advanced settings.

### Good to know

- If you go back to alpha 5, first remove the key for **Restart Rougarou** and turn off **Super + right-click resize** and **Center on screen**. Alpha 5 doesn't know them.

## 0.2.0 alpha 5 (2027-01-01)

A welcome screen that walks you through four kinds of desktop, profiles for your settings, and a big round of fixes.

### The last stop before beta

Alpha 5 is the precursor to the beta, so now is the time to shake out what is broken.

- **Please report bugs, breakage and concerns.** [Open an issue](https://github.com/CodyWan1990/Rougarou/issues) for anything that doesn't work, broke with an update or worries you. [Found a bug?](README.md#found-a-bug) says what to include.
- **Please hold feature requests until beta testing starts.** That goes for issues and for pull requests that add features.
- **Pull requests are open for two things right now:** fixes, and ways to install Rougarou on other distributions. For a new distribution, please also write down any problems you ran into on it.

Thank you to everyone who tries Rougarou, reports something or sends a fix. All of your input helps.

### New

- **A welcome screen.** On a new install, pick one of four styles: **KISS**, bare bones like dwm; **Desktop**, floating windows and a panel like KDE; **Rice Me Softly**, gaps and round corners without a dock; or **Full Moon**, Rougarou in full. Four short steps explain the thinking behind each style, show how it arranges windows and with which keys, let you start in another layout instead, and help you pick colors. Nothing changes before the last one. You can skip it, tick a box to not see it again, and open it any time with `rougarou msg welcome`.
- **Danger Zone**, at the bottom of Settings, resets to one of the four. Each has a picture. Pick one to see what it replaces and what stays, then say yes twice. You can also choose there whether the welcome screen shows when you log in, or open it. It only changes looks: your key binds, window rules, scratchpads, monitors, widget actions, pinned apps, wallpapers and saved bars stay.
- **Profiles** save what your desktop does, apart from how it looks: key binds, window rules, autostart, scratchpads, input, pinned apps, hooks and what widgets do. Save as many as you like under **Settings → Profiles** and switch between them. You see every change first, with the commands at the top, and can undo it. Each profile is one plain file in `~/.config/rougarou/profiles/`, ready for git or your dotfiles. In a terminal, use `rougarou msg profile-save`, `profile-list`, `profile-show` and `profile-use`.

### Changed

- **Settings is steadier and easier to read.** The switches at the top stay in place from page to page, short pages show everything at once, and the previews for the session panel, idle, the clipboard and the lock screen fit small windows.
- **Apps in a sandbox, such as Flatpaks, can no longer record the whole screen or draw over it by themselves.** They have to ask through the desktop portal. Tools such as `grim` and `wf-recorder` work as before.

### Fixed

- **Apps keep Rougarou's colors however you start them.** Kitty, Starship and WezTerm used your own colors when they came from the launcher, the dock or an app key.
- **A crowded bar stays readable.** Window and media titles get shorter, or make way for their icon, before the clock runs into them.
- **Recordings are safer.** One that is cut short is kept, an empty one is not, recording no longer hangs when ffmpeg has a lot to say, and the files can only be read by you.
- **Unplugging a monitor or waking up** no longer leaves half-finished drags or lost scratchpads behind, and monitors are looked for again when you come back to the session.
- Games and other apps only hold on to the pointer while they have the keyboard, and let go when they lose it.
- Several crashes: resizing very short windows in a column, very narrow Settings windows, and broken pictures in notifications or wallpapers.
- Clearing an optional value of a named entry in Settings, such as a notification filter, now sticks.
- Pasting into an app that stopped responding no longer piles up work in the background, and system updates can't be started twice at once.

### Good to know

- If you already have your own settings, the welcome screen doesn't open by itself after the update. Open it with `rougarou msg welcome` or from **Settings → Danger Zone**.

## 0.2.0 alpha 4 (2026-12-29)

Floating windows and titlebars that work the way you expect, an applications menu, and a taskbar and dock for the bar.

### New

- **Workspaces slide when you switch.** Choose **Horizontal** or **Vertical** under **Settings → Animations → Workspaces**. It is on if window animations are on.
- **The dock can live in the bar.** Turn on **Settings → Dock → Dock to Bar** and your pins, open apps and launcher button move there. To have both, leave it off and add the new **Dock** widget to the bar.
- **A taskbar with everything on it.** The **Taskbar** widget can show titles, combine the windows of an app and list them on a click, sort them, and follow the bar's height. Right-click a window for its menu. Windows stay in the order they were opened, also while minimized. Clicking the window in use now minimizes it; turn that off with **Click to Minimize**. The window in use has the accent color, other open ones a quiet tile, and minimized ones are faded without a tile.
- **App icons in titlebars**, from the icon theme you use. Grouped windows show one on each tab.
- **A window menu.** Right-click a titlebar to minimize, maximize, float or close the window, make it fullscreen, or use what its app offers, such as a new window.
- **Den, an applications menu.** Add the **Den** widget to the bar for a menu with your favorites, recent apps and categories, a search, and buttons for settings, locking and leaving. The button has a wolf on it that follows the height of the bar, unless you give it another icon or size. The menu shows icons, a list or a tree, and its parts can be moved, resized or hidden. Its search also knows `?` for the web, `!w` for Wikipedia, `#` for man pages, `-` for files and `!` for a command, and you can add your own.

### Changed

- **Floating windows resize from their edges.** Point at an edge or corner, the pointer turns into a resize arrow, and drag. Super is no longer needed, though it still works. Windows keep to the smallest and largest size their app allows, and stay steady when resized from the left or top.
- **Floating windows can hang off the screen**, at the sides and the bottom.
- **Better looking titlebars.** They follow the round corners of the window, center the title on it, and have round buttons. The window in use has a light tint of the focus color with clear text instead of colored text, and the middle button shows when a window is maximized. They are a bit taller, unless you set the height yourself.
- **Animations have a page of their own** in Settings, with separate switches and speeds for workspaces, windows, the shell and the wallpaper. Before, one switch and one speed did windows and shell together, and also turned the wallpaper's transitions off.
- **A scratchpad only takes the window it starts.** Opening the same app the usual way gives you a normal window, and the scratchpad's key no longer pulls in one you already had open. Apps that only run once, such as chat apps, can't open a second window: close the first one, or pick it for the scratchpad on the overview's shelf.

### Fixed

- The titlebar of a floating window now takes the mouse. Before, hovering, clicking and scrolling went to a window behind it.
- **Floating windows no longer get stuck behind tiled ones.** Tiles that slid into a new place could cover them, and also the menus, tooltips and splash screens of X11 apps.
- Dialogs that opened in the corner of a tile, partly under the bar, now open in the middle of the screen.
- Settings and the bar no longer crash when you click to add a scratchpad key, or any other shortcut, while one is already being recorded. The same goes for **Set a key** in the overview.
- Restoring a minimized window from another workspace no longer leaves the windows of the current one on the screen.

### Good to know

- If you had animations turned off, wallpaper transitions are back after this update. Clear all effects under **Settings → Animations → Wallpaper** to turn them off.

## 0.2.0 alpha 3 (2026-12-27)

One look for the whole desktop, calmer settings and a new Themes page. Your settings stay, though a few things look different after the update.

### New

- **Everything follows the bar.** Pick a style for the bar, and what is selected or pointed at in the launcher, dock, Control Center, menus, notifications, volume display and Settings is drawn the same way.
- **The look of all widgets is set in one place**, under **Settings → Bar → Widget Defaults**: style, colors, spacing, and little drawings or plain icons. A widget with a look of its own says so, and **Follow the bar** takes that back.
- **Themes & Wallpaper is easier to choose from.** Every palette is a card in its own colors, looks are bigger and say what they are made of, and the preview shows its colors as one strip you can copy from.

### Changed

- **A new default look.** Colors now come from the wallpaper, in the **Vivid** style, and the bar is slightly see-through with tinted widgets. Panels are glass, corners are tighter, times are 12-hour, notifications and the volume display are at the bottom, and the dock makes room when windows are open. What you set yourself stays, also a palette you chose. The rest changes with this update.
- **New installs also start with styled windows:** gaps, rounded corners, shadows, blur and animations. The windows of an existing install stay as they are.
- Saving a screenshot asks for a name first. Turn that off in **Settings → Screenshots**.
- **Settings shows far fewer options at first.** The finer ones are hidden until you turn on **Advanced** at the top of any page. Searching finds them either way, and a page tells you when a hidden setting was changed.
- The bar page has five tabs instead of eight, and the dock three instead of six.
- The clock, Control Center and session buttons on the default bar now look like the other widgets.
- Softer highlights when you point at something, and short fades between pages in Settings.

### Fixed

- Text on selected and hovered rows stays readable in every style, light and dark.
- Previews of widgets no longer use dark colors in light mode.

### Good to know

- To go back to the old colors, choose **Tokyo-Night** under **Themes & Wallpaper → Colors**.
- If you want the old amount of settings back, turn on **Advanced** once. It stays on.
- If a part of the desktop should not follow the bar, give it a style of its own under **Themes & Wallpaper → More → Highlights**. That is an advanced setting.

## Earlier versions

The notes of alpha 2.2 and older are with their [releases on GitHub](https://github.com/CodyWan1990/Rougarou/releases).
