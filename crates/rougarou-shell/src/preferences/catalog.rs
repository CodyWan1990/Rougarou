//! What the window shows: pages, rows and their controls, from the tables in `assets/shell`.
use super::super::{draw, settings};
use super::store::{Path, Store, path, resolve, text, trimmed};
use crate::config::shortcuts;
use std::{collections::HashMap, sync::OnceLock};
use toml::Value;

/// A label from the translations, or the key itself when there is none.
pub fn tr(key: &str) -> &str {
    static WORDS: OnceLock<HashMap<String, String>> = OnceLock::new();
    let words = WORDS.get_or_init(|| {
        fn walk(node: &serde_json::Value, at: String, out: &mut HashMap<String, String>) {
            if let Some(text) = node.as_str() {
                out.insert(at.clone(), text.into());
            }
            for (key, child) in node.as_object().into_iter().flatten() {
                walk(
                    child,
                    if at.is_empty() {
                        key.clone()
                    } else {
                        format!("{at}.{key}")
                    },
                    out,
                );
            }
        }
        let mut out = HashMap::new();
        walk(
            &serde_json::from_str(include_str!(
                "../../../../assets/shell/translations/en.json"
            ))
            .expect("bundled labels"),
            String::new(),
            &mut out,
        );
        out
    });
    words.get(key).map_or(key, String::as_str)
}

pub fn fill(key: &str, name: &str, value: &str) -> String {
    tr(key).replace(&format!("{{{name}}}"), value)
}

fn kebab(text: &str) -> String {
    text.replace(['.', '_'], "-")
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Plain,
    Folder,
    File,
    Command,
    Glyph,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(clippy::enum_variant_names)]
pub enum Time {
    Time,
    Date,
    EventTime,
    EventDate,
    /// A time of the day itself, not a pattern for one.
    Day,
    File,
    Clock,
    Vertical,
    Tooltip,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    Toggle,
    /// Follow the shared setting, on, or off.
    Tri,
    Slider {
        min: f64,
        max: f64,
        step: f64,
        int: bool,
        suffix: String,
    },
    Range {
        min: f64,
        max: f64,
        step: f64,
        high: Path,
        suffix: String,
    },
    Step {
        min: i64,
        max: i64,
        step: i64,
        suffix: String,
    },
    /// A stepper that can also be left unset.
    Maybe {
        min: i64,
        max: i64,
        fallback: Path,
        unset: String,
    },
    Pick {
        options: Vec<(Value, String)>,
        joined: bool,
    },
    Multi(Vec<(String, String)>),
    AutoHide,
    /// On, off, or whatever the bar has.
    Inherit,
    /// A colour, with the label of its unset choice if it has one.
    Color(Option<String>),
    Text {
        hint: String,
        kind: Kind,
    },
    Number {
        min: f64,
        max: f64,
        hint: String,
    },
    Time(Time),
    Keys,
    List {
        source: String,
        max: usize,
    },
    /// Shares of the screen, each drawn as a column on it.
    Widths,
    Map {
        key: String,
        value: String,
    },
    Button {
        label: String,
        glyph: String,
        act: String,
    },
    Search {
        source: String,
        width: f64,
    },
    Templates,
    Session,
    Idle,
    Filters,
    /// What else the search of a Den can do.
    Searches,
    Gesture,
    Lanes,
    Hook,
    /// A row of the shortcuts editor.
    Shortcut(usize),
    /// Which application opens a kind of file or link.
    App(usize),
    Commands,
    KeysFile,
    Pads,
    PadKeys,
    PadReset,
    BarPresets,
    /// Whole desktops to go back to.
    Desktops,
    /// What the desktop does, saved to switch between.
    Profiles,
    /// What widgets look like, each choice drawn on a bar.
    Styles,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub page: String,
    /// The heading it is under; folded sections keep their own.
    pub section: String,
    pub group: String,
    pub root: Path,
    pub path: Path,
    pub title: String,
    pub note: String,
    pub control: Control,
    pub advanced: bool,
    /// It is saved, but nothing uses it so far.
    pub idle: bool,
    when: String,
    tags: String,
}

impl Row {
    pub fn new(path: Path, title: &str, control: Control, when: &str) -> Self {
        Self {
            when: when.into(),
            ..made("", "", "", path, (title.into(), String::new()), control)
        }
    }

    pub fn visible(&self, store: &Store) -> bool {
        store.holds(&self.when, &self.root)
    }

    pub fn matches(&self, query: &str) -> bool {
        let words = [
            &self.page,
            &self.section,
            &self.group,
            &self.title,
            &self.note,
            &self.path.join("."),
            &self.tags,
        ];
        words.iter().any(|w| w.to_lowercase().contains(query))
            || (self.advanced && "advanced".contains(query))
    }
}

/// Fixed choices written as `prefix value value=label.key …`.
fn choices<'a>(mut words: impl Iterator<Item = &'a str>) -> Vec<(String, String)> {
    let prefix = words.next().unwrap_or_default();
    words
        .map(|word| match word.split_once('=') {
            Some((value, key)) => (value.into(), tr(key).into()),
            None => (word.into(), tr(&format!("{prefix}.{}", kebab(word))).into()),
        })
        .collect()
}

