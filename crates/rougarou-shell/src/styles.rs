//! Whole desktops to start from: the welcome screen offers them, and Settings goes back to one.
use super::{
    Result, Shell,
    appearance::Colors,
    preferences::{Change, bars},
    settings::{self, built_in, merge},
};
use crate::config::editor::{Editor, effective, get, put};
use toml::{Table, Value};

#[derive(serde::Deserialize)]
pub struct Style {
    pub id: String,
    pub name: String,
    pub about: String,
    /// What the walkthrough tells: the thinking behind it, whom it is for, and its bar, dock and motion.
    pub idea: String,
    pub fits: String,
    pub facts: [String; 3],
    #[serde(default)]
    bar: Table,
    #[serde(default)]
    widget: Table,
    #[serde(default)]
    dock: Table,
    /// For the compositor.
    pub windows: Table,
    #[serde(flatten)]
    rest: Table,
}

pub fn all() -> &'static [Style] {
    static STYLES: std::sync::OnceLock<Vec<Style>> = std::sync::OnceLock::new();
    STYLES.get_or_init(|| {
        let mut doc: Table =
            toml::from_str(include_str!("../../../assets/shell/styles.toml")).expect("styles");
        doc.remove("style")
            .and_then(|all| all.try_into().ok())
            .expect("a list of styles")
    })
}

/// The path of every single value in a table.
pub fn leaves(table: &Table, at: &[String], out: &mut Vec<Vec<String>>) {
    for (key, value) in table {
        let path = [at, std::slice::from_ref(key)].concat();
        match value {
            Value::Table(table) => leaves(table, &path, out),
            _ => out.push(path),
        }
    }
}

pub fn at<'a>(doc: &'a Value, path: &[String]) -> Option<&'a Value> {
    path.iter().try_fold(doc, |v, k| v.get(k))
}

/// Whether a setting of a widget says how it looks. The others are what it shows and does, such as clicks and commands.
pub fn visual(key: &str) -> bool {
    ["capsule", "font_", "color"].iter().any(|start| key.starts_with(start))
        || ["_color", "_format", "_opacity", "_scale", "_size", "_spacing"].iter().any(|end| key.ends_with(end))
        || ["follow_bar_height", "format", "length", "look", "max_length", "min_length", "scale", "show_window_title", "style", "underline", "underline_width", "visualization", "width"].contains(&key)
}

impl Style {
    /// All that has to be saved for the desktop to be this one, where `user` and `windows` have what was saved so far.
    /// Pins and what was set up to do something stay, and so does everything that says nothing about a style: monitors, keys, pictures, saved bars.
    pub fn changes(&self, user: &Value, windows: &Value, bar_id: &str) -> Vec<Change> {
        let over = |base: Option<&Value>, own: &Table| {
            let mut all = base.cloned().unwrap_or_else(|| Table::new().into());
            merge(&mut all, own.clone().into());
            all
        };
        let mut bar = over(get(built_in(), "bar.default"), &self.bar);
        // Clicks on all its widgets and beside them stay.
        let clicks = |from: &Value| {
            let mut own = Value::Table(Table::new());
            for path in [&["actions"][..], &["dead_zone", "actions"]] {
                if let Some(clicks) = path.iter().try_fold(from, |v, k| v.get(k)).filter(|v| v.is_table()) {
                    put(&mut own, path, Some(clicks.clone())).expect("a table");
                }
            }
            own
        };
        if let Some(from) = get(user, bar_id) {
            merge(&mut bar, clicks(from));
            for (name, from) in from.get("monitor").and_then(Value::as_table).into_iter().flatten() {
                let mut own = clicks(from);
                if own.as_table().is_some_and(|own| !own.is_empty()) {
                    put(&mut own, &["match"], from.get("match").cloned()).expect("a table");
                    put(&mut bar, &["monitor", name], Some(own)).expect("a table");
                }
            }
        }
        let widgets: Table = settings::widgets_on(&bar)
            .into_iter()
            .filter_map(|id| {
                let base = built_in()["widget"].get(id);
                let mut own = at(user, &["widget".into(), id.into()]).and_then(Value::as_table).cloned().unwrap_or_default();
                own.retain(|key, _| !visual(key));
                own.extend(self.widget.get(id).and_then(Value::as_table).cloned().unwrap_or_default());
                (base.is_some() || !own.is_empty()).then(|| (id.into(), over(base, &own)))
            })
            .collect();
        let preset = Table::from_iter([("settings".into(), bar), ("widgets".into(), widgets.into())]);
        let id = bar_id.trim_start_matches("bar.");
        let mut out = bars::changes(&preset.into(), id).unwrap_or_default();

        let keys = |v: Option<&Value>| -> Vec<String> {
            let table = v.and_then(Value::as_table);
            table.into_iter().flat_map(Table::keys).cloned().collect()
        };
        let dock = over(built_in().get("dock"), &self.dock);
        let mut names = [keys(Some(&dock)), keys(user.get("dock"))].concat();
        names.sort();
        names.dedup();
        names.retain(|key| !["pinned", "monitor"].contains(&key.as_str()));
        out.extend(
            names
                .into_iter()
                .map(|key| (vec!["dock".into(), key.clone()], dock.get(&key).cloned())),
        );
        for monitor in keys(get(user, "dock.monitor")) {
            let path = ["dock", "monitor", &monitor].map(String::from);
            for key in keys(at(user, &path)).into_iter().filter(|key| !["pinned", "match"].contains(&key.as_str())) {
                out.push(([&path[..], &[key]].concat(), None));
            }
        }

        let mut paths = vec![];
        for style in all() {
            leaves(&style.rest, &[], &mut paths);
        }
        paths.sort();
        paths.dedup();
        let rest = Value::Table(self.rest.clone());
        out.extend(paths.into_iter().map(|path| {
            let value = at(&rest, &path).or_else(|| at(built_in(), &path)).cloned();
            (path, value)
        }));

        for section in ["appearance", "animations", "layout"] {
            let path = vec!["rougarou".into(), section.into()];
            let mut value = self.windows[section].clone();
            // Without it the keys for tab groups do nothing.
            if section == "layout" && let Some(on) = get(windows, "layout.tab_grouping") {
                value.as_table_mut().expect("a section").insert("tab_grouping".into(), on.clone());
            }
            out.push((path, Some(value)));
        }
        out
    }

