use super::*;
use std::sync::OnceLock;
use style::{FONT_BODY, FONT_CAPTION, FONT_MINI, FONT_TITLE, SPACE_MD, SPACE_SM, SPACE_XS};
use ui::Action;
use view::Variant;

struct Expression<'a>(&'a [u8]);

impl Expression<'_> {
    fn space(&mut self) {
        while self.0.first().is_some_and(u8::is_ascii_whitespace) {
            self.0 = &self.0[1..];
        }
    }

    fn parse(&mut self, minimum: u8, depth: usize) -> Option<f64> {
        if depth > 32 {
            return None;
        }
        self.space();
        let mut left = match *self.0.first()? {
            b'(' => {
                self.0 = &self.0[1..];
                let inner = self.parse(0, depth + 1)?;
                self.0 = self.0.strip_prefix(b")")?;
                inner
            }
            sign @ (b'-' | b'+') => {
                self.0 = &self.0[1..];
                self.parse(3, depth + 1)? * if sign == b'-' { -1. } else { 1. }
            }
            _ => {
                let len = self
                    .0
                    .iter()
                    .take_while(|b| b.is_ascii_digit() || **b == b'.')
                    .count();
                let value = std::str::from_utf8(&self.0[..len])
                    .ok()?
                    .parse::<f64>()
                    .ok()?;
                self.0 = &self.0[len..];
                value
            }
        };
        loop {
            self.space();
            let Some(&op) = self.0.first() else { break };
            let power = match op {
                b'+' | b'-' => 1,
                b'*' | b'/' | b'%' => 2,
                b'^' => 3,
                _ => break,
            };
            if power < minimum {
                break;
            }
            self.0 = &self.0[1..];
            let right = self.parse(power + u8::from(op != b'^'), depth + 1)?;
            left = match op {
                b'+' => left + right,
                b'-' => left - right,
                b'*' => left * right,
                b'/' => left / right,
                b'%' => left % right,
                _ => left.powf(right),
            };
        }
        left.is_finite().then_some(left)
    }
}

pub fn calculate(text: &str) -> Option<String> {
    let mut expr = Expression(text.as_bytes());
    let answer = expr.parse(0, 0)?;
    expr.0.is_empty().then(|| answer.to_string())
}

/// From here on the letters are all there, but not next to each other.
const LOOSE: usize = 1000;

fn score(text: &str, query: &str) -> Option<usize> {
    let text = text.to_lowercase();
    if text == query {
        return Some(0);
    }
    if let Some(index) = text.find(query) {
        return Some(1 + index);
    }
    let mut rest = text.as_str();
    let mut skipped = 0;
    for ch in query.chars() {
        let i = rest.find(ch)?;
        skipped += i;
        rest = &rest[i + ch.len_utf8()..];
    }
    Some(LOOSE + skipped)
}

#[derive(serde::Deserialize)]
struct Emoji {
    emoji: String,
    name: String,
    keywords: Vec<String>,
    category: String,
}

/// The results of one kind.
fn provided(provider: &str, arg: &str, state: &Value, status: &Status) -> Vec<(String, Action)> {
    let browser = &status.launcher;
    match provider {
        "/session" => browser
            .session
            .iter()
            .enumerate()
            .filter(|(_, e)| e.words().contains(arg))
            .map(|(i, e)| (e.label().into(), Action::Session(i)))
            .collect(),
        "/win" => {
            let mut found: Vec<_> = ui::windows(state)
                .iter()
                .map(|w| {
                    (
                        ui::window_name(w),
                        w["app_id"].as_str().unwrap_or_default(),
                        w["id"].as_u64().unwrap_or_default(),
                    )
                })
                .filter(|(name, app, _)| score(&format!("{name} {app}"), arg).is_some())
                .collect();
            found.sort_by_key(|w| w.0.to_lowercase());
            found
                .into_iter()
                .map(|(name, _, id)| (name, Action::Window(id)))
                .collect()
        }
        "/pan" => browser
            .panels
            .iter()
            .filter(|(name, ..)| score(name, arg).is_some())
            .map(|&(name, _, id)| (name.into(), Action::Open(id)))
            .collect(),
        "/wall" => {
            let wanted = arg.to_lowercase();
            let mut choices: Vec<_> = status
                .browser
                .iter()
                .filter(|c| c.label.to_lowercase().contains(&wanted))
                .map(|c| (c.label.clone(), Action::Run(c.command.clone())))
                .collect();
            if browser.sort {
                choices.sort_by_key(|(_, action)| match action {
                    Action::Run(cmd) => std::cmp::Reverse(
                        cmd.strip_prefix("wallpaper-set ")
                            .and_then(|path| browser.wallpaper_counts.get(path))
                            .copied()
                            .unwrap_or(0),
                    ),
                    _ => std::cmp::Reverse(u64::MAX),
                });
            }
            choices
        }
        "/emo" => {
            static EMOJI: OnceLock<Vec<Emoji>> = OnceLock::new();
            let all = EMOJI.get_or_init(|| {
                serde_json::from_slice(include_bytes!("../../../assets/shell/emoji.json"))
                    .unwrap_or_default()
            });
            let mut found: Vec<_> = all
                .iter()
                .filter_map(|e| {
                    let rank = if e.emoji == arg {
                        0
                    } else {
                        score(&e.name, arg)
                            .filter(|n| *n < LOOSE)
                            .or_else(|| e.keywords.iter().any(|w| w.contains(arg)).then_some(1000))
                            .or_else(|| e.category.contains(arg).then_some(2000))?
                    };
                    Some((rank, e))
                })
                .collect();
            found.sort_by_key(|(rank, _)| *rank);
            found
                .into_iter()
                .map(|(_, e)| (e.name.clone(), Action::Copy(e.emoji.clone())))
                .collect()
        }
        _ => calculation(arg, browser).into_iter().collect(),
    }
}

fn calculation(text: &str, browser: &Browser) -> Option<(String, Action)> {
    let (label, number) = calculate(text)
        .map(|n| (format!("= {n}"), n))
        .or_else(|| browser.rates.convert(text))?;
    Some((label, Action::Copy(number)))
}

pub fn results(query: &str, apps: &[App], state: &Value, status: &Status) -> Vec<(String, Action)> {
    let owned = query.trim().to_lowercase();
    let q = owned.as_str();
    let browser = &status.launcher;
    let (provider, arg) = if q.is_empty() && !browser.view.is_empty() {
        (
            match browser.view.as_str() {
                "session" => "/session",
                "recent" => "/recent",
                "pinned" => "/pinned",
                _ => "",
            },
            "",
        )
    } else {
        browser.target(q)
    };
    match provider {
        "/recent" | "/pinned" => {
            return if provider == "/recent" {
                &browser.recent[..browser.recent.len().min(RECENT)]
            } else {
                &browser.pins
            }
            .iter()
            .copied()
            .filter(|&i| score(&apps[i].name, arg).is_some())
            .map(|i| (apps[i].name.clone(), Action::Launch(i)))
            .collect();
        }
        "/settings" => return ui::rows("settings", arg, &[], state, None, status),
        // Not one of them yet: those it could become.
        "/" => {
            return PROVIDERS
                .iter()
                .enumerate()
                .filter(|(i, p)| score(&format!("{} {}", p.name, browser.word(*i)), arg).is_some())
                .map(|(_, p)| (p.name.into(), Action::PickProvider(p.id)))
                .collect();
        }
        "" => {}
        _ => return provided(provider, arg, state, status),
    }
    let mut rows = vec![];
    if let Some(math) = q.strip_prefix('=') {
        return calculation(math, browser).into_iter().collect();
    }
    if browser.always("/calc") && (q.contains(['+', '-', '*', '/', '%', '^']) || rates::wanted(q)) {
        rows.extend(calculation(q, browser));
    }
    let mut matches = apps
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            if q.is_empty() && browser.category.is_some() && browser.category != a.category {
                return None;
            }
            let rank = if q.is_empty() {
                0
            } else {
                score(&a.name, q).into_iter().chain(score(&a.id, q)).min()?
            };
            let pin = if browser.simple && q.is_empty() && browser.category.is_none() {
                browser
                    .pins
                    .iter()
                    .position(|&p| p == i)
                    .unwrap_or(usize::MAX)
            } else {
                0
            };
            let usage = if browser.sort {
                browser.counts.get(i).copied().unwrap_or(0)
            } else {
                0
            };
            Some((pin, rank, std::cmp::Reverse(usage), i))
        })
        .collect::<Vec<_>>();
    matches.sort_unstable();
    // Whatever else has these very letters comes before applications that only have them scattered about.
    let near = matches
        .iter()
        .position(|m| m.1 >= LOOSE)
        .unwrap_or(matches.len());
    let app = |&(_, _, _, i): &(usize, usize, std::cmp::Reverse<u64>, usize)| {
        (apps[i].name.clone(), Action::Launch(i))
    };
    rows.extend(matches[..near].iter().map(app));
    if !q.is_empty() {
        let close = |text: &str| score(text, q).is_some_and(|n| n < LOOSE);
        rows.extend(
            browser
                .actions
                .iter()
                .filter(|(i, _, name)| {
                    close(name)
                        || !close(&apps[*i].name) && close(&format!("{} {name}", apps[*i].name))
                })
                .map(|(i, id, name)| {
                    (
                        format!("{name} · {}", apps[*i].name),
                        Action::AppAction(*i, id.clone()),
                    )
                }),
        );
        for p in PROVIDERS
            .iter()
            .filter(|p| p.id != "/calc" && browser.always(p.id))
        {
            rows.extend(
                provided(p.id, q, state, status)
                    .into_iter()
                    .filter(|(label, _)| close(label))
                    .take(8),
            );
        }
    }
    rows.extend(matches[near..].iter().map(app));
    rows
}