fn control(spec: &str, root: &[String]) -> Control {
    let (name, rest) = spec.split_once(' ').unwrap_or((spec, ""));
    let mut words = rest.split_whitespace();
    let named = |text: &str| text.strip_prefix('@').map_or(text, tr).to_string();
    let float = |word: Option<&str>| word.and_then(|w| w.parse::<f64>().ok()).unwrap_or(0.);
    let kind = match name {
        "folder" => Kind::Folder,
        "file" => Kind::File,
        "command" => Kind::Command,
        "glyph" => Kind::Glyph,
        _ => Kind::Plain,
    };
    match name {
        "toggle" => Control::Toggle,
        "tri" => Control::Tri,
        "slider" => {
            let (min, max, step) = (
                float(words.next()),
                float(words.next()),
                float(words.next()),
            );
            let rest: Vec<_> = words.collect();
            let suffix = rest
                .iter()
                .find(|w| **w != "int")
                .copied()
                .unwrap_or_default()
                .into();
            Control::Slider {
                min,
                max,
                step,
                int: rest.contains(&"int"),
                suffix,
            }
        }
        "range" => Control::Range {
            min: float(words.next()),
            max: float(words.next()),
            step: float(words.next()),
            high: resolve(words.next().unwrap_or_default(), root),
            suffix: words.next().unwrap_or_default().into(),
        },
        "step" => Control::Step {
            min: float(words.next()) as i64,
            max: float(words.next()) as i64,
            step: float(words.next()) as i64,
            suffix: words.next().unwrap_or_default().into(),
        },
        "maybe" => Control::Maybe {
            min: float(words.next()) as i64,
            max: float(words.next()) as i64,
            fallback: resolve(words.next().unwrap_or_default(), root),
            unset: tr(&format!("common.states.{}", words.next().unwrap_or("auto"))).into(),
        },
        "seg" | "select" => Control::Pick {
            options: choices(words)
                .into_iter()
                .map(|(v, l)| (v.into(), l))
                .collect(),
            joined: name == "seg",
        },
        "segb" => Control::Pick {
            options: choices(words)
                .into_iter()
                .map(|(v, l)| ((v == "true").into(), l))
                .collect(),
            joined: true,
        },
        "weight" => {
            let mut options = vec![(
                Value::from(""),
                tr("settings.options.font-weight.default").into(),
            )];
            for (n, key) in [
                (100, "thin"),
                (200, "ultra-light"),
                (300, "light"),
                (350, "semi-light"),
                (380, "book"),
                (400, "regular"),
                (500, "medium"),
                (600, "semi-bold"),
                (700, "bold"),
                (800, "ultra-bold"),
                (900, "heavy"),
                (1000, "ultra-heavy"),
            ] {
                options.push((
                    Value::from(n),
                    tr(&format!("settings.options.font-weight.{key}")).into(),
                ));
            }
            // A bar always has a weight; only its widgets can follow one.
            if root.first().is_some_and(|r| r == "bar") {
                options.remove(0);
            }
            Control::Pick {
                options,
                joined: false,
            }
        }
        "multi" => Control::Multi(choices(words)),
        "autohide" => Control::AutoHide,
        "inherit" => Control::Inherit,
        "color" => Control::Color(match rest {
            "none" => Some(tr("settings.options.theme-role.default").into()),
            "inherit" => Some(tr("common.states.inherit").into()),
            _ => None,
        }),
        "text" | "folder" | "file" | "command" | "glyph" => Control::Text {
            hint: named(rest),
            kind,
        },
        "number" => Control::Number {
            min: float(words.next()),
            max: float(words.next()),
            hint: words.next().unwrap_or_default().into(),
        },
        "time" => Control::Time(Time::Time),
        "date" => Control::Time(Time::Date),
        "event-time" => Control::Time(Time::EventTime),
        "event-date" => Control::Time(Time::EventDate),
        "daytime" => Control::Time(Time::Day),
        "file-name" => Control::Time(Time::File),
        "clock" => Control::Time(Time::Clock),
        "keys" => Control::Keys,
        "widths" => Control::Widths,
        "list" => Control::List {
            source: words.next().unwrap_or_default().into(),
            max: float(words.next()) as usize,
        },
        "tabs" => Control::List {
            source: name.into(),
            max: 0,
        },
        "map" => Control::Map {
            key: named(words.next().unwrap_or_default()),
            value: named(words.next().unwrap_or_default()),
        },
        "button" => {
            let mut next = || words.next().filter(|w| *w != "-").unwrap_or_default();
            Control::Button {
                label: named(next()),
                glyph: next().into(),
                act: next().into(),
            }
        }
        "picker" => Control::Search {
            source: words.next().unwrap_or_default().into(),
            width: float(words.next()),
        },
        "select-lang" => Control::Pick {
            options: languages(),
            joined: false,
        },
        "select-sounds" => Control::Pick {
            options: sounds(),
            joined: false,
        },
        "templates" => Control::Templates,
        "session" => Control::Session,
        "idle" => Control::Idle,
        "filters" => Control::Filters,
        "searches" => Control::Searches,
        "gesture" => Control::Gesture,
        "lanes" => Control::Lanes,
        "bar-presets" => Control::BarPresets,
        "desktops" => Control::Desktops,
        "profiles" => Control::Profiles,
        "styles" => Control::Styles,
        "hook" => Control::Hook,
        other => unreachable!("unknown control {other}"),
    }
}

/// `label+note`: names under `settings.schema`, or with `=` in full.
fn words(spec: &str, name: &str) -> (String, String) {
    let (label, note) = spec.split_once('+').unwrap_or((spec, spec));
    let full = |spec: &str, end: &str| match spec.strip_prefix('=') {
        Some("NAME") => name.to_string(),
        Some(key) => tr(key).to_string(),
        None if spec.is_empty() => String::new(),
        None => {
            let key = format!("settings.schema.{spec}.{end}");
            let text = tr(&key);
            if text == key {
                String::new()
            } else {
                text.into()
            }
        }
    };
    (
        full(label, "label").replace("{stat}", ""),
        full(note, "description"),
    )
}

fn row(line: &str, page: &str, section: &str, group: &str, root: &[String], name: &str) -> Row {
    let cells: Vec<&str> = line.split('|').map(str::trim).collect();
    let cell = |i: usize| cells.get(i).copied().unwrap_or_default();
    let (title, note) = words(cell(1), name);
    let path = if cell(0) == "-" {
        vec![]
    } else {
        resolve(cell(0), root)
    };
    Row {
        page: page.into(),
        section: section.into(),
        group: group.into(),
        root: root.to_vec(),
        idle: idle(&path),
        path,
        title,
        note,
        control: control(cell(2), root),
        advanced: cell(3) == "adv",
        when: cell(4).into(),
        tags: cell(5).into(),
    }
}

/// The page a folded section is on.
fn host(section: &str) -> &str {
    match section {
        "templates" | "wallpaper" => "appearance",
        "control-center" => "panels",
        "shell-shortcuts" => "rougarou-shortcuts",
        "osd" => "notifications",
        "location" => "calendar",
        "hooks" => "monitoring",
        other => other,
    }
}

pub struct Nav {
    pub page: String,
    pub label: String,
    pub glyph: &'static str,
    pub level: u8,
}

/// The sidebar: categories (level 0), pages (1), pages inside them (2) and what can be added there (3).
pub fn navigation(store: &Store) -> Vec<Nav> {
    let mut out = vec![];
    let mut add = |page: &str, label: String, glyph, level| {
        out.push(Nav {
            page: page.into(),
            label,
            glyph,
            level,
        })
    };
    let section = |id: &str| tr(&format!("settings.navigation.sections.{id}")).to_string();
    for (category, pages) in [
        (
            "look-and-feel",
            &[
                ("appearance", "palette"),
                ("effects", "sparkles"),
                ("animations", "transition-right"),
            ][..],
        ),
        (
            "desktop-shell",
            &[
                ("bar", "crop-3-2"),
                ("dock", "layout-bottombar-inactive"),
                ("desktop", "layout-board"),
                ("launcher", "rocket"),
                ("panels", "layout-bottombar"),
            ],
        ),
        (
            "compositor-input",
            &[
                ("rougarou", "paw"),
                ("scratchpads", "stack-2"),
                ("rougarou-displays", "device-desktop"),
                ("rougarou-shortcuts", "keyboard"),
            ],
        ),
        (
            "system-services",
            &[
                ("apps", "apps"),
                ("notifications", "bell"),
                ("services", "volume"),
                ("power", "bolt"),
                ("security", "shield-lock"),
                ("screenshot", "screenshot"),
                ("calendar", "calendar"),
                ("system", "tools"),
                ("monitoring", "activity-heartbeat"),
                ("profiles", "stack-2"),
            ],
        ),
        ("reset", &[("danger", "alert-triangle")]),
    ] {
        add(
            category,
            tr(&format!("settings.navigation.categories.{category}")).into(),
            "",
            0,
        );
        for &(id, glyph) in pages {
            let bar = format!("bar:{}", bar(store));
            let (page, label) = if id == "bar" {
                (
                    bar.as_str(),
                    fill("settings.entities.bar.label", "name", &bar[4..]),
                )
            } else {
                (id, section(id))
            };
            add(page, label, glyph, 1);
            if !matches!(id, "bar" | "dock") {
                continue;
            }
            for name in monitors(store, page) {
                add(
                    &format!("{page}/{name}"),
                    fill("settings.entities.monitor-override.label", "name", &name),
                    "device-desktop",
                    2,
                );
            }
            add(
                &format!("{page}/"),
                tr("settings.entities.monitor-override.new").into(),
                "add",
                3,
            );
        }
    }
    out
}

/// The name of the one bar this shell draws.
pub fn bar(store: &Store) -> &'static str {
    if store.own(&path("bar.default")).is_none() && store.own(&path("bar.main")).is_some() {
        "main"
    } else {
        "default"
    }
}

