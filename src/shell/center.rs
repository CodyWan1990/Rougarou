//! Control Center: its place against the bar, sidebar, header, tab changes, Home tab and input.
use super::*;
use draw::Rect;
use feed::{Args, Feed, Kind as Source, Weather, args};
use look::Edge;
use std::{cell::Cell, collections::HashSet, sync::OnceLock};
use style::{FONT_BODY, FONT_CAPTION, FONT_MINI, FONT_TITLE, SPACE_MD, SPACE_SM, SPACE_XS};
use ui::{Action, Hit};
use view::{Variant, View};

const TABS: &[(&str, &str, &str, usize)] = &[
    ("control-center", "Home", "home", 0), ("network", "Network", "wifi", 1), ("bluetooth", "Bluetooth", "bluetooth", 1),
    ("sound", "Audio", "volume", 2), ("monitor", "Display", "device-desktop", 2), ("media", "Media", "disc", 3),
    ("notifications", "Notifications", "bell", 4), ("calendar", "Calendar", "calendar-event", 5), ("weather", "Weather", "weather-cloud-sun", 5),
    ("system", "Resources", "activity-heartbeat", 6), ("power", "Power", "battery-charging-2", 6), ("screen-time", "Screen Time", "hourglass", 6),
];
const GROUPS: [(&str, &str); 7] = [("Home", "home"), ("Connections", "wifi"), ("Sound & Display", "volume"), ("Media", "disc"),
    ("Notifications", "bell"), ("Calendar & Weather", "calendar-event"), ("System", "activity-heartbeat")];

const HEIGHT: f64 = 520.;
pub const PAD: f64 = 14.;
pub const BUTTON: f64 = 32.;

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Config {
    pub sidebar: String,
    pub sidebar_section: String,
    pub width: i32,
    pub show_shortcut_labels: bool,
    pub show_session_button: bool,
    pub hidden_tabs: Vec<String>,
    pub shortcuts: Vec<toml::Table>,
    pub calendar: CalendarConfig,
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct CalendarConfig { pub show_events_card: bool, pub show_week_numbers: bool }

impl Default for CalendarConfig {
    fn default() -> Self { Self { show_events_card: true, show_week_numbers: false } }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            sidebar: "compact".into(), sidebar_section: "none".into(), width: 700,
            show_shortcut_labels: true, show_session_button: true, hidden_tabs: vec![],
            shortcuts: ["wifi", "bluetooth", "caffeine", "nightlight", "notification", "power_profile"]
                .map(|id| toml::Table::from_iter([("type".into(), id.into())])).to_vec(),
            calendar: Default::default(),
        }
    }
}

impl Config {
    pub fn read(v: Option<&toml::Value>) -> std::io::Result<Self> {
        let Some(v) = v else { return Ok(Self::default()) };
        let cfg: Self = v.clone().try_into().map_err(std::io::Error::other)?;
        if !(600..=1200).contains(&cfg.width) { return Err(std::io::Error::other("Control Center width must be 600 to 1200")); }
        if [&cfg.sidebar, &cfg.sidebar_section].iter().any(|s| !matches!(s.as_str(), "full" | "compact" | "none")) {
            return Err(std::io::Error::other("Choose full, compact or none for the Control Center sidebar"));
        }
        if cfg.shortcuts.iter().any(|s| s.get("type").and_then(toml::Value::as_str).is_none_or(str::is_empty)) {
            return Err(std::io::Error::other("Each shortcut needs a type"));
        }
        Ok(cfg)
    }

    fn mode(&self, section: bool) -> &str { if section { &self.sidebar_section } else { &self.sidebar } }

    fn width(&self, section: bool) -> f64 {
        f64::from(self.width) * match self.mode(section) { "full" => 1., "compact" => 0.85, _ => 0.75 }
    }
}

pub fn tab(panel: &str) -> Option<usize> { TABS.iter().position(|t| t.0 == panel) }

/// The panel a tab name from the original's commands opens.
pub fn named(name: &str, settings: &Settings) -> Option<&'static str> {
    let name = match name { "home" => "control-center", "audio" => "sound", "display" => "monitor", name => name };
    TABS.iter().find(|t| t.0 == name).map(|t| t.0).filter(|id| *id != "screen-time" || settings.shell.screen_time_enabled)
}

fn visible(id: &str, settings: &Settings) -> bool {
    let key = match id { "control-center" => return true, "sound" => "audio", id => id };
    let ready = match id { "system" => settings.monitor, "weather" => settings.weather.enabled, "screen-time" => settings.shell.screen_time_enabled, _ => true };
    ready && !settings.center.hidden_tabs.iter().any(|s| s == key)
}

pub fn cycle(panel: &str, backwards: bool, settings: &Settings) -> Option<&'static str> {
    let i = tab(panel)?;
    (1..=TABS.len()).map(|n| TABS[(i + if backwards { TABS.len() - n } else { n }) % TABS.len()].0).find(|id| visible(id, settings))
}

/// What a slider sets.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key { Output, Input, Stream(u64), Brightness, Seek }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Menu { Output, Input, Stream(u64), Player }

#[derive(Clone, PartialEq, Debug)]
pub enum Act {
    Slide(Key), Menu(Menu),
    /// System commands, then what to read again.
    Run(Vec<Args>, Source), Rescan(Source),
    /// A shell command.
    Say(String),
    Expand(String), Forget(u64), Filter(usize),
    Join(String), Reveal, Submit, Cancel,
    /// Months to move, and the day to choose there as noon in Unix time.
    Date(i32, Option<i64>), Events,
    Hourly(bool), Range(i32), Day(String),
}

/// A button or menu entry that runs commands.
pub fn run(steps: &[&[&str]], kind: Source) -> Action { Action::Center(Act::Run(steps.iter().map(|s| args(s)).collect(), kind)) }

struct Drag { key: Key, value: f64, sent: f64, held: bool }
pub struct Prompt { pub ssid: String, pub reveal: bool }

pub struct Center {
    pub feed: Feed,
    pub screen: screen_time::ScreenTime,
    pub spectrum: Option<spectrum::Spectrum>,
    pages: [Option<&'static str>; 7],
    /// Opened straight on a tab, which has its own sidebar setting.
    section: bool,
    /// The tab being left.
    from: Option<&'static str>,
    drag: Option<Drag>,
    scroll: f64,
    limit: Cell<f64>,
    pub prompt: Option<Prompt>,
    pub expanded: HashSet<String>,
    pub filter: usize,
    pub month: i32,
    pub date: Option<i64>,
    pub hourly: bool,
    pub range: i32,
    pub day: Option<String>,
    focus: Option<usize>,
    pub cursor: bool,
    second: u64,
}

impl Default for Center {
    fn default() -> Self {
        Self {
            feed: Feed::default(), screen: Default::default(), spectrum: None, pages: [None; 7], section: false, from: None, drag: None,
            scroll: 0., limit: Cell::new(0.), prompt: None, expanded: HashSet::new(), filter: 0, month: 0, date: None, hourly: false,
            range: 1, day: None, focus: None, cursor: false, second: 0,
        }
    }
}

impl Center {
    /// Back to how a tab first looks.
    fn reset(&mut self) {
        (self.drag, self.scroll, self.prompt, self.focus) = (None, 0., None, None);
        (self.filter, self.month, self.date, self.day) = (0, 0, None, None);
        self.limit.set(0.);
        self.expanded.clear();
        self.spectrum = None;
    }