#[test]
fn providers_copy_math_and_emoji_without_interpreting_commands() {
    assert_eq!(calculate(" 4 * (2 + 3) - 2^3^2"), Some("-492".into()));
    for input in ["1/0", "1+2x", "(3+", "exec(1)", "4 4", "2^9999"] {
        assert_eq!(calculate(input), None);
    }
    let result = results("/emo smile", &[], &Value::Null, &Status::default());
    assert!(
        result
            .iter()
            .any(|(_, a)| matches!(a,Action::Copy(s) if s == "😀"))
    );
    let apps = [App::fixture("File Manager"), App::fixture("fm")];
    let rows = results("fm", &apps, &Value::Null, &Status::default());
    assert!(matches!(
        rows.as_slice(),
        [(_, Action::Launch(1)), (_, Action::Launch(0))]
    ));
}

#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Options {
    pub default_view: String,
    pub categories: bool,
    pub category_icons_only: bool,
    pub show_settings_button: bool,
    pub show_session_button: bool,
    pub show_icons: bool,
    pub show_app_origin_indicator: bool,
    pub compact: bool,
    pub track_usage: bool,
    pub sort_by_usage: bool,
    pub provider_prefix: String,
    pub providers: std::collections::BTreeMap<String, ProviderOptions>,
    pub panels: PanelOptions,
    pub show_app_actions: bool,
    pub fetch_exchange_rates: bool,
    pub auto_paste: String,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct ProviderOptions {
    prefix: String,
    global: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct PanelOptions {
    ignored: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            default_view: "all".into(),
            categories: true,
            category_icons_only: false,
            show_settings_button: true,
            show_session_button: true,
            show_icons: true,
            show_app_origin_indicator: true,
            compact: true,
            track_usage: true,
            sort_by_usage: true,
            provider_prefix: "/".into(),
            providers: Default::default(),
            panels: Default::default(),
            show_app_actions: false,
            fetch_exchange_rates: true,
            auto_paste: "auto".into(),
        }
    }
}

impl Options {
    pub fn read(value: Option<&toml::Value>) -> std::io::Result<Self> {
        let Some(v) = value else {
            return Ok(Self::default());
        };
        let opts: Self = v.clone().try_into().map_err(std::io::Error::other)?;
        if !matches!(
            opts.default_view.as_str(),
            "all" | "recent" | "pinned" | "categories"
        ) {
            return Err(std::io::Error::other(
                "Choose all, recent, pinned or categories",
            ));
        }
        Ok(opts)
    }
}

pub const CATEGORIES: &[(&str, &str, &str)] = &[
    ("Internet", "Network", "world"),
    ("Multimedia", "AudioVideo;Audio;Video", "player-play"),
    ("Development", "Development", "code"),
    ("Games", "Game", "device-gamepad-2"),
    ("Graphics", "Graphics", "photo"),
    ("Office", "Office", "briefcase"),
    ("Education", "Education;Science", "school"),
    ("System", "System", "settings"),
    ("Utilities", "Utility;Settings", "tool"),
];

pub fn category(tokens: &str) -> Option<usize> {
    tokens.split(';').find_map(|token| {
        CATEGORIES
            .iter()
            .position(|(_, keys, _)| keys.split(';').any(|k| k == token))
    })
}

/// A kind of result: what it is called here and in the settings, and how it is shown.
struct Provider {
    id: &'static str,
    key: &'static str,
    name: &'static str,
    glyph: &'static str,
}

const PROVIDERS: &[Provider] = &[
    Provider {
        id: "/wall",
        key: "wallpaper",
        name: "Wallpaper",
        glyph: "wallpaper-selector",
    },
    Provider {
        id: "/win",
        key: "windows",
        name: "Windows",
        glyph: "app-window",
    },
    Provider {
        id: "/pan",
        key: "panels",
        name: "Panels",
        glyph: "rectangle",
    },
    Provider {
        id: "/session",
        key: "session",
        name: "Session",
        glyph: "power",
    },
    Provider {
        id: "/calc",
        key: "calculator",
        name: "Calculator",
        glyph: "calculator",
    },
    Provider {
        id: "/emo",
        key: "emoji",
        name: "Emoji",
        glyph: "mood-smile-beam",
    },
];

#[derive(Default)]
pub struct Browser {
    pub view: String,
    pub category: Option<usize>,
    pub pins: Vec<usize>,
    pub recent: Vec<usize>,
    counts: Vec<u64>,
    wallpaper_counts: std::collections::HashMap<String, u64>,
    simple: bool,
    sort: bool,
    session: Vec<super::session::Entry>,
    /// What to type before the word of a provider, the words, and whether they show without. Empty means the usual.
    start: String,
    words: Vec<String>,
    always: Vec<bool>,
    /// Extra actions of applications: which one, the id and the name.
    actions: Vec<(usize, String, String)>,
    rates: rates::Rates,
    /// The wallpapers have been looked up.
    walls: bool,
    /// Name, glyph and id of the panels that can be opened.
    panels: Vec<(&'static str, &'static str, &'static str)>,
    pub cursor: bool,
    scroll: std::cell::Cell<f64>,
    /// How far the results scroll, and what was selected and how many fitted when they were last drawn.
    limit: std::cell::Cell<f64>,
    seen: std::cell::Cell<Option<usize>>,
    pub shown: std::cell::Cell<(usize, usize)>,
}

/// How many applications the history keeps.
const REMEMBERED: usize = 100;
/// How many of them the launcher lists.
const RECENT: usize = 20;

fn document(path: &std::path::Path) -> std::io::Result<serde_json::Map<String, Value>> {
    match std::fs::read(path) {
        Ok(data) => Ok(serde_json::from_slice(&data)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(e),
    }
}

fn record_in(dir: &std::path::Path, provider: &str, id: &str) -> std::io::Result<()> {
    let counts = dir.join("usage_counts.json");
    let recent = dir.join("recently_used.json");
    let mut usage = document(&counts)?;
    let mut history = document(&recent)?;
    let entries = usage
        .entry(provider)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| std::io::Error::other("Invalid frequency data"))?;
    let count = entries.entry(id).or_insert(json!(0));
    *count = json!(
        count
            .as_u64()
            .ok_or_else(|| std::io::Error::other("Invalid usage count"))?
            .saturating_add(1)
    );
    let ids = history
        .entry(provider)
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or_else(|| std::io::Error::other("Invalid recent history"))?;
    if ids.iter().any(|v| !v.is_string()) {
        return Err(std::io::Error::other("Invalid recent item"));
    }
    ids.retain(|v| v != id);
    ids.insert(0, json!(id));
    ids.truncate(REMEMBERED);
    crate::config::editor::write(&counts, &serde_json::to_string_pretty(&usage)?)?;
    crate::config::editor::write(&recent, &serde_json::to_string_pretty(&history)?)
}

/// Forgets how often everything was opened.
pub fn clear_usage() -> std::io::Result<()> {
    let dir = settings::root("STATE", ".local/state")?;
    for (name, empty) in [("usage_counts.json", "{}"), ("recently_used.json", "{}")] {
        if dir.join(name).exists() {
            crate::config::editor::write(&dir.join(name), empty)?;
        }
    }
    Ok(())
}

pub fn record(provider: &str, id: &str) {
    if let Err(e) =
        settings::root("STATE", ".local/state").and_then(|dir| record_in(&dir, provider, id))
    {
        tracing::warn!(%e,"Could not save launcher history");
    }
}

impl Browser {
    /// Nothing to scroll and nothing selected.
    pub fn rest(&self) {
        self.scroll.set(0.);
        self.limit.set(0.);
        self.seen.set(None);
        self.shown.set((1, 1));
    }
    fn start(&self) -> &str {
        if self.start.is_empty() {
            "/"
        } else {
            &self.start
        }
    }
    fn word(&self, i: usize) -> &str {
        self.words
            .get(i)
            .map_or(&PROVIDERS[i].id[1..], String::as_str)
    }
    fn always(&self, id: &str) -> bool {
        PROVIDERS
            .iter()
            .position(|p| p.id == id)
            .and_then(|i| self.always.get(i))
            .copied()
            .unwrap_or(id == "/calc")
    }

