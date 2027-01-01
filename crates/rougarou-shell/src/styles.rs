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
fn leaves(table: &Table, at: &[String], out: &mut Vec<Vec<String>>) {
    for (key, value) in table {
        let path = [at, std::slice::from_ref(key)].concat();
        match value {
            Value::Table(table) => leaves(table, &path, out),
            _ => out.push(path),
        }
    }
}

fn at<'a>(doc: &'a Value, path: &[String]) -> Option<&'a Value> {
    path.iter().try_fold(doc, |v, k| v.get(k))
}

/// Whether a setting of a widget says how it looks. The others are what it shows and does, such as clicks and commands.
fn visual(key: &str) -> bool {
    ["capsule", "font_", "color"].iter().any(|start| key.starts_with(start))
        || ["_color", "_opacity", "_scale", "_size", "_spacing"].iter().any(|end| key.ends_with(end))
        || ["look", "style", "scale", "underline", "underline_width", "visualization"].contains(&key)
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
        // Clicks beside the widgets.
        if let Some(clicks) = get(user, bar_id).and_then(|b| b.get("dead_zone")?.get("actions")).and_then(Value::as_table) {
            let own = Table::from_iter([("dead_zone".into(), Table::from_iter([("actions".into(), clicks.clone().into())]).into())]);
            merge(&mut bar, own.into());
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

impl Shell {
    /// `colors` are for those who want others than the ones it comes with.
    pub fn use_style(&mut self, id: &str, colors: Option<&Colors>) -> Result<()> {
        let style = all().iter().find(|s| s.id == id).ok_or("There is no such style.")?;
        let mut changes = style.changes(&settings::read_values(None)?, &Editor::open()?.document, &self.settings.bar_id);
        changes.extend(colors.map(Colors::changes).unwrap_or_default());
        self.restyle(&changes, None, vec![])
    }
}

#[test]
fn a_style_replaces_the_look_and_nothing_else() {
    let user: Value = toml::from_str(
        "shell.font_family='Mine'\nshell.panel.transparency_mode='soft'\nlocation.address='Home'\nwidget.clock.color='error'
        widget.clock.timezone='Asia/Tokyo'\nwidget.clock.actions.left='exec mine'\nwidget.tray.hidden=['spam']\n
        [bar.default]\nposition='left'\ndead_zone.actions.left='exec beside'\n[bar.default.monitor.DP-1]\nthickness=90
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
        assert!(now["bar"]["default"].get("monitor").is_none());
        assert!(now["widget"]["clock"].get("color").is_none());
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
