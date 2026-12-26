//! Control Center: its place against the bar, sidebar, header, tab changes, Home tab and input.
use super::*;
use draw::Rect;
use calendar::{Event, REPEATS, written};
use feed::{Args, Feed, Kind as Source, Weather, args};
use look::Edge;
use std::{cell::Cell, collections::HashSet, sync::OnceLock};
use style::{
    FONT_BODY, FONT_CAPTION, FONT_MINI, FONT_TITLE, SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XS,
};
use ui::{Action, Hit};
use view::{Variant, View};

const TABS: &[(&str, &str, &str, usize)] = &[
    ("control-center", "Home", "home", 0),
    ("network", "Network", "wifi", 1),
    ("bluetooth", "Bluetooth", "bluetooth", 1),
    ("sound", "Audio", "volume", 2),
    ("monitor", "Display", "device-desktop", 2),
    ("media", "Media", "disc", 3),
    ("notifications", "Notifications", "bell", 4),
    ("calendar", "Calendar", "calendar-event", 5),
    ("weather", "Weather", "weather-cloud-sun", 5),
    ("system", "Resources", "activity-heartbeat", 6),
    ("power", "Power", "battery-charging-2", 6),
    ("screen-time", "Screen Time", "hourglass", 6),
];
const GROUPS: [(&str, &str); 7] = [
    ("Home", "home"),
    ("Connections", "wifi"),
    ("Sound & Display", "volume"),
    ("Media", "disc"),
    ("Notifications", "bell"),
    ("Calendar & Weather", "calendar-event"),
    ("System", "activity-heartbeat"),
];

const HEIGHT: f64 = 520.;
pub const PAD: f64 = 14.;
pub const BUTTON: f64 = 32.;

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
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
pub struct CalendarConfig {
    pub show_events_card: bool,
    pub show_week_numbers: bool,
}

impl Config {
    pub fn read(v: Option<&toml::Value>) -> std::io::Result<Self> {
        let cfg: Self = super::settings::section(v, "control_center")?;
        if !(600..=1200).contains(&cfg.width) {
            return Err(std::io::Error::other(
                "Control Center width must be 600 to 1200",
            ));
        }
        if [&cfg.sidebar, &cfg.sidebar_section]
            .iter()
            .any(|s| !matches!(s.as_str(), "full" | "compact" | "none"))
        {
            return Err(std::io::Error::other(
                "Choose full, compact or none for the Control Center sidebar",
            ));
        }
        if cfg.shortcuts.iter().any(|s| {
            s.get("type")
                .and_then(toml::Value::as_str)
                .is_none_or(str::is_empty)
        }) {
            return Err(std::io::Error::other("Each shortcut needs a type"));
        }
        Ok(cfg)
    }

    fn mode(&self, section: bool) -> &str {
        if section {
            &self.sidebar_section
        } else {
            &self.sidebar
        }
    }

    fn width(&self, section: bool) -> f64 {
        f64::from(self.width)
            * match self.mode(section) {
                "full" => 1.,
                "compact" => 0.85,
                _ => 0.75,
            }
    }
}

pub fn tab(panel: &str) -> Option<usize> {
    TABS.iter().position(|t| t.0 == panel)
}

/// Name, glyph and id of the tabs that can be opened.
pub fn list(
    settings: &Settings,
) -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    TABS.iter().filter(|t| visible(t.0, settings)).map(|t| {
        if t.3 == 0 {
            ("Control Center", "adjustments", t.0)
        } else {
            (t.1, t.2, t.0)
        }
    })
}

/// The panel a tab name from the original's commands opens.
pub fn named(name: &str, settings: &Settings) -> Option<&'static str> {
    let name = match name {
        "home" => "control-center",
        "audio" => "sound",
        "display" => "monitor",
        name => name,
    };
    TABS.iter()
        .find(|t| t.0 == name)
        .map(|t| t.0)
        .filter(|id| *id != "screen-time" || settings.shell.screen_time_enabled)
}

fn visible(id: &str, settings: &Settings) -> bool {
    let key = match id {
        "control-center" => return true,
        "sound" => "audio",
        id => id,
    };
    let ready = match id {
        "system" => settings.monitor,
        "weather" => settings.weather.enabled,
        "screen-time" => settings.shell.screen_time_enabled,
        _ => true,
    };
    ready && !settings.center.hidden_tabs.iter().any(|s| s == key)
}

pub fn cycle(panel: &str, backwards: bool, settings: &Settings) -> Option<&'static str> {
    let i = tab(panel)?;
    (1..=TABS.len())
        .map(|n| TABS[(i + if backwards { TABS.len() - n } else { n }) % TABS.len()].0)
        .find(|id| visible(id, settings))
}

/// What a slider sets.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Output,
    Input,
    Stream(u64),
    Brightness,
    /// A monitor with a cable, by its bus.
    External(u8),
    Seek,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Menu {
    Output,
    Input,
    Stream(u64),
    Player,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Act {
    Slide(Key),
    Menu(Menu),
    /// System commands, then what to read again.
    Run(Vec<Args>, Source),
    Rescan(Source),
    /// A shell command.
    Say(String),
    Expand(String),
    Forget(u64),
    Filter(usize),
    Ask(Ask),
    /// Types in another field of the form.
    Blank(usize),
    /// Takes an event away.
    Drop(usize),
    Reveal,
    Submit,
    Cancel,
    /// Months to move, and the day to choose there as noon in Unix time.
    Date(i32, Option<i64>),
    Events,
    Hourly(bool),
    Range(i32),
    Day(String),
}

/// A button or menu entry that runs commands.
pub fn run(steps: &[&[&str]], kind: Source) -> Action {
    Action::Center(Act::Run(steps.iter().map(|s| args(s)).collect(), kind))
}

struct Drag {
    key: Key,
    value: f64,
    sent: f64,
    held: bool,
}

/// What a form is for.
#[derive(Clone, PartialEq, Debug)]
pub enum Ask {
    Wifi(String),
    /// A network that wants a name and a password of its own for everyone.
    Company(String),
    /// The modem's device.
    Mobile(String),
    /// A new event, or one there is.
    Event(Option<usize>),
}

pub struct Blank {
    pub label: &'static str,
    pub value: String,
    pub secret: bool,
    pub needed: bool,
    /// What it can be, when it is not typed.
    pub choices: &'static [&'static str],
}

impl Blank {
    /// Takes the choice after this one, or before it.
    fn step(&mut self, back: bool) {
        let count = self.choices.len();
        let at = self.choices.iter().position(|c| *c == self.value).unwrap_or(0);
        if count > 0 {
            self.value = self.choices[(at + if back { count - 1 } else { 1 }) % count].into();
        }
    }
}

/// A form in a card.
pub struct Prompt {
    pub ask: Ask,
    pub blanks: Vec<Blank>,
    /// The one being typed in.
    pub at: usize,
    pub reveal: bool,
}

impl Prompt {
    pub fn new(ask: Ask) -> Self {
        let blank = |label, secret, needed| Blank {
            label,
            value: String::new(),
            secret,
            needed,
            choices: &[],
        };
        let blanks = match ask {
            Ask::Wifi(_) => vec![blank("Password", true, true)],
            Ask::Company(_) => vec![
                blank("Username", false, true),
                blank("Password", true, true),
                blank("Server name (optional)", false, false),
                blank("CA certificate file (optional)", false, false),
            ],
            Ask::Mobile(_) => vec![
                blank("Access point (APN)", false, true),
                blank("SIM PIN (optional)", true, false),
            ],
            Ask::Event(_) => vec![
                blank("Title", false, true),
                blank("Date, like 2026-12-31", false, true),
                blank("Time, like 2pm-3pm", false, false),
                Blank {
                    value: REPEATS[0].into(),
                    choices: &REPEATS,
                    ..blank("Repeat", false, true)
                },
            ],
        };
        Self {
            ask,
            blanks,
            at: 0,
            reveal: false,
        }
    }

    pub fn title(&self) -> String {
        match &self.ask {
            Ask::Wifi(ssid) => format!("Enter password for {ssid}"),
            Ask::Company(ssid) => format!("Sign in to {ssid}"),
            Ask::Mobile(_) => "Set up mobile data".into(),
            Ask::Event(None) => "New event".into(),
            Ask::Event(_) => "Edit event".into(),
        }
    }

    /// What someone should know before filling it in.
    pub fn note(&self) -> &'static str {
        match &self.ask {
            Ask::Company(_) if self.blanks[2].value.trim().is_empty() => {
                "Ask your company for the server name. Without it, a network that pretends to be this one could get your password."
            }
            Ask::Mobile(_) => "Your provider's website lists its access point.",
            Ask::Event(Some(_)) if self.blanks[3].value != REPEATS[0] => {
                "Changes count for every time it repeats. Without a time it takes the whole day."
            }
            Ask::Event(_) => "Pick the day in the calendar or type it. Without a time it takes the whole day.",
            _ => "",
        }
    }

    pub fn ready(&self) -> bool {
        self.blanks
            .iter()
            .all(|b| !b.needed || !b.value.trim().is_empty())
    }
}

