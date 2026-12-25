use super::*;

use toml::Value;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// What a key can ask the shell for: a name for its label, the message, and its group in Settings.
const SHELL: &[(&str, &str, &str)] = &[
    ("launcher", "panel-toggle launcher", "panels"),
    ("control-center", "panel-toggle control-center", "panels"),
    ("clipboard", "panel-toggle clipboard", "panels"),
    ("session-panel", "panel-toggle session", "panels"),
    ("wallpaper-picker", "panel-toggle wallpaper", "panels"),
    ("themes-open", "panel-toggle themes", "panels"),
    ("settings-toggle", "settings-toggle", "panels"),
    ("window-switcher", "window-switcher", "panels"),
    ("panel-close", "panel-close", "panels"),
    ("bar-toggle", "bar-toggle", "panels"),
    ("dock-toggle", "dock-toggle", "panels"),
    ("screenshot-region", "screenshot-region", "screenshot"),
    ("screenshot-window", "screenshot-window", "screenshot"),
    (
        "screenshot-fullscreen",
        "screenshot-fullscreen",
        "screenshot",
    ),
    ("screenshot-annotate", "screenshot-annotate", "screenshot"),
    ("annotate", "annotate", "screenshot"),
    ("volume-up", "volume-up", "audio"),
    ("volume-down", "volume-down", "audio"),
    ("volume-mute", "volume-mute", "audio"),
    ("mic-mute", "mic-mute", "audio"),
    ("mic-volume-up", "mic-volume-up", "audio"),
    ("mic-volume-down", "mic-volume-down", "audio"),
    ("media-toggle", "media toggle", "audio"),
    ("media-next", "media next", "audio"),
    ("media-previous", "media previous", "audio"),
    ("media-stop", "media stop", "audio"),
    ("media-next-player", "media next-player", "audio"),
    ("media-previous-player", "media previous-player", "audio"),
    ("brightness-up", "brightness-up", "display"),
    ("brightness-down", "brightness-down", "display"),
    ("keyboard-backlight-up", "keyboard-backlight-up", "display"),
    (
        "keyboard-backlight-down",
        "keyboard-backlight-down",
        "display",
    ),
    (
        "keyboard-backlight-toggle",
        "keyboard-backlight-toggle",
        "display",
    ),
    ("nightlight-toggle", "nightlight-toggle", "display"),
    (
        "nightlight-force-toggle",
        "nightlight-force-toggle",
        "display",
    ),
    ("caffeine-toggle", "caffeine-toggle", "display"),
    ("theme-next", "theme-next", "themes"),
    ("theme-previous", "theme-previous", "themes"),
    ("theme-mode-toggle", "theme-mode-toggle", "themes"),
    ("theme-wallpaper-next", "theme-wallpaper-next", "themes"),
    (
        "theme-wallpaper-previous",
        "theme-wallpaper-previous",
        "themes",
    ),
    ("theme-wallpaper-random", "theme-wallpaper-random", "themes"),
    ("wallpaper-next", "wallpaper-next", "themes"),
    ("wallpaper-previous", "wallpaper-previous", "themes"),
    ("wallpaper-random", "wallpaper-random", "themes"),
    (
        "notification-dnd-toggle",
        "notification-dnd-toggle",
        "system",
    ),
    (
        "notification-clear-active",
        "notification-clear-active",
        "system",
    ),
    (
        "notification-invoke-latest",
        "notification-invoke-latest",
        "system",
    ),
    (
        "notification-clear-history",
        "notification-clear-history",
        "system",
    ),
    ("clipboard-clear", "clipboard-clear", "system"),
    ("power-cycle", "power-cycle", "system"),
    ("wifi-toggle", "wifi-toggle", "system"),
    ("bluetooth-toggle", "bluetooth-toggle", "system"),
    ("network-toggle", "network-toggle", "system"),
    ("keyboard-layout-cycle", "keyboard-layout-cycle", "system"),
    ("osd-toggle", "osd-toggle", "system"),
    ("config-reload", "config-reload", "system"),
    ("session-lock", "session lock", "session"),
    ("session-suspend", "session suspend", "session"),
    (
        "session-lock-and-suspend",
        "session lock-and-suspend",
        "session",
    ),
    ("session-logout", "session logout", "session"),
    ("session-reboot", "session reboot", "session"),
    ("session-shutdown", "session shutdown", "session"),
];

