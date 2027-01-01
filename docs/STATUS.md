# What works, and what doesn't yet

[Back to the README](../README.md) · [Using Rougarou](USING.md) · [Configuration](CONFIGURATION.md) · [Development](DEVELOPMENT.md)

Rougarou is an alpha, and alpha 5 is the last stop before the beta. [What to report, and what to send now](../README.md#found-a-bug). "Works" below means it is built and in use, not that every corner has been tested on every machine.

| Area | Works | Not yet |
| --- | --- | --- |
| Windows and workspaces | Five layouts, overview, scratchpads, direct sessions, running in a window, X11 apps through XWayland | Wider testing on different graphics cards |
| Shell | One bar and dock per monitor, whole and fractional scaling, menus, tooltips, transitions | Screen reader support, drawing on the graphics card |
| Bar and dock | Widgets, an audio visualizer, gestures, workspace alerts, auto-hide, magnification, tray and dock menus | Several bars on one monitor, a tray drawer, scrolling when a bar is too full |
| Launcher | Apps, calculator, currencies, emoji, windows, wallpapers, session and settings; window switcher; dmenu mode | Dragging pins into order |
| Control Center | Sound per app, Wi-Fi with passwords, VPN, Bluetooth, media, weather, charge limits, screen time, company Wi-Fi with a name and password, mobile data, Bluetooth codes, a calendar with your own events and reminders, brightness of external monitors with ddcutil | Company Wi-Fi with certificates (EAP-TLS), online calendar accounts and syncing |
| Settings | A welcome screen with four styles, profiles, search, widget editor, monitor arrangement, per-monitor overrides, export, clock, printers, users and updates | Adding or deleting bars, the settings marked "Not active yet" |
| Keyboard shortcuts | A keyboard and mouse to click on, recording, conflict checks, app and command shortcuts | |
| Themes and wallpaper | A quick switcher for looks and bars, saved looks with a picture for each monitor, your own color themes, colors from a picture, app theming, slideshows, light and dark by time of day | |
| Notifications | Actions, pictures, Do Not Disturb, the last 50 messages, also after a restart, replying inline | |
| Lock and session | Password login, locking before sleep and when idle, session menu, permission prompts (polkit) | Fingerprint login, transitions, widgets on the lock screen |
| Screenshots | Window, area or monitor; drawing on them; save or copy | Opening a picture file to draw on, several monitors in one shot |
| Clipboard | History, in memory only | Keeping history after a restart, pasting automatically |
| Desktop | Hooks, night light, hot corners, icons, a clock, weather and events on the wallpaper, USB drives | Dragging and renaming desktop icons |
| Monitors and input | Mirroring, ICC color profiles, touchpad swipes, touchscreens, pens | HDR |
| Recording | A monitor, a window's area or a selection with sound, as MP4 | Pausing |

Built, but not yet tried on real hardware: mirroring, color profiles, swipes, touchscreens, drawing tablets, mobile data, company Wi-Fi, Bluetooth codes, encrypted drives and external brightness.
