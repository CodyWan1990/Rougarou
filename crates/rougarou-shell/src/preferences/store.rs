//! Reads and writes the settings behind the window: the shell's files, and the compositor's under `rougarou`.
use super::super::{Result, apps, settings};
use super::catalog;
use crate::config::editor::Editor;
use toml::Value;

pub type Path = Vec<String>;
pub type Change = (Path, Option<Value>);

pub fn path(text: &str) -> Path {
    text.split('.').map(String::from).collect()
}

fn table() -> Value {
    Value::Table(Default::default())
}

fn at<'a>(doc: &'a Value, path: &[String]) -> Option<&'a Value> {
    path.iter().try_fold(doc, |v, k| v.get(k))
}

pub fn number(value: &Value) -> Option<f64> {
    value
        .as_float()
        .or_else(|| value.as_integer().map(|n| n as f64))
}

/// A value as a text field shows it.
pub fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Float(n) => trimmed(*n),
        Value::Array(list) => list.iter().map(text).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

pub fn trimmed(n: f64) -> String {
    let text = format!("{n:.3}");
    text.trim_end_matches('0').trim_end_matches('.').into()
}

/// Two numbers, like "1920, 0".
pub fn pair(text: &str) -> Option<[f64; 2]> {
    let (x, y) = text.split_once(',')?;
    let pair = [x.trim().parse::<f64>().ok()?, y.trim().parse().ok()?];
    pair.iter().all(|n| n.is_finite()).then_some(pair)
}

