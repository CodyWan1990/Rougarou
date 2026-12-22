use super::*;

use toml::Value;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const SHELL: &[&str] = &[
    "panel-toggle launcher", "panel-toggle control-center", "settings-toggle",
    "window-switcher", "panel-toggle wallpapers", "panel-toggle themes",
    "panel-toggle calendar", "panel-toggle notifications", "panel-toggle sound",
    "panel-close", "bar-toggle", "dock-toggle", "volume-up", "volume-down",
    "volume-mute", "mic-mute", "media toggle", "media next", "media previous",
    "media stop", "brightness-up", "brightness-down", "notification-dnd-toggle",
    "annotate", "screenshot-annotate", "screenshot-region", "screenshot-fullscreen", "nightlight-toggle", "nightlight-force-toggle", "caffeine-toggle",
    "mic-volume-up", "mic-volume-down", "theme-toggle", "keyboard-layout-cycle", "taskbar-cycle next", "taskbar-cycle prev",
];

enum Kind {
    Action(&'static str),
    Numbered(&'static str, &'static str, usize),
    NewCommand,
    Command(Vec<String>),
    Shell(Vec<String>),
    Scratchpad(String),
}

pub struct Entry {
    pub label: String,
    pub keys: Vec<String>,
    pub defaults: Vec<String>,
    kind: Kind,
}

impl Entry {
    pub fn new_command(&self) -> bool { matches!(self.kind, Kind::NewCommand) }
    pub fn category(&self) -> &'static str {
        match self.kind {
            Kind::Shell(_) => "Shell",
            Kind::Command(_) | Kind::NewCommand => "Apps",
            Kind::Action(name) if !name.starts_with("workspace.") => "Windows",
            _ => "Spaces",
        }
    }
}

pub struct Editor {
    path: PathBuf,
    bindings: Value,
    pub rows: Vec<Entry>,
}

fn title(name: &str) -> String {
    let mut label = name.replace(['_', '.', '-'], " ");
    label[..1].make_ascii_uppercase();
    label
}

fn normalized(value: &Value) -> Result<Value> {
    let raw: RawBindings = value.clone().try_into()?;
    Ok(Value::try_from(raw)?)
}

fn rows(table: &Value) -> Result<Vec<Entry>> {
    let mut rows = vec![];
    for (name, keys) in default_bindings() {
        let defaults: Vec<_> = keys.iter().map(|s| s.to_string()).collect();
        let current = name.split('.').try_fold(table, |t, part| t.get(part));
        rows.push(Entry {
            label: title(name),
            keys: match current { Some(v) => v.clone().try_into()?, None => defaults.clone() },
            defaults, kind: Kind::Action(name),
        });
    }
    let defaults = Value::try_from(RawBindings::default())?;
    for (group, field, label) in [
        ("workspace", "switch", "Switch to workspace"), ("workspace", "move", "Move to workspace"),
        ("numbered_scratchpads", "toggle", "Toggle scratchpad"),
        ("numbered_scratchpads", "assign", "Assign to scratchpad"),
    ] {
        for i in 0..9 {
            rows.push(Entry {
                label: format!("{label} {}", i+1),
                keys: table[group][field][i].clone().try_into()?,
                defaults: defaults[group][field][i].clone().try_into()?,
                kind: Kind::Numbered(group, field, i),
            });
        }
    }
    let raw: RawBindings = table.clone().try_into()?;
    let mut pads = BTreeMap::<String, Vec<String>>::new();
    for (chord, name) in raw.scratchpads { pads.entry(name).or_default().push(chord); }
    for (name, keys) in pads {
        rows.push(Entry { label: format!("Scratchpad · {name}"), keys, defaults: vec![], kind: Kind::Scratchpad(name) });
    }
    let mut commands = BTreeMap::<Vec<String>, Vec<String>>::new();
    for (chord, argv) in raw.commands { commands.entry(argv).or_default().push(chord); }
    let exe = env::current_exe()?;
    for message in SHELL {
        let mut argv = vec![exe.to_string_lossy().into_owned(), "msg".to_string()];
        argv.extend(message.split_whitespace().map(String::from));
        let mut keys = vec![];
        commands.retain(|cmd, chords| {
            if cmd.len() == argv.len() && cmd[1..] == argv[1..] &&
                (cmd[0] == argv[0] || matches!(Path::new(&cmd[0]).file_name().and_then(|s| s.to_str()), Some("paw2-shell" | "paw-MAX"))) {
                keys.append(chords);
                false
            } else { true }
        });
        rows.push(Entry { label: format!("Shell · {}", title(message.trim_start_matches("panel-toggle "))),
            keys, defaults: vec![], kind: Kind::Shell(argv) });
    }
    rows.push(Entry { label: "Add a custom command".into(), keys: vec![], defaults: vec![], kind: Kind::NewCommand });
    let terminal = vec!["kitty".to_string(), "--single-instance".to_string()];
    commands.entry(terminal.clone()).or_default();
    for (argv, keys) in commands {
        let name = Path::new(&argv[0]).file_name().unwrap_or_default().to_string_lossy();
        let defaults = if argv == terminal { vec!["Super+Return".into()] } else { vec![] };
        rows.push(Entry { label: format!("Launch · {name}"), keys, defaults, kind: Kind::Command(argv) });
    }
    Ok(rows)
}