    /// Whether the last change was from one tab to another, rather than opening.
    pub fn switching(&self) -> bool { self.from.is_some() }

    pub fn place(&self, settings: &Settings, name: &str, size: (i32, i32)) -> (bar::Place, Option<Edge>) { place(settings, name, size, self.section) }

    /// A slider's position: where it is dragged to, or where the system says it is.
    pub fn value(&self, key: Key, actual: f64) -> f64 { self.drag.as_ref().filter(|d| d.key == key).map_or(actual, |d| d.value) }
}

/// Where the panel goes on an output, and the bar edge it grows from.
fn place(settings: &Settings, name: &str, (w, h): (i32, i32), section: bool) -> (bar::Place, Option<Edge>) {
    let (w, h) = (f64::from(w), f64::from(h));
    let bar = settings.bars.get(name);
    let edge = (settings.bar && bar.enabled).then_some(bar.position);
    let shadow = settings.shadow.bleed();
    let size = (settings.center.width(section).min(w - 32.).max(320.).floor(), HEIGHT.min(h - 64.).max(240.));
    let Some(edge) = edge else {
        let at = (((w - size.0) / 2. - shadow[0]).floor() as i32, ((h - size.1) / 2. - shadow[1]).floor() as i32);
        return (bar::Place {
            anchor: Anchor::TOP | Anchor::LEFT, zone: -1, margin: [at.1, 0, 0, at.0], body: [shadow[0], shadow[1], size.0, size.1],
            size: ((size.0 + shadow[0] + shadow[2]) as u32, (size.1 + shadow[1] + shadow[3]) as u32),
        }, None);
    };
    let start = (bar.margin_edge + bar.thickness - bar.panel_overlap) as i32;
    // The corners that curve out to the bar need room beside the body.
    let side = |a: f64, b: f64| a.max(b).ceil() + settings.radius(12.).ceil() + 2.;
    let middle = |room: f64, length: f64, side: f64| ((room - length) / 2. - side).floor() as i32;
    let (across, down) = (side(shadow[0], shadow[2]), side(shadow[1], shadow[3]));
    let place = |anchor, margin, extra: (f64, f64), at: (f64, f64)| bar::Place {
        anchor, margin, zone: -1, size: ((size.0 + extra.0) as u32, (size.1 + extra.1) as u32), body: [at.0, at.1, size.0, size.1],
    };
    let (x, y) = (middle(w, size.0, across), middle(h, size.1, down));
    (match edge {
        Edge::Top => place(Anchor::TOP | Anchor::LEFT, [start, 0, 0, x], (2. * across, shadow[3] + 2.), (across, 0.)),
        Edge::Bottom => place(Anchor::BOTTOM | Anchor::LEFT, [0, 0, start, x], (2. * across, shadow[1] + 2.), (across, shadow[1] + 2.)),
        Edge::Left => place(Anchor::LEFT | Anchor::TOP, [y, 0, 0, start], (shadow[2] + 2., 2. * down), (0., down)),
        Edge::Right => place(Anchor::RIGHT | Anchor::TOP, [y, start, 0, 0], (shadow[0] + 2., 2. * down), (shadow[0] + 2., down)),
    }, Some(edge))
}

pub struct Tile { pub glyph: &'static str, pub label: String, pub on: bool, pub action: Action }

pub fn shortcuts(settings: &Settings, status: &Status, feed: &Feed) -> Vec<Tile> {
    settings.center.shortcuts.iter().filter_map(|sc| {
        let radio = |r: Radio| status.radios[r as usize] == Some(true);
        let muted = |i: usize| status.levels[i].is_some_and(|l| l.muted);
        let (glyph, label, on, action) = match sc.get("type")?.as_str()? {
            "wifi" => {
                let ssid = feed.network.as_ref().and_then(|n| n.aps.iter().find(|a| a.active)).map_or("Wi-Fi", |a| &a.ssid);
                return Some(Tile { glyph: if radio(Radio::Wifi) { "wifi" } else { "wifi-off" }, label: ssid.into(), on: radio(Radio::Wifi), action: Action::Toggle(Radio::Wifi) });
            }
            "bluetooth" => (if radio(Radio::Bluetooth) { "bluetooth" } else { "bluetooth-off" }, "Bluetooth", radio(Radio::Bluetooth), Action::Toggle(Radio::Bluetooth)),
            "nightlight" => {
                let [on, forced] = settings.night;
                let (glyph, label) = match (forced, on) {
                    (true, _) => ("nightlight-forced", "Always On"),
                    (_, false) => ("nightlight-off", "Night Light"),
                    _ => ("nightlight-on", if light::daylight(settings) { "Scheduled" } else { "Running" }),
                };
                (glyph, label, on || forced, Action::Message("nightlight-toggle"))
            }
            "notification" => (if status.dnd { "bell-off" } else { "bell" }, "DND", status.dnd, Action::Message("notification-dnd-toggle")),
            "dark_mode" => ("theme-mode", if settings.auto_mode { "Auto Mode" } else if settings.light { "Light Mode" } else { "Dark Mode" }, !settings.light, Action::Message("theme-toggle")),
            "caffeine" => (if status.caffeine { "caffeine-on" } else { "caffeine-off" }, "Caffeine", status.caffeine, Action::Message("caffeine-toggle")),
            "audio" => (if muted(0) { "volume-mute" } else { "volume-high" }, "Audio", muted(0), Action::Message("volume-mute")),
            "mic_mute" => (if muted(1) { "microphone-mute" } else { "microphone" }, "Microphone", muted(1), Action::Message("mic-mute")),
            "power_profile" => {
                let profile = status.devices[devices::Panel::Power as usize].as_str();
                (match profile { "power-saver" => "powersaver", "performance" => "performance", _ => "balanced" }, "Power",
                    matches!(profile, "power-saver" | "performance"), Action::Message("power-cycle next"))
            }
            "weather" if settings.weather.enabled => (feed.weather.as_ref().map_or("weather-cloud", |w| w.now(settings).0), "Weather", false, Action::Tab("weather")),
            "keyboard_layout" => ("keyboard", "Keyboard Layout", false, Action::Message("keyboard-layout-cycle")),
            "paw2_layout" => ("layout-grid", "paw2 Layout", false, Action::Message("paw2-layout next")),
            "media" => {
                let playing = status.media.as_ref().is_some_and(|t| t.playing);
                (if playing { "media-pause" } else { "media-play" }, "Media", playing, Action::Message("media toggle"))
            }
            "system" if settings.monitor => ("activity-heartbeat", "System", false, Action::Tab("system")),
            "screen_time" if settings.shell.screen_time_enabled => ("hourglass", "Screen Time", false, Action::Tab("screen-time")),
            "wallpaper" => ("wallpaper-selector", "Wallpaper", false, Action::Open("wallpapers")),
            "themes" => ("palette", "Themes", false, Action::Open("themes")),
            "session" => ("shutdown", "Session", false, Action::Open("session")),
            "clipboard" => ("clipboard", "Clipboard", false, Action::Open("clipboard")),
            _ => return None,
        };
        Some(Tile { glyph, label: label.into(), on, action })
    }).take(6).collect()
}

pub fn secondary(action: &Action) -> Option<Action> {
    Some(match action {
        Action::Toggle(Radio::Wifi) => Action::Tab("network"),
        Action::Toggle(Radio::Bluetooth) => Action::Tab("bluetooth"),
        Action::Message("nightlight-toggle") => Action::Message("nightlight-force-toggle"),
        Action::Message("notification-dnd-toggle") => Action::Tab("notifications"),
        Action::Message("volume-mute" | "mic-mute") => Action::Tab("sound"),
        Action::Message("media toggle") => Action::Tab("media"),
        Action::Message("power-cycle next") => Action::Message("power-cycle prev"),
        _ => return None,
    })
}

pub fn tip(action: &Action) -> Option<&'static str> {
    Some(match action {
        Action::Center(Act::Events) => "Toggle events card",
        Action::Message("notification-clear-history") => "Clear all notifications",
        _ => return None,
    })
}

/// Who is logged in: full name, `user@host` and a picture.
fn user() -> &'static (String, String, Option<std::path::PathBuf>) {
    static USER: OnceLock<(String, String, Option<std::path::PathBuf>)> = OnceLock::new();
    USER.get_or_init(|| {
        let text = |p| unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned();
        // SAFETY: the entry stays valid until the next lookup, and nothing else in the shell does one.
        let (login, full) = unsafe {
            let entry = libc::getpwuid(libc::getuid());
            if entry.is_null() { ("user".into(), String::new()) } else { (text((*entry).pw_name), text((*entry).pw_gecos)) }
        };
        let name = full.split(',').next().filter(|s| !s.trim().is_empty()).unwrap_or(&login).to_owned();
        let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
        let picture = [Some(format!("/var/lib/AccountsService/icons/{login}").into()), std::env::home_dir().map(|h| h.join(".face"))]
            .into_iter().flatten().find(|p: &std::path::PathBuf| p.is_file());
        (name, format!("{login}@{}", host.trim()), picture)
    })
}

