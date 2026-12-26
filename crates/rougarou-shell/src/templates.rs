//! Gives other apps the shell's colours: fills in their theme files, runs their scripts, and puts everything back when one is turned off.
use super::{
    Shell,
    generate::{hex, readable},
    listen, settings,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, hash_map::DefaultHasher},
    env, fs,
    hash::{Hash, Hasher},
    io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::JoinHandle,
    time::SystemTime,
};

/// How it went: something worth knowing if it worked, or why it did not.
pub type Outcome = Result<String, String>;

/// Not an app: whether apps should be dark or light at all.
const SCHEME: &str = "color-scheme";
/// Not an app either: the focus ring, titlebars and overview backdrop.
const WINDOWS: &str = "rougarou";
/// Seconds a script may take.
const LIMIT: &str = "30";
/// Which apps there are, and how each takes colours.
pub const CATALOG: &str = include_str!("../../../assets/shell/templates/builtin.toml");

/// Apps that read a config of Rougarou's own instead of the user's, which stays as it is for other
/// desktops: the variable that leads them there, and its name in `~/.config/rougarou`.
const OWN: [(&str, &str, &str); 3] = [
    ("kitty", "KITTY_CONFIG_DIRECTORY", "kitty"),
    ("starship", "STARSHIP_CONFIG", "starship.toml"),
    ("wezterm", "WEZTERM_CONFIG_FILE", "wezterm.lua"),
];

/// Whether an app's colours also show on other desktops.
pub fn shared(id: &str) -> bool {
    id != WINDOWS && OWN.iter().all(|(own, ..)| *own != id)
}

fn config_home() -> PathBuf {
    crate::dirs::base(&["XDG_CONFIG_HOME"], ".config").unwrap_or_default()
}

/// Where such an app looks when nothing tells it.
fn usual(name: &str, config: &Path, home: &Path) -> PathBuf {
    if name != "wezterm.lua" {
        return config.join(name);
    }
    let first = home.join(".wezterm.lua");
    if first.exists() {
        first
    } else {
        config.join("wezterm").join(name)
    }
}

/// The user's own settings of such an app. Inside the session the variable may lead to Rougarou's.
fn theirs(var: &str, name: &str) -> PathBuf {
    let (config, get) = (config_home(), |var: &str| {
        env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    });
    get(&format!("ROUGAROU_USER_{var}"))
        .or_else(|| get(var).filter(|p| *p != config.join("rougarou").join(name)))
        .unwrap_or_else(|| usual(name, &config, &env::home_dir().unwrap_or_default()))
}

/// What to add to the environment of a program, so that it and those it starts have the colours.
pub fn environment() -> Vec<(String, PathBuf)> {
    let config = config_home();
    OWN.iter()
        .filter_map(|(_, var, name)| {
            let own = config.join("rougarou").join(name);
            // Turned off, it is a link to the user's.
            if own.is_symlink() || !(own.is_file() || own.join("rougarou.conf").is_file()) {
                return None;
            }
            let theirs = theirs(var, name);
            let moved = (theirs != usual(name, &config, &env::home_dir().unwrap_or_default()))
                .then(|| (format!("ROUGAROU_USER_{var}"), theirs));
            Some([Some((var.to_string(), own)), moved])
        })
        .flatten()
        .flatten()
        .collect()
}

/// Where the scripts are that belong to this version. Others may not match what gets kept of an app's settings.
fn scripts() -> Option<PathBuf> {
    [
        super::settings::INSTALLED,
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/shell"),
    ]
    .iter()
    .map(|p| Path::new(p).join("templates"))
    .find(|dir| fs::read_to_string(dir.join("builtin.toml")).is_ok_and(|t| t == CATALOG))
}

/// What the apps should look like.
#[derive(Clone, PartialEq)]
struct Wanted {
    apps: Vec<String>,
    palette: Option<Value>,
    light: bool,
    edited: Vec<Option<SystemTime>>,
    /// The user's own focus ring, border, titlebar and backdrop colours, where the palette's are not wanted.
    windows: [Option<u32>; 4],
}

/// The colours that the compositor's config sets itself.
fn configured(doc: &toml::Value) -> [Option<u32>; 4] {
    [
        ("appearance", "focus_ring_color"),
        ("appearance", "unfocused_border_color"),
        ("appearance", "titlebar_color"),
        ("overview", "backdrop_color"),
    ]
    .map(|(section, key)| super::style::parse_hex(doc.get(section)?.get(key)?.as_str()?))
}

#[derive(Default)]
pub struct Apps {
    job: Option<JoinHandle<Vec<(String, Outcome)>>>,
    last: Option<Wanted>,
    pub told: BTreeMap<String, Outcome>,
}

impl Apps {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
}

impl Shell {
    /// Brings the apps up to date after a change, one after the other. Changes in the meantime are picked up together.
    pub fn poll_apps(&mut self) {
        let apps = &mut self.themed;
        if let Some(job) = apps.job.take_if(|job| job.is_finished()) {
            for (id, outcome) in job.join().unwrap_or_default() {
                if let Err(error) = &outcome {
                    tracing::warn!(app = id, "theme: {error}");
                }
                apps.told.insert(id, outcome);
            }
            if let Some(w) = &mut self.preferences {
                w.show_apps(&self.themed);
            }
        }
        let apps = &mut self.themed;
        if apps.job.is_some() {
            return;
        }
        let (theme, settings) = (&self.settings.theme, &self.settings);
        // Release 15 had the windows among the apps.
        let list: Vec<String> = [WINDOWS.into()]
            .into_iter()
            .chain(theme.apps.iter().filter(|id| *id != WINDOWS).cloned())
            .chain(theme.sync_color_scheme.then(|| SCHEME.into()))
            .collect();
        // Rougarou's configs are made from the user's, so they follow those.
        let edited: Vec<_> = OWN
            .iter()
            .filter(|(id, ..)| list.iter().any(|app| app == id))
            .map(|(_, var, name)| {
                fs::metadata(theirs(var, name))
                    .and_then(|m| m.modified())
                    .ok()
            })
            // shortcut: only config.toml is watched, colors set in another drop-in wait for the next theme change.
            .chain([fs::metadata(config_home().join("rougarou/config.toml"))
                .and_then(|m| m.modified())
                .ok()])
            .collect();
        let windows = [settings.spec(&theme.focus_ring_color), None, None, None];
        if apps.last.as_ref().is_some_and(|l| {
            l.light == settings.light
                && l.edited == edited
                && l.windows == windows
                && l.palette == settings.palette
                && l.apps == list
        }) {
            return;
        }
        let mut wanted = Wanted {
            apps: list,
            palette: settings.palette.clone(),
            light: settings.light,
            edited,
            windows,
        };
        apps.last = Some(wanted.clone());
        let Some(place) = Place::here() else { return };
        apps.told.retain(|id, _| wanted.apps.contains(id));
        apps.job = Some(std::thread::spawn(move || {
            if let Ok(editor) = crate::config::editor::Editor::open() {
                for (own, set) in wanted.windows.iter_mut().zip(configured(&editor.document)) {
                    *own = own.or(set);
                }
            }
            let done = place.update(&wanted);
            listen::wake();
            done
        }));
        if let Some(w) = &mut self.preferences {
            w.show_apps(&self.themed);
        }
    }
}