/// Makes a network profile and connects with it, or leaves nothing behind. The words are what to add; `$1` is the id
/// of the new profile. Secrets come on standard input, where the process list does not show them.
fn connect_new(words: &[&str]) -> Args {
    const SCRIPT: &str = r#"id=$1; shift
nmcli connection add connection.uuid "$id" "$@" >/dev/null || exit
nmcli --wait 40 connection up uuid "$id" passwd-file /dev/stdin >/dev/null && exit
nmcli connection delete uuid "$id" >/dev/null 2>&1
exit 1"#;
    let id = std::fs::read_to_string("/proc/sys/kernel/random/uuid").unwrap_or_default();
    args(&[&["sh", "-c", SCRIPT, "sh", id.trim()], words].concat())
}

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
    pub calendar: super::calendar::Calendar,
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
            feed: Feed::default(),
            screen: Default::default(),
            spectrum: None,
            pages: [None; 7],
            section: false,
            from: None,
            drag: None,
            scroll: 0.,
            limit: Cell::new(0.),
            prompt: None,
            calendar: Default::default(),
            expanded: HashSet::new(),
            filter: 0,
            month: 0,
            date: None,
            hourly: false,
            range: 1,
            day: None,
            focus: None,
            cursor: false,
            second: 0,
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
    pub fn switching(&self) -> bool {
        self.from.is_some()
    }

    pub fn size(&self, settings: &Settings) -> (f64, f64) {
        (settings.center.width(self.section), HEIGHT)
    }

    /// A slider's position: where it is dragged to, or where the system says it is.
    pub fn value(&self, key: Key, actual: f64) -> f64 {
        self.drag
            .as_ref()
            .filter(|d| d.key == key)
            .map_or(actual, |d| d.value)
    }
}

pub struct Tile {
    pub glyph: &'static str,
    pub label: String,
    pub on: bool,
    pub action: Action,
}

pub fn shortcuts(settings: &Settings, status: &Status, feed: &Feed) -> Vec<Tile> {
    settings
        .center
        .shortcuts
        .iter()
        .filter_map(|sc| {
            let radio = |r: Radio| status.radios[r as usize] == Some(true);
            let muted = |i: usize| status.levels[i].is_some_and(|l| l.muted);
            let (glyph, label, on, action) = match sc.get("type")?.as_str()? {
                "wifi" => {
                    let ssid = feed
                        .network
                        .as_ref()
                        .and_then(|n| n.aps.iter().find(|a| a.active))
                        .map_or("Wi-Fi", |a| &a.ssid);
                    return Some(Tile {
                        glyph: if radio(Radio::Wifi) {
                            "wifi"
                        } else {
                            "wifi-off"
                        },
                        label: ssid.into(),
                        on: radio(Radio::Wifi),
                        action: Action::Toggle(Radio::Wifi),
                    });
                }
                "bluetooth" => (
                    if radio(Radio::Bluetooth) {
                        "bluetooth"
                    } else {
                        "bluetooth-off"
                    },
                    "Bluetooth",
                    radio(Radio::Bluetooth),
                    Action::Toggle(Radio::Bluetooth),
                ),
                "nightlight" => {
                    let [on, forced] = settings.night;
                    let (glyph, label) = match (forced, on) {
                        (true, _) => ("nightlight-forced", "Always On"),
                        (_, false) => ("nightlight-off", "Night Light"),
                        _ => (
                            "nightlight-on",
                            if light::daylight(settings) {
                                "Scheduled"
                            } else {
                                "Running"
                            },
                        ),
                    };
                    (
                        glyph,
                        label,
                        on || forced,
                        Action::Message("nightlight-toggle"),
                    )
                }
                "notification" => (
                    if status.dnd { "bell-off" } else { "bell" },
                    "DND",
                    status.dnd,
                    Action::Message("notification-dnd-toggle"),
                ),
                "dark_mode" => (
                    "theme-mode",
                    if settings.auto_mode {
                        "Auto Mode"
                    } else if settings.light {
                        "Light Mode"
                    } else {
                        "Dark Mode"
                    },
                    !settings.light,
                    Action::Message("theme-toggle"),
                ),
                "caffeine" => (
                    if status.caffeine {
                        "caffeine-on"
                    } else {
                        "caffeine-off"
                    },
                    "Caffeine",
                    status.caffeine,
                    Action::Message("caffeine-toggle"),
                ),
                "audio" => (
                    if muted(0) {
                        "volume-mute"
                    } else {
                        "volume-high"
                    },
                    "Audio",
                    muted(0),
                    Action::Message("volume-mute"),
                ),
                "mic_mute" => (
                    if muted(1) {
                        "microphone-mute"
                    } else {
                        "microphone"
                    },
                    "Microphone",
                    muted(1),
                    Action::Message("mic-mute"),
                ),
                "power_profile" => {
                    let profile = status.devices[devices::Panel::Power as usize].as_str();
                    (
                        match profile {
                            "power-saver" => "powersaver",
                            "performance" => "performance",
                            _ => "balanced",
                        },
                        "Power",
                        matches!(profile, "power-saver" | "performance"),
                        Action::Message("power-cycle next"),
                    )
                }
                "weather" if settings.weather.enabled => (
                    feed.weather
                        .as_ref()
                        .map_or("weather-cloud", |w| w.now(settings).0),
                    "Weather",
                    false,
                    Action::Tab("weather"),
                ),
                "keyboard_layout" => (
                    "keyboard",
                    "Keyboard Layout",
                    false,
                    Action::Message("keyboard-layout-cycle"),
                ),
                "rougarou_layout" => (
                    "layout-grid",
                    "Rougarou Layout",
                    false,
                    Action::Message("rougarou-layout next"),
                ),
                "media" => {
                    let playing = status.media.as_ref().is_some_and(|t| t.playing);
                    (
                        if playing { "media-pause" } else { "media-play" },
                        "Media",
                        playing,
                        Action::Message("media toggle"),
                    )
                }
                "system" if settings.monitor => {
                    ("activity-heartbeat", "System", false, Action::Tab("system"))
                }
                "screen_time" if settings.shell.screen_time_enabled => (
                    "hourglass",
                    "Screen Time",
                    false,
                    Action::Tab("screen-time"),
                ),
                "wallpaper" => (
                    "wallpaper-selector",
                    "Wallpaper",
                    false,
                    Action::Open("wallpapers"),
                ),
                "themes" => ("palette", "Themes", false, Action::Open("themes")),
                "session" => ("shutdown", "Session", false, Action::Open("session")),
                "clipboard" => ("clipboard", "Clipboard", false, Action::Open("clipboard")),
                _ => return None,
            };
            Some(Tile {
                glyph,
                label: label.into(),
                on,
                action,
            })
        })
        .take(6)
        .collect()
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
pub fn user() -> &'static (String, String, Option<std::path::PathBuf>) {
    static USER: OnceLock<(String, String, Option<std::path::PathBuf>)> = OnceLock::new();
    USER.get_or_init(|| {
        let (login, full) = lock::account().unwrap_or_default();
        let text = |s: std::ffi::CString| s.to_string_lossy().into_owned();
        let (mut login, full) = (text(login), text(full));
        if login.is_empty() {
            login = "user".into();
        }
        let name = full
            .split(',')
            .next()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&login)
            .to_owned();
        let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
        let picture = [
            Some(format!("/var/lib/AccountsService/icons/{login}").into()),
            std::env::home_dir().map(|h| h.join(".face")),
        ]
        .into_iter()
        .flatten()
        .find(|p: &std::path::PathBuf| p.is_file());
        (name, format!("{login}@{}", host.trim()), picture)
    })
}