/// `1 day 10 hours 36 minutes`.
pub fn duration(minutes: u64) -> String {
    let part = |n: u64, name: &str| (n > 0).then(|| format!("{n} {name}{}", if n == 1 { "" } else { "s" }));
    let parts: Vec<_> = [part(minutes / 1440, "day"), part(minutes / 60 % 24, "hour"), part(minutes % 60, "minute")].into_iter().flatten().collect();
    if parts.is_empty() { "<1m".into() } else { parts.join(" ") }
}

/// `3:45`.
pub fn stamp(seconds: f64) -> String {
    let s = seconds.max(0.) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

pub struct Page<'a> {
    pub settings: &'a Settings,
    pub status: &'a Status,
    pub state: &'a Center,
    pub apps: &'a [App],
    pub background: &'a wallpaper::Background,
    pub query: &'a str,
    /// Name and mode of each display.
    pub displays: &'a [(String, String)],
    /// The bar this panel grows from, and how opaque it is.
    pub edge: Option<(Edge, f64)>,
}

impl Page<'_> {
    pub fn card(&self) -> f64 {
        let panel = &self.settings.shell.panel;
        self.edge.map_or(panel.card(), |(_, bar)| panel.attached_card(bar))
    }

    /// The panel, `opened` and `switched` running from 0 to 1 as it appears and changes tab.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, c: &Canvas, panel: &str, body: Rect, pointer: Option<(f64, f64)>, hits: &mut Vec<Hit>, opened: f64, switched: f64) {
        let (settings, [x, y, w, h]) = (self.settings, body);
        let Some((edge, opacity)) = self.edge else {
            let look = &settings.shell.panel;
            let opacity = look.opacity();
            return c.transition(opened, || {
                bar::chrome(c, settings, body, [settings.radius(12.); 4], opacity, look.shadow.then_some(&settings.shadow), ("", 0.));
                if look.borders { c.border(body, [settings.radius(12.); 4], look.border_width, style::alpha(settings.role("outline"), opacity)); }
                self.content(c, panel, body, pointer, hits, switched);
            });
        };
        let hidden = 1. - opened;
        let shift = match edge { Edge::Top => (0., -h * hidden), Edge::Bottom => (0., h * hidden), Edge::Left => (-w * hidden, 0.), Edge::Right => (w * hidden, 0.) };
        c.shift(shift.0, shift.1, || {
            let shadow = &settings.shadow;
            if self.settings.shell.panel.shadow {
                // Reaches back under the bar, so it does not fade out before getting there.
                let back = 2. * shadow.size + shadow.offset().0.abs();
                let from = match edge { Edge::Top => [x, y - back, w, h + back], Edge::Bottom => [x, y, w, h + back], Edge::Left => [x - back, y, w + back, h], Edge::Right => [x, y, w + back, h] };
                c.shadow(from, [settings.radius(12.); 4], shadow.size, shadow.offset(), style::alpha(0xff000000, shadow.alpha.clamp(0., 1.) * opacity * opened));
            }
            c.attached(body, settings.radius(12.), edge, style::alpha(settings.role("surface"), opacity));
            self.content(c, panel, body, pointer, hits, switched);
        });
    }

    fn content(&self, c: &Canvas, panel: &str, [x, y, w, h]: Rect, pointer: Option<(f64, f64)>, hits: &mut Vec<Hit>, switched: f64) {
        let settings = self.settings;
        let mut v = View { c, settings, pointer, hits };
        let active = tab(panel).unwrap_or(0);
        let group = TABS[active].3;
        let mode = settings.center.mode(self.state.section);
        let (top, height) = (y + PAD, h - 2. * PAD);
        let mut left = x + PAD;
        if mode != "none" { left += self.sidebar(&mut v, [left, top, 0., height], group, mode == "full") + PAD; }
        let width = x + w - PAD - left;

        // Header.
        let middle = top + BUTTON / 2.;
        let mut buttons: Vec<(&str, Variant, Action)> = match panel {
            "control-center" => {
                let mut list = vec![("settings", Variant::Default, Action::Open("settings"))];
                if settings.center.show_session_button { list.push(("shutdown", Variant::Default, Action::Tab("session"))); }
                list
            }
            "notifications" => {
                let dnd = self.status.dnd;
                let mut list = vec![(if dnd { "bell-off" } else { "bell" }, if dnd { Variant::Primary } else { Variant::Default }, Action::Message("notification-dnd-toggle"))];
                if !self.status.history.is_empty() { list.insert(0, ("trash", Variant::Destructive, Action::Message("notification-clear-history"))); }
                list
            }
            "calendar" => {
                let on = settings.center.calendar.show_events_card;
                vec![(if on { "calendar-event" } else { "calendar-off" }, if on { Variant::Primary } else { Variant::Default }, Action::Center(Act::Events))]
            }
            _ => vec![],
        };
        if settings.shell.show_close_buttons { buttons.push(("close", Variant::Default, Action::Close)); }
        let mut right = left + width;
        for (glyph, variant, action) in buttons.into_iter().rev() {
            v.button([right - BUTTON, top, BUTTON, BUTTON], glyph, "", variant, action);
            right -= BUTTON + SPACE_SM;
        }
        v.text(GROUPS[group].0, (FONT_TITLE, 700), left, middle, right - left, settings.role("primary"));

        let mut at = top + BUTTON + SPACE_MD;
        let pages: Vec<_> = TABS.iter().filter(|t| t.3 == group && (t.0 == panel || visible(t.0, settings))).collect();
        if pages.len() > 1 {
            let items: Vec<_> = pages.iter().map(|t| (t.2, t.1, Action::Tab(t.0))).collect();
            v.segmented([left, at, width, BUTTON], &items, pages.iter().position(|t| t.0 == panel), settings.role("surface_variant"));
            at += BUTTON + SPACE_MD;
        }
        // A pixel short of the sidebar, like the original.
        let area = [left, at, width, top + height - at - 1.];
        match self.state.from.filter(|_| switched < 1.) {
            None => self.page(&mut v, panel, area),
            Some(old) => {
                // Both tabs move together, the way the new one lies in the list.
                let direction = if tab(panel) > tab(old) { 1. } else { -1. };
                c.clip(area, [0.; 4], || for (panel, offset, opacity) in [(old, -direction * switched, 1. - 0.3 * switched), (panel, direction * (1. - switched), 0.7 + 0.3 * switched)] {
                    c.shift(0., offset * area[3], || c.transition(opacity, || {
                        self.page(&mut View { c, settings, pointer: None, hits: &mut vec![] }, panel, area);
                    }));
                });
            }
        }
        if let Some(hit) = self.state.focus.and_then(|i| v.hits.get(i)) { c.border(hit.rect(), [settings.radius(6.); 4], 2., settings.role("secondary")); }
    }

    /// Returns its width.
    fn sidebar(&self, v: &mut View, [x, y, _, h]: Rect, group: usize, full: bool) -> f64 {
        let settings = self.settings;
        let label = if full { GROUPS.iter().map(|g| v.c.line(v.font(FONT_BODY, 700), g.0, None).w).fold(0., f64::max).ceil() } else { 0. };
        let inner = if full { SPACE_SM + 21. + SPACE_SM + label + SPACE_SM } else { BUTTON };
        let w = inner + 2. * SPACE_MD;
        v.card([x, y, w, h], self.card());
        let mut top = y + SPACE_MD;
        for (i, (name, glyph)) in GROUPS.iter().enumerate() {
            let mut options = TABS.iter().filter(|t| t.3 == i && visible(t.0, settings)).map(|t| t.0);
            let Some(first) = options.next() else { continue };
            let id = options.find(|id| Some(*id) == self.state.pages[i]).unwrap_or(first);
            if i == 1 || i == 4 {
                v.rule([x + SPACE_MD, top + 2., inner, 1.]);
                top += 5. + SPACE_XS;
            }
            let rect = [x + SPACE_MD, top, inner, BUTTON];
            let (on, hot) = (i == group, v.over(rect));
            if on || hot { v.c.fill(rect, [settings.radius(6.); 4], settings.role(if on { "primary" } else { "hover" })); }
            let ink = settings.role(if on { "on_primary" } else if hot { "on_hover" } else { "on_surface" });
            v.c.glyph(style::glyph(glyph), 21., if full { x + SPACE_MD + SPACE_SM + 10.5 } else { x + w / 2. }, top + BUTTON / 2., ink);
            if full { v.text(name, (FONT_BODY, 700), x + SPACE_MD + 2. * SPACE_SM + 21., top + BUTTON / 2., label, ink); }
            v.hits.push(bar::hit(rect, Action::Tab(id)));
            top += BUTTON + SPACE_XS;
        }
        w
    }

    fn page(&self, v: &mut View, panel: &str, area: Rect) {
        match panel {
            "control-center" => self.home(v, area),
            "sound" => self.audio(v, area),
            "calendar" => self.calendar(v, area),
            "media" => self.media(v, area),
            "system" => self.system(v, area),
            "weather" => self.weather(v, area),
            _ => {
                let [mut x, mut y, mut w, mut h] = area;
                if panel == "notifications" { y += self.filters(v, area); h -= y - area[1]; }
                if panel == "screen-time" { y += self.ranges(v, area); h -= y - area[1]; }
                let limit = v.scroll([x, y, w, h], self.state.scroll.min(self.state.limit.get()), self.state.limit.get() > 0., |v, left, top, width| {
                    (x, y, w, h) = (left, top, width, h);
                    match panel {
                        "network" => self.network(v, [x, y, w, h]),
                        "bluetooth" => self.bluetooth(v, [x, y, w, h]),
                        "monitor" => self.monitor(v, [x, y, w, h]),
                        "notifications" => self.notifications(v, [x, y, w, h]),
                        "power" => self.power(v, [x, y, w, h]),
                        _ => self.screen_time(v, [x, y, w, h]),
                    }
                });
                self.state.limit.set(limit);
            }
        }
    }

    /// A scrolling list inside a page.
    pub fn list(&self, v: &mut View, area: Rect, draw: impl FnOnce(&mut View, f64, f64, f64) -> f64) {
        let limit = self.state.limit.get();
        self.state.limit.set(v.scroll(area, self.state.scroll.min(limit), limit > 0., draw));
    }

    /// Fills a square with a picture, cropping its longer side.
    pub fn cover(&self, c: &Canvas, path: &std::path::Path, [x, y, size, _]: Rect, radius: f64) -> bool {
        draw::with_image(path, |icon| {
            let (w, h) = icon.size();
            let full = size * f64::from(w.max(h)) / f64::from(w.min(h).max(1));
            c.clip([x, y, size, size], [radius; 4], || c.picture(icon, x + (size - full) / 2., y + (size - full) / 2., full, 1.));
        }).is_some()
    }

    fn home(&self, v: &mut View, [x, y, w, h]: Rect) {
        // Its cards sit slightly higher than those of the other tabs.
        let (y, h) = (y - 0.8, h + 0.8);
        let (settings, status) = (self.settings, self.status);
        let role = |name: &str| settings.role(name);
        let round = [settings.radius(12.); 4];
        let hover = |v: &View, rect: Rect| if v.over(rect) { v.c.border(rect, round, 1., role("hover")); };
        // Square-ish shortcuts set the height of the lower cards, and the top card takes the rest.
        let tiles = shortcuts(settings, status, &self.state.feed);
        let columns = if tiles.len() <= 2 { 1 } else { 2 };
        let rows = tiles.len().div_ceil(columns).max(2) as f64;
        let least = 138.4;
        let cell = (((w - SPACE_MD) / 2.66 - SPACE_MD) / 2.).min((h - least - SPACE_MD - (rows - 1.) * SPACE_MD) / rows / 0.82);
        let cells = if tiles.is_empty() { 0. } else { cell * columns as f64 + (columns - 1) as f64 * SPACE_MD };
        let tile = cell * 0.82;
        let banner = h - SPACE_MD - rows * tile - (rows - 1.) * SPACE_MD;

        // Who is logged in, over the wallpaper.
        let card = [x, y, w, banner];
        let inside = [x + 1., y + 1., w - 2., banner - 2.];
        v.c.clip(inside, round, || self.background.card(v.c, inside));
        let surface = role("surface");
        v.c.gradient(card, round, false, &[(0., style::alpha(surface, 0.9)), (0.25, style::alpha(surface, 0.9)), (0.9, style::alpha(surface, 0.))]);
        if settings.shell.card_borders { v.c.border(card, round, 1., role("outline")); }
        hover(v, card);
        let (name, host, picture) = user();
        let size = 114.4;
        let (left, top) = (x + SPACE_MD, y + (banner - size) / 2.);
        let own = Some(settings::expand(&settings.shell.avatar_path)).filter(|p| p.is_file());
        if let Some(path) = own.as_ref().or(picture.as_ref())
            && self.cover(v.c, path, [left + 1., top + 1., size - 2., size - 2.], size / 2.) {
            v.c.border([left, top, size, size], [size / 2.; 4], 3., role("primary"));
        }
        let small = v.height(FONT_CAPTION);
        let title = FONT_TITLE * 1.12;
        let tall = v.height(title);
        let text = left + size + SPACE_MD;
        let mut at = y + (banner - tall - 3. * (small + 2.)) / 2.;
        let lines = [host.clone(), format!("Uptime – {}", status.uptime.map_or("unknown".into(), duration)), format!("paw-MAX v{}", env!("CARGO_PKG_VERSION"))];
        for (line, font, height, ink, shade) in std::iter::once((name, (title, 700), tall, role("on_surface"), 0.42))
            .chain(lines.iter().map(|l| (l, (FONT_CAPTION, 400), small, role("on_surface_variant"), 0.36))) {
            let room = x + w - SPACE_MD - text;
            v.text(line, font, text, at + height / 2. + 1., room, style::alpha(role("shadow"), shade));
            v.text(line, font, text, at + height / 2., room, ink);
            at += height + 2.;
        }
        v.hits.push(bar::hit(card, Action::Open("wallpapers")));

        let y = y + banner + SPACE_MD;
        let h = h - banner - SPACE_MD;
        let left = w - cells - if tiles.is_empty() { 0. } else { SPACE_MD };
        for (i, item) in tiles.into_iter().enumerate() {
            let last = i % columns == 0 && i + 1 == settings.center.shortcuts.len().min(6) && columns == 2;
            let rect = [x + w - cells + (i % columns) as f64 * (cell + SPACE_MD), y + (i / columns) as f64 * (tile + SPACE_MD), if last { cells } else { cell }, tile];
            let hot = v.over(rect);
            if item.on { v.c.fill(rect, round, role("primary")); } else { v.card(rect, self.card()); }
            if hot { v.c.border(rect, round, 1., role("hover")); }
            let ink = role(if item.on { "on_primary" } else { "on_surface" });
            let mini = if settings.center.show_shortcut_labels { v.height(FONT_MINI) } else { 0. };
            let block = 21.6 + if mini > 0. { SPACE_XS + mini } else { 0. };
            let (middle, top) = (rect[0] + rect[2] / 2., rect[1] + (tile - block) / 2.);
            v.c.glyph(style::glyph(item.glyph), 21.6, middle, top + 10.8, ink);
            if mini > 0. {
                let line = v.c.line(v.font(FONT_MINI, 400), &item.label, Some(rect[2] - 2. * SPACE_SM));
                v.c.write(&line, middle - line.w / 2., top + block - mini / 2. - line.h / 2., ink);
            }
            v.hits.push(bar::hit(rect, item.action));
        }

        let media = ((h - SPACE_MD) * 1.4 / 2.4).round();
        let card = [x, y, left, media];
        v.card(card, self.card());
        hover(v, card);
        let art = (media - 2. * SPACE_MD).clamp(53.7, 114.4);
        let (ax, middle) = (x + SPACE_MD, y + media / 2.);
        let track = status.media.as_ref();
        if !track.and_then(|t| t.art.as_ref()).is_some_and(|p| self.cover(v.c, p, [ax, middle - art / 2., art, art], settings.radius(9.))) {
            v.c.glyph(style::glyph("disc"), art * 0.55, ax + art / 2., middle, role("on_surface_variant"));
        }
        let or = |text: &str, other: &str| if text.is_empty() { other.to_owned() } else { text.to_owned() };
        let lines = match track {
            None => vec!["Nothing Playing".to_owned(), "Idle".into()],
            Some(t) => {
                let state = if t.playing { "Playing" } else { "Paused" };
                vec![or(&t.title, "Unknown track"), or(&t.artist, "Unknown artist"),
                    if t.length > 0. { format!("{state} · {} / {}", stamp(t.elapsed()), stamp(t.length)) } else { state.into() }]
            }
        };
        let sizes = [FONT_BODY * 0.95, FONT_CAPTION, FONT_CAPTION];
        let heights = sizes.map(|s| v.height(s));
        let mut at = middle - (heights[..lines.len()].iter().sum::<f64>() + 2. * (lines.len() - 1) as f64) / 2.;
        for (i, line) in lines.iter().enumerate() {
            let ink = match i { 0 => "on_surface", 2 if track.is_some_and(|t| t.playing) => "primary", _ => "on_surface_variant" };
            v.text(line, (sizes[i], 400), ax + art + SPACE_SM, at + heights[i] / 2., left - 2. * SPACE_MD - art - SPACE_SM, role(ink));
            at += heights[i] + 2.;
        }
        v.hits.push(bar::hit(card, Action::Tab("media")));

        let top = y + media + SPACE_MD;
        let card = [x, top, left, y + h - top];
        v.card(card, self.card());
        hover(v, card);
        let middle = top + card[3] / 2.;
        let time = v.c.line(v.font(FONT_TITLE * 1.7, 700), &style::time(&settings.shell.time_format), None);
        let date = v.c.line(v.font(FONT_BODY * 0.9, 400), &style::date(&settings.shell.date_format, style::now()), None);
        let (glyph, words) = self.forecast();
        let weather = v.c.line(v.font(FONT_CAPTION, 400), &words, Some((left - 2. * SPACE_MD - time.w - 32.).max(40.)));
        let icon = FONT_CAPTION * 1.12;
        let wide = date.w.max(if settings.weather.enabled { icon + SPACE_XS + weather.w } else { 0. });
        let start = x + (left - time.w - 16. - wide) / 2.;
        v.c.write(&time, start, middle - time.h / 2., role("primary"));
        let (tall, low) = (v.height(FONT_BODY * 0.9), if settings.weather.enabled { 2. + small } else { 0. });
        let (text, top) = (start + time.w + 16., middle - (tall + low) / 2.);
        v.c.write(&date, text, top + (tall - date.h) / 2., role("on_surface"));
        if settings.weather.enabled {
            let at = top + tall + 2. + small / 2.;
            v.c.glyph(style::glyph(glyph), icon, text + icon / 2., at, role(if self.state.feed.weather.is_some() { "primary" } else { "on_surface_variant" }));
            v.c.write(&weather, text + icon + SPACE_XS, at - weather.h / 2., role("on_surface_variant"));
        }
        v.hits.push(bar::hit(card, Action::Tab(if visible("weather", settings) { "weather" } else { "calendar" })));
    }

    /// One line about the weather, and its glyph.
    fn forecast(&self) -> (&'static str, String) {
        let feed = &self.state.feed;
        match &feed.weather {
            _ if !feed::located(self.settings) => ("weather-cloud", "No location set".into()),
            Some(w) => {
                let (glyph, degrees) = w.now(self.settings);
                (glyph, format!("{degrees} · {}", Weather::describe(w.doc["current"]["weather_code"].as_i64().unwrap_or(-1), false)))
            }
            None if feed.loading(Source::Weather) => ("weather-cloud", "Fetching forecast…".into()),
            None => ("weather-cloud", "Weather data unavailable.".into()),
        }
    }
}