/// Where everything is. The scripts are told the same.
struct Place {
    env: BTreeMap<&'static str, String>,
    keep: PathBuf,
    templates: Option<PathBuf>,
}

impl Place {
    fn here() -> Option<Self> {
        let home = env::var("HOME").ok()?;
        let of = |name, under: &str| {
            (
                name,
                env::var(name)
                    .ok()
                    .filter(|p| p.starts_with('/'))
                    .unwrap_or_else(|| format!("{home}/{under}")),
            )
        };
        let mut all = BTreeMap::from([
            of("XDG_CONFIG_HOME", ".config"),
            of("XDG_DATA_HOME", ".local/share"),
            of("XDG_CACHE_HOME", ".cache"),
        ]);
        for (_, var, name) in OWN {
            all.insert(var, theirs(var, name).to_string_lossy().into_owned());
        }
        all.insert("HOME", home);
        Some(Self {
            env: all,
            keep: settings::root("STATE", ".local/state")
                .ok()?
                .join("backups"),
            templates: scripts(),
        })
    }

    /// The apps that have the colours, whether or not they are still wanted.
    fn on(&self) -> Vec<String> {
        fs::read_dir(&self.keep)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().join("state.json").is_file())
            .filter_map(|e| e.file_name().into_string().ok())
            .collect()
    }

    /// Keeps the desktop and `restore` from changing the same files at once.
    fn lock(&self) -> io::Result<fs::File> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.keep)?;
        let file = fs::File::create(self.keep.join("lock"))?;
        file.lock()?;
        Ok(file)
    }

    /// Rougarou's own config of an app that has one, and what it is made from.
    fn own(&self, id: &str) -> Option<(PathBuf, String)> {
        let (_, var, name) = OWN.iter().find(|(own, ..)| *own == id)?;
        let theirs = &self.env[var];
        let source = fs::read_to_string(theirs).unwrap_or_else(|_| {
            let mut names: Vec<_> = fs::read_dir(theirs)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names.join("\n")
        });
        Some((self.path("$XDG_CONFIG_HOME/rougarou").join(name), source))
    }

    fn update(&self, wanted: &Wanted) -> Vec<(String, Outcome)> {
        let _lock = match self.lock() {
            Ok(lock) => lock,
            Err(e) => {
                tracing::warn!("theme lock failed: {e}");
                return wanted
                    .apps
                    .iter()
                    .map(|id| (id.clone(), Err(format!("Could not lock theme state: {e}"))))
                    .collect();
            }
        };
        let Some(templates) = &self.templates else {
            return wanted
                .apps
                .iter()
                .map(|id| {
                    (
                        id.clone(),
                        Err(
                            "Rougarou's theme files are from another version. Install it again."
                                .into(),
                        ),
                    )
                })
                .collect();
        };
        let catalog = catalog();
        let mut done = vec![];
        for id in self.on() {
            if !wanted.apps.contains(&id)
                && let Err(error) = self.undo(&id, catalog["templates"].get(&id))
            {
                done.push((id, Err(error)));
            }
        }
        let Some(palette) = &wanted.palette else {
            return done;
        };
        let mode = if wanted.light { "light" } else { "dark" };
        let mut tokens = tokens(&palette[mode], wanted.light);
        for (name, own) in [
            "window_ring",
            "window_border",
            "window_titlebar",
            "window_backdrop",
        ]
        .into_iter()
        .zip(wanted.windows)
        {
            if let Some(own) = own {
                tokens.insert(name.into(), own);
            }
        }
        for id in &wanted.apps {
            let outcome = catalog["templates"]
                .get(id)
                .ok_or_else(|| "Rougarou has no colors for this app.".to_string())
                .and_then(|app| self.apply(id, app, templates, &tokens, mode));
            done.push((id.clone(), outcome));
        }
        done
    }

    fn path(&self, text: &str) -> PathBuf {
        self.env
            .iter()
            .fold(text.to_string(), |text, (name, value)| {
                text.replace(&format!("${name}"), value)
            })
            .into()
    }

    fn paths(&self, app: &toml::Value, key: &str) -> Vec<PathBuf> {
        words(app, key).into_iter().map(|p| self.path(p)).collect()
    }

    /// Runs a line of shell script. Returns what it printed and its last complaint.
    fn run(&self, line: &str) -> Result<(String, String), String> {
        let out = Command::new("timeout")
            .args(["-k", "2", LIMIT, "bash", "-c", line])
            .envs(&self.env)
            .env("LC_ALL", "C.UTF-8")
            .stdin(Stdio::null())
            .output()
            .map_err(|e| e.to_string())?;
        let said = String::from_utf8_lossy(&out.stderr);
        let last: String = said
            .lines()
            .map(str::trim)
            .rfind(|l| !l.is_empty())
            .unwrap_or_default()
            .chars()
            .take(300)
            .collect();
        if out.status.success() {
            return Ok((String::from_utf8_lossy(&out.stdout).trim_end().into(), last));
        }
        Err(match out.status.code() {
            Some(124 | 137) => format!("Its script took longer than {LIMIT} seconds."),
            _ if last.is_empty() => "Its script failed.".into(),
            _ => last.trim_start_matches("Error: ").into(),
        })
    }

    /// Runs `gsettings` directly without a shell so values cannot inject commands.
    fn gsettings(&self, verb: &str, key: &str, value: Option<&str>) -> Result<String, String> {
        let mut parts = key.split_whitespace();
        let (Some(schema), Some(field), None) = (parts.next(), parts.next(), parts.next()) else {
            return Err(format!("Invalid gsettings key: {key}"));
        };
        let mut cmd = Command::new("timeout");
        cmd.args(["-k", "2", LIMIT, "gsettings", verb, schema, field]);
        if let Some(val) = value {
            cmd.arg(val);
        }
        let out = cmd
            .envs(&self.env)
            .env("LC_ALL", "C.UTF-8")
            .stdin(Stdio::null())
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).trim_end().into());
        }
        let said = String::from_utf8_lossy(&out.stderr);
        let last: String = said
            .lines()
            .map(str::trim)
            .rfind(|l| !l.is_empty())
            .unwrap_or_default()
            .chars()
            .take(300)
            .collect();
        Err(if last.is_empty() {
            "gsettings failed.".into()
        } else {
            last
        })
    }

    fn hook(&self, app: &toml::Value, key: &str, mode: &str) -> Result<(String, String), String> {
        let Some(line) = app.get(key).and_then(toml::Value::as_str) else {
            return Ok(Default::default());
        };
        let templates = self
            .templates
            .as_deref()
            .unwrap_or(Path::new(""))
            .to_string_lossy()
            .replace('\'', r"'\''");
        let safe_mode = mode.replace('\'', r"'\''");
        self.run(
            &line
                .replace("{{ config_dir }}", &templates)
                .replace("{{ mode }}", &safe_mode),
        )
    }

    fn apply(
        &self,
        id: &str,
        app: &toml::Value,
        templates: &Path,
        tokens: &HashMap<String, u32>,
        mode: &str,
    ) -> Outcome {
        let mut outputs = self.paths(app, "output_path");
        if app.get("output_path_dynamic").is_some() {
            let (path, _) = self.hook(app, "output_path_dynamic", mode)?;
            if path.is_empty() {
                return Err("It has no settings folder yet.".into());
            }
            outputs.push(path.into());
        }
        let own = self.own(id);
        let mut texts = vec![];
        for input in words(app, "input_path") {
            texts.push(fill(
                &fs::read_to_string(templates.join(input)).map_err(|e| format!("{input}: {e}"))?,
                tokens,
                mode,
            )?);
        }
        // One file for several places, or one for each.
        let files: Vec<_> = outputs
            .iter()
            .enumerate()
            .filter_map(|(i, path)| Some((path, texts.get(i).or(texts.last())?)))
            .collect();
        let mut hasher = DefaultHasher::new();
        (&texts, mode, app.to_string(), &own).hash(&mut hasher);
        let stamp = format!("{:x}", hasher.finish());

        let keep = self.keep.join(id);
        let state_path = keep.join("state.json");
        let mut state: Value = match fs::read_to_string(&state_path) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| {
                format!(
                    "Backup state at {} is unreadable ({e}); refusing to overwrite backups.",
                    state_path.display()
                )
            })?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Value::Null,
            Err(e) => return Err(format!("{}: {e}", state_path.display())),
        };
        if own.is_some()
            && state["files"]
                .as_array()
                .is_some_and(|files| !files.is_empty())
        {
            // An older version put the colours into the user's settings.
            self.undo(id, Some(app))?;
            state = Value::Null;
        }
        // Signals can end an app that is just starting, so nothing runs without need.
        if state["stamp"] == stamp.as_str() && files.iter().all(|(path, _)| path.is_file()) {
            return Ok(state["note"].as_str().unwrap_or_default().into());
        }

        let configs = self.paths(app, "config");
        let before = configs
            .iter()
            .map(|p| read(p))
            .collect::<Result<Vec<_>, _>>()?;
        let wrong = |e: io::Error| e.to_string();
        if state.is_null() {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&keep)
                .map_err(wrong)?;
            let mut kept = vec![];
            for (i, (path, text)) in configs.iter().zip(&before).enumerate() {
                let copy = format!(
                    "{}-{}",
                    i + 1,
                    path.file_name().unwrap_or_default().to_string_lossy()
                );
                if let Some(text) = text {
                    crate::config::editor::write(&keep.join(&copy), text).map_err(wrong)?;
                }
                kept.push(
                    json!({"path": path, "copy": text.is_some().then_some(copy), "after": text}),
                );
            }
            state = json!({"files": kept, "setting": app.get("gsettings").and_then(|s| Some(json!({"key": s.as_str()?, "was": self.gsettings("get", s.as_str()?, None).ok()?})))});
        } else {
            for (file, now) in state["files"]
                .as_array_mut()
                .into_iter()
                .flatten()
                .zip(&before)
            {
                if file["after"].as_str() != now.as_deref() {
                    file["edited"] = true.into();
                }
            }
            state["stamp"] = Value::Null;
        }
        // First of all what it takes to put it back.
        let save = |state: &Value| {
            crate::config::editor::write(&state_path, &state.to_string()).map_err(wrong)
        };
        save(&state)?;
        // Off, it was a link to the user's, which nothing may be written through.
        if let Some((own, _)) = &own
            && own.is_symlink()
        {
            fs::remove_file(own).map_err(wrong)?;
        }
        for (path, text) in files {
            if fs::read(path).is_ok_and(|now| now == text.as_bytes()) {
                continue;
            }
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir).map_err(wrong)?;
            }
            fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        let ran = self.hook(app, "post_hook", mode);
        for (file, path) in state["files"]
            .as_array_mut()
            .into_iter()
            .flatten()
            .zip(&configs)
        {
            let after = read(path)?;
            if file["edited"].is_null() {
                let was = file["copy"]
                    .as_str()
                    .and_then(|c| fs::read_to_string(keep.join(c)).ok())
                    .unwrap_or_default();
                file["lost"] = lost(&was, after.as_deref().unwrap_or_default()).into();
            }
            file["after"] = after.into();
        }
        if let Some(key) = state["setting"]["key"].as_str().map(String::from) {
            match self.gsettings("get", &key, None) {
                Ok(val) => state["setting"]["after"] = val.into(),
                Err(err) => tracing::warn!(%err, key, "could not read post-apply gsettings value"),
            }
        }
        let outcome = ran.map(|(_, last)| {
            last.strip_prefix("Warning: ")
                .or(app.get("note").and_then(toml::Value::as_str))
                .unwrap_or_default()
                .to_string()
        });
        if let Ok(note) = &outcome {
            (state["stamp"], state["note"]) = (stamp.into(), note.clone().into());
        }
        save(&state)?;
        outcome
    }

    fn undo(&self, id: &str, app: Option<&toml::Value>) -> Result<(), String> {
        let keep = self.keep.join(id);
        let wrong = |e: io::Error| e.to_string();
        let state: Value =
            serde_json::from_str(&fs::read_to_string(keep.join("state.json")).map_err(wrong)?)
                .map_err(|e| e.to_string())?;
        let files = state["files"].as_array().cloned().unwrap_or_default();
        let before = files
            .iter()
            .map(|f| read(Path::new(f["path"].as_str().unwrap_or_default())))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(app) = app {
            self.hook(app, "undo_hook", "")?;
        }
        for (file, before) in files.iter().zip(before) {
            let path = Path::new(file["path"].as_str().unwrap_or_default());
            let copy = file["copy"]
                .as_str()
                .map(|c| fs::read_to_string(keep.join(c)))
                .transpose()
                .map_err(wrong)?;
            let Some(now) = read(path)? else { continue };
            let text = if file["edited"].is_null() && before.as_deref() == file["after"].as_str() {
                // Nobody else changed it, so it becomes exactly what it was.
                let Some(copy) = copy else {
                    fs::remove_file(path).map_err(wrong)?;
                    continue;
                };
                copy
            } else {
                let lines: Vec<usize> = file["lost"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|i| Some(i.as_u64()? as usize))
                    .collect();
                give_back(&copy.unwrap_or_default(), &lines, &now)
            };
            // Through a link, not in place of it.
            if text != now {
                fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
            }
        }
        let setting = &state["setting"];
        if let (Some(key), Some(was)) = (setting["key"].as_str(), setting["was"].as_str())
            && self.gsettings("get", key, None)? == setting["after"].as_str().unwrap_or_default()
        {
            self.gsettings("set", key, Some(was))?;
        }
        // The copies stay, in case someone wants them.
        fs::remove_file(keep.join("state.json")).map_err(wrong)
    }

    /// The first of an app's files that is a link, and where it leads.
    fn link(&self, app: &toml::Value) -> Option<PathBuf> {
        let config = PathBuf::from(&self.env["XDG_CONFIG_HOME"]);
        let root = config.canonicalize().ok()?;
        self.paths(app, "config")
            .into_iter()
            .chain(self.paths(app, "output_path"))
            .find_map(|path| {
                let place = path.ancestors().find(|p| p.exists())?;
                let real = place.canonicalize().ok()?;
                (real != root.join(place.strip_prefix(&config).ok()?)).then_some(real)
            })
    }
}