    /// The kind of result a search asks for and the rest of it. "/" is the list of them, nothing means a plain search.
    pub fn target<'a>(&self, query: &'a str) -> (&'static str, &'a str) {
        let q = query.trim();
        // Compared in lower case, but the text itself is handed on.
        let Some(rest) = q
            .get(self.start().len()..)
            .filter(|_| q.to_lowercase().starts_with(&self.start().to_lowercase()))
        else {
            return ("", q);
        };
        let (word, arg) = rest.split_once(' ').unwrap_or((rest, ""));
        let word = word.to_lowercase();
        let id = (0..PROVIDERS.len())
            .find(|i| self.word(*i).to_lowercase() == word)
            .map(|i| PROVIDERS[i].id)
            .or_else(|| {
                ["/recent", "/pinned", "/settings"]
                    .into_iter()
                    .find(|id| id[1..] == word)
            });
        id.map_or(("/", rest), |id| (id, arg.trim()))
    }

    /// What to type for a provider, or for the list of them.
    pub fn typed(&self, id: &str) -> String {
        match PROVIDERS.iter().position(|p| p.id == id) {
            Some(i) => format!("{}{} ", self.start(), self.word(i)),
            None if id == "/" => self.start().into(),
            None => id.into(),
        }
    }

    pub fn open(settings: &Settings, apps: &[App]) -> Self {
        let mut browser = Self {
            view: if settings.launcher_simple {
                "all".into()
            } else {
                settings.launcher.default_view.clone()
            },
            ..Self::default()
        };
        browser.configure(settings, apps);
        browser
    }

    pub fn configure(&mut self, settings: &Settings, apps: &[App]) {
        self.pins = settings
            .launcher_pins
            .iter()
            .filter_map(|id| App::find(apps, id))
            .collect();
        self.simple = settings.launcher_simple;
        self.sort = settings.launcher.track_usage && settings.launcher.sort_by_usage;
        self.session = super::session::entries(settings)
            .into_iter()
            .cloned()
            .collect();
        let opts = &settings.launcher;
        self.start = opts.provider_prefix.trim().into();
        let set = |p: &Provider| opts.providers.get(p.key);
        self.words = PROVIDERS
            .iter()
            .map(|p| {
                set(p)
                    .map(|o| o.prefix.trim())
                    .filter(|w| !w.is_empty() && !w.contains(char::is_whitespace))
                    .unwrap_or(&p.id[1..])
                    .into()
            })
            .collect();
        self.always = PROVIDERS
            .iter()
            .map(|p| set(p).and_then(|o| o.global).unwrap_or(p.id == "/calc"))
            .collect();
        self.actions = if opts.show_app_actions {
            apps.iter()
                .enumerate()
                .flat_map(|(i, a)| a.actions().into_iter().map(move |(id, name)| (i, id, name)))
                .collect()
        } else {
            vec![]
        };
        self.rates = rates::Rates::load();
        let hidden = |id: &str| opts.panels.ignored.iter().any(|p| p == id);
        self.panels = [
            ("Clipboard", "clipboard", "clipboard"),
            ("Session", "power", "session"),
            ("Themes", "palette", "themes"),
            ("Wallpaper", "wallpaper-selector", "wallpapers"),
        ]
        .into_iter()
        .filter(|p| {
            (p.2 != "clipboard" || settings.shell.clipboard_enabled)
                && !hidden(if p.2 == "wallpapers" {
                    "wallpaper"
                } else {
                    p.2
                })
        })
        .chain(super::center::list(settings).filter(|_| !hidden("control-center")))
        .collect();
        self.panels.sort_by_key(|p| p.0);
        self.recent.clear();
        self.counts.clear();
        self.wallpaper_counts.clear();
        if settings.launcher.track_usage
            && let Ok(dir) = settings::root("STATE", ".local/state")
        {
            self.load(&dir, apps);
        }
        if (self.simple && self.view != "recent")
            || (self.view == "pinned" && self.pins.is_empty())
            || (self.view == "recent" && self.recent.is_empty())
            || (self.view == "categories" && !apps.iter().any(|a| a.category.is_some()))
        {
            self.view = "all".into();
        }
        if self.simple && !settings.launcher.categories {
            self.category = None;
            self.view = "all".into();
        }
        self.show(self.view.clone(), self.category, apps);
    }

    /// Categories always show one of them, first the first in use.
    pub fn show(&mut self, view: String, category: Option<usize>, apps: &[App]) {
        self.category = if view == "categories" {
            category.or_else(|| apps.iter().filter_map(|a| a.category).min())
        } else {
            category
        };
        self.view = view;
    }

    fn load(&mut self, dir: &std::path::Path, apps: &[App]) {
        if let Ok(history) = document(&dir.join("recently_used.json"))
            && let Some(ids) = history.get("Applications").and_then(Value::as_array)
        {
            self.recent = ids
                .iter()
                .take(REMEMBERED)
                .filter_map(|v| apps.iter().position(|a| v == &a.path))
                .collect();
        }
        if let Ok(usage) = document(&dir.join("usage_counts.json")) {
            if let Some(counts) = usage.get("Applications") {
                self.counts = apps
                    .iter()
                    .map(|a| counts.get(&a.path).and_then(Value::as_u64).unwrap_or(0))
                    .collect();
            }
            if let Some(counts) = usage.get("Wallpaper").and_then(Value::as_object) {
                self.wallpaper_counts = counts
                    .iter()
                    .filter_map(|(path, n)| Some((path.clone(), n.as_u64()?)))
                    .collect();
            }
        }
    }
}

fn find_launch(rows: &[(String, Action)], index: usize) -> usize {
    rows.iter()
        .position(|(_, a)| matches!(a,Action::Launch(i) if *i==index))
        .unwrap_or(0)
}

impl Shell {
    /// Whether a panel that lists applications is open.
    pub fn browsing(&self) -> bool {
        matches!(self.panel.as_deref(), Some("launcher" | "den"))
    }

