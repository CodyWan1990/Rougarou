use super::*;
use std::os::unix::fs::OpenOptionsExt;
use toml::Value;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub(crate) fn write(target: &Path, text: &str) -> io::Result<()> {
    if target.is_symlink() { return Err(io::Error::other("Cannot replace a symbolic link")); }
    fs::create_dir_all(target.parent().unwrap())?;
    let temp = target.with_extension(format!("tmp-{}", std::process::id()));
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temp)?;
    if let Err(err) = file.write_all(text.as_bytes()).and_then(|_| file.sync_all()).and_then(|_| fs::rename(&temp, target)) {
        let _ = fs::remove_file(temp);
        return Err(err);
    }
    Ok(())
}

pub fn get<'a>(doc: &'a Value, key: &str) -> Option<&'a Value> {
    key.split('.').try_fold(doc, |v, k| v.get(k))
}

pub fn set(doc: &mut Value, key: &str, value: Option<Value>) -> Result<()> {
    let mut node = doc;
    let mut parts = key.split('.').peekable();
    while let Some(part) = parts.next() {
        let table = node.as_table_mut().ok_or("Expected a configuration table")?;
        if parts.peek().is_none() {
            if let Some(v) = value { table.insert(part.into(), v); } else { table.remove(part); }
            break;
        }
        node = table.entry(part).or_insert_with(|| Value::Table(Default::default()));
    }
    Ok(())
}

pub struct Editor {
    path: PathBuf,
    pub document: Value,
}

impl Editor {
    pub fn open() -> Result<Self> { Self::read(config_path()?) }

    pub(super) fn read(path: PathBuf) -> Result<Self> {
        let layers = ConfigWatcher { path: path.clone(), sources: vec![], document: Value::Table(Default::default()) }.layers();
        let (document, _) = ConfigWatcher::read(&layers)?;
        parse_value(document.clone())?;
        Ok(Self { path, document })
    }

    pub fn save(&mut self, key: &str, value: Option<Value>) -> Result<()> {
        let group = key.split('.').next().unwrap();
        if !matches!(group, "layout" | "appearance" | "animations" | "overview" | "input" | "theme" | "backend" | "monitors") {
            return Err("Unsupported compositor section".into());
        }
        let watcher = ConfigWatcher { path: self.path.clone(), sources: vec![], document: Value::Table(Default::default()) };
        let mut layers = watcher.layers();
        let (mut doc, mut sources) = ConfigWatcher::read(&layers)?;
        if doc.get(group) != self.document.get(group) {
            return Err("Configuration changed. Reopen this page.".into());
        }
        let target = self.path.parent().unwrap().join(OVERLAY_DIR).join("shell.toml");
        let mut overlay = Value::Table(Default::default());
        let mut slot = 1;
        for (i, path) in layers.iter().enumerate().skip(1) {
            if path <= &target { slot = i+1; }
            if path == &target {
                overlay = toml::from_str(&sources[i])?;
                if overlay.get("bindings").is_some() { return Err("Unexpected bindings in shell.toml".into()); }
                slot = i;
            } else if path > &target && toml::from_str::<Value>(&sources[i])?.get(group).is_some() {
                return Err(format!("{} overrides {group}", path.display()).into());
            }
        }
        set(&mut doc, key, value)?;
        set(&mut overlay, group, doc.get(group).cloned())?;
        let text = toml::to_string_pretty(&overlay)?;
        if layers.get(slot) != Some(&target) {
            layers.insert(slot, target.clone());
            sources.insert(slot, String::new());
        }
        sources[slot] = text.clone();
        let merged = ConfigWatcher::merge_sources(&layers, &sources)?;
        parse_value(merged.clone())?;
        write(&target, &text)?;
        self.document = merged;
        Ok(())
    }
}

pub fn effective(doc: &Value) -> Result<Value> {
    let raw: RawConfig = doc.clone().try_into()?;
    let validated = parse_value(doc.clone())?;
    let mut values = Value::Table(Default::default());
    for (key, value) in [
        ("layout", Value::try_from(validated.layout)?),
        ("input", Value::try_from(raw.input)?),
        ("backend", Value::try_from(raw.backend)?),
        ("appearance", Value::try_from(raw.appearance)?),
        ("animations", Value::try_from(raw.animations)?),
        ("overview", Value::try_from(raw.overview)?),
    ] { set(&mut values,key,Some(value))?; }
    if let Some(theme) = doc.get("theme") { set(&mut values,"theme",Some(theme.clone()))?; }
    let appearance = validated.appearance;
    for (key,value) in [
        ("appearance.window_blur", appearance.window_blur.unwrap_or(appearance.blur).into()),
        ("appearance.shell_blur", appearance.shell_blur.unwrap_or(appearance.blur).into()),
        ("appearance.window_blur_radius", appearance.effective_window_blur_radius().into()),
        ("appearance.shell_blur_radius", appearance.effective_shell_blur_radius().into()),
        ("appearance.shadow", (appearance.effective_shadow_radius()>0).into()),
    ] { set(&mut values,key,Some(value))?; }
    Ok(values)
}