/// The groups of the compositor's own shortcuts in Settings, in the order they are shown.
const ACTIONS: &[(&str, &[&str])] = &[
    (
        "focus",
        &[
            "focus_left",
            "focus_right",
            "focus_up",
            "focus_down",
            "swap_left",
            "swap_right",
            "swap_up",
            "swap_down",
        ],
    ),
    (
        "windows",
        &[
            "close_window",
            "toggle_floating",
            "toggle_maximize",
            "toggle_fullscreen",
            "minimize_window",
            "restore_minimized",
            "consume_or_expel_left",
            "consume_or_expel_right",
        ],
    ),
    (
        "layout",
        &[
            "cycle_layout",
            "switch_layout_scrolling",
            "switch_layout_dwindle",
            "switch_layout_master_stack",
            "switch_layout_monocle",
            "switch_layout_floating",
        ],
    ),
    (
        "sizing",
        &[
            "cycle_column_width",
            "decrease_column_width",
            "increase_column_width",
            "decrease_row_height",
            "increase_row_height",
            "decrease_master_count",
            "increase_master_count",
        ],
    ),
    (
        "workspaces",
        &[
            "workspace.previous",
            "workspace.next",
            "workspace.move_previous",
            "workspace.move_next",
        ],
    ),
    (
        "monitors",
        &[
            "focus_monitor_left",
            "focus_monitor_right",
            "focus_monitor_up",
            "focus_monitor_down",
            "move_to_monitor_left",
            "move_to_monitor_right",
            "move_to_monitor_up",
            "move_to_monitor_down",
        ],
    ),
    (
        "tabs",
        &[
            "tab_group_left",
            "tab_group_right",
            "previous_tab",
            "next_tab",
            "tab_group_drag",
        ],
    ),
    (
        "session",
        &["toggle_overview", "toggle_scratchpad_overview", "quit"],
    ),
];

#[derive(Clone)]
enum Kind {
    Action(&'static str),
    Numbered(&'static str, &'static str, usize),
    Shell(Vec<String>),
}

#[derive(Clone)]
pub struct Entry {
    /// Its name in the translations, or its own label when it has none there.
    pub id: String,
    pub group: String,
    /// The message a shell shortcut sends.
    pub message: Option<&'static str>,
    pub keys: Vec<String>,
    pub defaults: Vec<String>,
    /// Whether a config file sets it.
    pub own: bool,
    kind: Kind,
}

pub struct Editor {
    path: PathBuf,
    bindings: Value,
    pub rows: Vec<Entry>,
    /// Keys that run a program: the chord and its arguments.
    pub commands: Vec<(String, Vec<String>)>,
    /// Keys that toggle a named scratchpad.
    pub scratchpads: Vec<(String, String)>,
}

fn normalized(value: &Value) -> Result<Value> {
    let raw: RawBindings = value.clone().try_into()?;
    Ok(Value::try_from(raw)?)
}

/// `written` is what the config files say, `bindings` the same with the defaults filled in.
fn read(path: PathBuf, written: &Value, bindings: Value) -> Result<Editor> {
    let mut rows = vec![];
    let known = default_bindings();
    for (group, name) in ACTIONS
        .iter()
        .flat_map(|(group, names)| names.iter().map(move |name| (group, name)))
    {
        let (name, keys) = known
            .iter()
            .find(|(known, _)| known == name)
            .ok_or_else(|| format!("Unknown action {name}"))?;
        let defaults: Vec<_> = keys.iter().map(|s| s.to_string()).collect();
        rows.push(Entry {
            id: name.replace(['.', '_'], "-"),
            group: format!("rougarou-keys-{}", group),
            message: None,
            own: super::editor::get(written, name).is_some(),
            keys: match super::editor::get(&bindings, name) {
                Some(v) => v.clone().try_into()?,
                None => defaults.clone(),
            },
            defaults,
            kind: Kind::Action(name),
        });
    }
    let defaults = Value::try_from(RawBindings::default())?;
    for (group, field, label) in [
        ("workspace", "switch", "Switch to workspace"),
        ("workspace", "move", "Move window to workspace"),
        ("numbered_scratchpads", "toggle", "Toggle scratchpad"),
        ("numbered_scratchpads", "assign", "Assign to scratchpad"),
    ] {
        for i in 0..crate::layout::WORKSPACE_COUNT {
            let keys = bindings
                .get(group)
                .and_then(|v| v.get(field))
                .and_then(|v| v.get(i))
                .ok_or("Missing numbered bindings")?
                .clone()
                .try_into()?;
            let default_keys = defaults
                .get(group)
                .and_then(|v| v.get(field))
                .and_then(|v| v.get(i))
                .ok_or("Missing default numbered bindings")?
                .clone()
                .try_into()?;
            rows.push(Entry {
                id: format!("{label} {}", i + 1),
                group: "rougarou-keys-workspaces".into(),
                message: None,
                own: false,
                keys,
                defaults: default_keys,
                kind: Kind::Numbered(group, field, i),
            });
        }
    }
    let raw: RawBindings = bindings.clone().try_into()?;
    let mut commands: Vec<(String, Vec<String>)> = raw.commands.into_iter().collect();
    let exe = env::current_exe()?;
    for (name, message, group) in SHELL {
        let mut argv = vec![exe.to_string_lossy().into_owned(), "msg".to_string()];
        argv.extend(message.split_whitespace().map(String::from));
        let mut keys = vec![];
        commands.retain(|(chord, cmd)| {
            let ours = cmd.len() == argv.len()
                && cmd[1..] == argv[1..]
                && (cmd[0] == argv[0]
                    || matches!(
                        Path::new(&cmd[0]).file_name().and_then(|s| s.to_str()),
                        Some("rougarou")
                    ));
            if ours {
                keys.push(chord.clone());
            }
            !ours
        });
        let defaults: Vec<_> = FIRST_RUN_KEYS
            .iter()
            .filter(|(_, m)| m == message)
            .map(|(key, _)| key.to_string())
            .collect();
        rows.push(Entry {
            id: name.to_string(),
            group: format!("shell-keys-{group}"),
            message: Some(message),
            own: keys != defaults,
            keys,
            defaults,
            kind: Kind::Shell(argv),
        });
    }
    Ok(Editor {
        path,
        rows,
        commands,
        scratchpads: raw.scratchpads.into_iter().collect(),
        bindings,
    })
}

fn map<'a>(bindings: &'a mut Value, field: &str) -> Result<&'a mut toml::Table> {
    bindings
        .get_mut(field)
        .and_then(Value::as_table_mut)
        .ok_or_else(|| "Missing bindings".into())
}