    /// The menu of an application, opened at a point on the launcher.
    pub fn app_menu(&mut self, index: usize, at: (f64, f64)) {
        let (Some(app), Some(s)) = (
            self.apps.get(index),
            self.surfaces.iter().find(|s| s.kind == Kind::Panel),
        ) else {
            return;
        };
        let mut rows = vec![popup::Row::text("Open", Some(Action::Launch(index)))];
        rows.extend(
            app.actions()
                .into_iter()
                .map(|(id, name)| popup::Row::text(&name, Some(Action::AppAction(index, id)))),
        );
        let pinned = self.status.launcher.pins.contains(&index);
        rows.push(popup::Row::text(
            match (self.panel.as_deref() == Some("den"), pinned) {
                (true, true) => "Remove from Favorites",
                (true, false) => "Add to Favorites",
                (_, true) => "Unpin from Launcher",
                _ => "Pin to Launcher",
            },
            Some(Action::LauncherPin(index)),
        ));
        let surface = s.layer.wl_surface().clone();
        self.open_menu(&surface, at, 8., 0., 240., rows, None);
    }

    pub fn launcher_scroll(&mut self, pixels: f64) {
        let b = &self.status.launcher;
        b.scroll
            .set((b.scroll.get() + pixels).clamp(0., b.limit.get()));
        self.redraw();
    }

    /// Gets what the search needs that is not there yet: the wallpapers, or exchange rates.
    pub fn launcher_typed(&mut self) {
        let browser = &self.status.launcher;
        let (provider, arg) = browser.target(&self.query);
        let walls = !browser.walls
            && (provider == "/wall"
                || provider.is_empty() && !arg.is_empty() && browser.always("/wall"));
        if rates::wanted(arg.trim_start_matches('='))
            && (provider == "/calc" || provider.is_empty())
            && self.settings.launcher.fetch_exchange_rates
            && !self.settings.shell.offline_mode
        {
            self.rates.start(&browser.rates);
        }
        if walls {
            (self.status.launcher.walls, self.status.browser) = (true, self.settings.browse());
        }
    }

    /// Presses the paste keys for the window that gets the keyboard back.
    pub fn paste(&mut self, mode: &str, image: bool) {
        let keys = match mode {
            "off" => return,
            "auto" => {
                let terminal = self.snapshot["windows"]
                    .as_array()
                    .and_then(|w| w.iter().find(|w| w["focused"] == true))
                    .and_then(|w| App::for_window(&self.apps, w["app_id"].as_str()?))
                    .is_some_and(|i| self.apps[i].is_terminal());
                if terminal && !image {
                    "ctrl-shift-v"
                } else {
                    "ctrl-v"
                }
            }
            mode => &mode.replace('_', "-"),
        };
        self.control.action(json!({"cmd":"paste","keys":keys}));
    }

    /// Blinks the text cursor.
    pub fn poll_launcher(&mut self) {
        if self.rates.done() {
            self.status.launcher.rates = rates::Rates::load();
            if self.browsing() {
                self.redraw();
            }
        }
        if !matches!(self.panel.as_deref(), Some("launcher" | "den" | "dmenu")) {
            return;
        }
        let Some(s) = self.surfaces.iter_mut().find(|s| s.kind == Kind::Panel) else {
            return;
        };
        let on = s.entered.is_none_or(caret);
        if self.status.launcher.cursor != on {
            self.status.launcher.cursor = on;
            s.dirty = true;
        }
    }

    pub fn save_launcher(&mut self, key: &str, value: toml::Value) {
        let panel = self.panel.clone().unwrap_or_default();
        let list = |shell: &Self| {
            ui::rows(&panel, &shell.query, &shell.apps, &shell.snapshot, None, &shell.status)
        };
        let current = list(self)
            .get(self.selected)
            .and_then(|(_, a)| {
                if let Action::Launch(i) = a {
                    Some(*i)
                } else {
                    None
                }
            });
        if let Err(err) = settings::save(&[(key, value)]) {
            self.notify("Launcher".into(), err.to_string());
            return;
        }
        let reply = self.message("config-reload");
        if reply.starts_with("error:") {
            self.notify("Launcher".into(), reply);
            return;
        }
        if let Some(i) = current {
            self.selected = find_launch(&list(self), i);
        }
        self.redraw();
    }
}

pub fn hint(action: &Action, settings: &Settings) -> Option<&'static str> {
    Some(match action {
        Action::Browse(_, Some(index)) => CATEGORIES[*index].0,
        Action::Browse("pinned", _) => "Pinned",
        Action::Browse("recent", _) => "Recent",
        Action::Browse("categories", _) => "Categories",
        Action::Browse("session", _) => "Power",
        Action::Browse(..) => "All Apps",
        Action::Provider("/") => "Providers",
        Action::Open("settings") => "Settings",
        Action::LauncherToggle("shell.launcher.app_grid") => {
            if settings.launcher_grid {
                "Show List View"
            } else {
                "Show Grid View"
            }
        }
        Action::LauncherToggle(_) => {
            if settings.launcher.sort_by_usage {
                "Use Default Ordering"
            } else {
                "Prioritize Frequent Results"
            }
        }
        _ => return None,
    })
}

const FIELD: f64 = 44.;
const PROFILE: f64 = 172.;
const COLUMNS: usize = 5;

pub fn size(settings: &Settings, panel: &str) -> (f64, f64) {
    if settings.launcher_simple || panel != "launcher" {
        (560., 500.)
    } else {
        (f64::from(settings.launcher_width), 620.)
    }
}

/// Whether these results show as tiles.
fn grid(settings: &Settings, browser: &Browser, query: &str, list: &[(String, Action)]) -> bool {
    let targeted = !browser.target(query).0.is_empty()
        && !list
            .iter()
            .all(|(_, a)| matches!(a, Action::PickProvider(_)));
    settings.launcher_grid
        && settings.launcher.show_icons
        && !list.is_empty()
        && !targeted
        && (!settings.launcher_simple
            || list.iter().all(|(_, a)| {
                matches!(
                    a,
                    Action::Launch(_) | Action::AppAction(..) | Action::PickProvider(_)
                )
            }))
}

pub fn distro() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        std::fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|text| {
                text.lines().find_map(|l| {
                    l.strip_prefix("PRETTY_NAME=")
                        .map(|n| n.trim_matches('"').to_owned())
                })
            })
            .unwrap_or_else(|| "Linux".into())
    })
}

/// The picture an entry would hang on the wall.
fn wallpaper(action: &Action) -> Option<&str> {
    match action {
        Action::Run(command) => command.strip_prefix("wallpaper-set "),
        _ => None,
    }
}

/// How a list of results is shown.
pub struct Style {
    pub icon: Option<f64>,
    /// Whether there is a second line, and room for one.
    pub below: bool,
    pub tall: bool,
    /// How many tiles are beside each other, if it is not rows.
    pub tiles: Option<usize>,
}

pub struct View<'a> {
    pub apps: &'a [App],
    pub state: &'a Value,
    pub status: &'a Status,
    /// `launcher`, `dmenu` or one of the plain lists.
    pub panel: &'a str,
    pub query: &'a str,
    pub selected: usize,
    pub menu: Option<&'a menu::Menu>,
    pub opacity: f64,
    pub pictures: &'a pictures::Pictures,
}