impl Shell {
    pub fn switch_tab(&mut self, panel: &str) {
        let Some(index) = tab(panel) else { return };
        if self.panel.as_deref() == Some(panel) { return; }
        self.center.from = self.panel.as_deref().and_then(tab).map(|i| TABS[i].0);
        self.center.reset();
        self.query.clear();
        self.panel = Some(TABS[index].0.into());
        if let Some(s) = self.surfaces.iter_mut().find(|s| s.kind == Kind::Panel) {
            s.hits.clear();
            s.entered = Some(Instant::now());
        }
        self.probe_panel(panel);
        self.redraw();
    }

    /// Gets a fresh panel ready for a tab.
    pub fn center_open(&mut self, section: bool) {
        self.center.reset();
        self.center.from = None;
        self.center.section = section;
    }

    /// Reads what a panel is about to show.
    pub fn probe_panel(&mut self, panel: &str) {
        if panel == "notifications" { self.status.unread = 0; }
        if let Some(index) = tab(panel) { self.center.pages[TABS[index].3] = Some(TABS[index].0); }
        if panel == "control-center" { self.request_device(devices::Panel::Power, "", None); self.center.feed.request(Source::Network); }
        if panel == "media" { self.center.spectrum = spectrum::Spectrum::start(); }
        self.probe_center(panel);
        if let Some(device) = devices::Panel::for_panel(panel) { self.request_device(device, "", None); }
    }

