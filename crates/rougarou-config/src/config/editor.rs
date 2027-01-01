use super::*;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicU64, Ordering};
use toml::Value;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn write(target: &Path, text: &str) -> io::Result<()> {
    if target.is_symlink() {
        return Err(io::Error::other("Cannot replace a symbolic link"));
    }
    let parent = target
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Missing parent directory"))?;
    fs::create_dir_all(parent)?;
    let name = target
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("config");
    let pid = std::process::id();
    let (temp, mut file) = loop {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{name}.tmp-{pid}-{seq}"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&candidate)
        {
            Ok(file) => break (candidate, file),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    };
    if let Err(err) = file
        .write_all(text.as_bytes())
        .and_then(|_| file.sync_all())
        .and_then(|_| fs::rename(&temp, target))
    {
        let _ = fs::remove_file(&temp);
        return Err(err);
    }
    Ok(())
}

pub fn get<'a>(doc: &'a Value, key: &str) -> Option<&'a Value> {
    key.split('.').try_fold(doc, |v, k| v.get(k))
}

pub fn set(doc: &mut Value, key: &str, value: Option<Value>) -> Result<()> {
    put(doc, &key.split('.').collect::<Vec<_>>(), value)
}

/// Sets or removes one value. Unlike `set`, a name on the way may hold dots, as monitor and key names do.
pub fn put(doc: &mut Value, path: &[impl AsRef<str>], value: Option<Value>) -> Result<()> {
    let table = doc.as_table_mut().ok_or("Expected a configuration table")?;
    match path {
        [] => return Err("Empty configuration key".into()),
        [last] => {
            if let Some(v) = value {
                table.insert(last.as_ref().into(), v);
            } else {
                table.remove(last.as_ref());
            }
        }
        [first, rest @ ..] => {
            if value.is_none() && !table.contains_key(first.as_ref()) {
                return Ok(());
            }
            put(
                table
                    .entry(first.as_ref())
                    .or_insert_with(|| Value::Table(Default::default())),
                rest,
                value,
            )?;
        }
    }
    Ok(())
}

/// Whether the configuration is still the one a first run wrote. The shell adds `theme.toml` by itself.
pub fn untouched() -> bool {
    config_path().is_ok_and(|path| {
        fs::read_to_string(&path).is_ok_and(|text| text == first_run_config())
            && ConfigWatcher::new(path)
                .layers()
                .iter()
                .skip(1)
                .all(|layer| layer.ends_with("theme.toml"))
    })
}

/// The files an editor writes: one for the keys, and one for the rest.
const OWN: [&str; 2] = ["keybinds.toml", "shell.toml"];

pub struct Editor {
    path: PathBuf,
    pub document: Value,
}

pub(super) fn overlay_path(config: &Path, name: &str) -> Result<PathBuf> {
    Ok(config
        .parent()
        .ok_or("Missing config directory")?
        .join(OVERLAY_DIR)
        .join(name))
}

impl Editor {
    pub fn open() -> Result<Self> {
        Self::read(config_path()?)
    }

    pub fn sample(document: Value) -> Self {
        Self {
            path: "/missing/config.toml".into(),
            document,
        }
    }

    pub(super) fn read(path: PathBuf) -> Result<Self> {
        let layers = ConfigWatcher::new(path.clone()).layers();
        let (document, _) = ConfigWatcher::read(&layers)?;
        parse_value(document.clone())?;
        Ok(Self { path, document })
    }

    /// What this editor's own files have, to put it back later.
    pub fn own(&self) -> Result<Value> {
        let mut own = Value::Table(Default::default());
        for name in OWN {
            match fs::read_to_string(overlay_path(&self.path, name)?) {
                Ok(text) => merge(&mut own, toml::from_str(&text)?),
                Err(err) if err.kind() == io::ErrorKind::NotFound => (),
                Err(err) => return Err(err.into()),
            }
        }
        Ok(own)
    }

    /// The configuration as it would be without this editor's own files.
    pub fn base(&self) -> Result<Value> {
        let watcher = ConfigWatcher::new(self.path.clone());
        let own = [overlay_path(&self.path, OWN[0])?, overlay_path(&self.path, OWN[1])?];
        let layers: Vec<_> = watcher
            .layers()
            .into_iter()
            .filter(|layer| !own.contains(layer))
            .collect();
        Ok(ConfigWatcher::read(&layers)?.0)
    }

    #[cfg(test)]
    pub fn save(&mut self, key: &str, value: Option<Value>) -> Result<()> {
        self.change(&[(key.split('.').map(String::from).collect(), value)])
    }