fn claim(map: &mut toml::Table, key: &str, value: Value) -> Result<()> {
    if map.insert(key.into(), value).is_some() {
        return Err(format!("{key} is already assigned").into());
    }
    Ok(())
}

fn put(next: &mut Value, entry: &Entry, keys: Vec<String>) -> Result<()> {
    match &entry.kind {
        Kind::Action(name) => {
            let (table, field) = match name.split_once('.') {
                Some((group, field)) => (next.get_mut(group).ok_or("Missing bindings")?, field),
                None => (next, *name),
            };
            table
                .as_table_mut()
                .ok_or("Missing bindings")?
                .insert(field.into(), Value::try_from(&keys)?);
        }
        Kind::Numbered(group, field, i) => {
            let slot = next
                .get_mut(*group)
                .and_then(|v| v.get_mut(*field))
                .and_then(Value::as_array_mut)
                .and_then(|arr| arr.get_mut(*i))
                .ok_or("Missing numbered bindings")?;
            *slot = Value::try_from(&keys)?;
        }
        Kind::Shell(argv) => {
            let map = map(next, "commands")?;
            for old in &entry.keys {
                map.remove(old);
            }
            for key in &keys {
                claim(map, key, Value::try_from(argv)?)?;
            }
        }
    }
    Ok(())
}

/// What a key is given to do: an action from the list, or a program.
pub enum Job {
    Row(usize),
    Run(Vec<String>),
}

impl Editor {
    pub fn open() -> Result<Self> {
        Self::read(config_path()?)
    }

    #[cfg(test)]
    pub fn preview() -> Self {
        let bindings = normalized(&fallback_document()["bindings"]).unwrap();
        read(PathBuf::new(), &Value::Table(Default::default()), bindings).unwrap()
    }

    fn load(path: &Path) -> Result<(Value, PathBuf)> {
        let watcher = ConfigWatcher::new(path.into());
        let layers = watcher.layers();
        let (doc, sources) = ConfigWatcher::read(&layers)?;
        let target = path
            .parent()
            .ok_or("Missing config directory")?
            .join(OVERLAY_DIR)
            .join("keybinds.toml");
        for (layer, source) in layers.iter().zip(sources).skip(1) {
            if layer < &target {
                continue;
            }
            let overlay: toml::Table = toml::from_str(&source)?;
            if layer == &target {
                if layer.is_symlink() || overlay.keys().any(|k| k != "bindings") {
                    return Err("Cannot replace a linked or shared keybinds.toml".into());
                }
            } else if overlay.contains_key("bindings") {
                return Err(format!("{} overrides keybinds.toml", layer.display()).into());
            }
        }
        Ok((doc, target))
    }

    pub(super) fn read(path: PathBuf) -> Result<Self> {
        let (doc, _) = Self::load(&path)?;
        parse_value(doc.clone())?;
        let raw_bindings = doc.get("bindings").ok_or("Missing bindings")?;
        let bindings = normalized(raw_bindings)?;
        read(path, raw_bindings, bindings)
    }