    /// Reads again what an open tab shows. Called every two seconds.
    pub fn probe_center(&mut self, panel: &str) {
        let kind = match panel {
            "sound" => Source::Audio,
            "network" => Source::Network,
            "bluetooth" => Source::Bluetooth,
            "power" => Source::Power,
            _ => Source::Weather,
        };
        if kind != Source::Weather { self.center.feed.request(kind); }
        if matches!(panel, "control-center" | "network" | "bluetooth") { self.refresh_radios(); }
        if matches!(panel, "monitor" | "control-center") { services::Job::refresh(&mut self.jobs); }
    }

    pub fn center_dirty(&mut self) { if let Some(s) = self.surfaces.iter_mut().find(|s| s.kind == Kind::Panel) { s.dirty = true; } }

    /// Name and mode of every display.
    pub fn displays(&self) -> Vec<(String, String)> {
        self.outputs.outputs().filter_map(|o| self.outputs.info(&o)).map(|info| {
            let connector = info.name.clone().unwrap_or_default();
            let label = info.description.clone().filter(|d| !d.is_empty()).unwrap_or_else(|| connector.clone());
            let mode = info.modes.iter().find(|m| m.current).map(|m| m.dimensions);
            let detail = match (mode, info.logical_size) {
                (Some((w, h)), Some((lw, _))) if lw > 0 => {
                    // A turned display swaps its sides.
                    let turned = info.logical_size.is_some_and(|(lw, lh)| (lw > lh) != (w > h));
                    format!("{w}x{h} @ {:.0}%", f64::from(if turned { h } else { w }) * 100. / f64::from(lw))
                }
                (_, Some((w, h))) => format!("{w}x{h}"),
                _ => "Unknown resolution".into(),
            };
            (if label.ends_with(&connector) { label } else { format!("{label} - {connector}") }, detail)
        }).collect()
    }