    /// Saves several values together, or none of them. `bindings` are only taken whole.
    pub fn change(&mut self, changes: &[(Vec<String>, Option<Value>)]) -> Result<()> {
        let mut groups: Vec<&str> = changes
            .iter()
            .filter_map(|(path, _)| path.first())
            .map(String::as_str)
            .collect();
        groups.sort_unstable();
        groups.dedup();
        if groups.iter().any(|g| {
            !matches!(
                *g,
                "layout"
                    | "appearance"
                    | "animations"
                    | "overview"
                    | "input"
                    | "theme"
                    | "backend"
                    | "monitors"
                    | "scratchpads"
                    | "window_rules"
                    | "autostart"
                    | "session"
                    | "bindings"
            )
        }) {
            return Err("Unsupported compositor section".into());
        }
        let watcher = ConfigWatcher::new(self.path.clone());
        let mut layers = watcher.layers();
        let mut parsed = ConfigWatcher::read_parsed(&layers)?;
        let mut doc = ConfigWatcher::merge_values(&parsed);
        if groups.iter().any(|g| doc.get(g) != self.document.get(g)) {
            return Err("Configuration changed. Reopen this page.".into());
        }
        for (path, value) in changes {
            put(&mut doc, path, value.clone())?;
        }
        let (keys, rest): (Vec<&str>, Vec<&str>) =
            groups.into_iter().partition(|g| *g == "bindings");
        let mut files = vec![];
        for (name, groups) in OWN.into_iter().zip([keys, rest]) {
            if groups.is_empty() {
                continue;
            }
            let keys = name == OWN[0];
            let target = overlay_path(&self.path, name)?;
            let mut overlay = toml::Table::new();
            let mut slot = 1;
            for (i, path) in layers.iter().enumerate().skip(1) {
                if path <= &target {
                    slot = i + 1;
                }
                if path == &target {
                    if path.is_symlink() {
                        return Err(format!("{name} is a symbolic link, which Settings does not replace").into());
                    }
                    overlay = parsed[i].clone().try_into()?;
                    if overlay.keys().any(|k| (k == "bindings") != keys) {
                        return Err(format!("{name} has sections that do not belong there").into());
                    }
                    slot = i;
                } else if path > &target
                    && let Some(group) = groups.iter().find(|g| parsed[i].get(**g).is_some())
                {
                    return Err(format!("{} overrides {group}", path.display()).into());
                }
            }
            for group in groups {
                match doc.get(group) {
                    Some(value) => overlay.insert(group.into(), value.clone()),
                    None => overlay.remove(group),
                };
            }
            if layers.get(slot) == Some(&target) {
                layers.remove(slot);
                parsed.remove(slot);
            }
            // With nothing in it there is no use for the file.
            let text = (!overlay.is_empty())
                .then(|| toml::to_string_pretty(&overlay))
                .transpose()?;
            if let Some(text) = &text {
                layers.insert(slot, target.clone());
                parsed.insert(slot, toml::from_str(text)?);
            }
            files.push((target, text));
        }
        let merged = ConfigWatcher::merge_values(&parsed);
        parse_value(merged.clone())?;
        let place = |target: &Path, text: Option<&str>| match text {
            Some(text) => write(target, text),
            None => fs::remove_file(target).or_else(|err| {
                if err.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(err) }
            }),
        };
        let mut done: Vec<(&Path, Option<String>)> = vec![];
        for (target, text) in &files {
            let before = fs::read_to_string(target).ok();
            if let Err(err) = place(target, text.as_deref()) {
                for (target, before) in done {
                    if let Err(err) = place(target, before.as_deref()) {
                        tracing::warn!(%err, ?target, "could not put the configuration back");
                    }
                }
                return Err(err.into());
            }
            done.push((target, before));
        }
        self.document = merged;
        Ok(())
    }
}

pub fn effective(doc: &Value) -> Result<Value> {
    let validated = parse_value(doc.clone())?;
    let mut values = Value::Table(Default::default());
    for (key, value) in [
        ("layout", Value::try_from(&validated.layout)?),
        ("input", Value::try_from(validated.input)?),
        ("backend", Value::try_from(&validated.backend)?),
        ("appearance", Value::try_from(validated.appearance)?),
        ("animations", Value::try_from(validated.animations)?),
        ("overview", Value::try_from(validated.overview)?),
    ] {
        set(&mut values, key, Some(value))?;
        // What was written wins over its parsed form, which has lost precision
        // to `f32` and, for the shadow, its colour to premultiplication.
        if key != "layout"
            && let Some(written) = doc.get(key)
            && let Some(slot) = values.get_mut(key)
        {
            merge(slot, written.clone());
        }
    }
    if let Some(theme) = doc.get("theme") {
        set(&mut values, "theme", Some(theme.clone()))?;
    }
    let appearance = validated.appearance;
    for (key, value) in [
        (
            "animations.workspaces",
            validated
                .animations
                .workspaces
                .unwrap_or(validated.animations.enabled)
                .into(),
        ),
        ("appearance.titlebars", appearance.titlebars.into()),
        (
            "appearance.window_blur",
            appearance.window_blur.unwrap_or(appearance.blur).into(),
        ),
        (
            "appearance.shell_blur",
            appearance.shell_blur.unwrap_or(appearance.blur).into(),
        ),
        (
            "appearance.window_blur_radius",
            appearance.effective_window_blur_radius().into(),
        ),
        (
            "appearance.shell_blur_radius",
            appearance.effective_shell_blur_radius().into(),
        ),
        (
            "appearance.shadow",
            (appearance.effective_shadow_radius() > 0).into(),
        ),
    ] {
        set(&mut values, key, Some(value))?;
    }
    Ok(values)
}