    pub fn save(&mut self, index: usize, keys: Vec<String>) -> Result<()> {
        let entry = self.rows.get(index).ok_or("Unknown shortcut")?.clone();
        self.update(|next| put(next, &entry, keys))
    }

    /// Makes `key` do one thing, or nothing, whatever it did before. `same` tells which chords are that key.
    pub fn assign(
        &mut self,
        key: &str,
        same: impl Fn(&str) -> bool,
        job: Option<Job>,
    ) -> Result<()> {
        if let Some(Job::Run(argv)) = &job {
            executable("Command", argv)?;
        }
        let row = match &job {
            Some(Job::Row(i)) => Some(
                self.rows
                    .get(*i)
                    .ok_or("This action no longer exists")?
                    .clone(),
            ),
            _ => None,
        };
        // From the rows, since the bindings leave out what is still at its default.
        let held: Vec<_> = self
            .rows
            .iter()
            .filter(|e| e.keys.iter().any(|k| same(k)))
            .cloned()
            .collect();
        self.update(|next| {
            for entry in &held {
                put(
                    next,
                    entry,
                    entry.keys.iter().filter(|k| !same(k)).cloned().collect(),
                )?;
            }
            for field in ["commands", "scratchpads"] {
                map(next, field)?.retain(|chord, _| !same(chord));
            }
            if let Some(entry) = row {
                let keys = entry
                    .keys
                    .iter()
                    .filter(|k| !same(k))
                    .cloned()
                    .chain([key.to_string()])
                    .collect();
                put(next, &entry, keys)?;
            } else if let Some(Job::Run(argv)) = job {
                claim(map(next, "commands")?, key, Value::try_from(argv)?)?;
            }
            Ok(())
        })
    }

    /// Replaces what a key runs: `old` is taken out and `new` put in.
    pub fn bind(&mut self, old: Option<&str>, new: Option<(&str, &[String])>) -> Result<()> {
        if let Some((_, argv)) = new {
            executable("Command", argv)?;
        }
        self.update(|next| {
            let map = map(next, "commands")?;
            if let Some(old) = old {
                map.remove(old);
            }
            if let Some((key, argv)) = new {
                claim(map, key, Value::try_from(argv)?)?;
            }
            Ok(())
        })
    }

    /// Gives a named scratchpad these keys and no others.
    pub fn toggle_scratchpad(&mut self, name: &str, keys: &[String]) -> Result<()> {
        self.update(|next| {
            let map = map(next, "scratchpads")?;
            map.retain(|_, pad| pad.as_str() != Some(name));
            for key in keys {
                claim(map, key, name.into())?;
            }
            Ok(())
        })
    }

    /// Whether shortcuts come from `config.d/keybinds.toml` rather than `config.toml`.
    pub fn owned(&self) -> bool {
        self.path
            .parent()
            .is_some_and(|dir| dir.join(OVERLAY_DIR).join("keybinds.toml").is_file())
    }

    pub fn folder(&self) -> String {
        self.path
            .parent()
            .unwrap_or(&self.path)
            .to_string_lossy()
            .into_owned()
    }

    /// Goes back to the shortcuts in `config.toml`.
    pub fn release(&mut self) -> Result<()> {
        let (_, target) = Self::load(&self.path)?;
        fs::remove_file(target)?;
        *self = Self::read(self.path.clone())?;
        Ok(())
    }

    fn update(&mut self, change: impl FnOnce(&mut Value) -> Result<()>) -> Result<()> {
        let (mut doc, target) = Self::load(&self.path)?;
        if normalized(&doc["bindings"])? != self.bindings {
            return Err("Bindings changed on disk. Reopen Keyboard & Shortcuts.".into());
        }
        let mut next = self.bindings.clone();
        change(&mut next)?;
        // A key left at its default is not written, so that only real choices show as changed.
        let mut written = next.clone();
        for (name, keys) in default_bindings() {
            if super::editor::get(&written, name) != Some(&Value::try_from(keys)?) {
                continue;
            }
            let (table, field) = match name.split_once('.') {
                Some((group, field)) => (&mut written[group], field),
                None => (&mut written, name),
            };
            table
                .as_table_mut()
                .ok_or("Missing bindings")?
                .remove(field);
        }
        let overlay = toml::Table::from_iter([("bindings".into(), written.clone())]);
        let text = toml::to_string_pretty(&overlay)?;
        replace_sections(&mut doc, toml::from_str(&text)?);
        parse_value(doc)?;
        super::editor::write(&target, &text)?;
        *self = read(self.path.clone(), &written, normalized(&written)?)?;
        Ok(())
    }
}