impl View<'_> {
    pub fn draw(&self, v: &mut view::View, [x, y, w, h]: draw::Rect, motion: &mut motion::Motion) {
        if self.panel == "den" {
            return den::draw(self, v, [x, y, w, h]);
        }
        let settings = v.settings;
        let opts = &settings.launcher;
        let browser = &self.status.launcher;
        let own = self.panel == "launcher";
        let list = ui::rows(
            self.panel,
            self.query,
            self.apps,
            self.state,
            self.menu,
            self.status,
        );
        let categories: Vec<_> = CATEGORIES
            .iter()
            .enumerate()
            .filter(|(i, _)| self.apps.iter().any(|a| a.category == Some(*i)))
            .map(|(i, (name, _, glyph))| (*glyph, *name, Action::Browse("categories", Some(i))))
            .collect();
        let overview = !browser.target(self.query).0.is_empty()
            && list
                .iter()
                .all(|(_, a)| matches!(a, Action::PickProvider(_)));
        if settings.launcher_simple || !own {
            let (x, w) = (x + center::PAD, w - 2. * center::PAD);
            let mut top = y + center::PAD;
            if ui::is_plain(self.panel) {
                self.heading(v, [x, top, w, FIELD]);
            } else {
                self.field(v, [x, top, w, FIELD]);
            }
            top += FIELD + SPACE_SM;
            if own && opts.categories && self.query.is_empty() && !categories.is_empty() {
                let mut chips = vec![("layout-grid", "", Action::Browse("all", None))];
                if !browser.recent.is_empty() {
                    chips.push(("history", "", Action::Browse("recent", None)));
                }
                let first = chips.len();
                chips.extend(categories);
                let chosen = if browser.view == "recent" {
                    Some(1)
                } else {
                    browser
                        .category
                        .and_then(|c| {
                            chips[first..]
                                .iter()
                                .position(|t| matches!(t.2,Action::Browse(_,Some(i)) if i==c))
                        })
                        .map_or(Some(0), |i| Some(first + i))
                };
                top = self.categories(v, [x, top, w], &chips, chosen);
            }
            return self.results(v, [x, top, w, y + h - center::PAD - top], list);
        }
        let rail = PROFILE.min(w * 0.32);
        let sidebar = [x + SPACE_MD, y + SPACE_MD, rail, h - 2. * SPACE_MD];
        v.card(sidebar, self.opacity);
        let (x, w) = (x + rail + 2. * SPACE_MD, w - rail - 3. * SPACE_MD);
        let mut top = y + SPACE_MD;
        let mut bottom = y + h - SPACE_MD;
        self.field(
            v,
            [
                x,
                if settings.search_bottom {
                    bottom - FIELD
                } else {
                    top
                },
                w,
                FIELD,
            ],
        );
        if settings.search_bottom {
            bottom -= FIELD + SPACE_MD;
        } else {
            top += FIELD + SPACE_MD;
        }
        let view = if overview {
            "providers"
        } else if !self.query.is_empty() || browser.view.is_empty() {
            "all"
        } else {
            &browser.view
        };
        let mut tabs = vec![];
        if !browser.recent.is_empty() {
            tabs.push(("history", "Recent", Action::Browse("recent", None)));
        }
        if !browser.pins.is_empty() {
            tabs.push(("pin-filled", "Pinned", Action::Browse("pinned", None)));
        }
        tabs.push(("apps", "All Apps", Action::Browse("all", None)));
        if !categories.is_empty() {
            tabs.push(("tag", "Categories", Action::Browse("categories", None)));
        }
        tabs.push(("sparkles", "Providers", Action::Provider("/")));
        let chosen = tabs.iter().position(|t| match t.2 {
            Action::Browse(id, _) => id == view,
            _ => view == "providers",
        });
        self.sidebar(v, sidebar, &tabs, chosen);
        let heading = if !self.query.is_empty() {
            "Search results"
        } else if view == "session" {
            "Session"
        } else {
            chosen.map_or("All Apps", |i| tabs[i].1)
        };
        let title = format!("{heading}  ·  {}", list.len());
        let room = w - 2. * center::BUTTON - 3. * SPACE_SM;
        // What Enter opens stands on a stage, where there is room for one.
        let star = list.get(self.selected).filter(|_| h >= 560.);
        let stage = star.map_or(center::BUTTON, |_| 76.);
        if let Some((label, action)) = star {
            let (rect, round) = ([x, top, w, stage], [settings.radius(12.); 4]);
            let accent = settings.role("primary");
            v.card(rect, self.opacity);
            let light = [(0., style::alpha(accent, 0.3)), (0.7, style::alpha(accent, 0.))];
            v.c.gradient(rect, round, false, &light);
            let (cx, cy) = (x + 44., top + stage / 2.);
            let elapsed = motion.since("launcher", Some(&self.selected.to_string()));
            let duration = style::ANIM_NORMAL as f64 * motion.pace / 1000.;
            let remaining = if elapsed < duration {
                motion.moving = true;
                (1. - elapsed / duration).powi(3)
            } else {
                0.
            };
            v.c.clip(rect, round, || {
                for r in [50. - 14. * remaining, 36. - 8. * remaining] {
                    art::disc(v.c, cx, cy, r, style::alpha(accent, 0.14));
                }
            });
            let wide = self.icon(v, label, action, [cx - 24., cy - 24., 48.], (true, true));
            let from = (cx + wide / 2.).max(cx + 36.) + SPACE_MD;
            let (big, small) = (v.height(FONT_TITLE * 1.25), v.height(FONT_CAPTION));
            let end = x + w - 2. * (center::BUTTON + SPACE_SM);
            let first = cy - (big + small) / 2.;
            let ink = settings.role("on_surface");
            v.text(label, (FONT_TITLE * 1.25, 700), from, first + big / 2., end - from, ink);
            let soft = settings.role("on_surface_variant");
            let foot = first + big + small / 2.;
            v.text(&title, (FONT_CAPTION, 400), from, foot, end - from, soft);
            let side = style::mix(settings.role("surface"), accent, 0.45);
            let key = [x + w - SPACE_SM - 30., top + stage - SPACE_SM - 24., 30., 24.];
            let face = art::key(v.c, key, settings.role("surface"), side, settings.role("outline"));
            let (kx, ky) = (face[0] + face[2] / 2., face[1] + face[3] / 2.);
            v.c.glyph(style::glyph("corner-down-left"), 15., kx, ky, ink);
        } else {
            let ink = settings.role("on_surface");
            let middle = top + center::BUTTON / 2.;
            v.text(&title, (FONT_TITLE, 700), x + SPACE_SM, middle, room, ink);
        }
        let mut right = x + w - center::BUTTON;
        v.tool(
            [right, top, center::BUTTON, center::BUTTON],
            if settings.launcher_grid {
                "list"
            } else {
                "layout-grid"
            },
            FONT_BODY,
            "",
            Variant::Ghost,
            Some(Action::LauncherToggle("shell.launcher.app_grid")),
        );
        if opts.track_usage && matches!(view, "all" | "categories") {
            right -= center::BUTTON + SPACE_XS;
            v.tool(
                [right, top, center::BUTTON, center::BUTTON],
                if opts.sort_by_usage {
                    "sort-ascending-letters"
                } else {
                    "sort-descending-small-big"
                },
                FONT_BODY,
                "",
                Variant::Ghost,
                Some(Action::LauncherToggle("shell.launcher.sort_by_usage")),
            );
        }
        top += stage + SPACE_SM;
        if view == "categories" {
            let chosen = browser
                .category
                .and_then(|c| {
                    categories
                        .iter()
                        .position(|t| matches!(t.2,Action::Browse(_,Some(i)) if i==c))
                })
                .unwrap_or(0);
            top = self.categories(v, [x, top, w], &categories, Some(chosen));
        }
        self.results(v, [x, top, w, bottom - top], list);
    }

    fn categories(
        &self,
        v: &mut view::View,
        [x, mut y, w]: [f64; 3],
        items: &[(&str, &str, Action)],
        chosen: Option<usize>,
    ) -> f64 {
        let icons = v.settings.launcher.category_icons_only;
        let widest = items
            .iter()
            .map(|(_, label, _)| v.c.line(v.font(FONT_CAPTION, 700), label, None).w)
            .fold(0., f64::max);
        let across = if icons {
            items.len().max(1)
        } else {
            ((w / (widest + FONT_BODY + 4. * SPACE_XS)) as usize).max(1)
        };
        let across = items
            .len()
            .div_ceil(items.len().div_ceil(across).max(1))
            .max(1);
        for (i, row) in items.chunks(across).enumerate() {
            v.tabs(
                [x, y, w, center::BUTTON],
                row,
                chosen.and_then(|n| n.checked_sub(i * across)),
                true,
                icons,
            );
            y += center::BUTTON + SPACE_XS;
        }
        y + SPACE_XS
    }

    /// The name of a plain list, between the ways back and out.
    fn heading(&self, v: &mut view::View, [x, y, w, h]: draw::Rect) {
        let title = if self.panel == "bar" {
            "Top bar".into()
        } else {
            let device = devices::Panel::Keyboard;
            let level = match self.status.devices[device as usize].as_str() {
                "" => "Checking…",
                level => level,
            };
            format!("{}    {level}", device.title())
        };
        for (x, glyph, action) in [
            (x, "arrow-left", Action::Back),
            (x + w - h, "close", Action::Close),
        ] {
            let rect = [x, y, h, h];
            v.tool(rect, glyph, FONT_BODY, "", Variant::Ghost, Some(action));
        }
        v.text(
            &title,
            (FONT_TITLE, 700),
            x + h + SPACE_SM,
            y + h / 2.,
            w - 2. * (h + SPACE_SM),
            v.settings.role("on_surface"),
        );
    }

    pub fn field(&self, v: &mut view::View, rect: draw::Rect) {
        let prompt = self.menu.map_or("Search applications…", |m| {
            if m.prompt.is_empty() {
                "Search…"
            } else {
                &m.prompt
            }
        });
        let [x, y, w, h] = rect;
        let width = if self.query.is_empty() {
            w
        } else {
            w - h - SPACE_XS
        };
        v.c.glyph(
            style::glyph("search"),
            FONT_TITLE,
            x + 12.,
            y + h / 2.,
            v.settings.role("primary"),
        );
        v.field(
            [x + 30., y, width - 30., h],
            self.query,
            prompt,
            self.opacity,
            self.status.launcher.cursor,
        );
        if !self.query.is_empty() {
            v.tool(
                [x + w - h, y, h, h],
                "close",
                FONT_BODY,
                "",
                Variant::Default,
                Some(Action::Provider("")),
            );
        }
    }

    fn sidebar(
        &self,
        v: &mut view::View,
        [x, y, w, h]: draw::Rect,
        tabs: &[(&str, &str, Action)],
        chosen: Option<usize>,
    ) {
        let settings = v.settings;
        let accent = settings.role("primary");
        let mut at = y + SPACE_SM;
        if h >= 440. {
            let (name, _, picture) = center::user();
            let mid = x + w / 2.;
            let avatar = [mid - 22., y + SPACE_MD, 44., 44.];
            if !picture.as_ref().is_some_and(|path| {
                draw::with_image(path, |image| {
                    v.c.clip(avatar, [22.; 4], || v.c.fitted(image, avatar));
                })
                .is_some()
            }) {
                v.badge([avatar[0], avatar[1], 44.], "person", accent, true);
            }
            at = avatar[1] + 44. + SPACE_SM;
            for (label, size, weight, role) in [
                (name.as_str(), FONT_BODY, 700, "on_surface"),
                (distro(), FONT_MINI, 400, "on_surface_variant"),
            ] {
                let line =
                    v.c.line(v.font(size, weight), label, Some(w - 2. * SPACE_SM));
                v.c.write(&line, mid - line.w / 2., at, settings.role(role));
                at += line.h;
            }
            at += SPACE_MD;
            v.rule([x, at, w, 1.]);
            at += SPACE_MD;
        }
        let mut row = |top: f64, glyph: &str, label: &str, on: bool, action: Action| {
            let rect = [x + SPACE_SM, top, w - 2. * SPACE_SM, 38.];
            let (ink, tint) = v.pick(rect, on, v.over(rect));
            v.c.glyph(
                style::glyph(glyph),
                FONT_TITLE,
                rect[0] + 19.,
                top + 19.,
                tint,
            );
            v.text(
                label,
                (FONT_CAPTION, if on { 700 } else { 500 }),
                rect[0] + 36.,
                top + 19.,
                rect[2] - 40.,
                ink,
            );
            v.hits.push(bar::hit(rect, action));
        };
        for (i, (glyph, label, action)) in tabs.iter().enumerate() {
            row(at, glyph, label, chosen == Some(i), action.clone());
            at += 42.;
        }
        let mut bottom = y + h - SPACE_SM - 38.;
        if settings.launcher.show_session_button {
            let on = self.status.launcher.view == "session";
            row(
                bottom,
                "shutdown",
                "Session",
                on,
                Action::Browse(if on { "all" } else { "session" }, None),
            );
            bottom -= 42.;
        }
        if settings.launcher.show_settings_button {
            row(
                bottom,
                "settings",
                "Settings",
                false,
                Action::Open("settings"),
            );
        }
    }

    /// How the launcher and the plain lists show their results in this much room.
    fn style(&self, settings: &Settings, w: f64, list: &[(String, Action)]) -> Style {
        let opts = &settings.launcher;
        let own = self.panel == "launcher";
        let icon = if opts.compact { 28. } else { 40. };
        let tiles = own && grid(settings, &self.status.launcher, self.query, list);
        Style {
            icon: (own && opts.show_icons).then_some(icon),
            below: !opts.compact && self.menu.is_none(),
            tall: !opts.compact,
            tiles: tiles.then(|| ((w / 102.) as usize).clamp(1, COLUMNS)),
        }
    }

    fn results(&self, v: &mut view::View, area: draw::Rect, list: Vec<(String, Action)>) {
        let style = self.style(v.settings, area[2], &list);
        self.list(v, area, list, &style);
    }

    /// Rows or tiles, with the one that is selected in view.
    pub fn list(
        &self,
        v: &mut view::View,
        area: draw::Rect,
        list: Vec<(String, Action)>,
        style: &Style,
    ) {
        let settings = v.settings;
        let browser = &self.status.launcher;
        let [x, y, w, h] = area;
        if list.is_empty() {
            browser.limit.set(0.);
            browser.shown.set((1, 1));
            return v.blank(
                area,
                "search",
                "No results found",
                "Try a different search.",
            );
        }
        let caption = v.height(FONT_CAPTION);
        let text = v.c.height(v.font(FONT_BODY, 600)) + if style.tall { caption } else { 0. };
        let icon = style.icon.unwrap_or(0.);
        let row = if style.tiles.is_some() {
            2. * SPACE_SM + icon + SPACE_XS + 2. * caption
        } else {
            (text.max(icon) + if style.tall { 14. } else { 10. }).ceil()
        };
        let (columns, gap) = style.tiles.map_or((1, SPACE_XS), |n| (n, SPACE_SM));
        let total = list.len().div_ceil(columns) as f64 * (row + gap) - gap;
        browser.shown.set((
            columns,
            ((h + gap) / (row + gap)).floor().max(1.) as usize * columns,
        ));
        let limit = (total - h).max(0.);
        browser.limit.set(limit);
        if browser.seen.replace(Some(self.selected)) != Some(self.selected) {
            // Brings a new selection into view, and nothing else.
            let top = (self.selected / columns) as f64 * (row + gap);
            browser
                .scroll
                .set(browser.scroll.get().min(top).max(top + row - h));
        }
        let offset = browser.scroll.get().clamp(0., limit);
        browser.scroll.set(offset);
        v.scroll([x, y, w, h], offset, limit > 0., |v, x, top, w| {
            for (i, (label, action)) in list.into_iter().enumerate() {
                let wide = (w - gap * (columns - 1) as f64) / columns as f64;
                let rect = [
                    x + (i % columns) as f64 * (wide + gap),
                    top + (i / columns) as f64 * (row + gap),
                    wide,
                    row,
                ];
                if rect[1] + row < y || rect[1] > y + h {
                    continue;
                }
                let label = if ui::current(&action, settings) {
                    format!("✓   {label}")
                } else {
                    label
                };
                self.item(
                    v,
                    rect,
                    &label,
                    &action,
                    i == self.selected,
                    style,
                );
                v.hits.push(bar::hit(rect, action));
            }
            top + total
        });
    }

    /// The application an entry is about.
    fn app(&self, action: &Action) -> Option<&App> {
        match action {
            Action::Launch(i) | Action::AppAction(i, _) => self.apps.get(*i),
            Action::Window(id) => ui::windows(self.state)
                .iter()
                .find(|w| w["id"].as_u64() == Some(*id))
                .and_then(|w| App::for_window(self.apps, w["app_id"].as_str()?))
                .and_then(|i| self.apps.get(i)),
            _ => None,
        }
    }

    /// Draws the picture of an entry into a square. Returns how wide it is.
    fn icon(
        &self,
        v: &view::View,
        label: &str,
        action: &Action,
        at @ [_, _, size]: [f64; 3],
        (chosen, tile): (bool, bool),
    ) -> f64 {
        let (c, browser) = (v.c, &self.status.launcher);
        let (ink, accent) = (v.settings.role("on_surface"), v.settings.role("primary"));
        let app = self.app(action);
        let mut wide = size;
        let glyph = match action {
            Action::PickProvider(id) => PROVIDERS
                .iter()
                .find(|p| p.id == *id)
                .map_or("app-window", |p| p.glyph),
            Action::Session(i) => browser.session.get(*i).map_or("power", |e| e.glyph()),
            Action::Open(id) => browser
                .panels
                .iter()
                .find(|p| p.2 == *id)
                .map_or("settings", |p| p.1),
            Action::Run(..) => "wallpaper-selector",
            Action::Copy(_) => "calculator",
            Action::Den(act) => self.status.den.glyph(act),
            _ => "app-window",
        };
        let picture = wallpaper(action).is_some_and(|path| {
            self.pictures.draw(
                c,
                std::path::Path::new(path),
                [at[0], at[1], size, size],
                [0.; 4],
            ) != Some(false)
        });
        if let Action::Copy(emoji) = action
            && !label.starts_with("= ")
        {
            let line = c.line(v.font(size, 400), emoji, None);
            wide = line.w.max(size);
            c.write(
                &line,
                at[0] + if tile { (size - line.w) / 2. } else { 0. },
                at[1] + (size - line.h) / 2.,
                ink,
            );
        } else if let Some(icon) = app.and_then(App::icon) {
            c.picture(icon, at[0], at[1], size, 1.);
        } else if !picture {
            v.badge([at[0], at[1], size], glyph, accent, chosen);
        }
        wide
    }

    #[allow(clippy::too_many_arguments)]
    fn item(
        &self,
        v: &mut view::View,
        rect: draw::Rect,
        label: &str,
        action: &Action,
        chosen: bool,
        style: &Style,
    ) {
        let (tile, icon) = (style.tiles.is_some(), style.icon);
        let (c, settings, browser) = (v.c, v.settings, &self.status.launcher);
        let [x, y, w, h] = rect;
        let hot = v.over(rect);
        if settings.shell.panel.list_item_background {
            c.fill(
                rect,
                [settings.radius(6.); 4],
                style::alpha(settings.role("surface_variant"), 0.42 * self.opacity),
            );
        }
        let ink = if tile { v.slab(rect, chosen, hot) } else { v.pick(rect, chosen, hot).0 };
        let soft = if chosen { ink } else { settings.role("on_surface_variant") };
        let (app, wallpaper) = (self.app(action), wallpaper(action));
        let mut lead = x + SPACE_SM + self.status.den.indent(self.panel, self.query, action);
        if let Some(size) = icon {
            let at = if tile {
                [x + (w - size) / 2., y + SPACE_SM]
            } else {
                [lead, y + (h - size) / 2.]
            };
            let wide = self.icon(v, label, action, [at[0], at[1], size], (chosen, tile));
            lead += wide
                + if style.tall { SPACE_MD } else { SPACE_SM };
        }
        let pinned = matches!(action,Action::Launch(i) if browser.pins.contains(i));
        let packaged = settings.launcher.show_app_origin_indicator
            && matches!(action, Action::Launch(_))
            && app.is_some_and(App::packaged);
        if tile {
            let size = icon.unwrap_or(0.);
            let title = c.block(
                draw::Font {
                    family: &settings.font_family,
                    size: FONT_CAPTION,
                    weight: if chosen { 700 } else { 400 },
                },
                label,
                w - 2. * SPACE_SM,
                2,
            );
            c.centred(
                &title,
                x + SPACE_SM,
                y + SPACE_SM + size + SPACE_XS,
                w - 2. * SPACE_SM,
                ink,
            );
            if pinned {
                c.glyph(
                    style::glyph("pin-filled"),
                    FONT_BODY,
                    x + w - SPACE_SM - 7.,
                    y + SPACE_SM + 7.,
                    soft,
                );
            }
            if packaged {
                c.glyph(
                    style::glyph("package"),
                    FONT_BODY,
                    x + w - SPACE_SM - 7.,
                    y + h - SPACE_SM - 7.,
                    soft,
                );
            }
            return;
        }
        let (mut right, middle) = (x + w - SPACE_SM, y + h / 2.);
        for glyph in [
            self.status.den.fold(action),
            pinned.then_some("pin-filled"),
            packaged.then_some("package"),
        ]
        .into_iter()
        .flatten()
        {
            c.glyph(style::glyph(glyph), FONT_BODY, right - 7., middle, soft);
            right -= FONT_BODY + SPACE_SM;
        }
        if let Action::PickProvider(id) = action {
            let typed = c.line(
                v.font(FONT_BODY, 400),
                browser.typed(id).trim(),
                Some(w / 2.),
            );
            right -= typed.w + SPACE_SM;
            c.write(&typed, right, middle - typed.h / 2., soft);
        }
        let title = c.line(v.font(FONT_BODY, 600), label, Some(right - lead));
        let below = if !style.below {
            String::new()
        } else {
            match action {
                Action::Launch(_) if self.panel == "den" => app
                    .map_or(String::new(), |a| self.status.den.below(a)),
                Action::Launch(_) => app.map_or(String::new(), |a| a.subtitle.clone()),
                Action::Window(id) => ui::windows(self.state)
                    .iter()
                    .find(|w| w["id"].as_u64() == Some(*id))
                    .and_then(|w| w["app_id"].as_str())
                    .unwrap_or_default()
                    .into(),
                Action::Session(i) => browser
                    .session
                    .get(*i)
                    .map_or("", |e| {
                        if e.action == "command" {
                            "Run configured command"
                        } else {
                            "Run session action"
                        }
                    })
                    .into(),
                Action::Open(id) if center::tab(id).is_some() => "Control Center".into(),
                Action::Copy(_) if label.starts_with("= ") => browser
                    .target(self.query)
                    .1
                    .trim_start_matches('=')
                    .trim()
                    .into(),
                _ => wallpaper.unwrap_or_default().into(),
            }
        };
        if below.is_empty() {
            return c.write(&title, lead, middle - title.h / 2., ink);
        }
        let below = c.line(v.font(FONT_CAPTION, 400), &below, Some(right - lead));
        let top = middle - (title.h + below.h) / 2.;
        c.write(&title, lead, top, ink);
        c.write(&below, lead, top + title.h, soft);
    }
}