/// Where a bar or dock page keeps its settings.
pub fn root(page: &str) -> Path {
    let (page, monitor) = page
        .split_once('/')
        .map_or((page, None), |(p, m)| (p, Some(m)));
    let mut root = page.split(':').map(String::from).collect::<Path>();
    if let Some(name) = monitor {
        root.extend(["monitor".to_string(), name.into()]);
    }
    root
}

/// The monitors with settings of their own on a bar or dock page.
pub fn monitors(store: &Store, page: &str) -> Vec<String> {
    let mut root = root(page);
    root.push("monitor".into());
    store
        .own(&root)
        .and_then(|v| v.as_table().map(|t| t.keys().cloned().collect()))
        .unwrap_or_default()
}

/// Every row of every page.
pub fn rows(store: &Store, outputs: &[Output], keys: Option<&shortcuts::Editor>) -> Vec<Row> {
    let mut rows: Vec<Row> = vec![];
    let table = include_str!("../../../../assets/shell/settings.txt");
    let bar = format!("bar:{}", bar(store));
    let mut blocks: Vec<(&str, &str, Vec<&str>)> = vec![];
    for line in table.lines() {
        if let Some(head) = line.strip_prefix("# ") {
            let (section, group) = head.split_once(' ').unwrap_or((head, ""));
            blocks.push((section, group, vec![]));
        } else if let Some(block) = blocks.last_mut() {
            block.2.push(line);
        }
    }
    let mut displays = false;
    for (section, group, lines) in &blocks {
        match (*section, *group) {
            ("dock" | "bar", _) => {
                let base = if *section == "bar" {
                    bar.clone()
                } else {
                    "dock".into()
                };
                for page in std::iter::once(base.clone()).chain(
                    monitors(store, &base)
                        .into_iter()
                        .map(|name| format!("{base}/{name}")),
                ) {
                    let own = page.contains('/');
                    for line in lines {
                        let key = line.split(' ').next().unwrap_or_default();
                        // These belong to the bar as a whole.
                        if own
                            && (*group == "presets"
                                || matches!(
                                    key,
                                    "~.font_family"
                                        | "~.font_weight"
                                        | "~.hover_highlight"
                                        | "~.show_tooltip"
                                ))
                        {
                            continue;
                        }
                        let mut row = row(line, &page, section, group, &root(&page), "");
                        if own && let Control::Color(none) = &mut row.control {
                            *none = Some(tr("common.states.inherit").into());
                        }
                        rows.push(row);
                    }
                }
            }
            ("wallpaper", "monitors") => {
                for output in outputs {
                    for line in lines {
                        rows.push(row(
                            line,
                            host(section),
                            section,
                            group,
                            &["wallpaper".into(), "monitor".into(), output.name.clone()],
                            output.title(),
                        ));
                    }
                }
            }
            _ => {
                if *section == "shell-shortcuts"
                    && let Some(keys) = keys
                {
                    shortcut_rows(keys, &mut rows);
                }
                if *section == "rougarou-displays" && !std::mem::replace(&mut displays, true) {
                    display_rows(store, outputs, &mut rows);
                }
                rows.extend(
                    lines
                        .iter()
                        .map(|line| row(line, host(section), section, group, &[], "")),
                );
            }
        }
    }
    pad_rows(store, &mut rows);
    for (i, kind) in super::super::defaults::KINDS.iter().enumerate() {
        rows.push(Row {
            tags: format!("default open with {}", kind.words),
            ..made(
                "apps",
                "apps",
                "default-apps",
                vec![],
                (kind.title.into(), String::new()),
                Control::App(i),
            )
        });
    }
    for row in &mut rows {
        match row.path.join(".").as_str() {
            "shell.panel_anchor_bar" => {
                row.control = Control::Pick {
                    options: store
                        .table("bar")
                        .iter()
                        .filter(|(_, bar)| bar.is_table())
                        .map(|(name, _)| (name.as_str().into(), name.clone()))
                        .collect(),
                    joined: false,
                }
            }
            "brightness.enable_ddcutil" if !on_path("ddcutil") => {
                row.note = tr("settings.schema.services.ddcutil.requires-ddcutil").into()
            }
            _ => (),
        }
    }
    if !super::super::status::battery(false).is_some() {
        rows.retain(|row| row.group != "battery");
    }
    // Groups keep the order they first appear in, with their later rows gathered up.
    let mut order: HashMap<(String, String, String), usize> = HashMap::new();
    for row in &rows {
        let n = order.len();
        order
            .entry((row.page.clone(), row.section.clone(), row.group.clone()))
            .or_insert(n);
    }
    rows.sort_by_key(|row| {
        (
            match row.section.as_str() {
                "osd" | "location" => 0,
                section if host(section) == section => 1,
                _ => 2,
            },
            order[&(row.page.clone(), row.section.clone(), row.group.clone())],
        )
    });
    rows
}

fn made(
    page: &str,
    section: &str,
    group: &str,
    path: Path,
    (title, note): (String, String),
    control: Control,
) -> Row {
    Row {
        page: page.into(),
        section: section.into(),
        group: group.into(),
        root: vec![],
        idle: idle(&path),
        path,
        title,
        note,
        control,
        advanced: false,
        when: String::new(),
        tags: String::new(),
    }
}

fn shortcut_rows(keys: &shortcuts::Editor, rows: &mut Vec<Row>) {
    let mut add = |section: &str, group: &str, words, control| {
        rows.push(made(
            "rougarou-shortcuts",
            section,
            group,
            vec![],
            words,
            control,
        ))
    };
    let binding = |key: &str| tr(&format!("settings.schema.rougarou.bindings.{key}")).to_string();
    let bound = |entry: &shortcuts::Entry| {
        let key = format!(
            "settings.schema.rougarou.bindings.{}.{}",
            if entry.message.is_some() {
                "shell"
            } else {
                "actions"
            },
            entry.id
        );
        let label = tr(&key);
        let label = if label == key {
            entry.id.clone()
        } else {
            label.into()
        };
        let note = match entry.message {
            Some(message) => fill(
                "settings.schema.rougarou.bindings.shell.runs",
                "command",
                &format!("rougarou msg {message}"),
            ),
            None if entry.defaults.is_empty() => binding("no-default"),
            None => fill(
                "settings.schema.rougarou.bindings.default",
                "keys",
                &entry.defaults.join(", "),
            ),
        };
        (label, note)
    };
    const ORDER: [&str; 8] = [
        "focus",
        "windows",
        "layout",
        "sizing",
        "workspaces",
        "monitors",
        "tabs",
        "session",
    ];
    for group in ORDER.map(|g| format!("rougarou-keys-{g}")) {
        for (i, entry) in keys
            .rows
            .iter()
            .enumerate()
            .filter(|(_, e)| e.group == group)
        {
            add(
                "rougarou-shortcuts",
                &group,
                bound(entry),
                Control::Shortcut(i),
            );
        }
    }
    add(
        "rougarou-shortcuts",
        "rougarou-keys-commands",
        (binding("commands.label"), binding("commands.description")),
        Control::Commands,
    );
    let file = if keys.owned() {
        "file.owned"
    } else {
        "file.config"
    };
    add(
        "rougarou-shortcuts",
        "rougarou-keys-file",
        (
            binding(&format!("{file}.label")),
            binding(&format!("{file}.description")),
        ),
        Control::KeysFile,
    );
    for (i, entry) in keys
        .rows
        .iter()
        .enumerate()
        .filter(|(_, e)| e.message.is_some())
    {
        add(
            "shell-shortcuts",
            &entry.group,
            bound(entry),
            Control::Shortcut(i),
        );
    }
}

