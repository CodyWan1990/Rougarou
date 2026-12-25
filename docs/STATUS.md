# What works, and what doesn't yet

[Back to the README](../README.md) · [Using Rougarou](USING.md) · [Configuration](CONFIGURATION.md) · [Development](DEVELOPMENT.md)

Rougarou is a pre-alpha. "Works" below means it is built and in use, not that every corner has been tested on every machine.

| Area | Works | Not yet |
| --- | --- | --- |
| Windows and workspaces | Five layouts, overview, scratchpads, direct sessions, running in a window, X11 apps through XWayland | Wider testing on different graphics cards |
| Shell | One bar and dock per monitor, whole and fractional scaling, menus, tooltips, transitions | Screen reader support, drawing on the graphics card |
| Bar and dock | Widgets, gestures, workspace alerts, auto-hide, magnification, tray and dock menus | Several bars on one monitor, a tray drawer, scrolling when a bar is too full |
| Launcher | Apps, calculator, currencies, emoji, windows, wallpapers, session and settings; window switcher; dmenu mode | Dragging pins into order |
| Control Center | Sound per app, Wi-Fi with passwords, VPN, Bluetooth, media, weather, charge limits, screen time | Company Wi-Fi logins, mobile data, Bluetooth codes, calendar accounts and events, brightness of external monitors |
| Settings | Search, widget editor, monitor arrangement, per-monitor overrides, export | Adding or deleting bars, calendar accounts, the settings marked "Not active yet" |
| Keyboard shortcuts | A keyboard and mouse to click on, recording, conflict checks, app and command shortcuts | |
| Themes and wallpaper | A quick switcher for looks and bars, saved looks with a picture for each monitor, your own color themes, colors from a picture, app theming, slideshows, light and dark by time of day | Pure black backgrounds |
| Notifications | Actions, pictures, Do Not Disturb, the last 50 messages | Keeping messages after a restart, replying inline |
| Lock and session | Password login, locking before sleep and when idle, session menu | Fingerprint login, a grace period, widgets on the lock screen, permission prompts (Polkit) |
| Screenshots | Window, area or monitor; drawing on them; save or copy | Opening a picture file to draw on, several monitors in one shot |
| Clipboard | History, in memory only | Keeping history after a restart, pasting automatically |
| Desktop | Hooks, night light, hot corners | Widgets on the desktop |