    /// Takes in new data and keeps moving parts moving.
    pub fn poll_center(&mut self) {
        self.center.feed.update_weather(&self.settings);
        let (changed, failed) = self.center.feed.poll();
        if let Some(error) = failed { self.notify("Control Center".into(), error); }
        if changed.contains(&Source::Weather) { for s in self.surfaces.iter_mut().filter(|s| s.kind == Kind::Bar) { s.dirty = true; } }
        if changed.contains(&Source::Audio) && self.center.feed.busy == 0 && self.center.drag.as_ref().is_some_and(|d| d.held) { self.center.drag = None; }
        if self.panel.as_deref() != Some("media") { self.center.spectrum = None; }
        let Some(panel) = self.panel.clone().filter(|p| tab(p).is_some()) else { return };
        let panel = panel.as_str();
        let mut dirty = !changed.is_empty();
        // The value follows the pointer while it moves, one command at a time.
        if self.center.feed.busy == 0 && let Some(d) = self.center.drag.as_mut().filter(|d| d.key != Key::Seek && d.key != Key::Brightness && d.sent != d.value) {
            d.sent = d.value;
            let (key, value) = (d.key, d.value);
            self.slide(key, value);
        }
        if let Some(spectrum) = &mut self.center.spectrum { dirty |= spectrum.update(); }
        let scanning = self.center.feed.busy > 0 || self.center.feed.bluetooth.as_ref().is_some_and(|b| b.scanning);
        dirty |= matches!(panel, "network" | "bluetooth") && scanning;
        let second = self.center.second;
        self.center.second = style::now() as u64;
        dirty |= second != self.center.second && matches!(panel, "media" | "control-center") && self.status.media.as_ref().is_some_and(|t| t.playing);
        if self.center.prompt.is_some() {
            let on = self.surfaces.iter().find(|s| s.kind == Kind::Panel).and_then(|s| s.entered).is_none_or(|t| (t.elapsed().as_millis() / 530).is_multiple_of(2));
            dirty |= self.center.cursor != on;
            self.center.cursor = on;
        }
        if dirty { self.center_dirty(); }
    }