/// A connected display.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Output {
    pub name: String,
    /// What it says of itself, if anything.
    pub maker: String,
    pub model: String,
    /// Its diagonal, or zero.
    pub inches: f64,
    /// Position and size in logical pixels.
    pub area: [i64; 4],
    /// Width, height and refresh rate of what it can show.
    pub modes: Vec<([i64; 2], f64)>,
    /// What it shows now.
    pub now: Option<([i64; 2], f64)>,
}

impl Output {
    /// Adds what the compositor says about a display to its place on the desk.
    pub fn new(name: String, about: String, area: [i64; 4], snapshot: &serde_json::Value) -> Self {
        let entry = snapshot["outputs"]
            .as_array()
            .and_then(|list| list.iter().find(|o| o["name"] == name.as_str()));
        let mode = |m: &serde_json::Value| {
            Some((
                [m["width"].as_i64()?, m["height"].as_i64()?],
                m["refresh"].as_f64()?,
            ))
        };
        let all = || {
            entry
                .and_then(|o| o["modes"].as_array())
                .into_iter()
                .flatten()
        };
        let mut modes: Vec<_> = all().filter_map(mode).collect();
        modes.dedup();
        let (maker, model) = advertised(&about, &name);
        Self {
            name,
            maker,
            model,
            inches: 0.,
            area,
            modes,
            now: all().find(|m| m["current"] == true).and_then(mode),
        }
    }

    /// What to call it: its model, or else the port it is on.
    pub fn title(&self) -> &str {
        if self.model.is_empty() {
            &self.name
        } else {
            &self.model
        }
    }
}

/// The maker and model in "GIGA-BYTE TECHNOLOGY CO., LTD. - M27Q P - DP-2".
fn advertised(about: &str, name: &str) -> (String, String) {
    const FIRM: [&str; 12] = [
        "technology",
        "technologies",
        "electronics",
        "electric",
        "computer",
        "display",
        "co",
        "ltd",
        "inc",
        "corp",
        "corporation",
        "company",
    ];
    let known = |text: &str| {
        Some(text.trim())
            .filter(|t| {
                !t.is_empty() && !t.eq_ignore_ascii_case("unknown") && !t.starts_with("PNP(")
            })
            .unwrap_or_default()
            .to_string()
    };
    let Some((maker, model)) = about
        .strip_suffix(name)
        .and_then(|rest| rest.strip_suffix(" - "))
        .and_then(|rest| rest.split_once(" - "))
    else {
        return Default::default();
    };
    let words: Vec<_> = maker
        .split_whitespace()
        .enumerate()
        .take_while(|(i, word)| {
            *i == 0 || !FIRM.contains(&word.trim_matches(['.', ',']).to_lowercase().as_str())
        })
        .map(|(_, word)| word.trim_end_matches(','))
        .collect();
    (known(&words.join(" ")), known(model))
}

#[test]
fn displays_go_by_the_name_they_advertise() {
    let of = |about: &str| {
        let o = Output::new(
            "DP-2".into(),
            about.into(),
            [0; 4],
            &serde_json::Value::Null,
        );
        (o.title().to_string(), o.maker)
    };
    assert_eq!(
        of("GIGA-BYTE TECHNOLOGY CO., LTD. - M27Q P - DP-2"),
        ("M27Q P".into(), "GIGA-BYTE".into())
    );
    assert_eq!(
        of("LG Electronics - LG - HDR 4K - DP-2"),
        ("LG - HDR 4K".into(), "LG".into())
    );
    assert_eq!(
        of("Unknown - Unknown - DP-2"),
        ("DP-2".into(), String::new())
    );
    assert_eq!(of(""), ("DP-2".into(), String::new()));
}