pub fn join(argv: &[String]) -> String {
    argv.iter()
        .map(|word| {
            if !word.is_empty()
                && !word.contains(|c: char| c.is_whitespace() || "\"'\\".contains(c))
            {
                return word.clone();
            }
            format!("\"{}\"", word.replace('\\', "\\\\").replace('"', "\\\""))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Where the order of a table's entries is kept.
fn ordered(path: &[String]) -> Path {
    let mut path = path.to_vec();
    if let Some(last) = path.last_mut() {
        last.push_str("_order");
    }
    path
}

fn table_at(doc: &Value, path: &[String]) -> bool {
    at(doc, path).is_some_and(Value::is_table)
}

/// The setting a monitor's own value stands in for.
pub fn inherited(path: &[String]) -> Option<Path> {
    let word = |i: usize| path.get(i).map(String::as_str);
    let from = match (word(0), word(1), word(2)) {
        (Some("bar"), _, Some("monitor")) => 2,
        (Some("dock"), Some("monitor"), _) => 1,
        _ => return None,
    };
    (path.len() > from + 2).then(|| {
        path[..from]
            .iter()
            .chain(&path[from + 2..])
            .cloned()
            .collect()
    })
}

/// An entry of a list that is open in a sheet. Its settings go by the path `#.key`.
#[derive(Clone)]
pub struct Draft {
    pub list: Path,
    /// Where it is in the list, unless it is new.
    pub index: Option<usize>,
    pub table: toml::Table,
}

pub struct Store {
    pub draft: Option<Draft>,
    base: Value,
    saved: Value,
    merged: Value,
    pub paw: Option<Editor>,
    paw_base: Value,
    paw_values: Value,
    /// A value being dragged, not saved yet.
    pub live: Option<(Path, Value)>,
    /// Why the compositor's settings cannot be shown.
    pub notice: String,
}

impl Default for Store {
    fn default() -> Self {
        Self::new(table(), table(), None)
    }
}

impl Store {
    pub fn new(files: Value, saved: Value, paw: Option<Editor>) -> Self {
        let mut user = files.clone();
        settings::merge(&mut user, saved.clone());
        let mut base = settings::defaults(&user);
        settings::merge(&mut base, files);
        let mut merged = base.clone();
        settings::merge(&mut merged, saved.clone());
        let mut store = Self {
            base,
            saved,
            merged,
            paw,
            paw_base: table(),
            paw_values: table(),
            draft: None,
            live: None,
            notice: String::new(),
        };
        store.compositor();
        store
    }

    #[cfg(test)]
    pub fn saved_with(&mut self, key: &str, value: Value) -> Self {
        crate::config::editor::put(&mut self.saved, &path(key), Some(value)).unwrap();
        Self::new(table(), self.saved.clone(), self.paw.take())
    }

    pub fn load() -> Self {
        let mut notices = Vec::new();
        let (files, saved) = match settings::layers() {
            Ok(layers) => layers,
            Err(err) => {
                tracing::warn!(%err, "could not read shell settings layers");
                notices.push(err.to_string());
                (table(), table())
            }
        };
        let paw = match Editor::open() {
            Ok(editor) => Some(editor),
            Err(err) => {
                tracing::warn!(%err, "could not open compositor config editor");
                notices.push(err.to_string());
                None
            }
        };
        Self {
            notice: notices.join(" "),
            ..Self::new(files, saved, paw)
        }
    }

    fn compositor(&mut self) {
        let Some(editor) = &self.paw else { return };
        self.paw_base = editor.base().unwrap_or_else(|err| {
            tracing::warn!(%err, "could not load compositor base config");
            table()
        });
        self.paw_values =
            crate::config::editor::effective(&editor.document).unwrap_or_else(|err| {
                tracing::warn!(%err, "could not compute effective compositor config");
                editor.document.clone()
            });
    }

    /// The setting's value, whether set here, inherited or built in.
    pub fn get(&self, path: &[String]) -> Option<Value> {
        if let Some((live, value)) = &self.live
            && live == path
        {
            return Some(value.clone());
        }
        if path.first().is_some_and(|p| p == "rougarou") {
            return self.compositor_value(&path[1..]);
        }
        if let [root, key] = path
            && root == "#"
        {
            return self.draft.as_ref()?.table.get(key).cloned();
        }
        self.own(path)
            .filter(|value| !self.blank(path, value))
            .or_else(|| self.get(&inherited(path)?))
            .or_else(|| {
                let [root, id, key @ ..] = path else {
                    return None;
                };
                if root == "widget"
                    && let [key] = key
                    && let Some(key) = catalog::shared(&self.kind(id), key)
                    && let Some(bar) =
                        self.own(&["bar".into(), catalog::bar(self).into(), key.into()])
                {
                    return Some(bar);
                }
                (root == "widget")
                    .then(|| catalog::widget_default(&self.kind(id), &key.join(".")))
                    .flatten()
            })
    }

    /// Takes back what makes a widget look unlike the others on its bar, as far as it was set here.
    pub fn own_look(&self, id: &str) -> Vec<Change> {
        let whole = |key: &str| vec!["widget".to_string(), id.into(), key.into()];
        let kind = self.kind(id);
        let set = self.table(&format!("widget.{id}"));
        set.keys()
            .filter(|key| catalog::looks(&kind, key))
            .map(|key| whole(key))
            .filter(|path| self.overridden(path) && self.own(path).is_some_and(|now| !self.blank(path, &now)))
            .map(|path| {
                // What a file says would come back, so there it is an empty text that follows the bar.
                let empty = Some(Value::from("")).filter(|v| at(&self.base, &path).is_some() && self.blank(&path, v));
                (path, empty)
            })
            .collect()
    }

    /// An empty text that leaves a widget with the look of its bar. For lines it means none.
    fn blank(&self, path: &[String], value: &Value) -> bool {
        matches!(path, [root, id, key] if root == "widget"
            && value.as_str() == Some("")
            && !["capsule_border", "underline"].contains(&key.as_str())
            && catalog::looks(&self.kind(id), key))
    }

    /// The value written for exactly this setting.
    pub fn own(&self, path: &[String]) -> Option<Value> {
        if path.first().is_some_and(|p| p == "rougarou") {
            return at(&self.paw.as_ref()?.document, &path[1..]).cloned();
        }
        at(&self.merged, path).cloned()
    }

    pub fn key(&self, key: &str) -> Option<Value> {
        self.get(&path(key))
    }
    pub fn on(&self, key: &str) -> bool {
        self.key(key).and_then(|v| v.as_bool()).unwrap_or(false)
    }
    pub fn table(&self, key: &str) -> toml::Table {
        self.own(&path(key))
            .and_then(|v| v.as_table().cloned())
            .unwrap_or_default()
    }

    pub fn list(&self, path: &[String]) -> Vec<Value> {
        self.get(path)
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
    }

    pub fn strings(&self, path: &[String]) -> Vec<String> {
        self.get(path)
            .and_then(|v| v.as_array().map(|list| list.iter().map(text).collect()))
            .unwrap_or_default()
    }

    /// The entries of a list, or of a table with its order beside it, by name.
    pub fn entries(&self, path: &[String]) -> Vec<(String, toml::Table)> {
        match self.get(path) {
            Some(Value::Array(list)) => list
                .iter()
                .enumerate()
                .filter_map(|(i, entry)| Some((i.to_string(), entry.as_table()?.clone())))
                .collect(),
            Some(Value::Table(table)) => {
                let order = self.strings(&ordered(path));
                let mut names: Vec<_> = table.keys().cloned().collect();
                names
                    .sort_by_key(|name| order.iter().position(|n| n == name).unwrap_or(usize::MAX));
                names
                    .into_iter()
                    .filter_map(|name| Some((name.clone(), table.get(&name)?.as_table()?.clone())))
                    .collect()
            }
            _ => vec![],
        }
    }

    /// The changes that write one entry of a list, or take it out.
    pub fn entry(
        &self,
        list: &[String],
        index: Option<usize>,
        table: Option<toml::Table>,
    ) -> Vec<Change> {
        let mut entries = self.entries(list);
        if !self.named(list) {
            match (index.filter(|i| *i < entries.len()), table) {
                (Some(i), Some(table)) => entries[i].1 = table,
                (Some(i), None) => {
                    entries.remove(i);
                }
                (None, Some(table)) => entries.push((String::new(), table)),
                (None, None) => return vec![],
            }
            return vec![(
                list.to_vec(),
                Some(Value::Array(
                    entries
                        .into_iter()
                        .map(|(_, table)| Value::Table(table))
                        .collect(),
                )),
            )];
        }
        let at = |name: &str| {
            list.iter()
                .cloned()
                .chain([name.to_string()])
                .collect::<Path>()
        };
        let order = |names: Vec<String>| (ordered(list), Some(Value::from(names)));
        let mut names: Vec<String> = entries.iter().map(|(name, _)| name.clone()).collect();
        match (index.and_then(|i| names.get(i).cloned()), table) {
            (Some(name), Some(table)) => table
                .into_iter()
                .map(|(key, value)| {
                    let mut path = at(&name);
                    path.push(key);
                    (path, Some(value))
                })
                .collect(),
            // One that a file defines can only be switched off here.
            (Some(name), None) if table_at(&self.base, &at(&name)) => {
                let mut path = at(&name);
                path.push("enabled".into());
                vec![(path, Some(false.into()))]
            }
            (Some(name), None) => {
                names.retain(|n| *n != name);
                vec![(at(&name), None), order(names)]
            }
            (None, Some(mut table)) => {
                let wanted = table
                    .remove("name")
                    .map(|n| text(&n))
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or("custom".into());
                let mut name = wanted.clone();
                let mut n = 2;
                while names.contains(&name) {
                    name = format!("{wanted}-{n}");
                    n += 1;
                }
                names.push(name.clone());
                vec![(at(&name), Some(Value::Table(table))), order(names)]
            }
            (None, None) => vec![],
        }
    }

    fn named(&self, list: &[String]) -> bool {
        matches!(list.last().map(String::as_str), Some("behavior" | "filter"))
    }

    pub fn swap(&self, list: &[String], a: usize, b: usize) -> Vec<Change> {
        let mut entries = self.entries(list);
        if a.max(b) >= entries.len() {
            return vec![];
        }
        entries.swap(a, b);
        if self.named(list) {
            return vec![(
                ordered(list),
                Some(Value::from(
                    entries
                        .into_iter()
                        .map(|(name, _)| name)
                        .collect::<Vec<_>>(),
                )),
            )];
        }
        vec![(
            list.to_vec(),
            Some(Value::Array(
                entries
                    .into_iter()
                    .map(|(_, table)| Value::Table(table))
                    .collect(),
            )),
        )]
    }

    /// Turns changes to the open entry into changes to its list. A new entry waits until it is added.
    pub fn settle(&mut self, changes: Vec<Change>) -> Vec<Change> {
        let mut out = vec![];
        let mut edited = vec![];
        for (path, value) in changes {
            let Some(draft) = self.draft.as_mut().filter(|_| path[0] == "#") else {
                out.push((path, value));
                continue;
            };
            match &value {
                Some(v) => {
                    draft.table.insert(path[1].clone(), v.clone());
                }
                None => {
                    draft.table.remove(&path[1]);
                }
            }
            edited.push((path[1].clone(), value));
        }
        if !edited.is_empty()
            && let Some(draft) = &self.draft
            && let Some(index) = draft.index
        {
            if self.named(&draft.list) {
                if let Some((name, _)) = self.entries(&draft.list).get(index) {
                    for (key, value) in edited {
                        let mut path = draft.list.clone();
                        path.push(name.clone());
                        path.push(key);
                        out.push((path, value));
                    }
                }
            } else {
                out.extend(self.entry(&draft.list, Some(index), Some(draft.table.clone())));
            }
        }
        out
    }

    /// The type of a bar widget.
    pub fn kind(&self, id: &str) -> String {
        self.own(&["widget".into(), id.into(), "type".into()])
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_else(|| id.into())
    }

    fn compositor_value(&self, path: &[String]) -> Option<Value> {
        match path {
            [root, name, key] if root == "monitors" => {
                let none = table();
                let entry = self
                    .paw
                    .as_ref()?
                    .document
                    .get("monitors")
                    .and_then(Value::as_array)
                    .and_then(|all| {
                        all.iter()
                            .find(|m| m.get("connector").and_then(Value::as_str) == Some(name))
                    })
                    .unwrap_or(&none);
                match key.as_str() {
                    "mode" => {
                        let Some([w, h]) = entry
                            .get("resolution")
                            .and_then(Value::as_array)
                            .map(Vec::as_slice)
                        else {
                            return Some("auto".into());
                        };
                        let rate = entry
                            .get("refresh")
                            .and_then(number)
                            .map(|hz| format!("@{}", trimmed(hz)))
                            .unwrap_or_default();
                        Some(format!("{}x{}{rate}", text(w), text(h)).into())
                    }
                    "position" => Some(text(entry.get("position")?).into()),
                    _ => entry.get(key).cloned().or_else(|| {
                        Some(match key.as_str() {
                            "scale" => 1f64.into(),
                            "transform" => "normal".into(),
                            "vrr" => "automatic".into(),
                            "focus_at_startup" => false.into(),
                            "mirror" => "".into(),
                            _ => return None,
                        })
                    }),
                }
            }
            [root, name, key] if root == "scratchpads" => {
                let pad = at(&self.paw.as_ref()?.document, &path[..2])
                    .cloned()
                    .unwrap_or_else(|| {
                        let _ = name;
                        table()
                    });
                let size = |i: usize, default: f64| {
                    pad.get("size")
                        .and_then(|s| s.get(i))
                        .and_then(number)
                        .unwrap_or(default)
                };
                Some(match key.as_str() {
                    "command" => join(
                        &pad.get("command")?
                            .as_array()?
                            .iter()
                            .map(text)
                            .collect::<Vec<_>>(),
                    )
                    .into(),
                    "width" => size(0, 75.).into(),
                    "height" => size(1, 60.).into(),
                    "position" => text(pad.get("position")?).into(),
                    "margin" => pad.get(key).cloned().unwrap_or(24.into()),
                    "edge" => pad.get(key).cloned().unwrap_or("top".into()),
                    "center" | "autostart" | "hide_on_focus_loss" => {
                        pad.get(key).cloned().unwrap_or(false.into())
                    }
                    _ => pad.get(key).cloned()?,
                })
            }
            // Written only when set: the effective values would hide that these follow the shared one.
            [root, key]
                if root == "appearance" && matches!(key.as_str(), "window_blur" | "shell_blur") =>
            {
                at(&self.paw.as_ref()?.document, path).cloned()
            }
            _ => at(&self.paw_values, path)
                .or_else(|| at(&self.paw.as_ref()?.document, path))
                .cloned()
                .or_else(|| (path == ["theme", "cursor_size"]).then(|| 24.into())),
        }
    }

    /// Whether a change made here is what decides this setting.
    pub fn overridden(&self, path: &[String]) -> bool {
        if path.first().is_some_and(|p| p == "rougarou") {
            let own = !matches!(
                path.get(1).map(String::as_str),
                Some("monitors" | "scratchpads" | "bindings")
            );
            return own
                && self.paw.as_ref().is_some_and(|paw| {
                    at(&paw.document, &path[1..]) != at(&self.paw_base, &path[1..])
                });
        }
        !path.is_empty()
            && at(&self.saved, path).is_some()
            && at(&self.merged, path).filter(|now| !self.blank(path, now)) != at(&self.base, path)
    }

    /// Whether this came from the window rather than from a file the user wrote.
    pub fn made_here(&self, path: &[String]) -> bool {
        at(&self.saved, path).is_some() && at(&self.base, path).is_none()
    }

    /// `a&b` needs both, `a,b` either; `key`, `!key` and `key=value` test one setting, `~` being `root`.
    pub fn holds(&self, when: &str, root: &[String]) -> bool {
        when.is_empty()
            || when.split(',').any(|all| {
                all.split('&').all(|test| {
                    let (test, wanted) = match test.strip_prefix('!') {
                        Some(rest) => (rest, false),
                        None => (test, true),
                    };
                    let (key, value) = test
                        .split_once('=')
                        .map_or((test, None), |(k, v)| (k, Some(v)));
                    let found = self.get(&resolve(key, root));
                    wanted
                        == match (value, found) {
                            (Some(value), found) => found.is_some_and(|v| text(&v) == value),
                            (None, None) => false,
                            (None, Some(Value::Boolean(on))) => on,
                            (None, Some(Value::String(text))) => !text.trim().is_empty(),
                            (None, Some(Value::Array(list))) => !list.is_empty(),
                            (None, Some(other)) => number(&other).is_none_or(|n| n != 0.),
                        }
                })
            })
    }

    /// Saves changes together. Returns whether the shell's own settings are among them.
    pub fn apply(&mut self, mut changes: Vec<Change>) -> Result<bool> {
        self.live = None;
        let linked: Vec<Change> = changes
            .iter()
            .flat_map(|(path, value)| self.linked(path, value.as_ref()))
            .collect();
        // Without the compositor's file there is nothing to keep in step.
        if self.paw.is_some() {
            changes.extend(linked);
        }
        let (paw, shell): (Vec<Change>, Vec<Change>) = changes
            .into_iter()
            .partition(|(path, _)| path.first().is_some_and(|p| p == "rougarou"));
        if !paw.is_empty() {
            let changes = self.compositor_changes(paw)?;
            self.paw
                .as_mut()
                .ok_or("The compositor's settings are not available")?
                .change(&changes)?;
            self.compositor();
        }
        if shell.is_empty() {
            return Ok(false);
        }
        settings::edit(&shell)?;
        Ok(true)
    }

    fn compositor_changes(&self, changes: Vec<Change>) -> Result<Vec<Change>> {
        const PAIR: &str = "A position is two numbers, like \"1920, 0\".";
        let doc = &self
            .paw
            .as_ref()
            .ok_or("The compositor's settings are not available")?
            .document;
        let mut monitors = doc
            .get("monitors")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let named =
            |v: &Value, name: &str| v.get("connector").and_then(Value::as_str) == Some(name);
        let (mut out, mut moved): (Vec<Change>, _) = (vec![], false);
        for (path, value) in changes {
            let path = path[1..].to_vec();
            let value = value.filter(|v| v.as_str().is_none_or(|s| !s.trim().is_empty()));
            let whole = |key: &str| {
                self.compositor_value(&super::store::path(key))
                    .as_ref()
                    .and_then(number)
                    .unwrap_or(0.) as i64
            };
            match path
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .as_slice()
            {
                ["monitors", name, key] => {
                    moved = true;
                    if *key == "focus_at_startup" {
                        for m in &mut monitors {
                            m.as_table_mut().map(|t| t.remove(*key));
                        }
                    }
                    let index = monitors
                        .iter()
                        .position(|m| named(m, name))
                        .unwrap_or_else(|| {
                            monitors.push(Value::Table(toml::Table::from_iter([(
                                "connector".into(),
                                Value::from(*name),
                            )])));
                            monitors.len() - 1
                        });
                    let entry = monitors[index].as_table_mut().ok_or("Expected a monitor")?;
                    match (*key, value) {
                        ("mode", value) => {
                            entry.remove("resolution");
                            entry.remove("refresh");
                            if let Some(mode) = value
                                .as_ref()
                                .and_then(Value::as_str)
                                .filter(|m| *m != "auto")
                            {
                                let (size, rate) = mode.split_once('@').unwrap_or((mode, ""));
                                let (w, h) = size.split_once('x').ok_or("Unknown display mode")?;
                                entry.insert(
                                    "resolution".into(),
                                    Value::Array(vec![
                                        w.parse::<i64>()?.into(),
                                        h.parse::<i64>()?.into(),
                                    ]),
                                );
                                if !rate.is_empty() {
                                    entry.insert("refresh".into(), rate.parse::<f64>()?.into());
                                }
                            }
                        }
                        ("position", Some(value)) => {
                            let [x, y] = pair(&text(&value)).ok_or(PAIR)?;
                            entry.insert(
                                "position".into(),
                                Value::Array(vec![
                                    (x.round() as i64).into(),
                                    (y.round() as i64).into(),
                                ]),
                            );
                        }
                        (_, Some(value)) => {
                            entry.insert(key.to_string(), value);
                        }
                        (_, None) => {
                            entry.remove(*key);
                        }
                    }
                    continue;
                }
                ["scratchpads", name, key @ ("width" | "height")] => {
                    let read = |side: &str| {
                        self.compositor_value(&[
                            "scratchpads".into(),
                            name.to_string(),
                            side.into(),
                        ])
                    };
                    let mut size =
                        [read("width"), read("height")].map(|v| v.unwrap_or(60.0.into()));
                    size[usize::from(*key == "height")] = value.unwrap_or(60.0.into());
                    out.push((
                        vec!["scratchpads".into(), name.to_string(), "size".into()],
                        Some(Value::Array(size.into())),
                    ));
                    continue;
                }
                ["scratchpads", name, "center"] if value == Some(true.into()) => {
                    out.push((
                        vec!["scratchpads".into(), name.to_string(), "position".into()],
                        None,
                    ));
                }
                ["scratchpads", name, "position"] if value.is_some() => {
                    let [x, y] = pair(&value.map(|v| text(&v)).unwrap_or_default()).ok_or(PAIR)?;
                    out.push((
                        vec!["scratchpads".into(), name.to_string(), "center".into()],
                        Some(false.into()),
                    ));
                    out.push((path, Some(Value::Array(vec![x.into(), y.into()]))));
                    continue;
                }
                ["scratchpads", _, "command"] => {
                    let argv = apps::parse_command(&value.map(|v| text(&v)).unwrap_or_default())?;
                    out.push((path, Some(Value::try_from(argv)?)));
                    continue;
                }
                // The focus ring sits inside the gap, so each pushes the other along.
                ["appearance", "gaps"] => {
                    if let Some(gaps) = value.as_ref().and_then(Value::as_integer)
                        && whole("appearance.focus_ring_width") > gaps
                    {
                        out.push((
                            super::store::path("appearance.focus_ring_width"),
                            Some(gaps.into()),
                        ));
                    }
                }
                ["appearance", "focus_ring_width"] => {
                    if let Some(ring) = value.as_ref().and_then(Value::as_integer)
                        && ring > whole("appearance.gaps")
                    {
                        out.push((super::store::path("appearance.gaps"), Some(ring.into())));
                    }
                }
                ["appearance", name @ ("shadow" | "blur")] if value == Some(true.into()) => {
                    let key = format!("appearance.{name}_radius");
                    if whole(&key) == 0 {
                        out.push((
                            super::store::path(&key),
                            Some(if *name == "blur" { 8 } else { 12 }.into()),
                        ));
                    }
                }
                // These lived one level up once, and would shadow the new place.
                ["layout", "scrolling", key]
                    if doc.get("layout").and_then(|l| l.get(key)).is_some() =>
                {
                    out.push((vec!["layout".into(), key.to_string()], None))
                }
                _ => (),
            }
            out.push((path, value));
        }
        if moved {
            monitors.retain(|m| m.as_table().is_none_or(|t| t.len() > 1));
            out.push((vec!["monitors".into()], Some(Value::Array(monitors))));
        }
        Ok(out)
    }

    /// Settings the windows share with the shell, kept in step with it.
    fn linked(&self, from: &[String], value: Option<&Value>) -> Vec<Change> {
        let to = |key: &str, value: Option<Value>| (path(&format!("rougarou.{key}")), value);
        let n = value.and_then(number);
        match from.join(".").as_str() {
            // Until it is set, the slide between workspaces follows the windows. Here each has its own switch.
            "rougarou.animations.enabled" => {
                let slide = path("rougarou.animations.workspaces");
                match self.own(&slide) {
                    None => vec![(slide.clone(), self.get(&slide))],
                    Some(_) => vec![],
                }
            }
            "shell.font_family" => {
                let size = self
                    .key("rougarou.theme.font")
                    .and_then(|f| {
                        f.as_str()?
                            .rsplit_once(' ')
                            .map(|(_, size)| size.to_string())
                    })
                    .filter(|s| s.parse::<f64>().is_ok())
                    .unwrap_or("11".into());
                vec![to(
                    "theme.font",
                    value
                        .and_then(Value::as_str)
                        .filter(|f| !f.is_empty())
                        .map(|f| format!("{f} {size}").into()),
                )]
            }
            "shell.shadow.alpha" => vec![to(
                "appearance.shadow_opacity",
                n.map(|n| n.clamp(0., 1.).into()),
            )],
            "shell.shadow.direction" => {
                let toward = |less: &str, more: &str| {
                    value.and_then(Value::as_str).map(|d| {
                        if d.contains(less) {
                            -4
                        } else if d.contains(more) {
                            4
                        } else {
                            0
                        }
                        .into()
                    })
                };
                vec![
                    to("appearance.shadow_offset_x", toward("left", "right")),
                    to("appearance.shadow_offset_y", toward("up", "down")),
                ]
            }
            "shell.shadow.size" => {
                let mut out = vec![to(
                    "appearance.shadow_radius",
                    n.map(|n| (n.round().clamp(0., 64.) as i64).into()),
                )];
                let off = self.own(&path("rougarou.appearance.shadow")) == Some(false.into());
                if value.is_none() || !off {
                    out.push(to("appearance.shadow", n.map(|n| (n > 0.).into())));
                }
                out
            }
            "shell.corner_radius_scale" => vec![to(
                "appearance.corner_radius",
                n.map(|n| ((9. * n).round().clamp(0., 64.) as i64).into()),
            )],
            _ => vec![],
        }
    }
}

/// A registry key, whose `~` stands for the page's own place in the file.
pub fn resolve(key: &str, root: &[String]) -> Path {
    match key.strip_prefix("~.") {
        Some(rest) => root.iter().cloned().chain(path(rest)).collect(),
        None => path(key),
    }
}

#[test]
fn overrides_conditions_and_inheritance_read_through_the_layers() {
    let of = |text: &str| toml::from_str::<Value>(text).unwrap();
    let store = Store::new(
        of("[bar.main]\nthickness=30\n[bar.main.monitor.DP-1]\nradius=4\n[dock]\nicon_size=40"),
        of(
            "[bar.main]\nthickness=36\n[bar.main.monitor.DP-1]\nthickness=20\n[dock]\nicon_size=40\nposition='left'",
        ),
        None,
    );
    let bar = path("bar.main.monitor.DP-1");
    let key = |name: &str| resolve(&format!("~.{name}"), &bar);
    assert_eq!(store.get(&key("thickness")), Some(20.into()));
    assert_eq!(store.get(&key("padding")), Some(0.into()));
    assert!(store.own(&key("padding")).is_none() && store.own(&path("bar.default")).is_none());
    // Saving what the file already says is no override.
    assert!(
        store.overridden(&path("bar.main.thickness"))
            && store.overridden(&path("dock.position"))
            && !store.overridden(&path("dock.icon_size"))
    );
    assert!(
        store.holds("~.radius=4&!~.capsule", &bar)
            && store.holds("~.capsule,dock.position=left", &bar)
            && !store.holds("~.capsule", &bar)
    );
    assert_eq!(store.key("widget.clock.show_tooltip"), Some(true.into()));
    assert_eq!(
        join(&["sh".into(), "-c".into(), "a \"b\"".into()]),
        r#"sh -c "a \"b\"""#
    );
    assert_eq!(
        (text(&0.85.into()), text(&2.0.into())),
        ("0.85".into(), "2".into())
    );
}

#[test]
fn entries_keep_their_order_and_those_from_files_are_only_switched_off() {
    let mut store = Store::new(
        table(),
        toml::from_str(
            "[idle]\nbehavior_order=['mine','lock']\n[idle.behavior.mine]\naction='command'",
        )
        .unwrap(),
        None,
    );
    let list = path("idle.behavior");
    assert_eq!(
        store
            .entries(&list)
            .iter()
            .map(|e| e.0.as_str())
            .collect::<Vec<_>>()[..2],
        ["mine", "lock"]
    );
    assert_eq!(
        store.entry(&list, Some(1), None),
        [(path("idle.behavior.lock.enabled"), Some(false.into()))]
    );
    assert_eq!(
        store.entry(&list, Some(0), None)[0],
        (path("idle.behavior.mine"), None)
    );
    let named = toml::from_str("name='mine'\ntimeout=5").unwrap();
    assert_eq!(
        store.entry(&list, None, Some(named))[0].0,
        path("idle.behavior.mine-2")
    );
    let actions = path("shell.session.actions");
    let count = store.entries(&actions).len();
    assert_eq!(
        store.entry(&actions, Some(0), None)[0]
            .1
            .as_ref()
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        count - 1
    );
    store.draft = Some(Draft {
        list: actions.clone(),
        index: Some(1),
        table: store.entries(&actions)[1].1.clone(),
    });
    let saved = store.settle(vec![(path("#.label"), Some("Bye".into()))]);
    assert_eq!(
        (
            saved[0].0.clone(),
            saved[0].1.as_ref().unwrap()[1]["label"].as_str()
        ),
        (actions.clone(), Some("Bye"))
    );
    store.draft.as_mut().unwrap().index = None;
    assert!(
        store
            .settle(vec![(path("#.label"), Some("Later".into()))])
            .is_empty()
    );
}

#[test]
fn compositor_edits_keep_monitors_and_shared_values_in_step() {
    let of = |text: &str| toml::from_str::<Value>(text).unwrap();
    let paw = Editor::sample(of(
        "[appearance]\nfocus_ring_width=2\ngaps=6\n[[monitors]]\nconnector='DP-1'\nposition=[0,0]\nfocus_at_startup=true",
    ));
    let store = Store::new(table(), table(), Some(paw));
    let mode = store
        .compositor_changes(vec![
            (
                path("rougarou.monitors.DP-2.mode"),
                Some("2560x1440@143.9".into()),
            ),
            (
                path("rougarou.monitors.DP-2.focus_at_startup"),
                Some(true.into()),
            ),
            (path("rougarou.monitors.DP-1.position"), Some("".into())),
        ])
        .unwrap();
    let list = mode[0].1.as_ref().unwrap().as_array().unwrap();
    assert_eq!(
        (mode.len(), list.len(), list[0]["connector"].as_str()),
        (1, 1, Some("DP-2"))
    );
    assert_eq!(
        (
            list[0]["resolution"][1].as_integer(),
            list[0]["refresh"].as_float()
        ),
        (Some(1440), Some(143.9))
    );
    assert!(
        store
            .compositor_changes(vec![(
                path("rougarou.monitors.DP-1.position"),
                Some("left".into())
            )])
            .is_err()
    );
    assert_eq!(
        store.key("rougarou.monitors.DP-1.position"),
        Some("0, 0".into())
    );
    let gaps = store
        .compositor_changes(vec![(path("rougarou.appearance.gaps"), Some(1.into()))])
        .unwrap();
    assert_eq!(
        gaps[0],
        (path("appearance.focus_ring_width"), Some(1.into()))
    );
    let slide = path("rougarou.animations.workspaces");
    assert_eq!(
        store.linked(&path("rougarou.animations.enabled"), Some(&true.into())),
        [(slide.clone(), Some(false.into()))]
    );
    let set = Editor::sample(of("[animations]\nworkspaces=true"));
    let set = Store::new(table(), table(), Some(set));
    assert!(set.on("rougarou.animations.workspaces"));
    assert!(set.linked(&path("rougarou.animations.enabled"), Some(&true.into())).is_empty());
    for own in ["shell.animation.enabled", "shell.animation.speed"] {
        assert!(store.linked(&path(own), Some(&1.into())).is_empty());
    }
    assert_eq!(
        store.linked(&path("shell.shadow.direction"), Some(&"down_left".into())),
        [
            (
                path("rougarou.appearance.shadow_offset_x"),
                Some((-4).into())
            ),
            (path("rougarou.appearance.shadow_offset_y"), Some(4.into()))
        ]
    );
}

#[test]
fn clearing_an_optional_key_on_a_named_entry_emits_a_removal() {
    let mut store = Store::new(
        table(),
        toml::from_str("[notification.filter.work]\napp_id='slack'\noverride_duration=6000\n")
            .unwrap(),
        None,
    );
    let list = path("notification.filter");
    let entries = store.entries(&list);
    store.draft = Some(Draft {
        list,
        index: Some(0),
        table: entries[0].1.clone(),
    });
    let changes = store.settle(vec![(path("#.override_duration"), None)]);
    assert_eq!(
        changes,
        vec![(path("notification.filter.work.override_duration"), None)]
    );
}