    /// Sets what a slider controls, from 0 to 1.
    fn slide(&mut self, key: Key, value: f64) {
        let top = if self.settings.overdrive { 150. } else { 100. };
        let percent = format!("{:.0}%", value * top);
        let step = match key {
            Key::Output => args(&["pactl", "set-sink-volume", "@DEFAULT_SINK@", &percent]),
            Key::Input => args(&["pactl", "set-source-volume", "@DEFAULT_SOURCE@", &percent]),
            Key::Stream(id) => args(&["pactl", "set-sink-input-volume", &id.to_string(), &percent]),
            Key::Brightness => {
                let least = self.settings.minimum_brightness;
                let reply = self.message(&format!("brightness-set {:.0}%", (least + value * (1. - least)) * 100.));
                if reply.starts_with("error:") { self.notify("Brightness".into(), reply); }
                return;
            }
            Key::Seek => {
                let Some(track) = &mut self.status.media else { return };
                (track.position, track.at) = (value * track.length, Some(Instant::now()));
                let line = format!("media seek {:.3}", track.position);
                return self.request_device(devices::Panel::Media, &line, None);
            }
        };
        self.center.feed.run(vec![step], None, Source::Audio);
        // The bar shows the same levels.
        services::Job::refresh(&mut self.jobs);
    }

    fn drag_to(&mut self, x: f64) {
        let Some(key) = self.center.drag.as_ref().map(|d| d.key) else { return };
        let track = self.surfaces.iter().find(|s| s.kind == Kind::Panel).and_then(|s| s.hits.iter().find(|h| matches!(h.action, Action::Center(Act::Slide(k)) if k == key)));
        let Some([left, _, width, _]) = track.map(Hit::rect) else { return };
        if let Some(d) = &mut self.center.drag { d.value = (((x - left) / width.max(1.)).clamp(0., 1.) * 100.).round() / 100.; }
        self.center_dirty();
    }

    /// Pointer events on the panel.
    pub fn center_pointer(&mut self, event: &smithay_client_toolkit::seat::pointer::PointerEvent) -> bool {
        use smithay_client_toolkit::seat::pointer::PointerEventKind as Event;
        if self.panel.as_deref().and_then(tab).is_none() { return false; }
        let Some(s) = self.surfaces.iter_mut().find(|s| s.kind == Kind::Panel && s.layer.wl_surface() == &event.surface) else { return false };
        let (x, y) = event.position;
        let target = s.hits.iter().position(|h| h.contains(x as i32, y as i32));
        match event.kind {
            Event::Enter { .. } | Event::Motion { .. } => {
                (s.pointer, s.dirty) = (Some((x, y)), true);
                self.center.focus = None;
                if self.center.drag.as_ref().is_some_and(|d| !d.held) { self.drag_to(x); } else { self.hover(&event.surface, target); }
            }
            Event::Leave { .. } => {
                (s.pointer, s.dirty) = (None, true);
                self.hover(&event.surface, None);
                self.release();
            }
            Event::Axis { vertical, .. } => {
                let over = target.map(|i| s.hits[i].action.clone());
                let steps = wayland::scroll_steps(&mut s.scroll, vertical);
                match over {
                    Some(Action::Center(Act::Slide(key))) if key != Key::Seek => if steps != 0 && self.center.drag.as_ref().is_none_or(|d| d.held) {
                        let now = self.center.value(key, self.level(key));
                        self.center.drag = Some(Drag { key, value: ((now * 100. - steps as f64).round() / 100.).clamp(0., 1.), sent: now, held: true });
                        if key == Key::Brightness { self.release_to(key); }
                    },
                    Some(Action::Message("power-cycle next")) => if steps != 0 { self.command(if steps < 0 { "power-cycle next" } else { "power-cycle prev" }, None); },
                    _ if self.panel.as_deref() == Some("calendar") => if steps != 0 { self.center_act(Act::Date(steps.signum() as i32, None)); },
                    _ => {
                        let pixels = if vertical.value120 != 0 { f64::from(vertical.value120) / 120. * 56. } else { vertical.absolute };
                        self.center.scroll = (self.center.scroll + pixels).clamp(0., self.center.limit.get());
                    }
                }
                self.center_dirty();
            }
            Event::Press { button: button @ (0x110 | 0x111), serial, .. } => {
                let action = target.map(|i| s.hits[i].action.clone());
                self.clipboard.serial = Some(serial);
                self.hover(&event.surface, None);
                match action {
                    Some(action) if button == 0x111 => if let Some(action) = secondary(&action) { self.activate(action, None); },
                    Some(Action::Center(Act::Slide(key))) => {
                        let now = self.level(key);
                        self.center.drag = Some(Drag { key, value: now, sent: now, held: false });
                        self.drag_to(x);
                    }
                    Some(Action::Center(Act::Menu(menu))) => self.center_menu(menu, &event.surface, (x, y)),
                    Some(action) => self.activate(action, None),
                    None => (),
                }
            }
            Event::Release { button: 0x110, .. } => self.release(),
            _ => (),
        }
        true
    }

    /// Where the system has a slider, from 0 to 1.
    fn level(&self, key: Key) -> f64 {
        let top = if self.settings.overdrive { 150. } else { 100. };
        let audio = self.center.feed.audio.as_ref();
        let node = match key {
            Key::Output => audio.and_then(|a| a.current(false)),
            Key::Input => audio.and_then(|a| a.current(true)),
            Key::Stream(id) => audio.and_then(|a| a.streams.iter().find(|n| n.id == id)),
            Key::Brightness => {
                let least = self.settings.minimum_brightness;
                return self.status.levels[2].map_or(0., |l| ((f64::from(l.percent) / 100. - least) / (1. - least).max(0.01)).clamp(0., 1.));
            }
            Key::Seek => return self.status.media.as_ref().filter(|t| t.length > 0.).map_or(0., |t| t.elapsed() / t.length),
        };
        node.map_or(0., |n| n.percent / top)
    }

    /// Lets go of a slider.
    fn release(&mut self) {
        let Some(d) = self.center.drag.as_mut().filter(|d| !d.held) else { return };
        d.held = true;
        let key = d.key;
        // The others are sent as they move.
        if matches!(key, Key::Seek | Key::Brightness) { self.release_to(key); }
    }

    fn release_to(&mut self, key: Key) {
        let Some(d) = self.center.drag.take() else { return };
        self.slide(key, d.value);
        if key == Key::Brightness {
            // Shows the new level until the device reports it.
            let least = self.settings.minimum_brightness;
            if let Some(l) = &mut self.status.levels[2] { l.percent = ((least + d.value * (1. - least)) * 100.).round() as i32; }
        }
        self.center_dirty();
    }