/// Turns the colours off for every app and puts their settings back, such as before Rougarou is removed.
pub fn restore() -> super::Result<()> {
    let place = Place::here().ok_or("HOME is not set.")?;
    if place.templates.is_none() {
        return Err(
            "Rougarou's theme files are missing or from another version. Install it again first."
                .into(),
        );
    }
    let on = place.on();
    // Saved first, or a running desktop would colour them again.
    settings::save(&[
        ("theme.apps", toml::Value::Array(vec![])),
        ("theme.sync_color_scheme", false.into()),
    ])?;
    let failed = place.update(&Wanted {
        apps: vec![],
        palette: None,
        light: false,
        edited: vec![],
        windows: [None; 4],
    });
    if on.is_empty() {
        println!("No app has Rougarou's colors, so there is nothing to put back.");
    }
    for id in on
        .iter()
        .filter(|id| failed.iter().all(|(other, _)| other != *id))
    {
        println!("{id}: settings put back");
    }
    for (id, outcome) in &failed {
        if let Err(error) = outcome {
            eprintln!("{id}: {error}");
        }
    }
    if !failed.is_empty() {
        return Err(format!(
            "Some settings were not put back. The copies are in {}.",
            place.keep.display()
        )
        .into());
    }
    Ok(())
}

fn catalog() -> &'static toml::Value {
    static PARSED: std::sync::OnceLock<toml::Value> = std::sync::OnceLock::new();
    PARSED.get_or_init(|| toml::from_str(CATALOG).expect("the bundled catalog"))
}