    /// Whether the desktop is this one. `windows` has the compositor's settings.
    pub fn worn(&self, user: &Value, windows: &Value, bar_id: &str) -> bool {
        let now = settings::all(user.clone());
        let mut wanted = windows.clone();
        // Other colors are still the same style.
        let changes = self.changes(user, windows, bar_id);
        let same = changes.into_iter().filter(|(path, _)| path[0] != "theme").all(|(path, value)| {
            if path[0] == "rougarou" {
                return put(&mut wanted, &path[1..], value).is_ok();
            }
            at(&now, &path) == value.as_ref()
        });
        // A default that is written out is still the same.
        same && matches!((effective(windows), effective(&wanted)), (Ok(a), Ok(b)) if a == b)
    }
}

/// Makes workspaces start in another layout than they would after `changes`. `windows` is what the compositor has now.
pub fn start_in(changes: &mut Vec<Change>, windows: &Value, layout: &str) {
    let path = ["rougarou", "layout"].map(String::from);
    let section = changes.iter().position(|(p, _)| *p == path).and_then(|i| changes.remove(i).1);
    let section = section.or_else(|| windows.get("layout").cloned());
    let mut section = section.and_then(|s| s.as_table().cloned()).unwrap_or_default();
    section.insert("default".into(), layout.into());
    // One that is left out of the list could not be used.
    if let Some(all) = section.get_mut("enabled_layouts").and_then(Value::as_array_mut)
        && !all.iter().any(|l| l.as_str() == Some(layout))
    {
        all.push(layout.into());
    }
    changes.push((path.into(), Some(section.into())));
}

impl Shell {
    /// `colors` and `layout` are for those who want others than the ones it comes with.
    pub fn use_style(&mut self, id: &str, colors: Option<&Colors>, layout: Option<&str>) -> Result<()> {
        let style = all().iter().find(|s| s.id == id).ok_or("There is no such style.")?;
        let windows = Editor::open()?.document;
        let mut changes = style.changes(&settings::read_values(None)?, &windows, &self.settings.bar_id);
        changes.extend(colors.map(Colors::changes).unwrap_or_default());
        if let Some(layout) = layout {
            start_in(&mut changes, &windows, layout);
        }
        self.restyle(&changes, None, vec![])
    }
}

#[cfg(test)]
use super::profiles::{Part, part};

#[test]
fn a_desktop_can_start_in_another_layout() {
    let windows: Value = toml::from_str("[layout]\ntab_grouping=true\nenabled_layouts=['dwindle']").unwrap();
    let started = |mut changes: Vec<Change>| {
        start_in(&mut changes, &windows, "floating");
        let mut all = changes.into_iter().filter(|(path, _)| path[..] == ["rougarou", "layout"]);
        let layout = all.next().unwrap().1.unwrap();
        assert!(all.next().is_none());
        effective(&Table::from_iter([("layout".into(), layout)]).into()).unwrap()["layout"].clone()
    };
    let own = started(vec![]);
    assert_eq!((own["default"].as_str(), own["tab_grouping"].as_bool()), (Some("floating"), Some(true)));
    assert_eq!(own["enabled_layouts"].as_array().unwrap().len(), 2);
    let user = Value::Table(Table::new());
    for style in all() {
        let layout = started(style.changes(&user, &windows, "bar.default"));
        assert_eq!((layout["default"].as_str(), layout["enabled_layouts"].as_array().unwrap().len()), (Some("floating"), 5));
    }
}