fn display_rows(store: &Store, outputs: &[Output], rows: &mut Vec<Row>) {
    // One that copies another is not a monitor of its own to programs, this one included.
    let copies = store
        .paw
        .as_ref()
        .and_then(|paw| paw.document.get("monitors")?.as_array())
        .into_iter()
        .flatten()
        .filter(|m| m.get("mirror").and_then(Value::as_str).is_some_and(|s| !s.is_empty()))
        .filter_map(|m| m.get("connector")?.as_str())
        .filter(|name| outputs.iter().all(|o| o.name != *name))
        .map(|name| Output {
            name: name.into(),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    for (output, own) in outputs
        .iter()
        .map(|o| (o, true))
        .chain(copies.iter().map(|o| (o, false)))
    {
        let group = format!("rougarou-output:{}", output.name);
        let mut modes = vec![(
            Value::from("auto"),
            tr("settings.schema.rougarou.monitor.mode.auto").to_string(),
        )];
        for ([w, h], hz) in &output.modes {
            modes.push((
                format!("{w}x{h}@{}", trimmed(*hz)).into(),
                format!("{w} × {h} @ {} Hz", trimmed((hz * 100.).round() / 100.)),
            ));
        }
        let named = |key: &str, values: &[&str]| Control::Pick {
            options: values
                .iter()
                .map(|v| {
                    (
                        (*v).into(),
                        tr(&format!(
                            "settings.schema.rougarou.monitor.{key}.options.{v}"
                        ))
                        .into(),
                    )
                })
                .collect(),
            joined: false,
        };
        for (key, control, advanced) in [
            (
                "mode",
                Control::Pick {
                    options: modes,
                    joined: false,
                },
                false,
            ),
            (
                "scale",
                Control::Slider {
                    min: 0.5,
                    max: 3.,
                    step: 0.05,
                    int: false,
                    suffix: String::new(),
                },
                false,
            ),
            (
                "transform",
                named(
                    "transform",
                    &[
                        "normal",
                        "90",
                        "180",
                        "270",
                        "flipped",
                        "flipped-90",
                        "flipped-180",
                        "flipped-270",
                    ],
                ),
                false,
            ),
            (
                "vrr",
                named("vrr", &["automatic", "always", "never"]),
                false,
            ),
            (
                "position",
                Control::Text {
                    hint: tr("settings.schema.rougarou.monitor.position.placeholder").into(),
                    kind: Kind::Plain,
                },
                true,
            ),
            ("focus-at-startup", Control::Toggle, false),
            (
                "mirror",
                Control::Pick {
                    options: std::iter::once((
                        Value::from(""),
                        tr("settings.schema.rougarou.monitor.mirror.none").into(),
                    ))
                    .chain(
                        outputs
                            .iter()
                            .filter(|o| o.name != output.name)
                            .map(|o| (o.name.as_str().into(), o.title().to_string())),
                    )
                    .collect(),
                    joined: false,
                },
                false,
            ),
            (
                "color-profile",
                Control::Text {
                    hint: tr("settings.schema.rougarou.monitor.color-profile.placeholder").into(),
                    kind: Kind::File,
                },
                false,
            ),
        ] {
            if !own && key != "mirror" {
                continue;
            }
            let at = vec![
                "rougarou".into(),
                "monitors".into(),
                output.name.clone(),
                key.replace('-', "_"),
            ];
            let mut row = made(
                "rougarou-displays",
                "rougarou-displays",
                &group,
                at,
                words(&format!("rougarou.monitor.{key}"), ""),
                control,
            );
            row.advanced = advanced;
            rows.push(row);
        }
    }
}

fn pad_rows(store: &Store, rows: &mut Vec<Row>) {
    let text = |key: &str| words(&format!("rougarou.scratchpads.{key}"), "");
    rows.push(made(
        "scratchpads",
        "scratchpads",
        "rougarou-scratchpads",
        path("rougarou.scratchpads"),
        text("list"),
        Control::Pads,
    ));
    for name in store.table("rougarou.scratchpads").keys() {
        let slider = |min: f64, max: f64, int: bool| Control::Slider {
            min,
            max,
            step: 1.,
            int,
            suffix: if int { "px" } else { "%" }.into(),
        };
        let hint = |key: &str| Control::Text {
            hint: tr(&format!(
                "settings.schema.rougarou.scratchpads.{key}.placeholder"
            ))
            .into(),
            kind: Kind::Plain,
        };
        let edges = ["top", "bottom", "left", "right"].map(|e| {
            (
                e.into(),
                tr(&format!(
                    "settings.schema.rougarou.scratchpads.edge.options.{e}"
                ))
                .into(),
            )
        });
        for (key, control) in [
            ("keys", Control::PadKeys),
            ("app-id", hint("app-id")),
            (
                "edge",
                Control::Pick {
                    options: edges.into(),
                    joined: false,
                },
            ),
            ("center", Control::Toggle),
            ("width", slider(1., 100., false)),
            ("height", slider(1., 100., false)),
            ("position", hint("position")),
            ("margin", slider(0., 256., true)),
            ("autostart", Control::Toggle),
            ("hide-on-focus-loss", Control::Toggle),
            ("reset", Control::PadReset),
        ] {
            let at = vec![
                "rougarou".into(),
                "scratchpads".into(),
                name.clone(),
                key.replace('-', "_"),
            ];
            rows.push(made(
                "scratchpads",
                "scratchpads",
                &format!("rougarou-scratchpad:{name}"),
                at,
                text(key),
                control,
            ));
        }
    }
}

/// The heading of a group of rows.
pub fn group(id: &str) -> String {
    match id.split_once(':') {
        Some(("rougarou-output", name)) => name.into(),
        Some((_, name)) => fill(
            "settings.navigation.groups.rougarou-scratchpad",
            "name",
            name,
        ),
        None => tr(&format!("settings.navigation.groups.{id}")).into(),
    }
}

/// The heading and glyph of a section of rows.
pub fn heading(row: &Row, nav: &[Nav]) -> (String, &'static str) {
    // Sections that are folded into another one's page.
    let folded = [
        ("templates", "color-swatch"),
        ("wallpaper", "photo"),
        ("control-center", "adjustments"),
        ("shell-shortcuts", "command"),
        ("osd", "message-circle"),
        ("location", "map-pin"),
        ("hooks", "link"),
    ]
    .into_iter()
    .find(|(id, _)| *id == row.section);
    let glyph = folded
        .map(|(_, glyph)| glyph)
        .or_else(|| {
            nav.iter()
                .find(|n| n.level > 0 && n.page.split('/').next() == row.page.split('/').next())
                .map(|n| n.glyph)
        })
        .unwrap_or_default();
    let mut title = if row.section == "bar" {
        fill("settings.entities.bar.label", "name", &root(&row.page)[1])
    } else {
        tr(&format!("settings.navigation.sections.{}", row.section)).into()
    };
    if let Some((_, monitor)) = row.page.split_once('/') {
        title += &format!(" / {monitor}");
    }
    (title, glyph)
}

/// Settings that are saved but that nothing uses so far. A name also stands for what is below it.
pub const IDLE: &str = "bar.concave_edge_corners bar.contact_shadow dock.concave_edge_corners dock.launcher_custom_image keybinds
    dock.launcher_custom_image_colorize lockscreen.edge_smoothness lockscreen.fingerprint lockscreen.transition lockscreen.transition_duration
    lockscreen_widgets.enabled  shell.app_icon_color shell.app_icon_colorize shell.external_ip_enabled shell.input_borders shell.keyboard_layout shell.lang
    shell.panel_anchor_bar
    shell.password_style shell.readline_shortcuts
    system.monitor.*_seconds weather.effects";

/// The same for the settings of bar widgets, by their kind; `*` stands for every kind.
const WIDGET_IDLE: &str = "*.anchor *.scroll_repeat battery.device
    taskbar.empty_color taskbar.focused_color taskbar.focused_output_only taskbar.group_by_workspace taskbar.group_single_icon_per_app taskbar.hide_empty_workspaces
    taskbar.minimal taskbar.occupied_color taskbar.show_workspace_label
    taskbar.urgent_color taskbar.workspace_group_capsule taskbar.workspace_group_content
    taskbar.workspace_label_placement tray.detached_panel tray.drawer tray.drawer_columns tray.drawer_item_size tray.match_adjacent_spacing tray.pinned
    volume.effects_profile_glyphs workspaces.label_source workspaces.max_label_chars workspaces.show_icons";

/// Whether nothing uses this setting of a kind of widget, or with an empty key the kind itself.
pub fn widget_idle(kind: &str, key: &str) -> bool {
    WIDGET_IDLE.split_whitespace().any(|name| {
        let (of, own) = name.split_once('.').unwrap_or((name, ""));
        (of == kind || of == "*" && !key.is_empty()) && (own.is_empty() || own == key)
    })
}

fn idle(path: &Path) -> bool {
    let mut path: Vec<&str> = path.iter().map(String::as_str).collect();
    if path.len() > 2 && path[0] == "bar" {
        path.remove(1);
        if path.len() > 3 && path[1] == "monitor" {
            path.drain(1..3);
            // These follow the bar itself on every monitor.
            if ["auto_hide", "layer", "reserve_space"].contains(&path[1]) {
                return true;
            }
        }
    }
    let key = path.join(".");
    IDLE.split_whitespace()
        .any(|name| match name.split_once('*') {
            Some((start, end)) => key.starts_with(start) && key.ends_with(end),
            None => key
                .strip_prefix(name)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('.')),
        })
}

struct Widget {
    id: &'static str,
    glyph: &'static str,
    rows: Vec<(&'static str, &'static str)>,
}

/// The kinds of bar widget; `look` and `common` hold what they share.
fn kinds() -> &'static [Widget] {
    static KINDS: OnceLock<Vec<Widget>> = OnceLock::new();
    KINDS.get_or_init(|| {
        let mut out: Vec<Widget> = vec![];
        let mut group = "";
        for line in include_str!("../../../../assets/shell/widgets.txt").lines() {
            if let Some(head) = line.strip_prefix("@ ") {
                let (id, glyph) = head.split_once(' ').unwrap_or((head, ""));
                out.push(Widget {
                    id,
                    glyph,
                    rows: vec![],
                });
            } else if let Some(head) = line.strip_prefix("# widget ") {
                group = head
            } else if let Some(widget) = out.last_mut() {
                widget.rows.push((group, line));
            }
        }
        out
    })
}

fn specs(kind: &str) -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    let own = kinds()
        .iter()
        .find(|k| k.id == kind && !k.glyph.starts_with('-'));
    let key = |line: &'static str| line.split(' ').next().unwrap_or_default();
    let taken: Vec<_> = own
        .iter()
        .flat_map(|k| &k.rows)
        .map(|(_, line)| key(line))
        .collect();
    let shared = move |id: &'static str| {
        kinds()
            .iter()
            .filter(move |k| k.id == id)
            .flat_map(|k| &k.rows)
    };
    let (first, last) = (taken.clone(), taken);
    shared("look")
        .filter(move |(_, line)| !first.contains(&key(line)))
        .chain(own.into_iter().flat_map(|k| &k.rows))
        .chain(shared("common").filter(move |(_, line)| !last.contains(&key(line))))
}

/// Whether all kinds of widget have this setting, and this one does not have its own instead.
pub fn common(kind: &str, key: &str) -> bool {
    has("common", key) && !has(kind, key)
}