/// Where the settings of apps lead that are links, such as into a dotfiles folder.
pub fn links() -> BTreeMap<String, PathBuf> {
    let Some(place) = Place::here() else {
        return BTreeMap::new();
    };
    catalog()["templates"]
        .as_table()
        .into_iter()
        .flatten()
        .filter(|(id, _)| shared(id))
        .filter_map(|(id, app)| Some((id.clone(), place.link(app)?)))
        .collect()
}

/// One word or several.
fn words<'a>(app: &'a toml::Value, key: &str) -> Vec<&'a str> {
    match app.get(key) {
        Some(toml::Value::Array(all)) => all.iter().filter_map(toml::Value::as_str).collect(),
        Some(one) => one.as_str().into_iter().collect(),
        None => vec![],
    }
}

/// A settings file, if there is one. One that is not text is left alone.
fn read(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Which lines of `was` are gone in `now`, leaving out empty ones.
fn lost(was: &str, now: &str) -> Vec<usize> {
    let mut there: HashMap<&str, usize> = HashMap::new();
    for line in now.lines() {
        *there.entry(line).or_default() += 1;
    }
    was.lines()
        .enumerate()
        .filter(|(_, line)| match there.get_mut(line) {
            Some(n) if *n > 0 => {
                *n -= 1;
                false
            }
            _ => !line.trim().is_empty(),
        })
        .map(|(i, _)| i)
        .collect()
}

/// Puts lines of `was` back into `now`, each below the one that was above it.
fn give_back(was: &str, lines: &[usize], now: &str) -> String {
    let (was, mut now): (Vec<_>, Vec<_>) = (was.lines().collect(), now.lines().collect());
    let missing = lost(&was.join("\n"), &now.join("\n"));
    for &i in lines.iter().filter(|i| missing.contains(i)) {
        let at = was[..i]
            .iter()
            .rev()
            .filter(|l| !l.trim().is_empty())
            .find_map(|above| now.iter().position(|l| l == above))
            .map_or(0, |i| i + 1);
        now.insert(at, was[i]);
    }
    if now.is_empty() {
        String::new()
    } else {
        now.join("\n") + "\n"
    }
}

/// Hue, saturation and lightness, each from 0 to 1.
fn hsl(color: u32) -> [f64; 3] {
    let [r, g, b] = [16, 8, 0].map(|s| f64::from(color >> s & 0xff) / 255.);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (light, d) = ((max + min) / 2., max - min);
    if d == 0. {
        return [0., 0., light];
    }
    let hue = if max == r {
        (g - b) / d
    } else if max == g {
        (b - r) / d + 2.
    } else {
        (r - g) / d + 4.
    };
    [
        (hue / 6.).rem_euclid(1.),
        d / (1. - (2. * light - 1.).abs()),
        light,
    ]
}

fn color([hue, sat, light]: [f64; 3]) -> u32 {
    let a = sat * light.min(1. - light);
    [0., 8., 4.].iter().fold(0xff, |all, n| {
        let k = (n + hue * 12.) % 12.;
        all << 8
            | ((light - a * (k - 3.).min(9. - k).clamp(-1., 1.)) * 255.)
                .round()
                .clamp(0., 255.) as u32
    })
}

/// Every colour the theme files ask for, from the sixteen of a palette.
fn tokens(palette: &Value, light: bool) -> HashMap<String, u32> {
    let get = |at: &Value, or: u32| {
        at.as_str()
            .and_then(|s| u32::from_str_radix(s.strip_prefix('#')?, 16).ok())
            .map_or(or, |c| c | 0xff00_0000)
    };
    let mut all: HashMap<String, u32> = HashMap::new();
    for role in [
        "primary",
        "on_primary",
        "secondary",
        "on_secondary",
        "tertiary",
        "on_tertiary",
        "error",
        "on_error",
        "surface",
        "on_surface",
        "surface_variant",
        "on_surface_variant",
        "outline",
        "shadow",
        "hover",
        "on_hover",
    ] {
        let key: String = role
            .split('_')
            .map(|w| w[..1].to_uppercase() + &w[1..])
            .collect();
        all.insert(
            role.into(),
            get(
                &palette[format!("m{key}")],
                if role.starts_with("on_") == light {
                    0xff00_0000
                } else {
                    0xffff_ffff
                },
            ),
        );
    }
    let of = |name: &str| all[name];
    let (surface, variant, text) = (of("surface"), of("surface_variant"), of("on_surface"));
    let mut more: Vec<(String, u32)> = vec![];
    for role in ["primary", "secondary", "tertiary", "error"] {
        let [h, s, l] = hsl(of(role));
        let back = color(if light {
            [h, (s - 0.2).max(0.3), (l + 0.35).min(0.85)]
        } else {
            [h, s + 0.15 * (1. - s), (l - 0.35).max(0.15)]
        });
        more.push((format!("{role}_container"), back));
        more.push((
            format!("on_{role}_container"),
            readable(color([h, s, if light { 0.15 } else { 0.9 }]), back, 4.5),
        ));
        more.push((
            format!("{role}_fixed_dim"),
            color([h, s.max(0.65), if light { 0.3 } else { 0.75 }]),
        ));
    }
    let mix = |t: f64| {
        [16, 8, 0].iter().fold(0xff, |c, s| {
            let part = |c: u32| f64::from(c >> s & 0xff);
            c << 8 | (part(surface) + (part(variant) - part(surface)) * t) as u32
        })
    };
    let [h, s, l] = hsl(variant);
    let step = |by: f64, dark: f64, bright: f64| {
        color([
            h,
            s,
            if light {
                (l - by).max(bright)
            } else {
                (l + by).min(dark)
            },
        ])
    };
    more.extend(
        [
            ("surface_container", variant),
            ("surface_container_lowest", mix(0.2)),
            ("surface_container_low", mix(0.5)),
            ("surface_container_high", step(0.04, 0.4, 0.6)),
            ("surface_container_highest", step(0.08, 0.45, 0.55)),
            ("background", surface),
            ("on_background", text),
            ("window_ring", of("primary")),
            ("window_border", readable(of("outline"), surface, 3.)),
            ("window_titlebar", variant),
            ("window_backdrop", surface),
            ("outline_variant", of("outline")),
            ("outline", readable(of("outline"), surface, 3.)),
            (
                "inverse_surface",
                color([hsl(surface)[0], 0.08, if light { 0.15 } else { 0.9 }]),
            ),
        ]
        .map(|(k, v)| (k.to_string(), v)),
    );
    all.extend(more);
    // A palette can bring colours for terminals. Otherwise they come from the others.
    let own = &palette["terminal"];
    let (back, of) = (get(&own["background"], surface), |name: &str| all[name]);
    let on = |name: &str| readable(of(name), back, 4.5);
    let mut term = vec![
        ("foreground".to_string(), get(&own["foreground"], text)),
        ("background".into(), back),
        ("cursor".into(), get(&own["cursor"], text)),
        ("cursor_text".into(), get(&own["cursorText"], back)),
        (
            "selection_fg".into(),
            get(&own["selectionFg"], of("on_surface_variant")),
        ),
        ("selection_bg".into(), get(&own["selectionBg"], variant)),
    ];
    for (name, normal, bright) in [
        ("black", variant, of("outline")),
        ("red", on("error"), 0),
        ("green", on("primary"), 0),
        ("yellow", on("secondary"), 0),
        ("blue", on("tertiary"), 0),
        ("magenta", on("primary_fixed_dim"), 0),
        ("cyan", on("secondary_fixed_dim"), 0),
        ("white", text, 0),
    ] {
        term.push((format!("normal_{name}"), get(&own["normal"][name], normal)));
        term.push((
            format!("bright_{name}"),
            get(
                &own["bright"][name],
                if bright == 0 { normal } else { bright },
            ),
        ));
    }
    all.extend(
        term.into_iter()
            .map(|(name, color)| (format!("terminal_{name}"), color)),
    );
    all
}

/// Puts the colours into a theme file.
fn fill(text: &str, tokens: &HashMap<String, u32>, mode: &str) -> Result<String, String> {
    let (mut out, mut rest) = (String::new(), text);
    while let Some((before, (inside, after))) = rest
        .split_once("{{")
        .and_then(|(b, r)| Some((b, r.split_once("}}")?)))
    {
        out += before;
        rest = after;
        let ask = || {
            format!(
                "Its theme file asks for “{}”, which Rougarou doesn't know.",
                inside.trim()
            )
        };
        if inside.trim() == "mode" {
            out += mode;
            continue;
        }
        let (what, filter) = inside.split_once('|').unwrap_or((inside, ""));
        let [_, name, _, form] = what.trim().split('.').collect::<Vec<_>>()[..] else {
            return Err(ask());
        };
        let mut c = *tokens.get(name).ok_or_else(ask)?;
        if let Some(by) = filter.trim().strip_prefix("darken ") {
            let [h, s, l] = hsl(c);
            c = color([
                h,
                s,
                (l - by.trim().parse::<f64>().map_err(|_| ask())?).max(0.),
            ]);
        } else if !filter.is_empty() {
            return Err(ask());
        }
        match form {
            "hex" => out += &hex(c),
            "hex_stripped" => out += &hex(c)[1..],
            "rgb_csv" => out += &format!("{},{},{}", c >> 16 & 0xff, c >> 8 & 0xff, c & 0xff),
            _ => return Err(ask()),
        }
    }
    Ok(out + rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn palette() -> Value {
        settings::palette_from("builtin", "Nord").unwrap()
    }

    /// A home of its own, where nothing reaches the programs of the real session.
    fn place(name: &str) -> Place {
        let root = env::temp_dir().join(format!("rougarou-themes-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let bin = root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(root.join("home/.config")).unwrap();
        let stand = |name: &str, script: &str| {
            let path = bin.join(name);
            fs::write(&path, format!("#!/bin/bash\n{script}\n")).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        };
        for name in [
            "pkill",
            "pgrep",
            "systemctl",
            "gdbus",
            "dconf",
            "emacsclient",
            "kreadconfig6",
            "plasma-apply-colorscheme",
        ] {
            stand(
                name,
                "echo \"$(basename $0) $*\" >>$HOME/../ran; case $0 in *pgrep) exit 1;; esac",
            );
        }
        stand(
            "gsettings",
            r#"f="$HOME/../set-$3"; case $1 in get) cat "$f" 2>/dev/null || echo "'old'";; set) echo "$4" | sed "s/^'*/'/; s/'*$/'/" >"$f";; list-schemas) echo org.gnome.desktop.interface;; esac"#,
        );
        let home = root.join("home").to_str().unwrap().to_string();
        let env = BTreeMap::from([
            ("PATH", format!("{}:/usr/bin:/bin", bin.display())),
            ("XDG_CONFIG_HOME", format!("{home}/.config")),
            ("XDG_DATA_HOME", format!("{home}/.local/share")),
            ("XDG_CACHE_HOME", format!("{home}/.cache")),
            ("XDG_CONFIG_DIRS", format!("{home}/none")),
            ("STARSHIP_CONFIG", format!("{home}/.config/starship.toml")),
            ("KITTY_CONFIG_DIRECTORY", format!("{home}/.config/kitty")),
            (
                "WEZTERM_CONFIG_FILE",
                format!("{home}/.config/wezterm/wezterm.lua"),
            ),
            ("HOME", home),
        ]);
        Place {
            env,
            keep: root.join("backups"),
            templates: scripts(),
        }
    }

    /// Every file below a folder, with what is in it and where it leads.
    fn tree(dir: &Path) -> BTreeMap<PathBuf, (String, Option<PathBuf>)> {
        let mut all = BTreeMap::new();
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            // Rougarou's own configs, which are not the user's.
            if path.ends_with(".config/rougarou") {
                continue;
            }
            if path.is_dir() {
                all.extend(tree(&path));
            } else {
                all.insert(
                    path.clone(),
                    (
                        fs::read_to_string(&path).unwrap(),
                        fs::read_link(&path).ok(),
                    ),
                );
            }
        }
        all
    }

    fn wanted(apps: &[&str], light: bool) -> Wanted {
        Wanted {
            apps: apps.iter().map(|a| a.to_string()).collect(),
            palette: Some(palette()),
            light,
            edited: vec![],
            windows: [None; 4],
        }
    }

    /// Settings as people have them: with a theme of their own, and with more than one way to write it.
    const CONFIGS: [(&str, &[(&str, &str)]); 12] = [
        (
            "alacritty",
            &[(
                "alacritty/alacritty.toml",
                "[general]\nimport = [\"~/a.toml\"]\nlive_config_reload = true\n\n[font]\nsize = 12\n",
            )],
        ),
        (
            "alacritty",
            &[(
                "alacritty/alacritty.toml",
                "[general]\nimport = [\n    \"~/a.toml\",\n]\n[font]\nsize = 12\n",
            )],
        ),
        (
            "alacritty",
            &[("alacritty/alacritty.toml", "[font]\nsize = 12\n")],
        ),
        (
            "btop",
            &[(
                "btop/btop.conf",
                "#? Config\ncolor_theme = \"Default\"\ntruecolor = true\n",
            )],
        ),
        (
            "cava",
            &[(
                "cava/config",
                "[general]\nbars = 0\n\n[color]\ntheme = \"mine\"\n; foreground = red\n\n[smoothing]\nmonstercat = 1\n",
            )],
        ),
        (
            "foot",
            &[(
                "foot/foot.ini",
                "[main]\nfont=Mono:size=11\ninclude=~/.config/foot/themes/nord\n\n[scrollback]\nlines=2000\n",
            )],
        ),
        (
            "ghostty",
            &[(
                "ghostty/config",
                "font-size = 12\ntheme = Nord\nwindow-decoration = false\n",
            )],
        ),
        (
            "gtk",
            &[
                ("gtk-3.0/gtk.css", "window { margin: 0; }\n"),
                ("gtk-4.0/gtk.css", "@import url(\"mine.css\");\n"),
            ],
        ),
        (
            "kitty",
            &[(
                "kitty/kitty.conf",
                "font_size 11\n# BEGIN_KITTY_THEME\n# Nord\ninclude current-theme.conf\n# END_KITTY_THEME\nshell fish",
            )],
        ),
        (
            "starship",
            &[(
                "starship.toml",
                "\"$schema\" = 'https://starship.rs/config-schema.json'\nadd_newline = false\npalette = \"mine\"\n\n[palettes.mine]\nred = \"#ff0000\"\n\n\n",
            )],
        ),
        (
            "wezterm",
            &[(
                "wezterm/wezterm.lua",
                "local config = {}\nconfig.color_scheme = \"Nord\"\nreturn config\n",
            )],
        ),
        ("emacs", &[("emacs/init.el", "(menu-bar-mode -1)\n")]),
    ];

    #[test]
    fn every_theme_file_fills_in() {
        let place = place("fill");
        let (catalog, templates) = (catalog(), place.templates.clone().unwrap());
        for light in [false, true] {
            for palette in [palette(), settings::palette_from("builtin", "Ayu").unwrap()] {
                let mode = if light { "light" } else { "dark" };
                let tokens = tokens(&palette[mode], light);
                for (id, app) in catalog["templates"].as_table().unwrap() {
                    for input in words(app, "input_path") {
                        let text = fill(
                            &fs::read_to_string(templates.join(input)).unwrap(),
                            &tokens,
                            mode,
                        )
                        .unwrap_or_else(|e| panic!("{id}: {e}"));
                        assert!(!text.contains("{{") && !text.contains("}}"), "{id}");
                        if input.ends_with(".toml") {
                            text.parse::<toml::Table>()
                                .unwrap_or_else(|e| panic!("{id}: {e}"));
                        }
                    }
                }
                for name in ["red", "green", "blue", "cyan"] {
                    assert!(
                        super::super::generate::contrast(
                            tokens[&format!("terminal_normal_{name}")],
                            tokens["terminal_background"]
                        ) > if palette["dark"]["terminal"].is_null() {
                            4.49
                        } else {
                            1.2
                        },
                        "{name}"
                    );
                }
            }
        }
        assert!(
            catalog["catalog"]
                .as_table()
                .unwrap()
                .keys()
                .all(|id| catalog["templates"].get(id).is_some())
        );
        assert_eq!(
            (
                hsl(0xffff0000),
                color([0., 1., 0.5]),
                color(hsl(0xff336699))
            ),
            ([0., 1., 0.5], 0xffff0000, 0xff336699)
        );
        assert!(
            fill(
                "{{colors.nothing.default.hex}}",
                &tokens(&palette()["dark"], false),
                "dark"
            )
            .is_err()
        );
        fs::remove_dir_all(place.keep.parent().unwrap()).unwrap();
    }

    #[test]
    fn turning_an_app_off_leaves_its_settings_as_they_were() {
        std::thread::scope(|scope| {
            for (i, (id, files)) in CONFIGS.into_iter().enumerate() {
                scope.spawn(move || {
                    for linked in [false, true] {
                        let place = place(&format!("off-{i}-{linked}"));
                        let config = PathBuf::from(&place.env["XDG_CONFIG_HOME"]);
                        for (name, text) in files {
                            let path = config.join(name);
                            fs::create_dir_all(path.parent().unwrap()).unwrap();
                            if linked {
                                let real = place
                                    .keep
                                    .parent()
                                    .unwrap()
                                    .join("home/dotfiles")
                                    .join(name);
                                fs::create_dir_all(real.parent().unwrap()).unwrap();
                                fs::write(&real, text).unwrap();
                                symlink(&real, &path).unwrap();
                            } else {
                                fs::write(path, text).unwrap();
                            }
                        }
                        let home = PathBuf::from(&place.env["HOME"]);
                        let before = tree(&home);
                        let what = format!("{id} {i} linked:{linked}");
                        for light in [false, true] {
                            assert_eq!(
                                place.update(&wanted(&[id], light)),
                                [(id.to_string(), Ok(String::new()))],
                                "{what}"
                            );
                        }
                        let on = tree(&home);
                        // What a script needs for itself is in the cache.
                        let theirs = |all: &BTreeMap<PathBuf, _>| {
                            all.clone()
                                .into_iter()
                                .filter(|(path, _)| !path.starts_with(home.join(".cache")))
                                .collect::<BTreeMap<_, (String, Option<PathBuf>)>>()
                        };
                        assert_eq!(theirs(&on) == before, !shared(id), "{what}");
                        if id == "foot" {
                            // Later colors win.
                            let text = &on[&config.join(files[0].0)].0;
                            let at = |line: &str| text.find(line).unwrap_or_else(|| panic!("{what}: {text}"));
                            assert!(at("themes/nord") < at("themes/rougarou"), "{text}");
                        }
                        if id == "alacritty" {
                            let text = &on[&config.join(files[0].0)].0;
                            let doc: toml::Value = text
                                .parse::<toml::Table>()
                                .unwrap_or_else(|e| panic!("{what}: {e}\n{text}"))
                                .into();
                            assert!(
                                doc["general"]["import"]
                                    .as_array()
                                    .unwrap()
                                    .last()
                                    .unwrap()
                                    .as_str()
                                    .unwrap()
                                    .ends_with("rougarou.toml"),
                                "{text}"
                            );
                        }
                        assert_eq!(
                            place.link(&catalog()["templates"][id]).is_some(),
                            linked && id != "emacs" && shared(id),
                            "{what}"
                        );
                        assert_eq!(place.update(&wanted(&[], true)), [], "{what}");
                        assert_eq!(tree(&home), before, "{what}");
                        // With a change in between, that stays and the rest comes back.
                        if id == "emacs" || !shared(id) {
                            fs::remove_dir_all(place.keep.parent().unwrap()).unwrap();
                            continue;
                        }
                        place.update(&wanted(&[id], false));
                        for (name, _) in files {
                            let path = config.join(name);
                            let text = fs::read_to_string(&path).unwrap();
                            fs::write(path, format!("# my own line\n{text}")).unwrap();
                        }
                        place.update(&wanted(&[id], true));
                        assert_eq!(place.update(&wanted(&[], true)), [], "{what}");
                        for (name, text) in files {
                            let now = fs::read_to_string(config.join(name)).unwrap();
                            let lines = |t: &str| {
                                t.lines()
                                    .filter(|l| !l.trim().is_empty())
                                    .map(String::from)
                                    .collect::<Vec<_>>()
                            };
                            assert_eq!(
                                lines(&now),
                                lines(&format!("# my own line\n{text}")),
                                "{what}"
                            );
                        }
                        assert!(place.on().is_empty());
                        fs::remove_dir_all(place.keep.parent().unwrap()).unwrap();
                    }
                });
            }
        });
    }

    #[test]
    fn apps_without_settings_get_none_left_behind() {
        let place = place("none");
        let home = PathBuf::from(&place.env["HOME"]);
        let all: Vec<String> = catalog()["templates"]
            .as_table()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        let done: BTreeMap<_, _> = place.update(&wanted(&all, false)).into_iter().collect();
        // These need a file of the user's, and say so.
        for id in ["cava", "ghostty", "emacs"] {
            assert!(done[id].is_err(), "{id} {:?}", done[id]);
        }
        for id in [
            "kitty",
            "foot",
            "gtk",
            "alacritty",
            "starship",
            "wezterm",
            "kcolorscheme",
            "color-scheme",
        ] {
            assert_eq!(done[id], Ok(String::new()), "{id}");
        }
        for id in ["qt", "helix", "btop"] {
            assert!(done[id].as_ref().is_ok_and(|n| !n.is_empty()), "{id}");
        }
        let set =
            |key: &str| fs::read_to_string(home.join(format!("../set-{key}"))).unwrap_or_default();
        assert_eq!(set("color-scheme").trim(), "'prefer-dark'");
        // Nothing runs again without a change.
        let ran = || {
            fs::read_to_string(home.join("../ran"))
                .unwrap_or_default()
                .lines()
                .filter(|l| l.contains("kitty"))
                .count()
        };
        let before = ran();
        place.update(&wanted(&all, false));
        assert_eq!(ran(), before);
        place.update(&wanted(&all, true));
        assert!(ran() > before && set("color-scheme").trim() == "'prefer-light'");
        place.update(&wanted(&[], true));
        assert_eq!(tree(&home), BTreeMap::new());
        assert_eq!(set("color-scheme").trim(), "'old'");
        assert!(place.on().is_empty());
        fs::remove_dir_all(place.keep.parent().unwrap()).unwrap();
    }

    #[test]
    fn window_borders_follow_the_palette() {
        let place = place("borders");
        let path =
            PathBuf::from(&place.env["XDG_CONFIG_HOME"]).join("rougarou/config.d/theme.toml");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        // As paw2-shell left it.
        let old = "[colors]\nfocus_ring = '#BD93F9'\n";
        fs::write(&path, old).unwrap();
        for light in [false, true] {
            assert_eq!(
                place.update(&wanted(&["rougarou"], light)),
                [("rougarou".to_string(), Ok(String::new()))]
            );
            let doc: toml::Table = fs::read_to_string(&path).unwrap().parse().unwrap();
            let mode = if light { "light" } else { "dark" };
            assert!(
                doc["colors"]["focus_ring"]
                    .as_str()
                    .unwrap()
                    .eq_ignore_ascii_case(palette()[mode]["mPrimary"].as_str().unwrap())
            );
        }
        // Colours of the user's own stay, the others still follow.
        let mut own = wanted(&["rougarou"], false);
        own.windows =
            configured(&toml::from_str("[appearance]\nfocus_ring_color = '#123456'\n").unwrap());
        place.update(&own);
        let doc: toml::Table = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(doc["colors"]["focus_ring"].as_str(), Some("#123456"));
        assert_ne!(doc["colors"]["unfocused_border"], doc["colors"]["backdrop"]);
        assert!(
            doc["colors"]["backdrop"]
                .as_str()
                .unwrap()
                .eq_ignore_ascii_case(palette()["dark"]["mSurface"].as_str().unwrap())
        );
        assert_eq!(
            fs::read_to_string(place.keep.join("rougarou/1-theme.toml")).unwrap(),
            old
        );
        assert_eq!(place.update(&wanted(&[], false)), []);
        assert!(!path.exists());
        fs::remove_dir_all(place.keep.parent().unwrap()).unwrap();
    }

    #[test]
    fn wezterm_loads_the_users_config_from_where_it_would_look() {
        let home = crate::dirs::Tree::new("wezterm");
        let config = home.join(".config");
        assert_eq!(
            usual("wezterm.lua", &config, &home),
            config.join("wezterm/wezterm.lua")
        );
        fs::write(home.join(".wezterm.lua"), "").unwrap();
        assert_eq!(
            usual("wezterm.lua", &config, &home),
            home.join(".wezterm.lua")
        );
        assert_eq!(usual("kitty", &config, &home), config.join("kitty"));

        let place = place("wezterm");
        let config = PathBuf::from(&place.env["XDG_CONFIG_HOME"]);
        let (theirs, own) = (
            config.join("wezterm/wezterm.lua"),
            config.join("rougarou/wezterm.lua"),
        );
        fs::create_dir_all(theirs.parent().unwrap()).unwrap();
        fs::write(&theirs, "return { font_size = 15 }").unwrap();
        let good = [("wezterm".to_string(), Ok(String::new()))];
        assert_eq!(place.update(&wanted(&["wezterm"], false)), good);
        assert!(
            fs::read_to_string(&own)
                .unwrap()
                .contains(&format!("\"{}\"", theirs.display()))
        );
        assert_eq!(
            fs::read_to_string(&theirs).unwrap(),
            "return { font_size = 15 }"
        );
        assert_eq!(place.update(&wanted(&[], false)), []);
        assert_eq!(
            (
                fs::read_link(&own).unwrap(),
                fs::read_to_string(&theirs).unwrap().as_str()
            ),
            (theirs, "return { font_size = 15 }")
        );
        fs::remove_dir_all(place.keep.parent().unwrap()).unwrap();
    }

    #[test]
    fn kitty_and_starship_leave_the_users_config_alone() {
        let place = place("own");
        let config = PathBuf::from(&place.env["XDG_CONFIG_HOME"]);
        let (theirs, own) = (config.join("kitty"), config.join("rougarou/kitty"));
        let (star, own_star) = (
            config.join("starship.toml"),
            config.join("rougarou/starship.toml"),
        );
        fs::create_dir_all(theirs.join("scripts")).unwrap();
        let old = "font_size 11\n";
        fs::write(
            theirs.join("kitty.conf"),
            format!("{old}include themes/rougarou.conf\n"),
        )
        .unwrap();
        fs::write(theirs.join("tab_bar.py"), "# mine\n").unwrap();
        fs::write(&star, "add_newline = false\npalette = \"mine\"\n").unwrap();
        // As a version left it that wrote into the user's file.
        fs::create_dir_all(place.keep.join("kitty")).unwrap();
        fs::write(place.keep.join("kitty/1-kitty.conf"), old).unwrap();
        fs::write(place.keep.join("kitty/state.json"), json!({"stamp": "old", "files": [{"path": theirs.join("kitty.conf"), "copy": "1-kitty.conf", "lost": [], "after": format!("{old}include themes/rougarou.conf\n")}]}).to_string()).unwrap();

        let good = [
            ("kitty".to_string(), Ok(String::new())),
            ("starship".to_string(), Ok(String::new())),
        ];
        assert_eq!(place.update(&wanted(&["kitty", "starship"], false)), good);
        assert_eq!(fs::read_to_string(theirs.join("kitty.conf")).unwrap(), old);
        let made = fs::read_to_string(own.join("kitty.conf")).unwrap();
        let line = |text: &str| made.lines().position(|l| l == text).unwrap();
        assert!(
            line(&format!("include {}", theirs.join("kitty.conf").display()))
                < line("include rougarou.conf")
        );
        assert!(
            fs::read_to_string(own.join("rougarou.conf"))
                .unwrap()
                .contains("background #")
        );
        assert_eq!(
            fs::read_link(own.join("tab_bar.py")).unwrap(),
            theirs.join("tab_bar.py")
        );
        assert!(own.join("scripts").is_dir());
        let prompt = || {
            fs::read_to_string(&own_star)
                .unwrap()
                .parse::<toml::Table>()
                .unwrap()
        };
        assert_eq!(
            (
                prompt()["palette"].as_str(),
                prompt()["add_newline"].as_bool()
            ),
            (Some("rougarou"), Some(false))
        );

        // An edit of the user's arrives, and a file that is gone does not stay.
        fs::write(&star, "add_newline = true\n").unwrap();
        fs::remove_file(theirs.join("tab_bar.py")).unwrap();
        fs::write(theirs.join("open-actions.conf"), "").unwrap();
        assert_eq!(place.update(&wanted(&["kitty", "starship"], false)), good);
        assert_eq!(prompt()["add_newline"].as_bool(), Some(true));
        assert!(!own.join("tab_bar.py").is_symlink() && own.join("open-actions.conf").is_symlink());

        // Off, whatever still looks there finds the user's, and on again does not write into it.
        for _ in 0..2 {
            assert_eq!(place.update(&wanted(&[], false)), []);
            assert_eq!(
                (
                    fs::read_link(&own).unwrap(),
                    fs::read_link(&own_star).unwrap()
                ),
                (theirs.clone(), star.clone())
            );
            place.update(&wanted(&["kitty", "starship"], true));
            assert!(
                !own.is_symlink()
                    && !own_star.is_symlink()
                    && !theirs.join("rougarou.conf").exists()
            );
            assert_eq!(fs::read_to_string(&star).unwrap(), "add_newline = true\n");
        }
        fs::remove_dir_all(place.keep.parent().unwrap()).unwrap();
    }
}