    fn center_menu(&mut self, menu: Menu, surface: &wayland_client::protocol::wl_surface::WlSurface, at: (f64, f64)) {
        let row = |label: &str, on: bool, action: Action| {
            let mut row = popup::Row::text(label, Some(action));
            if on { row.glyph = "check"; }
            row
        };
        let Some(audio) = self.center.feed.audio.clone().or_else(|| (menu == Menu::Player).then(Default::default)) else { return };
        let device = |what: &str, n: &feed::Node, on: bool| row(&n.label, on, run(&[&["pactl", what, &n.name]], Source::Audio));
        let rows: Vec<_> = match menu {
            Menu::Output => audio.outputs.iter().map(|n| device("set-default-sink", n, n.name == audio.chosen[0])).collect(),
            Menu::Input => audio.inputs.iter().map(|n| device("set-default-source", n, n.name == audio.chosen[1])).collect(),
            Menu::Stream(id) => {
                let target = audio.streams.iter().find(|n| n.id == id).map_or(0, |n| n.target);
                let step = |name: &str| run(&[&["pactl", "move-sink-input", &id.to_string(), name]], Source::Audio);
                std::iter::once(row("Default device", false, step("@DEFAULT_SINK@")))
                    .chain(audio.outputs.iter().map(|n| row(&n.label, n.id == target, step(&n.name)))).collect()
            }
            Menu::Player => self.status.media.iter().flat_map(|t| &t.players).map(|name| {
                let label = name.split(".instance").next().unwrap_or(name);
                row(label, *name == self.status.player, Action::Center(Act::Say(format!("media select {name}"))))
            }).collect(),
        };
        if !rows.is_empty() { self.open_menu(surface, at, BUTTON, SPACE_XS, 200., rows, None); }
    }

    pub fn center_act(&mut self, act: Act) {
        let c = &mut self.center;
        match act {
            Act::Slide(_) | Act::Menu(_) => (),
            Act::Run(steps, kind) => c.feed.run(steps, None, kind),
            Act::Rescan(Source::Network) => c.feed.run(vec![args(&["nmcli", "device", "wifi", "rescan"]), args(&["sleep", "2"])], None, Source::Network),
            Act::Rescan(kind) => c.feed.run(vec![args(&["bluetoothctl", "--timeout", "10", "scan", "on"])], None, kind),
            Act::Say(line) => self.command(&line, None),
            Act::Expand(id) => if !c.expanded.remove(&id) { c.expanded.insert(id); },
            Act::Forget(key) => self.status.history.retain(|n| n.key != key),
            Act::Filter(i) => (c.filter, c.scroll) = (i, 0.),
            Act::Join(ssid) => {
                c.prompt = Some(Prompt { ssid, reveal: false });
                c.scroll = 0.;
                self.query.clear();
            }
            Act::Reveal => if let Some(p) = &mut c.prompt { p.reveal = !p.reveal; },
            Act::Cancel => { c.prompt = None; self.query.clear(); }
            Act::Submit => if let Some(p) = c.prompt.take() {
                // Asked for on standard input, so the password never shows in the process list.
                let password = std::mem::take(&mut self.query) + "\n";
                c.feed.run(vec![args(&["nmcli", "--ask", "device", "wifi", "connect", &p.ssid])], Some(password), Source::Network);
            },
            Act::Date(step, day) => {
                c.month = (c.month + step).clamp(-1200, 1200);
                if day.is_some() { c.date = day; }
                if step == 0 && day.is_none() { (c.month, c.date) = (0, None); }
            }
            Act::Events => {
                let on = !self.settings.center.calendar.show_events_card;
                self.settings.center.calendar.show_events_card = on;
                if let Err(e) = settings::save(&[("control_center.calendar.show_events_card", on.into())]) { self.notify("Calendar".into(), e.to_string()); }
            }
            Act::Hourly(on) => c.hourly = on,
            Act::Range(days) => (c.range, c.day, c.scroll) = (days, None, 0.),
            Act::Day(day) => (c.day, c.scroll) = ((!day.is_empty()).then_some(day), 0.),
        }
        self.redraw();
    }

    pub fn center_key(&mut self, key: xkb::Keysym, text: String) {
        use xkb::Keysym as K;
        if self.center.prompt.is_some() {
            match key {
                K::Escape => return self.center_act(Act::Cancel),
                K::Return | K::KP_Enter => return self.center_act(Act::Submit),
                K::BackSpace => { self.query.pop(); }
                _ if !text.is_empty() && !text.chars().any(char::is_control) && self.query.len() < 256 => self.query.push_str(&text),
                _ => (),
            }
            return self.center_dirty();
        }
        let count = self.surfaces.iter().find(|s| s.kind == Kind::Panel).map_or(0, |s| s.hits.len());
        let panel = self.panel.clone().unwrap_or_default();
        let held = |name| self.keys.as_ref().is_some_and(|k| k.mod_name_is_active(name, xkb::STATE_MODS_EFFECTIVE));
        let step = |focus: Option<usize>, back: bool| (count > 0).then(|| match focus { None => if back { count - 1 } else { 0 }, Some(i) => (i + if back { count - 1 } else { 1 }) % count });
        match key {
            K::Escape => return self.close(),
            K::Page_Up | K::Page_Down => if let Some(next) = cycle(&panel, key == K::Page_Up, &self.settings) { return self.switch_tab(next); },
            K::Tab | K::ISO_Left_Tab if held(xkb::MOD_NAME_CTRL) => if let Some(next) = cycle(&panel, key == K::ISO_Left_Tab, &self.settings) { return self.switch_tab(next); },
            K::Left if panel == "calendar" && self.center.focus.is_none() => return self.center_act(Act::Date(-1, None)),
            K::Right if panel == "calendar" && self.center.focus.is_none() => return self.center_act(Act::Date(1, None)),
            K::Home if panel == "calendar" => return self.center_act(Act::Date(0, None)),
            K::Tab | K::Down | K::Right => self.center.focus = step(self.center.focus, false),
            K::ISO_Left_Tab | K::Up | K::Left => self.center.focus = step(self.center.focus, true),
            K::Return | K::KP_Enter | K::space => {
                let hit = self.surfaces.iter().find(|s| s.kind == Kind::Panel).and_then(|s| Some((s.layer.wl_surface().clone(), s.hits.get(self.center.focus?)?)));
                let Some((surface, hit)) = hit else { return };
                let ([x, y, w, h], action) = (hit.rect(), hit.action.clone());
                match action {
                    Action::Center(Act::Menu(menu)) => self.center_menu(menu, &surface, (x + w / 2., y + h / 2.)),
                    action => self.activate(action, None),
                }
            }
            _ => return,
        }
        self.center_dirty();
    }
}