impl Editor {
    pub fn open() -> Result<Self> { Self::read(config_path()?) }

    pub fn command(&mut self, argv: Vec<String>) -> Result<usize> {
        executable("Command",&argv)?;
        if let Some(index) = self.rows.iter().position(|entry| matches!(&entry.kind,
            Kind::Command(cmd) | Kind::Shell(cmd) if cmd == &argv)) { return Ok(index); }
        let label = format!("Launch · {}",argv[0]);
        self.rows.push(Entry { label, keys: vec![], defaults: vec![], kind: Kind::Command(argv) });
        Ok(self.rows.len()-1)
    }

    pub fn add_apps<'a>(&mut self, apps: impl Iterator<Item = (&'a str, &'a str)>) -> Result<()> {
        let exe = env::current_exe()?.to_string_lossy().into_owned();
        for (id, name) in apps {
            if id.is_empty() || id.contains(char::is_whitespace) { continue; }
            let label = format!("Launch · {name}");
            let argv = vec![exe.clone(), "msg".into(), "launch-app".into(), id.into()];
            if let Some(entry) = self.rows.iter_mut().find(|r| matches!(&r.kind, Kind::Command(cmd) if *cmd == argv)) {
                entry.label = label;
            } else {
                self.rows.push(Entry { label, keys: vec![], defaults: vec![], kind: Kind::Command(argv) });
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn preview() -> Self {
        let bindings = normalized(&fallback_document()["bindings"]).unwrap();
        Self { path: PathBuf::new(), rows: rows(&bindings).unwrap(), bindings }
    }

    fn load(path: &Path) -> Result<(Value, PathBuf)> {
        let watcher = ConfigWatcher { path: path.into(), sources: vec![], document: Value::Table(Default::default()) };
        let layers = watcher.layers();
        let (doc, sources) = ConfigWatcher::read(&layers)?;
        let target = path.parent().ok_or("Missing config directory")?.join(OVERLAY_DIR).join("keybinds.toml");
        for (layer, source) in layers.iter().zip(sources).skip(1) {
            if layer < &target { continue; }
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
        let bindings = normalized(&doc["bindings"])?;
        parse_value(doc)?;
        Ok(Self { path, rows: rows(&bindings)?, bindings })
    }

    pub fn save(&mut self, index: usize, keys: Vec<String>) -> Result<()> {
        let (mut doc, target) = Self::load(&self.path)?;
        if normalized(&doc["bindings"])? != self.bindings {
            return Err("Bindings changed on disk. Reopen Keyboard & Shortcuts.".into());
        }
        let entry = &self.rows[index];
        let mut next = self.bindings.clone();
        match &entry.kind {
            Kind::NewCommand => return Err("Enter a command first".into()),
            Kind::Action(name) => {
                let (table, field) = match name.split_once('.') {
                    Some((group, field)) => (&mut next[group], field),
                    None => (&mut next, *name),
                };
                table.as_table_mut().unwrap().insert(field.into(), Value::try_from(&keys)?);
            }
            Kind::Numbered(group, field, i) => next[*group][*field][*i] = Value::try_from(&keys)?,
            Kind::Shell(_) | Kind::Command(_) | Kind::Scratchpad(_) => {
                let (field, value) = match &entry.kind {
                    Kind::Shell(argv) | Kind::Command(argv) => ("commands", Value::try_from(argv)?),
                    Kind::Scratchpad(name) => ("scratchpads", Value::String(name.clone())),
                    _ => unreachable!(),
                };
                let map = next[field].as_table_mut().unwrap();
                for old in &entry.keys { map.remove(old); }
                for key in &keys {
                    if map.insert(key.clone(), value.clone()).is_some() {
                        return Err(format!("{key} is already assigned").into());
                    }
                }
            }
        }
        let overlay = toml::Table::from_iter([("bindings".into(), next.clone())]);
        let text = toml::to_string_pretty(&overlay)?;
        replace_sections(&mut doc, toml::from_str(&text)?);
        parse_value(doc)?;
        super::editor::write(&target, &text)?;
        self.bindings = next;
        self.rows[index].keys = keys;
        Ok(())
    }
}