#[test]
fn usage_keeps_other_providers_and_rejects_damaged_history() {
    let dir = crate::dirs::Tree::new("launch");
    let apps = [App::fixture("Alpha"), App::fixture("Beta")];
    record_in(&dir, "Wallpaper", "/test/image.png").unwrap();
    for index in [1, 1, 0] {
        record_in(&dir, "Applications", &apps[index].path).unwrap();
    }
    let mut status = Status::default();
    status.launcher.load(&dir, &apps);
    assert_eq!(status.launcher.wallpaper_counts["/test/image.png"], 1);
    assert_eq!(status.launcher.recent, [0, 1]);
    assert_eq!(status.launcher.counts, [1, 2]);
    let first = |s: &Status| results("", &apps, &Value::Null, s)[0].0.clone();
    assert_eq!(first(&status), "Alpha");
    status.launcher.sort = true;
    assert_eq!(first(&status), "Beta");
    assert_eq!(
        find_launch(&results("", &apps, &Value::Null, &status), 0),
        1
    );
    status.launcher.view = "recent".into();
    assert_eq!(first(&status), "Alpha");
    let counts = dir.join("usage_counts.json");
    let recent = dir.join("recently_used.json");
    assert_eq!(
        document(&counts).unwrap()["Wallpaper"]["/test/image.png"],
        1
    );
    assert_eq!(
        document(&recent).unwrap()["Wallpaper"][0],
        "/test/image.png"
    );
    let before = std::fs::read(&counts).unwrap();
    std::fs::write(&recent, "broken").unwrap();
    assert!(record_in(&dir, "Applications", "Alpha").is_err());
    assert_eq!(std::fs::read(&counts).unwrap(), before);
    assert_eq!(std::fs::read_to_string(&recent).unwrap(), "broken");
}