#[test]
fn a_style_replaces_the_look_and_nothing_else() {
    let user: Value = toml::from_str(
        "shell.font_family='Mine'\nshell.panel.transparency_mode='soft'\nlocation.address='Home'\nwidget.clock.color='error'
widget.clock.format='{:%H}'
        widget.clock.timezone='Asia/Tokyo'\nwidget.clock.actions.left='exec mine'\nwidget.tray.hidden=['spam']\n
        [bar.default]\nposition='left'\ndead_zone.actions.left='exec beside'\nactions.left='exec all'\n[bar.default.monitor.DP-1]\nthickness=90\n[bar.default.monitor.DP-2]\nthickness=90\nmatch='DP-4'\nactions.left='exec there'
        [dock]\npinned=['kitty']\nshadow_size=3\n[dock.monitor.DP-1]\npinned=['foot']\nmatch='DP-3'\nauto_hide=true
        [bar_presets.Mine.settings]\nposition='right'",
    )
    .unwrap();
    let keys: Value = toml::from_str("[layout]\ntab_grouping=true").unwrap();
    for style in all() {
        let mut now = user.clone();
        put(&mut now, &["rougarou"], Some(Table::new().into())).unwrap();
        assert!(!style.worn(&user, &now["rougarou"], "bar.default"));
        for (path, value) in style.changes(&user, &keys, "bar.default") {
            // Keys, rules, scratchpads, monitors and the like are in other sections.
            assert!(path[0] != "rougarou" || ["appearance", "animations", "layout"].contains(&path[1].as_str()));
            put(&mut now, &path, value).unwrap();
        }
        // Styles and profiles share no setting.
        let mut changed = vec![];
        for doc in [&now, &user] {
            leaves(doc.as_table().unwrap(), &[], &mut changed);
        }
        // A default that is written out changes nothing.
        let full = [&now, &user].map(|doc| settings::all(doc.clone()));
        for path in changed.iter().filter(|path| path[0] != "rougarou" && at(&full[0], path) != at(&full[1], path)) {
            assert!(part(path) != Part::Function, "{} {path:?}", style.id);
        }
        let windows = now.as_table_mut().unwrap().remove("rougarou").unwrap();
        for other in all() {
            let same = other.id == style.id;
            assert_eq!(other.worn(&now, &windows, "bar.default"), same, "{}", other.id);
        }
        // Both halves are settings that their readers take.
        settings::Settings::from_values(&now).unwrap();
        effective(&windows).unwrap();
        for (path, kept) in [
            ("shell.font_family", "Mine"),
            ("location.address", "Home"),
            ("widget.clock.timezone", "Asia/Tokyo"),
            ("widget.clock.actions.left", "exec mine"),
            ("bar.default.dead_zone.actions.left", "exec beside"),
            ("bar.default.actions.left", "exec all"),
            ("bar_presets.Mine.settings.position", "right"),
        ] {
            assert_eq!(get(&now, path).and_then(Value::as_str), Some(kept));
        }
        assert_eq!(now["widget"]["tray"]["hidden"][0].as_str(), Some("spam"));
        let layout = &effective(&windows).unwrap()["layout"];
        assert_eq!(layout["tab_grouping"].as_bool(), Some(true));
        assert_eq!(layout["enabled_layouts"].as_array().unwrap().len(), 5);
        assert_eq!(now["dock"]["pinned"][0].as_str(), Some("kitty"));
        let monitor = now["dock"]["monitor"]["DP-1"].as_table().unwrap();
        assert_eq!(monitor.keys().collect::<Vec<_>>(), ["match", "pinned"]);
        assert!(now["dock"].get("shadow_size").is_none());
        let bars = now["bar"]["default"]["monitor"].as_table().unwrap();
        assert_eq!(bars.keys().collect::<Vec<_>>(), ["DP-2"]);
        assert_eq!(bars["DP-2"], toml::from_str("match='DP-4'\nactions.left='exec there'").unwrap());
        assert!(now["widget"]["clock"].get("color").is_none());
        assert!(get(&now, "widget.clock.format").and_then(Value::as_str) != Some("{:%H}"));
        // A name that is spelled wrong would be ignored without a word.
        let known = |base: &str, own: &Table| {
            let base = get(built_in(), base).unwrap();
            own.keys()
                .filter(|key| !["capsule_radius"].contains(&key.as_str()))
                .all(|key| base.get(key).is_some())
        };
        assert!(known("bar.default", &style.bar) && known("dock", &style.dock));
        let mut paths = vec![];
        leaves(&style.rest, &[], &mut paths);
        assert!(paths.iter().all(|path| at(built_in(), path).is_some()));
    }
}