fn has(kind: &str, key: &str) -> bool {
    let name = format!("~.{key}");
    let mut rows = kinds().iter().filter(|k| k.id == kind).flat_map(|k| &k.rows);
    rows.any(|(_, line)| line.split(' ').next() == Some(&name))
}

/// Whether this is about how a widget looks and not about what it does. Some kinds have a `style` that is not.
pub fn looks(kind: &str, key: &str) -> bool {
    let own = ["style", "underline", "underline_width", "color", "icon_color", "font_family", "font_weight", "font_scale"];
    key == "look" || (own.contains(&key) || key.starts_with("capsule")) && !has(kind, key)
}

/// The setting of the bar that widgets follow where they have none of their own.
pub fn shared<'a>(kind: &str, key: &'a str) -> Option<&'a str> {
    match key {
        "look" if specs(kind).any(|(_, line)| line.starts_with("~.look ")) => Some("widget_look"),
        "capsule" | "show_tooltip" | "color" | "icon_color" | "font_family" | "font_weight"
        | "capsule_radius" | "capsule_border_width" | "capsule_foreground" | "capsule_padding" => Some(key),
        _ => None,
    }
}

/// The built-in value of a widget's setting.
pub fn widget_default(kind: &str, key: &str) -> Option<Value> {
    if (kind, key) == ("spacer", "interactive") {
        return Some(false.into());
    }
    let line = specs(kind)
        .find(|(_, line)| line.split(' ').next().and_then(|k| k.strip_prefix("~.")) == Some(key))?
        .1;
    let default = line.rsplit('|').next()?.trim();
    toml::from_str::<toml::Table>(&format!("v = {default}"))
        .ok()?
        .remove("v")
}

/// The built-in values of all settings that are special to a kind of widget.
pub fn widget_defaults(kind: &str) -> toml::Table {
    let own = kinds().iter().filter(|k| k.id == kind).flat_map(|k| &k.rows);
    own.filter_map(|(_, line)| line.split(' ').next()?.strip_prefix("~."))
        .filter_map(|key| Some((key.into(), widget_default(kind, key)?)))
        .collect()
}

/// What a widget's setting is called in its panel, where the bundled name takes some decoding.
fn plain(kind: &str, key: &str) -> Option<&'static str> {
    Some(match key {
        "display" if kind == "den" => return None,
        "display" if kind != "active_window" => "Names",
        "display" => "What to show",
        "display_mode" => "Symbol",
        "label_content" => "The text says",
        "show_label" => "Text",
        "show_glyph" => "Icon",
        "show_value" => "Number",
        "show_temperature" => "Temperature",
        "show_condition" => "Sky in words",
        "show_progress" => "Progress",
        "glyph" => "Icon",
        "mute_glyph" => "Icon when muted",
        "glyph_position" => "Icon goes",
        "custom_image_colorize" => "Color it like an icon",
        "title_scroll" => "Titles that are too long",
        "format" => "How the time is written",
        "timezone" => "Time from",
        "vpn_status" => "With a VPN on",
        "stat" => "What it measures",
        "visualization" => "Drawn as",
        "highlight_color" => "Color when it runs high",
        "warning_color" => "Color when it runs low",
        "label_show_units" => "Units",
        "label_min_width" => "Least width",
        "custom_label" => "Text of your own",
        "item_spacing" | "icon_spacing" => "Space between",
        "hidden" => "Never show these",
        _ => return None,
    })
}

/// The settings of one bar widget.
pub fn widget_rows(store: &Store, id: &str) -> Vec<Row> {
    let root = ["widget".to_string(), id.into()];
    let kind = store.kind(id);
    specs(&kind)
        .map(|(group, line)| {
            let (spec, _) = line.rsplit_once('|').unwrap_or((line, ""));
            let mut row = row(spec, "widget", "widget", group, &root, "");
            row.idle = widget_idle(&kind, &row.path[2..].join("."));
            // Without this one the button does nothing.
            row.advanced &= kind != "custom_button" || row.path[2..].join(".") != "actions.left";
            if let Some(title) = plain(&kind, &row.path[2..].join(".")) {
                row.title = title.into();
            }
            if let Control::Time(time) = &mut row.control {
                *time = match row.path.last().map(String::as_str) {
                    Some("vertical_format") => Time::Vertical,
                    Some("tooltip_format") => Time::Tooltip,
                    _ => Time::Clock,
                };
            }
            if let Control::Maybe { fallback, .. } = &mut row.control {
                *fallback = vec!["bar".into(), bar(store).into(), "capsule_radius".into()];
            }
            row
        })
        .collect()
}

fn kind_name(kind: &str) -> String {
    // The original has no name for this one among its widgets.
    if kind == "rougarou_layout" {
        tr("control-center.shortcuts.rougarou-layout").into()
    } else {
        tr(&format!("settings.widgets.types.{}", kebab(kind))).into()
    }
}

/// Every kind of widget: its id, label and glyph.
pub fn widgets() -> &'static [(&'static str, String, &'static str)] {
    static WIDGETS: OnceLock<Vec<(&'static str, String, &'static str)>> = OnceLock::new();
    WIDGETS.get_or_init(|| {
        kinds()
            .iter()
            .filter(|k| k.glyph != "-")
            .map(|k| (k.id, kind_name(k.id), k.glyph))
            .collect()
    })
}

/// A widget's name and glyph in the editor.
pub fn widget(store: &Store, id: &str) -> (String, String) {
    let kind = store.kind(id);
    let known = widgets().iter().find(|w| w.0 == kind);
    let instance = format!("settings.widgets.instances.{}", kebab(id));
    let name = if tr(&instance) != instance {
        tr(&instance).into()
    } else if id != kind {
        id.into()
    } else {
        known.map_or(id.into(), |w| w.1.clone())
    };
    let own = store
        .own(&["widget".into(), id.into(), "glyph".into()])
        .map(|g| text(&g))
        .filter(|g| !g.is_empty());
    let stat = (kind == "sysmon")
        .then(|| store.get(&["widget".into(), id.into(), "stat".into()]))
        .flatten()
        .map(|s| match text(&s).as_str() {
            "cpu_usage" | "cpu_freq" => "cpu-usage",
            "cpu_temp" | "gpu_temp" => "cpu-temperature",
            "gpu_usage" | "gpu_vram" | "gpu_vram_used" => "gpu-usage",
            "net_rx" => "download-speed",
            "net_tx" => "upload-speed",
            s if s.starts_with("ram") || s.starts_with("swap") => "memory",
            _ => "storage",
        });
    let mic = (kind == "volume"
        && store.get(&["widget".into(), id.into(), "device".into()]) == Some("input".into()))
    .then_some("microphone");
    (
        name,
        own.unwrap_or_else(|| {
            stat.or(mic)
                .or(known.map(|w| w.2))
                .unwrap_or("warning")
                .into()
        }),
    )
}

/// An event can also follow the clock, with an empty one.
const TIMES: &[&str] = &[
    "",
    "{:%H:%M}",
    "{:%H:%M:%S}",
    "{:%-I:%M %p}",
    "{:%I:%M %p}",
    "{:%-I:%M:%S %p}",
    "{:%X}",
];

const DATES: &[&str] = &[
    "",
    "%A, %x",
    "%x",
    "%Y-%m-%d",
    "%m/%d/%Y",
    "%d/%m/%Y",
    "%d.%m.%Y",
    "%b %-d, %Y",
    "%B %-d, %Y",
    "%a, %b %-d",
    "%A, %B %-d",
    "%A, %B %-d, %Y",
    "%d %b %Y",
];