#[test]
fn providers_follow_their_settings() {
    let settings = Settings::read(
        "[shell.launcher]\nprovider_prefix=':'\nshow_app_actions=true\npanels.ignored=['control-center','wallpaper']\n[shell.launcher.providers]\n\
        emoji={prefix='face',global=true}\ncalculator.global=false\npanels.global=true\nsession.prefix='two words'",
    );
    let mut apps = [App::fixture("Files"), App::fixture("Tsession")];
    let mut status = Status::default();
    status.launcher = Browser::open(&settings, &apps);
    let find = |q: &str, s: &Status, apps: &[App]| results(q, apps, &Value::Null, s);
    assert_eq!(find(":", &status, &apps).len(), PROVIDERS.len());
    assert!(matches!(
        find(":face smile", &status, &apps)[0].1,
        Action::Copy(_)
    ));
    assert!(
        matches!(find(":session", &status, &apps)[0].1, Action::Session(_)),
        "a word with a space cannot be typed"
    );
    assert_eq!(
        (status.launcher.typed("/emo"), status.launcher.typed("/")),
        (":face ".into(), ":".into())
    );
    assert!(
        find("/emo smile", &status, &apps).is_empty() && find("2+2", &status, &apps).is_empty()
    );
    assert_eq!(find(":calc 2+2", &status, &apps)[0].0, "= 4");
    // Shown without a prefix: after what has the letters in a row, before what does not.
    let mixed = find("session", &status, &apps);
    assert!(matches!(
        (&mixed[0].1, &mixed[1].1),
        (Action::Launch(1), Action::Open("session"))
    ));
    assert!(
        find("smile", &status, &apps)
            .iter()
            .all(|(_, a)| matches!(a, Action::Copy(_)))
    );
    let panels: Vec<_> = find(":pan", &status, &apps)
        .into_iter()
        .map(|r| r.0)
        .collect();
    assert_eq!(panels, ["Clipboard", "Session", "Themes"]);
    status.launcher.actions = vec![(0, "new".into(), "New Window".into())];
    assert_eq!(find("new win", &status, &apps)[0].0, "New Window · Files");
    assert!(matches!(
        find("files new", &status, &apps)[0].1,
        Action::AppAction(0, _)
    ));
    assert_eq!(find("files", &status, &apps).len(), 1);
    apps[0].name = "New York".into();
    assert!(matches!(
        find("new", &status, &apps)[..2],
        [(_, Action::Launch(0)), (_, Action::AppAction(0, _))]
    ));
}