/// `1 day 10 hours 36 minutes`.
pub fn duration(minutes: u64) -> String {
    let part = |n: u64, name: &str| {
        (n > 0).then(|| format!("{n} {name}{}", if n == 1 { "" } else { "s" }))
    };
    let parts: Vec<_> = [
        part(minutes / 1440, "day"),
        part(minutes / 60 % 24, "hour"),
        part(minutes % 60, "minute"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() {
        "<1m".into()
    } else {
        parts.join(" ")
    }
}

/// `3:45`.
pub fn stamp(seconds: f64) -> String {
    let s = seconds.max(0.) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

pub struct Page<'a> {
    pub settings: &'a Settings,
    pub status: &'a Status,
    pub state: &'a Center,
    pub apps: &'a [App],
    pub background: &'a wallpaper::Background,
    /// Name and mode of each display.
    pub displays: &'a [(String, String)],
    /// The bar this panel grows from, and how opaque it is.
    pub edge: Option<(Edge, f64)>,
}

#[test]
fn a_short_control_center_can_scroll_to_volume() {
    let settings = Settings::read("control_center.sidebar='full'");
    let mut state = Center::default();
    let mut pixels = vec![0; 600 * 412 * 4];
    for bottom in [false, true] {
        let mut hits = vec![];
        Canvas::paint(&mut pixels, 600, 412, 1, |c| {
            Page {
                settings: &settings,
                status: &Status::default(),
                state: &state,
                apps: &[],
                background: &Default::default(),
                displays: &[],
                edge: None,
            }
            .draw(
                c,
                "control-center",
                [0., 0., 600., 412.],
                None,
                &mut hits,
                1.,
                1.,
            )
        });
        ui::assert_separate(&hits, 600, 412);
        assert!(state.limit.get() > 0.);
        state.scroll = state.limit.get();
        if bottom {
            assert!(
                hits.iter()
                    .any(|h| matches!(h.action, Action::Message("volume-mute")) && h.h >= 24)
            );
        }
    }
}

impl Page<'_> {
    pub fn card(&self) -> f64 {
        frame::card(self.settings, self.edge)
    }

    /// The panel, `opened` and `switched` running from 0 to 1 as it appears and changes tab.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        c: &Canvas,
        panel: &str,
        body: Rect,
        pointer: Option<(f64, f64)>,
        hits: &mut Vec<Hit>,
        opened: f64,
        switched: f64,
    ) {
        frame::chrome(c, self.settings, body, self.edge, opened, || {
            self.content(c, panel, body, pointer, hits, switched)
        });
    }

    fn content(
        &self,
        c: &Canvas,
        panel: &str,
        [x, y, w, h]: Rect,
        pointer: Option<(f64, f64)>,
        hits: &mut Vec<Hit>,
        switched: f64,
    ) {
        let settings = self.settings;
        let mut v = View {
            c,
            settings,
            pointer,
            hits,
        };
        let active = tab(panel).unwrap_or(0);
        let group = TABS[active].3;
        let mode = settings.center.mode(self.state.section);
        let (top, height) = (y + PAD, h - 2. * PAD);
        let mut left = x + PAD;
        if mode != "none" {
            left += self.sidebar(&mut v, [left, top, 0., height], group, mode == "full") + PAD;
        }
        let width = x + w - PAD - left;

        // Header.
        let middle = top + BUTTON / 2.;
        let mut buttons: Vec<(&str, Variant, Action)> = match panel {
            "control-center" => {
                let mut list = vec![("settings", Variant::Default, Action::Open("settings"))];
                if settings.center.show_session_button {
                    list.push(("shutdown", Variant::Default, Action::Tab("session")));
                }
                list
            }
            "notifications" => {
                let dnd = self.status.dnd;
                let mut list = vec![(
                    if dnd { "bell-off" } else { "bell" },
                    if dnd {
                        Variant::Primary
                    } else {
                        Variant::Default
                    },
                    Action::Message("notification-dnd-toggle"),
                )];
                if !self.status.history.is_empty() {
                    list.insert(
                        0,
                        (
                            "trash",
                            Variant::Destructive,
                            Action::Message("notification-clear-history"),
                        ),
                    );
                }
                list
            }
            "calendar" => {
                let on = settings.center.calendar.show_events_card;
                let mut list = vec![(
                    if on { "calendar-event" } else { "calendar-off" },
                    if on {
                        Variant::Primary
                    } else {
                        Variant::Default
                    },
                    Action::Center(Act::Events),
                )];
                if self.state.prompt.is_none() {
                    list.insert(
                        0,
                        (
                            "calendar-plus",
                            Variant::Default,
                            Action::Center(Act::Ask(Ask::Event(None))),
                        ),
                    );
                }
                list
            }
            _ => vec![],
        };
        if settings.shell.show_close_buttons {
            buttons.push(("close", Variant::Default, Action::Close));
        }
        let mut right = left + width;
        for (glyph, variant, action) in buttons.into_iter().rev() {
            v.button(
                [right - BUTTON, top, BUTTON, BUTTON],
                glyph,
                "",
                variant,
                action,
            );
            right -= BUTTON + SPACE_SM;
        }
        v.badge(
            [left, top, BUTTON],
            GROUPS[group].1,
            settings.role("primary"),
            true,
        );
        let from = left + BUTTON + SPACE_SM + SPACE_XS;
        let title = if panel == "control-center" {
            "Control Center"
        } else {
            GROUPS[group].0
        };
        let used = v.text(
            title,
            (style::FONT_HEADER, 700),
            from,
            middle,
            right - from,
            settings.role("on_surface"),
        );
        let detail = self.subtitle(panel);
        let room = right - from - used - SPACE_MD;
        if room > 80. {
            v.text(
                &detail,
                (FONT_CAPTION, 400),
                from + used + SPACE_MD,
                middle,
                room,
                settings.role("on_surface_variant"),
            );
        }

        let mut at = top + BUTTON + SPACE_MD;
        let pages: Vec<_> = TABS
            .iter()
            .filter(|t| t.3 == group && (t.0 == panel || visible(t.0, settings)))
            .collect();
        if pages.len() > 1 {
            let items: Vec<_> = pages.iter().map(|t| (t.2, t.1, Action::Tab(t.0))).collect();
            v.tabs(
                [left, at, width, BUTTON],
                &items,
                pages.iter().position(|t| t.0 == panel),
                true,
                false,
            );
            at += BUTTON + SPACE_MD;
        }
        // A pixel short of the sidebar, like the original.
        let area = [left, at, width, top + height - at - 1.];
        match self.state.from.filter(|_| switched < 1.) {
            None => self.page(&mut v, panel, area),
            Some(old) => {
                // Both tabs move together, the way the new one lies in the list.
                let direction = if tab(panel) > tab(old) { 1. } else { -1. };
                c.clip(area, [0.; 4], || {
                    for (panel, offset, opacity) in [
                        (old, -direction * switched, 1. - 0.3 * switched),
                        (panel, direction * (1. - switched), 0.7 + 0.3 * switched),
                    ] {
                        c.shift(0., offset * area[3], || {
                            c.transition(opacity, || {
                                self.page(
                                    &mut View {
                                        c,
                                        settings,
                                        pointer: None,
                                        hits: &mut vec![],
                                    },
                                    panel,
                                    area,
                                );
                            })
                        });
                    }
                });
            }
        }
        if let Some(hit) = self.state.focus.and_then(|i| v.hits.get(i)) {
            c.border(
                hit.rect(),
                [settings.radius(6.); 4],
                2.,
                settings.role("secondary"),
            );
        }
    }

    /// What a tab is about right now, beside its title.
    fn subtitle(&self, panel: &str) -> String {
        let feed = &self.state.feed;
        match panel {
            "sound" => feed
                .audio
                .as_ref()
                .and_then(|a| a.current(false))
                .map(|n| n.label.clone())
                .unwrap_or_default(),
            "network" => feed
                .network
                .as_ref()
                .map(|n| n.title.clone())
                .unwrap_or_default(),
            "bluetooth" => feed
                .bluetooth
                .as_ref()
                .map(|b| b.devices.iter().filter(|d| d.connected).count())
                .filter(|n| *n > 0)
                .map(|n| format!("{n} connected"))
                .unwrap_or_default(),
            "notifications" => match self.status.history.len() {
                0 => String::new(),
                n => format!("{n} saved"),
            },
            "calendar" => style::date("Week %V", style::now()),
            "weather" => self.forecast().1,
            "system" => self
                .status
                .uptime
                .map(|n| format!("Up {}", duration(n)))
                .unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// Returns its width.
    fn sidebar(&self, v: &mut View, [x, y, _, h]: Rect, group: usize, full: bool) -> f64 {
        let settings = self.settings;
        let label = if full {
            GROUPS
                .iter()
                .map(|g| v.c.line(v.font(FONT_BODY, 700), g.0, None).w)
                .fold(0., f64::max)
                .ceil()
        } else {
            0.
        };
        let inner = if full {
            SPACE_SM + 21. + SPACE_SM + label + SPACE_SM
        } else {
            BUTTON
        };
        let w = inner + 2. * SPACE_MD;
        v.card([x, y, w, h], self.card());
        let mut top = y + SPACE_MD;
        for (i, (name, glyph)) in GROUPS.iter().enumerate() {
            let mut options = TABS
                .iter()
                .filter(|t| t.3 == i && visible(t.0, settings))
                .map(|t| t.0);
            let Some(first) = options.next() else {
                continue;
            };
            let id = options
                .find(|id| Some(*id) == self.state.pages[i])
                .unwrap_or(first);
            if i == 1 || i == 4 {
                v.rule([x + SPACE_MD, top + 2., inner, 1.]);
                top += 5. + SPACE_XS;
            }
            let rect = [x + SPACE_SM, top, w - 2. * SPACE_SM, BUTTON + SPACE_SM];
            let on = i == group;
            if on || v.over(rect) {
                v.c.fill(
                    rect,
                    [settings.radius(10.); 4],
                    style::alpha(settings.role("primary"), if on { 1. } else { 0.14 }),
                );
            }
            let ink = settings.role(if on { "on_primary" } else { "on_surface" });
            v.c.glyph(
                style::glyph(glyph),
                21.,
                if full {
                    x + SPACE_MD + SPACE_SM + 10.5
                } else {
                    x + w / 2.
                },
                top + rect[3] / 2.,
                ink,
            );
            if full {
                v.text(
                    name,
                    (FONT_BODY, 700),
                    x + SPACE_MD + 2. * SPACE_SM + 21.,
                    top + rect[3] / 2.,
                    label,
                    ink,
                );
            }
            v.hits.push(bar::hit(rect, Action::Tab(id)));
            top += rect[3] + SPACE_XS;
        }
        w
    }

    fn page(&self, v: &mut View, panel: &str, area: Rect) {
        match panel {
            "control-center" => self.list(v, area, |v, x, y, w| {
                let h = area[3].max(380.);
                self.home(v, [x, y, w, h]);
                y + h
            }),
            "sound" => self.audio(v, area),
            "calendar" => self.calendar(v, area),
            "media" => self.media(v, area),
            "system" => self.system(v, area),
            "weather" => self.weather(v, area),
            _ => {
                let [mut x, mut y, mut w, mut h] = area;
                if panel == "notifications" {
                    y += self.filters(v, area);
                    h -= y - area[1];
                }
                if panel == "screen-time" {
                    y += self.ranges(v, area);
                    h -= y - area[1];
                }
                let limit = v.scroll(
                    [x, y, w, h],
                    self.state.scroll.min(self.state.limit.get()),
                    self.state.limit.get() > 0.,
                    |v, left, top, width| {
                        (x, y, w, h) = (left, top, width, h);
                        match panel {
                            "network" => self.network(v, [x, y, w, h]),
                            "bluetooth" => self.bluetooth(v, [x, y, w, h]),
                            "monitor" => self.monitor(v, [x, y, w, h]),
                            "notifications" => self.notifications(v, [x, y, w, h]),
                            "power" => self.power(v, [x, y, w, h]),
                            _ => self.screen_time(v, [x, y, w, h]),
                        }
                    },
                );
                self.state.limit.set(limit);
            }
        }
    }

    /// A scrolling list inside a page.
    pub fn list(
        &self,
        v: &mut View,
        area: Rect,
        draw: impl FnOnce(&mut View, f64, f64, f64) -> f64,
    ) {
        let limit = self.state.limit.get();
        self.state
            .limit
            .set(v.scroll(area, self.state.scroll.min(limit), limit > 0., draw));
    }

    /// Fills a square with a picture, cropping its longer side.
    pub fn cover(
        &self,
        c: &Canvas,
        path: &std::path::Path,
        [x, y, size, _]: Rect,
        radius: f64,
    ) -> bool {
        draw::with_image(path, |icon| {
            let (w, h) = icon.size();
            let full = size * f64::from(w.max(h)) / f64::from(w.min(h).max(1));
            c.clip([x, y, size, size], [radius; 4], || {
                c.picture(
                    icon,
                    x + (size - full) / 2.,
                    y + (size - full) / 2.,
                    full,
                    1.,
                )
            });
        })
        .is_some()
    }

    fn home(&self, v: &mut View, [x, y, w, h]: Rect) {
        // Its cards sit slightly higher than those of the other tabs.
        let (y, h) = (y - 0.8, h + 0.8);
        let (settings, status) = (self.settings, self.status);
        let role = |name: &str| settings.role(name);
        let round = [settings.radius(12.); 4];
        let hover = |v: &View, rect: Rect| {
            if v.over(rect) {
                v.c.border(rect, round, 1., role("primary"));
            }
        };
        let tiles = shortcuts(settings, status, &self.state.feed);
        let columns = if tiles.len() > 4 && w >= 470. { 3 } else { 2 };
        let rows = tiles.len().div_ceil(columns);
        let tile = if rows > 2 {
            ((h - 235.) / 3. - SPACE_SM).clamp(44., 54.)
        } else {
            66.
        };
        let shortcuts_height = rows as f64 * (tile + SPACE_SM);
        let banner = (h - shortcuts_height - 180.).clamp(90., 132.);

        // Who is logged in and the time, over the wallpaper.
        let card = [x, y, w, banner];
        let inside = [x + 1., y + 1., w - 2., banner - 2.];
        v.c.clip(inside, round, || self.background.card(v.c, inside));
        let surface = role("surface");
        v.c.gradient(
            card,
            round,
            false,
            &[
                (0., style::alpha(surface, 0.9)),
                (0.3, style::alpha(surface, 0.8)),
                (0.55, style::alpha(surface, 0.35)),
                (1., style::alpha(surface, 0.85)),
            ],
        );
        v.c.gradient(
            card,
            round,
            false,
            &[
                (0., style::alpha(role("primary"), 0.16)),
                (0.5, style::alpha(role("primary"), 0.)),
            ],
        );
        if settings.shell.card_borders {
            v.c.border(card, round, 1., role("outline"));
        }
        let shade = |v: &View, line: &draw::Line, x: f64, y: f64, ink: u32| {
            v.c.write(line, x, y + 1., style::alpha(role("shadow"), 0.42));
            v.c.write(line, x, y, ink);
        };
        let room = Some(w * 0.5 - SPACE_LG);
        let time = v.c.line(
            v.font(FONT_TITLE * 2.4, 700),
            &style::time(&settings.shell.time_format),
            room,
        );
        let day = v.c.line(
            v.font(FONT_BODY, 400),
            &style::date(&settings.shell.date_format, style::now()),
            room,
        );
        let wide = time.w.max(day.w) + 2. * SPACE_LG;
        let (clock, person) = ([x + w - wide, y, wide, banner], [x, y, w - wide, banner]);
        let top = y + (banner - time.h - day.h) / 2. - 3.;
        let hot = v.over(clock);
        shade(
            v,
            &time,
            x + w - SPACE_LG - time.w,
            top,
            role(if hot { "on_surface" } else { "primary" }),
        );
        shade(
            v,
            &day,
            x + w - SPACE_LG - day.w,
            top + time.h,
            role("on_surface"),
        );
        let (name, host, picture) = user();
        let size = 68_f64.min(banner - 2. * SPACE_MD);
        let (left, top) = (x + SPACE_MD, y + (banner - size) / 2.);
        let own = Some(settings::expand(&settings.shell.avatar_path)).filter(|p| p.is_file());
        let mut text = left + SPACE_XS;
        if let Some(path) = own.as_ref().or(picture.as_ref())
            && self.cover(
                v.c,
                path,
                [left + 1., top + 1., size - 2., size - 2.],
                size / 2.,
            )
        {
            v.c.border([left, top, size, size], [size / 2.; 4], 3., role("primary"));
            text = left + size + SPACE_MD;
        }
        let lines = [
            v.c.line(
                v.font(FONT_TITLE * 1.25, 700),
                name,
                Some(person[0] + person[2] - text),
            ),
            v.c.line(
                v.font(FONT_CAPTION, 400),
                host,
                Some(person[0] + person[2] - text),
            ),
            v.c.line(
                v.font(FONT_CAPTION, 400),
                &format!("Up {}", status.uptime.map_or("unknown".into(), duration)),
                Some(person[0] + person[2] - text),
            ),
        ];
        let mut at = y + (banner - lines.iter().map(|l| l.h + 2.).sum::<f64>()) / 2. - 3.;
        for (i, line) in lines.iter().enumerate() {
            shade(
                v,
                line,
                text,
                at,
                role(if i == 0 {
                    "on_surface"
                } else {
                    "on_surface_variant"
                }),
            );
            at += line.h + 2.;
        }
        // The day from midnight to midnight along the foot, with the sun or the moon where it is now.
        let strip = [x, y + banner - 5., w, 5.];
        v.c.clip(card, round, || {
            let day = [
                (0., 0xff1a_1f4a),
                (0.22, 0xff2f_3a78),
                (0.29, 0xffe8_9a6c),
                (0.4, 0xff7f_bde8),
                (0.68, 0xff7f_bde8),
                (0.79, 0xffe8_7a5c),
                (0.88, 0xff2f_3a78),
                (1., 0xff1a_1f4a),
            ];
            v.c.gradient(strip, [0.; 4], false, &day);
        });
        let now = style::local(style::now());
        let hour = f64::from(now.tm_hour) + f64::from(now.tm_min) / 60.;
        let sun = if (6.5..19.5).contains(&hour) { 0xffff_d14a } else { 0xffe9_ecf7 };
        let at = x + (w * hour / 24.).clamp(14., w - 14.);
        art::disc(v.c, at, strip[1] + 1., 8., role("surface"));
        art::disc(v.c, at, strip[1] + 1., 5.5, sun);
        hover(v, card);
        v.hits.push(bar::hit(person, Action::Open("wallpapers")));
        v.hits.push(bar::hit(clock, Action::Tab("calendar")));

        let top = y + banner + SPACE_MD;
        let count = tiles.len();
        for (i, item) in tiles.into_iter().enumerate() {
            let col = i % columns;
            let across = columns.min(count - i + col);
            let cell = (w + SPACE_SM) / across as f64;
            let rect = [
                x + col as f64 * cell,
                top + (i / columns) as f64 * (tile + SPACE_SM),
                cell - SPACE_SM,
                tile,
            ];
            let hot = v.over(rect);
            let fill = role(if item.on {
                "primary"
            } else {
                "surface_variant"
            });
            let ink = role(if item.on { "on_primary" } else { "on_surface" });
            v.c.fill(
                rect,
                round,
                style::alpha(fill, if item.on || hot { 1. } else { 0.85 }),
            );
            if hot {
                v.c.border(
                    rect,
                    round,
                    2.,
                    role(if item.on { "on_surface" } else { "primary" }),
                );
            }
            let middle = rect[1] + tile / 2.;
            if settings.center.show_shortcut_labels {
                let cx = rect[0] + 24.;
                v.c.fill(
                    [cx - 16., middle - 16., 32., 32.],
                    [16.; 4],
                    style::alpha(ink, 0.10),
                );
                v.c.glyph(
                    style::glyph(item.glyph),
                    19.,
                    cx,
                    middle,
                    if item.on { ink } else { role("primary") },
                );
                let (from, room) = (rect[0] + 48., rect[2] - 56.);
                let state = match &item.action {
                    Action::Message("power-cycle next") => {
                        match status.devices[devices::Panel::Power as usize].as_str() {
                            "power-saver" => "Saver",
                            "performance" => "Performance",
                            _ => "Balanced",
                        }
                    }
                    Action::Toggle(_)
                    | Action::Message(
                        "nightlight-toggle" | "notification-dnd-toggle" | "caffeine-toggle",
                    ) => {
                        if item.on {
                            "On"
                        } else {
                            "Off"
                        }
                    }
                    Action::Message("volume-mute" | "mic-mute") => {
                        if item.on {
                            "Muted"
                        } else {
                            "On"
                        }
                    }
                    _ => "",
                };
                let label = v.c.block(
                    v.font(FONT_CAPTION, 700),
                    &item.label,
                    room,
                    if state.is_empty() { 2 } else { 1 },
                );
                let detail = if state.is_empty() {
                    0.
                } else {
                    v.height(FONT_CAPTION)
                };
                let top = middle - (label.h + detail) / 2.;
                v.c.write(&label, from, top, ink);
                if detail > 0. {
                    v.text(
                        state,
                        (FONT_CAPTION, 400),
                        from,
                        top + label.h + detail / 2.,
                        room,
                        if item.on {
                            ink
                        } else {
                            role("on_surface_variant")
                        },
                    );
                }
            } else {
                v.c.glyph(
                    style::glyph(item.glyph),
                    26.,
                    rect[0] + rect[2] / 2.,
                    middle,
                    ink,
                );
            }
            v.hits.push(bar::hit(rect, item.action));
        }

        let left = w;
        let h = h - banner - SPACE_MD - shortcuts_height;
        let y = top + shortcuts_height;
        let media = ((h - SPACE_MD) * 0.57).round();
        let card = [x, y, left, media];
        v.card(card, self.card());
        let track = status.media.as_ref();
        let cover = track.and_then(|t| t.art.as_ref());
        if let Some(path) = cover {
            self.wash(v.c, path, card);
        }
        let art = (media - 2. * SPACE_MD).clamp(53.7, if track.is_some() { 114.4 } else { 64. });
        let (ax, middle) = (x + SPACE_MD, y + media / 2.);
        // The record looks out of its sleeve, further while it plays.
        let out = match track.filter(|_| cover.is_some()) {
            Some(t) if t.playing => art * 0.5,
            Some(_) => art * 0.3,
            None => 0.,
        };
        if let Some(path) = cover {
            let r = art / 2. - 2.;
            art::vinyl(v.c, ax + art - r + out, middle, r, r * 0.4, 0., |rect| {
                self.cover(v.c, path, rect, 0.);
            });
        }
        if !cover.is_some_and(|p| {
            self.cover(
                v.c,
                p,
                [ax, middle - art / 2., art, art],
                settings.radius(9.),
            )
        }) {
            let side = art.min(64.);
            v.badge(
                [ax + (art - side) / 2., middle - side / 2., side],
                "disc",
                role("primary"),
                false,
            );
        }
        let or = |text: &str, other: &str| {
            if text.is_empty() {
                other.to_owned()
            } else {
                text.to_owned()
            }
        };
        let lines = match track {
            None => vec!["Nothing Playing".to_owned(), "Play music or a video".into()],
            Some(t) => {
                let state = if t.playing { "Playing" } else { "Paused" };
                vec![
                    or(&t.title, "Unknown track"),
                    or(&t.artist, "Unknown artist"),
                    if t.length > 0. {
                        format!("{state} · {} / {}", stamp(t.elapsed()), stamp(t.length))
                    } else {
                        state.into()
                    },
                ]
            }
        };
        let play = if track.is_some() { 40. + SPACE_MD } else { 0. };
        let sizes = [FONT_BODY, FONT_CAPTION, FONT_MINI];
        let heights = sizes.map(|s| v.height(s));
        let mut at = middle
            - (heights[..lines.len()].iter().sum::<f64>() + 2. * (lines.len() - 1) as f64) / 2.;
        for (i, line) in lines.iter().enumerate() {
            let ink = match i {
                0 => "on_surface",
                2 if track.is_some_and(|t| t.playing) => "primary",
                _ => "on_surface_variant",
            };
            v.text(
                line,
                (sizes[i], if i == 0 { 700 } else { 400 }),
                ax + art + out + SPACE_MD,
                at + heights[i] / 2.,
                left - 3. * SPACE_MD - art - out - play,
                role(ink),
            );
            at += heights[i] + 2.;
        }
        if let Some(t) = track.filter(|t| t.length > 0.) {
            v.c.clip(card, round, || {
                v.c.fill(
                    [
                        x,
                        y + media - 3.,
                        left * (t.elapsed() / t.length).clamp(0., 1.),
                        3.,
                    ],
                    [0.; 4],
                    role("primary"),
                )
            });
        }
        hover(v, card);
        if play > 0. {
            v.press(
                [x + left - play, middle - 20., 40.],
                if track.is_some_and(|t| t.playing) {
                    "media-pause"
                } else {
                    "media-play"
                },
                role("primary"),
                true,
                Action::Message("media toggle"),
            );
        }
        v.hits
            .push(bar::hit([x, y, left - play, media], Action::Tab("media")));

        // The weather and the volume share the last line.
        let top = y + media + SPACE_MD;
        let low = y + h - top;
        let sky = settings.weather.enabled;
        let each = if sky {
            ((left - SPACE_MD) / 2.).round()
        } else {
            left
        };
        if sky {
            let card = [x, top, each, low];
            let (glyph, words) = self.forecast();
            let now = self.state.feed.weather.as_ref().map(|w| &w.doc["current"]);
            let now = now.filter(|_| feed::located(settings));
            let code = now.and_then(|n| n["weather_code"].as_i64());
            match code {
                Some(code) => {
                    let day = now.is_none_or(|n| n["is_day"] != 0);
                    art::sky(v.c, card, settings.radius(12.), code, day)
                }
                None => v.card(card, self.card()),
            }
            hover(v, card);
            let side = 36_f64.min(low - 2. * SPACE_SM);
            if code.is_none() {
                let at = [x + SPACE_MD, top + (low - side) / 2., side];
                v.badge(at, glyph, role("on_surface_variant"), false);
            }
            let (first, rest) = words
                .split_once(" · ")
                .map_or(("", words.as_str()), |(a, b)| (a, b));
            // Beside the sun and the clouds of the picture.
            let lead = if code.is_some() {
                each * 0.2 + low * 0.55 + SPACE_SM
            } else {
                SPACE_MD + side + SPACE_SM
            };
            let (from, room) = (x + lead, each - lead - SPACE_MD);
            let inks = if code.is_some() {
                [0xffff_ffff, 0xe6ff_ffff]
            } else {
                [role("on_surface"), role("on_surface_variant")]
            };
            let block = v.c.block(v.font(FONT_CAPTION, 400), rest, room, 2);
            let big = (!first.is_empty())
                .then(|| v.c.line(v.font(FONT_TITLE * 1.25, 700), first, Some(room)));
            let mut at = top + (low - block.h - big.as_ref().map_or(0., |b| b.h)) / 2.;
            if let Some(big) = &big {
                v.c.write(big, from, at, inks[0]);
                at += big.h;
            }
            v.c.write(&block, from, at, inks[1]);
            v.hits.push(bar::hit(
                card,
                Action::Tab(if visible("weather", settings) {
                    "weather"
                } else {
                    "calendar"
                }),
            ));
        }
        let from = x + left - each;
        let card = [from, top, each, low];
        v.card(card, self.card());
        let level = status.levels[0];
        let most = if settings.overdrive { 150. } else { 100. };
        let value = level.map(|l| self.state.value(Key::Output, f64::from(l.percent) / most));
        let muted = level.is_some_and(|l| l.muted);
        let side = (if each < 160. { 26_f64 } else { 32. }).min(low - 2. * SPACE_SM);
        let roomy = low >= side + 18. + SPACE_SM + 2. * SPACE_MD;
        let middle = if roomy {
            top + (low - side - SPACE_SM - 18.) / 2. + side / 2.
        } else {
            top + low / 2.
        };
        v.press(
            [from + SPACE_MD, middle - side / 2., side],
            if muted { "volume-mute" } else { "volume-high" },
            role(if muted { "error" } else { "primary" }),
            false,
            Action::Message("volume-mute"),
        );
        let text = v.c.line(
            v.font(FONT_TITLE, 700),
            &value.map_or("--".into(), |n| format!("{:.0}%", n * most)),
            None,
        );
        v.c.write(
            &text,
            from + each - SPACE_MD - text.w,
            middle - text.h / 2.,
            role("on_surface"),
        );
        let start = from + SPACE_MD + side + SPACE_SM;
        let slide = Action::Center(Act::Slide(Key::Output));
        if roomy {
            v.text(
                "Volume",
                (FONT_CAPTION, 500),
                start,
                middle,
                from + each - SPACE_MD - text.w - SPACE_XS - start,
                role("on_surface"),
            );
            v.meter(
                [
                    from + SPACE_MD,
                    middle + side / 2. + 16. + 1.,
                    each - 2. * SPACE_MD,
                ],
                14.,
                most / 100.,
                value,
                slide,
            );
        } else {
            v.meter(
                [
                    start,
                    middle,
                    from + each - SPACE_MD - text.w - SPACE_SM - start,
                ],
                14.,
                most / 100.,
                value,
                slide,
            );
        }
    }

    /// A cover as the faint back of a card, giving it the colours of the picture.
    pub fn wash(&self, c: &Canvas, path: &std::path::Path, card @ [x, y, w, h]: Rect) {
        let (round, side, surface) = (
            [self.settings.radius(12.); 4],
            w.max(h),
            self.settings.role("surface"),
        );
        c.clip(card, round, || {
            self.cover(
                c,
                path,
                [x + (w - side) / 2., y + (h - side) / 2., side, side],
                0.,
            );
        });
        c.gradient(
            card,
            round,
            false,
            &[
                (0., style::alpha(surface, 0.9)),
                (1., style::alpha(surface, 0.72)),
            ],
        );
    }

    /// One line about the weather, and its glyph.
    fn forecast(&self) -> (&'static str, String) {
        let feed = &self.state.feed;
        match &feed.weather {
            _ if !feed::located(self.settings) => ("weather-cloud", "No location set".into()),
            Some(w) => {
                let (glyph, degrees) = w.now(self.settings);
                (
                    glyph,
                    format!(
                        "{degrees} · {}",
                        Weather::describe(
                            w.doc["current"]["weather_code"].as_i64().unwrap_or(-1),
                            false
                        )
                    ),
                )
            }
            None if feed.loading(Source::Weather) => ("weather-cloud", "Fetching forecast…".into()),
            None => ("weather-cloud", "Weather data unavailable.".into()),
        }
    }
}

impl Shell {
    pub fn switch_tab(&mut self, panel: &str) {
        let Some(index) = tab(panel) else { return };
        if self.panel.as_deref() == Some(panel) {
            return;
        }
        self.center.from = self.panel.as_deref().and_then(tab).map(|i| TABS[i].0);
        self.center.reset();
        self.query.clear();
        self.panel = Some(TABS[index].0.into());
        if let Some(s) = self.panel_surface_mut() {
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
        if panel == "notifications" {
            self.status.unread = 0;
        }
        if let Some(index) = tab(panel) {
            self.center.pages[TABS[index].3] = Some(TABS[index].0);
        }
        if panel == "control-center" {
            self.request_device(devices::Panel::Power, "", None);
            self.center.feed.request(Source::Network);
        }
        self.probe_center(panel);
        if let Some(device) = devices::Panel::for_panel(panel) {
            self.request_device(device, "", None);
        }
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
        if kind != Source::Weather {
            self.center.feed.request(kind);
        }
        if matches!(panel, "control-center" | "network" | "bluetooth") {
            self.refresh_radios();
        }
        if matches!(panel, "monitor" | "control-center") {
            services::Job::refresh(&mut self.jobs);
        }
    }

    pub fn panel_dirty(&mut self) {
        if let Some(s) = self.panel_surface_mut() {
            s.dirty = true;
        }
    }

    /// Name and mode of every display.
    pub fn displays(&self) -> Vec<(String, String)> {
        self.outputs
            .outputs()
            .filter_map(|o| self.outputs.info(&o))
            .map(|info| {
                let connector = info.name.clone().unwrap_or_default();
                let label = info
                    .description
                    .clone()
                    .filter(|d| !d.is_empty())
                    .unwrap_or_else(|| connector.clone());
                let mode = info.modes.iter().find(|m| m.current).map(|m| m.dimensions);
                let detail = match (mode, info.logical_size) {
                    (Some((w, h)), Some((lw, _))) if lw > 0 => {
                        // A turned display swaps its sides.
                        let turned = info
                            .logical_size
                            .is_some_and(|(lw, lh)| (lw > lh) != (w > h));
                        format!(
                            "{w}x{h} @ {:.0}%",
                            f64::from(if turned { h } else { w }) * 100. / f64::from(lw)
                        )
                    }
                    (_, Some((w, h))) => format!("{w}x{h}"),
                    _ => "Unknown resolution".into(),
                };
                (
                    if label.ends_with(&connector) {
                        label
                    } else {
                        format!("{label} - {connector}")
                    },
                    detail,
                )
            })
            .collect()
    }

    /// Listens to the speakers while something shows them. Returns whether what is heard changed.
    // shortcut: the bar listens while a player says it plays, so games and calls are not heard; ask PipeWire if someone misses them
    fn listen(&mut self) -> bool {
        let playing = self.status.media.as_ref().is_some_and(|t| t.playing);
        let bar = playing
            && self.settings.bar
            && self.lock.is_none()
            && bar::shows(&self.settings, &["audio_visualizer"]);
        if !bar && self.panel.as_deref() != Some("media") {
            self.center.spectrum = None;
        } else if self.center.spectrum.is_none() {
            self.center.spectrum = spectrum::Spectrum::start();
        }
        let heard = self.center.spectrum.as_mut().is_some_and(spectrum::Spectrum::update);
        let sound = self.center.spectrum.as_ref().filter(|_| bar).map(|s| s.levels);
        if heard && bar || sound.is_some() != self.status.sound.is_some() {
            for s in self.surfaces.iter_mut().filter(|s| s.kind == Kind::Bar) {
                s.dirty = true;
            }
        }
        self.status.sound = sound;
        heard
    }

    /// Takes in new data and keeps moving parts moving.
    pub fn poll_center(&mut self) {
        self.center.feed.update_weather(&self.settings);
        let (changed, failed) = self.center.feed.poll();
        if let Some(error) = failed {
            self.notify("Control Center".into(), error);
        }
        let mut news = changed.contains(&Source::Weather);
        for kind in [Source::Network, Source::Bluetooth] {
            news |= changed.contains(&kind) && self.name(kind);
        }
        if news {
            for s in self.surfaces.iter_mut().filter(|s| s.kind == Kind::Bar) {
                s.dirty = true;
            }
        }
        if changed.contains(&Source::Audio)
            && self.center.feed.busy == 0
            && self.center.drag.as_ref().is_some_and(|d| d.held)
        {
            self.center.drag = None;
        }
        let heard = self.listen();
        let Some(panel) = self.panel.clone().filter(|p| tab(p).is_some()) else {
            return;
        };
        let panel = panel.as_str();
        let mut dirty = !changed.is_empty();
        // The value follows the pointer while it moves, one command at a time.
        if self.center.feed.busy == 0
            && let Some(d) = self
                .center
                .drag
                .as_mut()
                .filter(|d| {
                    !matches!(d.key, Key::Seek | Key::Brightness | Key::External(_))
                        && d.sent != d.value
                })
        {
            d.sent = d.value;
            let (key, value) = (d.key, d.value);
            self.slide(key, value);
        }
        dirty |= heard;
        let scanning = self.center.feed.busy > 0
            || self
                .center
                .feed
                .bluetooth
                .as_ref()
                .is_some_and(|b| b.scanning);
        dirty |= matches!(panel, "network" | "bluetooth") && scanning;
        let second = self.center.second;
        self.center.second = style::now() as u64;
        dirty |= second != self.center.second
            && matches!(panel, "media" | "control-center")
            && self.status.media.as_ref().is_some_and(|t| t.playing);
        if self.center.prompt.is_some() {
            let on = self
                .panel_surface()
                .and_then(|s| s.entered)
                .is_none_or(caret);
            dirty |= self.center.cursor != on;
            self.center.cursor = on;
        }
        if dirty {
            self.panel_dirty();
        }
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
                let reply = self.message(&format!(
                    "brightness-set {:.0}%",
                    (least + value * (1. - least)) * 100.
                ));
                if reply.starts_with("error:") {
                    self.notify("Brightness".into(), reply);
                }
                return;
            }
            Key::External(bus) => {
                let least = self.settings.minimum_brightness;
                return self.set_external(bus, ((least + value * (1. - least)) * 100.).round() as i32);
            }
            Key::Seek => {
                let Some(track) = &mut self.status.media else {
                    return;
                };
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
        let Some(key) = self.center.drag.as_ref().map(|d| d.key) else {
            return;
        };
        let track = self.panel_surface().and_then(|s| {
            s.hits
                .iter()
                .find(|h| matches!(h.action, Action::Center(Act::Slide(k)) if k == key))
        });
        let Some([left, _, width, _]) = track.map(Hit::rect) else {
            return;
        };
        if let Some(d) = &mut self.center.drag {
            d.value = (((x - left) / width.max(1.)).clamp(0., 1.) * 100.).round() / 100.;
        }
        self.panel_dirty();
    }

    /// Pointer events on the panel.
    pub fn center_pointer(
        &mut self,
        event: &smithay_client_toolkit::seat::pointer::PointerEvent,
    ) -> bool {
        use smithay_client_toolkit::seat::pointer::PointerEventKind as Event;
        if self.panel.as_deref().and_then(tab).is_none() {
            return false;
        }
        let Some(s) = self
            .surfaces
            .iter_mut()
            .find(|s| s.kind == Kind::Panel && s.layer.wl_surface() == &event.surface)
        else {
            return false;
        };
        let (x, y) = event.position;
        let target = s.hits.iter().position(|h| h.contains(x as i32, y as i32));
        match event.kind {
            Event::Enter { .. } | Event::Motion { .. } => {
                let prev = s.pointer.and_then(|(px, py)| {
                    s.hits.iter().position(|h| h.contains(px as i32, py as i32))
                });
                let entered = matches!(event.kind, Event::Enter { .. });
                let dragging = self.center.drag.as_ref().is_some_and(|d| !d.held);
                let focus_cleared = self.center.focus.take().is_some();
                s.pointer = Some((x, y));
                s.dirty |= entered || dragging || focus_cleared || prev != target;
                if dragging {
                    self.drag_to(x);
                } else {
                    self.hover(&event.surface, target);
                }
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
                    Some(Action::Center(Act::Slide(key))) if key != Key::Seek => {
                        if steps != 0 && self.center.drag.as_ref().is_none_or(|d| d.held) {
                            let now = self.center.value(key, self.level(key));
                            self.center.drag = Some(Drag {
                                key,
                                value: ((now * 100. - steps as f64).round() / 100.).clamp(0., 1.),
                                sent: now,
                                held: true,
                            });
                            if matches!(key, Key::Brightness | Key::External(_)) {
                                self.release_to(key);
                            }
                        }
                    }
                    Some(Action::Message("power-cycle next")) => {
                        if steps != 0 {
                            self.command(
                                if steps < 0 {
                                    "power-cycle next"
                                } else {
                                    "power-cycle prev"
                                },
                                None,
                            );
                        }
                    }
                    _ if self.panel.as_deref() == Some("calendar") => {
                        if steps != 0 {
                            self.center_act(Act::Date(steps.signum() as i32, None));
                        }
                    }
                    _ => {
                        let pixels = if vertical.value120 != 0 {
                            f64::from(vertical.value120) / 120. * 56.
                        } else {
                            vertical.absolute
                        };
                        self.center.scroll =
                            (self.center.scroll + pixels).clamp(0., self.center.limit.get());
                    }
                }
                self.panel_dirty();
            }
            Event::Press {
                button: button @ (0x110 | 0x111),
                serial,
                ..
            } => {
                let action = target.map(|i| s.hits[i].action.clone());
                self.serial = Some(serial);
                self.hover(&event.surface, None);
                match action {
                    Some(action) if button == 0x111 => {
                        if let Some(action) = secondary(&action) {
                            self.activate(action, None);
                        }
                    }
                    Some(Action::Center(Act::Slide(key))) => {
                        let now = self.level(key);
                        self.center.drag = Some(Drag {
                            key,
                            value: now,
                            sent: now,
                            held: false,
                        });
                        self.drag_to(x);
                    }
                    Some(Action::Center(Act::Menu(menu))) => {
                        self.center_menu(menu, &event.surface, (x, y))
                    }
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
                return self.status.levels[2].map_or(0., |l| {
                    ((f64::from(l.percent) / 100. - least) / (1. - least).max(0.01)).clamp(0., 1.)
                });
            }
            Key::External(bus) => {
                let least = self.settings.minimum_brightness;
                let m = self.status.external.iter().find(|m| m.bus == bus);
                return m.map_or(0., |m| {
                    ((f64::from(m.percent) / 100. - least) / (1. - least).max(0.01)).clamp(0., 1.)
                });
            }
            Key::Seek => {
                return self
                    .status
                    .media
                    .as_ref()
                    .filter(|t| t.length > 0.)
                    .map_or(0., |t| t.elapsed() / t.length);
            }
        };
        node.map_or(0., |n| n.percent / top)
    }

    /// Lets go of a slider.
    fn release(&mut self) {
        let Some(d) = self.center.drag.as_mut().filter(|d| !d.held) else {
            return;
        };
        d.held = true;
        let key = d.key;
        // The others are sent as they move.
        if matches!(key, Key::Seek | Key::Brightness | Key::External(_)) {
            self.release_to(key);
        }
    }

    fn release_to(&mut self, key: Key) {
        let Some(d) = self.center.drag.take() else {
            return;
        };
        self.slide(key, d.value);
        if key == Key::Brightness {
            // Shows the new level until the device reports it.
            let least = self.settings.minimum_brightness;
            if let Some(l) = &mut self.status.levels[2] {
                l.percent = ((least + d.value * (1. - least)) * 100.).round() as i32;
            }
        }
        self.panel_dirty();
    }

    fn center_menu(
        &mut self,
        menu: Menu,
        surface: &wayland_client::protocol::wl_surface::WlSurface,
        at: (f64, f64),
    ) {
        let row = |label: &str, on: bool, action: Action| {
            let mut row = popup::Row::text(label, Some(action));
            if on {
                row.glyph = "check";
            }
            row
        };
        let Some(audio) = self
            .center
            .feed
            .audio
            .clone()
            .or_else(|| (menu == Menu::Player).then(Default::default))
        else {
            return;
        };
        let device = |what: &str, n: &feed::Node, on: bool| {
            row(
                &n.label,
                on,
                run(&[&["pactl", what, &n.name]], Source::Audio),
            )
        };
        let rows: Vec<_> = match menu {
            Menu::Output => audio
                .outputs
                .iter()
                .map(|n| device("set-default-sink", n, n.name == audio.chosen[0]))
                .collect(),
            Menu::Input => audio
                .inputs
                .iter()
                .map(|n| device("set-default-source", n, n.name == audio.chosen[1]))
                .collect(),
            Menu::Stream(id) => {
                let target = audio
                    .streams
                    .iter()
                    .find(|n| n.id == id)
                    .map_or(0, |n| n.target);
                let step = |name: &str| {
                    run(
                        &[&["pactl", "move-sink-input", &id.to_string(), name]],
                        Source::Audio,
                    )
                };
                std::iter::once(row("Default device", false, step("@DEFAULT_SINK@")))
                    .chain(
                        audio
                            .outputs
                            .iter()
                            .map(|n| row(&n.label, n.id == target, step(&n.name))),
                    )
                    .collect()
            }
            Menu::Player => self
                .status
                .media
                .iter()
                .flat_map(|t| &t.players)
                .map(|name| {
                    let label = name.split(".instance").next().unwrap_or(name);
                    row(
                        label,
                        *name == self.status.player,
                        Action::Center(Act::Say(format!("media select {name}"))),
                    )
                })
                .collect(),
        };
        if !rows.is_empty() {
            self.open_menu(surface, at, BUTTON, SPACE_XS, 200., rows, None);
        }
    }

    pub fn center_act(&mut self, act: Act) {
        let c = &mut self.center;
        match act {
            Act::Slide(_) | Act::Menu(_) => (),
            Act::Run(steps, kind) => c.feed.run(steps, None, kind),
            Act::Rescan(Source::Network) => c.feed.run(
                vec![
                    args(&["nmcli", "device", "wifi", "rescan"]),
                    args(&["sleep", "2"]),
                ],
                None,
                Source::Network,
            ),
            Act::Rescan(kind) => c.feed.run(
                vec![args(&["bluetoothctl", "--timeout", "10", "scan", "on"])],
                None,
                kind,
            ),
            Act::Say(line) => self.command(&line, None),
            Act::Expand(id) => {
                if !c.expanded.remove(&id) {
                    c.expanded.insert(id);
                }
            }
            Act::Forget(key) => self.status.history.retain(|n| n.key != key),
            Act::Filter(i) => (c.filter, c.scroll) = (i, 0.),
            Act::Ask(ask) => {
                let mut prompt = Prompt::new(ask);
                if let Ask::Event(at) = prompt.ask {
                    // The form takes the place of the events.
                    self.settings.center.calendar.show_events_card = true;
                    let known = at.and_then(|i| c.calendar.events.as_ref()?.get(i));
                    match known {
                        Some(event) => {
                            for (blank, value) in prompt.blanks.iter_mut().zip(event.fields()) {
                                blank.value = value;
                            }
                        }
                        None => prompt.blanks[1].value = written(c.date.unwrap_or_else(style::now)),
                    }
                }
                (c.prompt, c.scroll) = (Some(prompt), 0.);
            }
            Act::Blank(i) => {
                if let Some(p) = &mut c.prompt {
                    p.at = i;
                    p.blanks[i].step(false);
                }
            }
            Act::Drop(i) => {
                c.prompt = None;
                if let Err(error) = self.change_event(Some(i), None) {
                    self.notify("Calendar".into(), error);
                }
            }
            Act::Reveal => {
                if let Some(p) = &mut c.prompt {
                    p.reveal = !p.reveal;
                }
            }
            Act::Cancel => {
                c.prompt = None;
            }
            Act::Submit => {
                if let Some(p) = c.prompt.take_if(|p| p.ready()) {
                    let value = |i: usize| p.blanks[i].value.trim();
                    let (steps, input) = match &p.ask {
                        // Asked for on standard input, so the password never shows in the process list.
                        Ask::Wifi(ssid) => (
                            args(&["nmcli", "--ask", "device", "wifi", "connect", ssid]),
                            format!("{}\n", p.blanks[0].value),
                        ),
                        Ask::Company(ssid) => {
                            let mut words = vec![
                                "type", "wifi", "con-name", ssid, "ssid", ssid,
                                "wifi-sec.key-mgmt", "wpa-eap", "802-1x.eap", "peap,ttls",
                                "802-1x.phase2-auth", "mschapv2", "802-1x.identity", value(0),
                            ];
                            if !value(2).is_empty() {
                                words.extend(["802-1x.domain-suffix-match", value(2)]);
                            }
                            // The server always has to prove who it is.
                            if value(3).is_empty() {
                                words.extend(["802-1x.system-ca-certs", "yes"]);
                            } else {
                                words.extend(["802-1x.ca-cert", value(3)]);
                            }
                            (connect_new(&words), format!("802-1x.password:{}\n", p.blanks[1].value))
                        }
                        Ask::Mobile(device) => (
                            connect_new(&[
                                "type", "gsm", "con-name", "Mobile data", "ifname", device, "apn", value(0),
                            ]),
                            match value(1) {
                                "" => String::new(),
                                pin => format!("gsm.pin:{pin}\n"),
                            },
                        ),
                        Ask::Event(at) => {
                            let saved = Event::new([value(0), value(1), value(2), value(3)])
                                .and_then(|event| self.change_event(*at, Some(event)));
                            if let Err(error) = saved {
                                self.center.prompt = Some(p);
                                self.notify("Calendar".into(), error);
                            }
                            return self.redraw();
                        }
                    };
                    c.feed.run(vec![steps], Some(input), Source::Network);
                }
            }
            Act::Date(step, day) => {
                c.month = (c.month + step).clamp(-1200, 1200);
                if let Some(day) = day {
                    (c.date, c.filter) = (Some(day), 0);
                    if let Some(p) = c.prompt.as_mut().filter(|p| matches!(p.ask, Ask::Event(_))) {
                        p.blanks[1].value = written(day);
                    }
                }
                if step == 0 && day.is_none() {
                    (c.month, c.date) = (0, None);
                }
            }
            Act::Events => {
                let on = !self.settings.center.calendar.show_events_card;
                self.settings.center.calendar.show_events_card = on;
                if let Err(e) =
                    settings::save(&[("control_center.calendar.show_events_card", on.into())])
                {
                    self.notify("Calendar".into(), e.to_string());
                }
            }
            Act::Hourly(on) => c.hourly = on,
            Act::Range(days) => (c.range, c.day, c.scroll) = (days, None, 0.),
            Act::Day(day) => (c.day, c.scroll) = ((!day.is_empty()).then_some(day), 0.),
        }
        self.redraw();
    }

    pub fn center_key(&mut self, key: xkb::Keysym, text: String) {
        use xkb::Keysym as K;
        if let Some(p) = &mut self.center.prompt {
            let control = self
                .keys
                .as_ref()
                .is_some_and(|k| k.mod_name_is_active(xkb::MOD_NAME_CTRL, xkb::STATE_MODS_EFFECTIVE));
            let pasted = (control && matches!(key, K::v | K::V))
                .then(|| self.history.text())
                .flatten();
            let count = p.blanks.len();
            let ready = p.ready();
            let blank = &mut p.blanks[p.at];
            match key {
                K::Escape => return self.center_act(Act::Cancel),
                K::Return | K::KP_Enter if ready => return self.center_act(Act::Submit),
                K::Return | K::KP_Enter | K::Tab | K::Down => p.at = (p.at + 1) % count,
                K::ISO_Left_Tab | K::Up => p.at = (p.at + count - 1) % count,
                K::Left | K::Right | K::space if !blank.choices.is_empty() => {
                    blank.step(key == K::Left);
                }
                _ if !blank.choices.is_empty() => (),
                K::BackSpace => {
                    blank.value.pop();
                }
                _ => {
                    let typed = pasted.unwrap_or(if control { String::new() } else { text });
                    // An address is copied with the line's end now and then.
                    blank.value.extend(typed.trim_matches(['\r', '\n']).chars().filter(|c| !c.is_control()));
                    if blank.value.len() > 2048 {
                        blank.value.clear();
                    }
                }
            }
            return self.panel_dirty();
        }
        let count = self.panel_surface().map_or(0, |s| s.hits.len());
        let panel = self.panel.clone().unwrap_or_default();
        let held = |name| {
            self.keys
                .as_ref()
                .is_some_and(|k| k.mod_name_is_active(name, xkb::STATE_MODS_EFFECTIVE))
        };
        let step = |focus: Option<usize>, back: bool| {
            (count > 0).then(|| match focus {
                None => {
                    if back {
                        count - 1
                    } else {
                        0
                    }
                }
                Some(i) => (i + if back { count - 1 } else { 1 }) % count,
            })
        };
        match key {
            K::Escape => return self.close(),
            K::Page_Up | K::Page_Down => {
                if let Some(next) = cycle(&panel, key == K::Page_Up, &self.settings) {
                    return self.switch_tab(next);
                }
            }
            K::Tab | K::ISO_Left_Tab if held(xkb::MOD_NAME_CTRL) => {
                if let Some(next) = cycle(&panel, key == K::ISO_Left_Tab, &self.settings) {
                    return self.switch_tab(next);
                }
            }
            K::Left if panel == "calendar" && self.center.focus.is_none() => {
                return self.center_act(Act::Date(-1, None));
            }
            K::Right if panel == "calendar" && self.center.focus.is_none() => {
                return self.center_act(Act::Date(1, None));
            }
            K::Home if panel == "calendar" => return self.center_act(Act::Date(0, None)),
            K::Tab | K::Down | K::Right => self.center.focus = step(self.center.focus, false),
            K::ISO_Left_Tab | K::Up | K::Left => self.center.focus = step(self.center.focus, true),
            K::Return | K::KP_Enter | K::space => {
                let hit = self.panel_surface().and_then(|s| {
                    Some((
                        s.layer.wl_surface().clone(),
                        s.hits.get(self.center.focus?)?,
                    ))
                });
                let Some((surface, hit)) = hit else { return };
                let ([x, y, w, h], action) = (hit.rect(), hit.action.clone());
                match action {
                    Action::Center(Act::Menu(menu)) => {
                        self.center_menu(menu, &surface, (x + w / 2., y + h / 2.))
                    }
                    action => self.activate(action, None),
                }
            }
            _ => return,
        }
        self.panel_dirty();
    }
}