#[rustfmt::skip]
const DAYTIMES: &[&str] = &[
    "",
    "00:00", "00:30", "01:00", "01:30", "02:00", "02:30", "03:00", "03:30",
    "04:00", "04:30", "05:00", "05:30", "06:00", "06:30", "07:00", "07:30",
    "08:00", "08:30", "09:00", "09:30", "10:00", "10:30", "11:00", "11:30",
    "12:00", "12:30", "13:00", "13:30", "14:00", "14:30", "15:00", "15:30",
    "16:00", "16:30", "17:00", "17:30", "18:00", "18:30", "19:00", "19:30",
    "20:00", "20:30", "21:00", "21:30", "22:00", "22:30", "23:00", "23:30",
];

/// Names for files, without the `/` and `:` they cannot have.
const FILES: &[&str] = &[
    "%B-%d-%Y-%I-%M-%S-%p",
    "%Y-%m-%d-%H-%M-%S",
    "%m-%d-%Y-%I-%M-%S-%p",
    "%d-%m-%Y-%H-%M-%S",
    "%Y%m%d-%H%M%S",
    "Screenshot %Y-%m-%d %H-%M-%S",
    "Screenshot_%Y%m%d_%H%M%S",
    "screenshot-%s",
];

/// Format patterns to pick from. An empty one follows the default.
pub fn formats(time: Time) -> &'static [&'static str] {
    match time {
        Time::Time => &TIMES[1..],
        Time::EventTime => TIMES,
        Time::Date => &DATES[1..],
        Time::EventDate => DATES,
        Time::Day => DAYTIMES,
        Time::File => FILES,
        Time::Clock => &[
            "{:%H:%M}",
            "{:%H:%M:%S}",
            "{:%-I:%M %p}",
            "{:%I:%M %p}",
            "{:%-I:%M:%S %p}",
            "{:%a %b %-d  %H:%M}",
            "{:%a %b %-d  %-I:%M %p}",
            "{:%A, %B %-d, %H:%M}",
            "{:%A, %B %-d, %-I:%M %p}",
            "{:%A, %B %-d %Y, %H:%M}",
            "{:%A, %B %-d %Y, %-I:%M %p}",
            "{:%Y-%m-%d %H:%M}",
            "{:%H:%M}\\n{:%d/%m}",
            "{:%H:%M}\\n{:%m/%d}",
            "{:%-I:%M %p}\\n{:%b %-d}",
            "{:%H:%M}\\n{:%Y-%m-%d}",
            "{:%a, %b %-d}",
            "{:%A, %B %-d}",
            "{:%A, %B %-d, %Y}",
            "{:%Y-%m-%d}",
            "{:%m/%d/%Y}",
            "{:%d/%m/%Y}",
            "{:%d.%m.%Y}",
            "{:%x}",
        ],
        Time::Vertical => &[
            "",
            "{:%H\\n%M}",
            "{:%H\\n%M\\n%S}",
            "{:%-I\\n%M\\n%p}",
            "{:%I\\n%M\\n%p}",
            "{:%H\\n%M\\n%d/%m}",
            "{:%H\\n%M\\n%m/%d}",
        ],
        Time::Tooltip => &[
            "",
            "{:%A, %B %-d, %Y}",
            "{:%A, %x}",
            "{:%a, %b %-d, %Y}",
            "{:%Y-%m-%d}",
            "{:%m/%d/%Y}",
            "{:%d/%m/%Y}",
            "{:%d.%m.%Y}",
            "{:%Y-%m-%d %H:%M:%S}",
            "{:%A, %B %-d %Y, %H:%M}",
            "{:%A, %B %-d %Y, %-I:%M %p}",
            "{:%c}",
        ],
    }
}

/// A pattern as it looks on an afternoon in September. A time of the day looks like the clock, whose pattern is `clock`.
pub fn sample(time: Time, pattern: &str, clock: &str) -> String {
    use super::super::{light, style};
    if let Some(minute) = light::minute(pattern).filter(|_| time == Time::Day) {
        return style::of_day(clock, minute);
    }
    if pattern.is_empty() {
        return tr(match time {
            Time::Tooltip => "common.states.off",
            Time::EventTime | Time::EventDate => "common.states.system",
            Time::Day => "common.states.unset",
            _ => "common.states.auto",
        })
        .into();
    }
    let at = style::noon(2026, 8, 3) + 2 * 3600 + 5 * 60 + 9;
    let text = style::time_at(&pattern.replace("\\n", "\n"), at);
    let text = text.trim().replace('\n', " / ");
    if ["%x", "%X", "%c"].iter().any(|p| pattern.contains(p)) {
        format!("{text} (Locale)")
    } else {
        text
    }
}

/// The names in a list that depends on the system: value, label and up to three colours.
pub fn source(
    name: &str,
    settings: &settings::Settings,
    outputs: &[Output],
) -> Vec<(String, String, Vec<u32>)> {
    let plain = |list: Vec<String>| {
        list.into_iter()
            .map(|n| (n.clone(), n, vec![]))
            .collect::<Vec<_>>()
    };
    let known = |prefix: &str, list: &[&str]| {
        list.iter()
            .map(|id| {
                (
                    id.to_string(),
                    tr(&format!("{prefix}.{}", kebab(id))).to_string(),
                    vec![],
                )
            })
            .collect::<Vec<_>>()
    };
    match name {
        "fonts" => plain(draw::families()),
        "cursors" => plain(themes("icons", &["cursors"])),
        "icons" => plain(themes("icons", &["index.theme"])),
        "gtk" => plain(themes("themes", &["gtk-3.0", "gtk-4.0"])),
        "outputs" => outputs
            .iter()
            .map(|o| {
                (
                    o.name.clone(),
                    if o.model.is_empty() {
                        o.name.clone()
                    } else {
                        format!("{} ({})", o.model, o.name)
                    },
                    vec![],
                )
            })
            .collect(),
        "layouts" => known(
            "settings.schema.rougarou.layout.names",
            &[
                "scrolling",
                "dwindle",
                "master_stack",
                "monocle",
                "floating",
            ],
        ),
        "shortcuts" => {
            let mut all = known(
                "control-center.shortcuts",
                &[
                    "wifi",
                    "bluetooth",
                    "nightlight",
                    "notification",
                    "dark_mode",
                    "caffeine",
                    "audio",
                    "mic_mute",
                    "power_profile",
                    "media",
                    "weather",
                    "system",
                    "screen_time",
                    "keyboard_layout",
                    "wallpaper",
                    "themes",
                    "session",
                    "clipboard",
                    "rougarou_layout",
                ],
            );
            for item in &mut all {
                if item.0 == "dark_mode" {
                    item.1 = tr("control-center.shortcuts.dark-mode.dark").into();
                }
            }
            all.retain(|(id, ..)| match id.as_str() {
                "weather" => settings.weather.enabled,
                "system" => settings.monitor,
                "screen_time" => settings.shell.screen_time_enabled,
                "clipboard" => settings.shell.clipboard_enabled,
                _ => true,
            });
            all
        }
        "tabs" => [
            ("network", "Network"),
            ("bluetooth", "Bluetooth"),
            ("audio", "Audio"),
            ("monitor", "Display"),
            ("media", "Media"),
            ("notifications", "Notifications"),
            ("calendar", "Calendar"),
            ("weather", "Weather"),
            ("system", "Resources"),
            ("power", "Power"),
            ("screen-time", "Screen Time"),
        ]
        .map(|(id, label)| (id.into(), label.into(), vec![]))
        .into(),
        "panels" => [
            ("clipboard", "Clipboard"),
            ("control-center", "Control Center"),
            ("session", "Session"),
            ("themes", "Themes"),
            ("wallpaper", "Wallpaper"),
        ]
        .map(|(id, label)| (id.into(), label.into(), vec![]))
        .into(),
        _ => vec![],
    }
}

