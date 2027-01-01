use super::*;

use toml::Value;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// What a key can ask the shell for: group -> `(name, message)` where `""` means `message == name`.
const SHELL: &[(&str, &[(&str, &str)])] = &[
    (
        "panels",
        &[
            ("launcher", "panel-toggle launcher"),
            ("control-center", "panel-toggle control-center"),
            ("clipboard", "panel-toggle clipboard"),
            ("session-panel", "panel-toggle session"),
            ("wallpaper-picker", "panel-toggle wallpaper"),
            ("themes-open", "panel-toggle themes"),
            ("settings-toggle", ""),
            ("window-switcher", ""),
            ("look-switcher", ""),
            ("bar-switcher", ""),
            ("welcome", ""),
            ("panel-close", ""),
            ("bar-toggle", ""),
            ("dock-toggle", ""),
        ],
    ),
    (
        "screenshot",
        &[
            ("screenshot-region", ""),
            ("screenshot-window", ""),
            ("screenshot-fullscreen", ""),
            ("screenshot-annotate", ""),
            ("annotate", ""),
        ],
    ),
    (
        "audio",
        &[
            ("volume-up", ""),
            ("volume-down", ""),
            ("volume-mute", ""),
            ("mic-mute", ""),
            ("mic-volume-up", ""),
            ("mic-volume-down", ""),
            ("media-toggle", "media toggle"),
            ("media-next", "media next"),
            ("media-previous", "media previous"),
            ("media-stop", "media stop"),
            ("media-next-player", "media next-player"),
            ("media-previous-player", "media previous-player"),
        ],
    ),
    (
        "display",
        &[
            ("brightness-up", ""),
            ("brightness-down", ""),
            ("keyboard-backlight-up", ""),
            ("keyboard-backlight-down", ""),
            ("keyboard-backlight-toggle", ""),
            ("nightlight-toggle", ""),
            ("nightlight-force-toggle", ""),
            ("caffeine-toggle", ""),
        ],
    ),
    (
        "themes",
        &[
            ("theme-next", ""),
            ("theme-previous", ""),
            ("theme-mode-toggle", ""),
            ("theme-wallpaper-next", ""),
            ("theme-wallpaper-previous", ""),
            ("theme-wallpaper-random", ""),
            ("wallpaper-next", ""),
            ("wallpaper-previous", ""),
            ("wallpaper-random", ""),
        ],
    ),
    (
        "system",
        &[
            ("notification-dnd-toggle", ""),
            ("notification-clear-active", ""),
            ("notification-invoke-latest", ""),
            ("notification-clear-history", ""),
            ("clipboard-clear", ""),
            ("power-cycle", ""),
            ("wifi-toggle", ""),
            ("bluetooth-toggle", ""),
            ("network-toggle", ""),
            ("keyboard-layout-cycle", ""),
            ("osd-toggle", ""),
            ("config-reload", ""),
        ],
    ),
    (
        "session",
        &[
            ("session-lock", "session lock"),
            ("session-suspend", "session suspend"),
            ("session-lock-and-suspend", "session lock-and-suspend"),
            ("session-logout", "session logout"),
            ("session-reboot", "session reboot"),
            ("session-shutdown", "session shutdown"),
        ],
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

/// Leaves out the keys that are at their default, so that only real choices show as changed.
fn chosen(bindings: &Value) -> Result<Value> {
    let mut written = bindings.clone();
    for (name, keys) in default_bindings() {
        if super::editor::get(&written, name) == Some(&Value::try_from(keys)?) {
            super::editor::set(&mut written, name, None)?;
        }
    }
    Ok(written)
}

/// Bindings in the short form that says the same on every computer, wherever Rougarou is installed.
pub fn portable(bindings: &Value) -> Result<Value> {
    let mut all = chosen(&normalized(bindings)?)?;
    for argv in map(&mut all, "commands")?.iter_mut() {
        // Another program of the user's may have the name.
        let of_ours = argv.1.get(1).and_then(Value::as_str) == Some("msg");
        if let Some(Value::String(program)) = argv.1.as_array_mut().and_then(|argv| argv.first_mut())
            && of_ours
            && Path::new(program).file_name().is_some_and(|name| name == "rougarou")
        {
            *program = "rougarou".into();
        }
    }
    let plain = chosen(&normalized(&Value::Table(Default::default()))?)?;
    if let Value::Table(all) = &mut all {
        // The commands always say what they are, for there is one by default.
        all.retain(|name, value| name == "commands" || plain.get(name) != Some(value));
    }
    Ok(all)
}

/// `written` is what the config files say, `bindings` the same with the defaults filled in.
fn read(path: PathBuf, written: &Value, bindings: Value) -> Result<Editor> {
    let mut rows = vec![];
    for (group, name, keys) in action_entries() {
        let defaults: Vec<_> = keys.iter().map(|s| s.to_string()).collect();
        rows.push(Entry {
            id: name.replace(['.', '_'], "-"),
            group: format!("rougarou-keys-{group}"),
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
    let raw: RawBindings = bindings.clone().try_into()?;
    let default_raw = RawBindings::default();
    for (group, field, label, lists, default_lists) in [
        (
            "workspace",
            "switch",
            "Switch to workspace",
            &raw.workspace.switch,
            &default_raw.workspace.switch,
        ),
        (
            "workspace",
            "move",
            "Move window to workspace",
            &raw.workspace.r#move,
            &default_raw.workspace.r#move,
        ),
        (
            "numbered_scratchpads",
            "toggle",
            "Toggle scratchpad",
            &raw.numbered_scratchpads.toggle,
            &default_raw.numbered_scratchpads.toggle,
        ),
        (
            "numbered_scratchpads",
            "assign",
            "Assign to scratchpad",
            &raw.numbered_scratchpads.assign,
            &default_raw.numbered_scratchpads.assign,
        ),
    ] {
        for i in 0..crate::WORKSPACE_COUNT {
            let keys = lists.get(i).ok_or("Missing numbered bindings")?.clone();
            let default_keys = default_lists
                .get(i)
                .ok_or("Missing default numbered bindings")?
                .clone();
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
    let mut commands: Vec<(String, Vec<String>)> = raw.commands.into_iter().collect();
    let exe = crate::process::own_path()?;
    for (group, entries) in SHELL {
        for &(name, msg) in *entries {
            let message = if msg.is_empty() { name } else { msg };
            let mut argv = vec![exe.clone(), "msg".to_string()];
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
                .filter(|(_, m)| *m == message)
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
        Kind::Action(name) => super::editor::set(next, name, Some(Value::try_from(&keys)?))?,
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

    pub fn preview() -> Self {
        let bindings = normalized(&fallback_document()["bindings"]).unwrap();
        read(PathBuf::new(), &Value::Table(Default::default()), bindings).unwrap()
    }

    fn load(path: &Path) -> Result<(Value, PathBuf)> {
        let watcher = ConfigWatcher::new(path.into());
        let layers = watcher.layers();
        let (doc, sources) = ConfigWatcher::read(&layers)?;
        let target = super::editor::overlay_path(path, "keybinds.toml")?;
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
        let written = chosen(&next)?;
        let overlay = toml::Table::from_iter([("bindings".into(), written.clone())]);
        let text = toml::to_string_pretty(&overlay)?;
        replace_sections(&mut doc, toml::from_str(&text)?);
        parse_value(doc)?;
        super::editor::write(&target, &text)?;
        *self = read(self.path.clone(), &written, normalized(&written)?)?;
        Ok(())
    }
}