#[test]
fn views_respect_categories_pins_and_disabled_tracking() {
    let mut apps = [App::fixture("Alpha"), App::fixture("Beta")];
    apps[0].category = category("Other;Network;Utility;");
    apps[1].category = category("Science;");
    assert_eq!(apps[0].category, Some(0));
    assert_eq!(apps[1].category, Some(6));
    let mut status = Status::default();
    let mut settings = Settings::read(
        "[shell.launcher]\ntrack_usage=false\ndefault_view='recent'\npinned=['Beta.desktop']",
    );
    status.launcher = Browser::open(&settings, &apps);
    assert_eq!(status.launcher.view, "all");
    assert!(!status.launcher.sort);
    assert_eq!(
        results("/pinned", &apps, &Value::Null, &status)[0].0,
        "Beta"
    );
    assert_eq!(
        results("/", &apps, &Value::Null, &status).len(),
        PROVIDERS.len()
    );
    status.launcher.category = Some(0);
    assert_eq!(results("", &apps, &Value::Null, &status).len(), 1);
    assert_eq!(results("beta", &apps, &Value::Null, &status)[0].0, "Beta");
    settings.launcher_simple = true;
    status.launcher = Browser::open(&settings, &apps);
    assert_eq!(results("", &apps, &Value::Null, &status)[0].0, "Beta");
    status.launcher.view = "session".into();
    assert!(matches!(
        results("", &apps, &Value::Null, &status)[0].1,
        Action::Session(0)
    ));
}

#[test]
fn toolbar_category_and_provider_targets_fit_full_and_simple_launchers() {
    let apps: Vec<_> = CATEGORIES
        .iter()
        .enumerate()
        .map(|(i, (name, _, _))| {
            let mut app = App::fixture(name);
            app.category = Some(i);
            app.subtitle = "Example application".into();
            app
        })
        .collect();
    let mut settings = Settings::read("theme.builtin='Tokyo-Night'");
    let mut status = Status::default();
    status.launcher.view = "categories".into();
    status.launcher.pins = vec![1, 2];
    status.launcher.recent = vec![3];
    for (w, h, simple, grid, query, shown) in [
        (760, 620, false, true, "", 9),
        (560, 420, false, true, "", 9),
        (560, 620, false, false, "", 9),
        (560, 500, true, false, "", 9),
        (560, 500, true, true, "", 9),
        (760, 620, false, true, "/", 0),
        (560, 620, false, false, "education", 0),
    ] {
        (settings.launcher_simple, settings.launcher_grid) = (simple, grid);
        for bottom in [true, false] {
            settings.search_bottom = bottom;
            let mut motion = motion::Motion::default();
            motion.begin(if bottom { 1. } else { 0. });
            let mut hits = vec![];
            let mut pixels = vec![0; (w * h * 4) as usize];
            Canvas::paint(&mut pixels, w, h, 1, |c| {
                View {
                    apps: &apps,
                    state: &Value::Null,
                    status: &status,
                    panel: "launcher",
                    query,
                    selected: 0,
                    menu: None,
                    opacity: 1.,
                    pictures: &Default::default(),
                }
                .draw(
                    &mut view::View {
                        c,
                        settings: &settings,
                        pointer: None,
                        hits: &mut hits,
                    },
                    [0., 0., f64::from(w), f64::from(h)],
                    &mut motion,
                )
            });
            assert_eq!(motion.moving, bottom && !simple && h >= 560);
            assert_eq!(
                hits.iter()
                    .filter(|h| matches!(h.action, Action::PickProvider(_)))
                    .count(),
                if query == "/" { 6 } else { 0 }
            );
            assert_eq!(
                hits.iter()
                    .filter(|h| matches!(h.action, Action::Browse(_, Some(_))))
                    .count(),
                shown
            );
            if !simple {
                assert!(
                    hits.iter()
                        .any(|h| matches!(h.action, Action::Open("settings")))
                );
                assert!(
                    hits.iter()
                        .any(|h| matches!(h.action, Action::Browse("session", None)))
                );
            }
            if grid && query.is_empty() {
                assert_eq!(
                    status.launcher.shown.get().0,
                    if w == 560 && !simple { 3 } else { 5 }
                );
            }
            // The clear button sits on the field, which is not a target itself.
            ui::assert_separate(&hits, w, h);
        }
    }
}

#[test]
fn a_new_selection_scrolls_into_view_and_the_wheel_leaves_it_alone() {
    let apps: Vec<_> = (0..60)
        .map(|i| App::fixture(&format!("App {i:02}")))
        .collect();
    let settings = Settings::read("");
    let status = Status::default();
    let visible = |selected| {
        let mut hits = vec![];
        let mut pixels = vec![0; 760 * 620 * 4];
        Canvas::paint(&mut pixels, 760, 620, 1, |c| {
            View {
                apps: &apps,
                state: &Value::Null,
                status: &status,
                panel: "launcher",
                query: "",
                selected,
                menu: None,
                opacity: 1.,
                pictures: &Default::default(),
            }
            .draw(
                &mut view::View {
                    c,
                    settings: &settings,
                    pointer: None,
                    hits: &mut hits,
                },
                [0., 0., 760., 620.],
                &mut Default::default(),
            )
        });
        hits.iter()
            .filter_map(|h| {
                if let Action::Launch(i) = h.action {
                    Some(i)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(visible(0)[0], 0);
    assert_eq!(*visible(40).last().unwrap(), 40);
    status.launcher.scroll.set(0.);
    assert_eq!(visible(40)[0], 0);
}

#[test]
fn launcher_results_are_case_insensitive_for_direct_callers() {
    let apps = [App::fixture("Firefox"), App::fixture("Terminal")];
    let lower = results("fire", &apps, &Value::Null, &Status::default());
    let upper = results("FIRE", &apps, &Value::Null, &Status::default());
    assert_eq!(lower.len(), 1);
    assert_eq!(lower.len(), upper.len());
    assert_eq!(lower[0].0, upper[0].0);
}