fn sounds() -> Vec<(Value, String)> {
    std::iter::once((
        "freedesktop".into(),
        tr("settings.schema.services.sound-theme.default").into(),
    ))
    .chain(
        themes("sounds", &["index.theme"])
            .into_iter()
            .filter(|id| id != "freedesktop")
            .map(|id| (id.as_str().into(), id)),
    )
    .collect()
}

/// The interface languages, each by its own name.
fn languages() -> Vec<(Value, String)> {
    std::iter::once(("".into(), tr("common.states.auto").into()))
        .chain(
            [
                ("ar", "العربية"),
                ("be", "Беларуская"),
                ("be-Latn", "Biełaruskaja (Łacinka)"),
                ("ca", "Català"),
                ("cs", "Čeština"),
                ("de", "Deutsch"),
                ("en", "English"),
                ("es", "Español"),
                ("fr", "Français"),
                ("gl-ES", "Galego"),
                ("he", "עברית"),
                ("hu", "Magyar"),
                ("it", "Italiano"),
                ("ja", "日本語"),
                ("ko", "한국어"),
                ("ku", "Kurdî"),
                ("nl", "Nederlands"),
                ("nn", "Norsk nynorsk"),
                ("pl", "Polski"),
                ("pt-BR", "Português (Brasil)"),
                ("ru", "Русский"),
                ("sv", "Svenska"),
                ("tr", "Türkçe"),
                ("uk-UA", "Українська"),
                ("vi", "Tiếng Việt"),
                ("zh-Hans", "简体中文"),
                ("zh-Hant", "繁體中文"),
            ]
            .map(|(id, label)| (id.into(), label.into())),
        )
        .collect()
}

pub fn on_path(program: &str) -> bool {
    static FOUND: std::sync::Mutex<Option<HashMap<String, bool>>> = std::sync::Mutex::new(None);
    let mut cache = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    let map = cache.get_or_insert_default();
    if let Some(&present) = map.get(program) {
        return present;
    }
    let present = std::env::var_os("PATH")
        .is_some_and(|dirs| std::env::split_paths(&dirs).any(|dir| dir.join(program).is_file()));
    map.insert(program.to_owned(), present);
    present
}

/// Installed themes of a kind that hold one of `parts`.
fn themes(kind: &str, parts: &[&str]) -> Vec<String> {
    let home = std::env::home_dir().unwrap_or_default();
    let dirs = [home.join(format!(".{kind}"))]
        .into_iter()
        .chain(crate::dirs::data().into_iter().map(|d| d.join(kind)));
    let mut names: Vec<String> = dirs
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flatten()
        .flatten()
        .filter(|entry| parts.iter().any(|part| entry.path().join(part).exists()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name != "default" && name != "hicolor")
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

/// The bundled app templates: id, name and category.
pub fn templates() -> &'static [(String, String, String)] {
    static LIST: OnceLock<Vec<(String, String, String)>> = OnceLock::new();
    LIST.get_or_init(|| {
        let doc: Value =
            toml::from_str(super::super::templates::CATALOG).expect("the bundled catalog");
        doc.get("catalog")
            .and_then(Value::as_table)
            .into_iter()
            .flatten()
            .map(|(id, t)| {
                let word = |key: &str| t.get(key).and_then(Value::as_str).unwrap_or(id).to_string();
                (id.clone(), word("name"), word("category"))
            })
            .collect()
    })
}

#[test]
fn every_row_has_a_label_and_every_condition_a_value() {
    let store = Store::new(
        toml::from_str("[bar.main.monitor.DP-1]\nradius=4\n[dock.monitor.DP-1]\nradius=2").unwrap(),
        toml::from_str("").unwrap(),
        Some(crate::config::editor::Editor::sample(
            toml::from_str("[scratchpads.notes]\ncommand=['kitty']\napp_id='notes'").unwrap(),
        )),
    );
    let outputs = [Output::new(
        "DP-1".into(),
        String::new(),
        [0, 0, 2560, 1440],
        &serde_json::json!({"outputs":[{"name":"DP-1","modes":[{"width":3840,"height":2160,"refresh":143.988}]}]}),
    )];
    assert_eq!(outputs[0].modes, [([3840, 2160], 143.988)]);
    let rows = rows(&store, &outputs, Some(&shortcuts::Editor::preview()));
    let nav = navigation(&store);
    for row in &rows {
        let at = format!("{} {}", row.page, row.path.join("."));
        assert!(
            !row.title.is_empty() && !row.title.starts_with("settings."),
            "{at}: {}",
            row.title
        );
        assert!(!row.note.starts_with("settings."), "{at}: {}", row.note);
        assert!(
            !group(&row.group).starts_with("settings."),
            "{at}: {}",
            row.group
        );
        assert!(!heading(row, &nav).0.starts_with("settings."), "{at}");
        assert!(nav.iter().any(|n| n.page == row.page), "{at} has no page");
        for test in row.when.split([',', '&']).filter(|t| !t.is_empty()) {
            let key = test.trim_start_matches('!').split('=').next().unwrap();
            assert!(
                store.get(&resolve(key, &row.root)).is_some()
                    || matches!(
                        key,
                        "rougarou.appearance.window_blur" | "rougarou.appearance.shell_blur"
                    ),
                "{at} asks for {key}"
            );
        }
    }
    let count = |page: &str| rows.iter().filter(|r| r.page == page).count();
    assert!(
        count("bar:main") > 50
            && count("bar:main/DP-1") == count("bar:main") - 5
            && count("dock/DP-1") == count("dock")
    );
    // A page starts with its own rows; sections folded into it follow.
    assert_eq!(
        (
            rows.iter()
                .find(|r| r.page == "notifications")
                .unwrap()
                .section
                .as_str(),
            rows.iter()
                .find(|r| r.page == "appearance")
                .unwrap()
                .group
                .as_str()
        ),
        ("osd", "theme")
    );
    for (id, label, _) in widgets() {
        assert!(!label.starts_with("settings."), "{id}");
        for row in widget_rows(&store, id) {
            assert!(
                !row.title.starts_with("settings.") && !row.note.starts_with("settings."),
                "{id} {}",
                row.title
            );
            let _ = row.visible(&store);
        }
    }
    assert_eq!(
        widget_default("workspaces", "style"),
        Some("regular".into())
    );
    assert_eq!(widget_default("clock", "style"), Some("".into()));
    assert_eq!(widget(&store, "cpu"), ("CPU".into(), "cpu-usage".into()));
    assert_eq!(sample(Time::Time, "{:%-I:%M %p}", "").chars().next(), Some('2'));
    assert_eq!(sample(Time::EventDate, "%Y-%m-%d", ""), "2026-09-03");
    assert_eq!(sample(Time::EventTime, "", ""), "Same as System");
    assert_eq!(sample(Time::Day, "19:30", "{:%-I.%M}"), "7.30");
    assert_eq!(sample(Time::Day, "", "{:%-I.%M}"), "Not Set");
    let names: Vec<_> = FILES.iter().map(|f| sample(Time::File, f, "")).collect();
    assert_eq!(names[1], "2026-09-03-14-05-09");
    assert!(names.iter().all(|n| !n.contains(['/', ':', '%'])));
    assert!(!formats(Time::Time).contains(&"") && !formats(Time::Date).contains(&""));
    assert!(super::store::number(&store.key("dock.icon_size").unwrap()) == Some(32.));
}
