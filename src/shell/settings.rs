use std::{env, fs, io, path::{Path, PathBuf}, time::SystemTime};
use toml::Value;

#[derive(Debug, PartialEq)]
pub struct Settings {
    pub dock: bool,
    pub reserve: bool,
    pub show_running: bool,
    pub active_monitor_only: bool,
    pub pinned: Vec<String>,
    pub light: bool,
    pub wallpaper: Option<PathBuf>,
    pub bar: bool,
    pub monitor: bool,
    pub osd_delay_ms: u64,
    pub osd_kinds: [bool; 3],
    pub palette: Option<serde_json::Value>,
}

fn root(kind: &str, fallback: &str) -> io::Result<PathBuf> {
    let path = [format!("PAW2_SHELL_{kind}_HOME"), format!("XDG_{kind}_HOME")]
        .iter()
        .filter_map(env::var_os)
        .map(PathBuf::from)
        .find(|p| p.is_absolute())
        .or_else(|| env::home_dir().map(|p| p.join(fallback)))
        .ok_or_else(|| io::Error::other("no home directory"))?;
    Ok(path.join("paw2-shell"))
}

pub fn asset(name: &str) -> PathBuf {
    let installed = Path::new("/usr/share/paw2-de-preview").join(name);
    if installed.is_file() {
        installed
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/shell").join(name)
    }
}

fn merge(base: &mut Value, other: Value) {
    match (base, other) {
        (Value::Table(a), Value::Table(b)) => {
            for (k, v) in b {
                if let Some(old) = a.get_mut(&k) {
                    merge(old, v);
                } else {
                    a.insert(k, v);
                }
            }
        }
        (old, new) => *old = new,
    }
}

fn files(path: Option<&Path>) -> io::Result<Vec<PathBuf>> {
    let dir = match path {
        Some(file) if file.is_file() => return Ok(vec![file.to_owned()]),
        Some(dir) => dir.to_owned(),
        None => root("CONFIG", ".config")?,
    };
    let mut files = Vec::new();
    if path.is_some() || dir.try_exists()? {
        for entry in fs::read_dir(dir)? {
            let p = entry?.path();
            if p.extension().is_some_and(|s| s == "toml") && p.is_file() {
                files.push(p);
            }
        }
    }
    files.sort();
    if path.is_none() {
        let overrides = root("STATE", ".local/state")?.join("settings.toml");
        if overrides.try_exists()? {
            files.push(overrides);
        }
    }
    Ok(files)
}

pub fn revision() -> io::Result<Vec<(PathBuf, SystemTime)>> {
    files(None)?.into_iter().map(|p| {
        let modified = fs::metadata(&p)?.modified()?;
        Ok((p, modified))
    }).collect()
}

impl Settings {
    pub fn load(path: Option<&Path>) -> io::Result<Self> {
        let mut values = Value::Table(Default::default());
        for file in files(path)? {
            let layer = toml::from_str::<Value>(&fs::read_to_string(&file)?)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", file.display())))?;
            merge(&mut values, layer);
        }
        Self::from_values(&values)
    }

    pub fn from_values(v: &Value) -> io::Result<Self> {
        let get = |key: &str| key.split('.').try_fold(v, |v,k| v.get(k));
        let flag = |key: &str, default| match get(key) {
            None => Ok(default),
            Some(v) => v.as_bool().ok_or_else(|| io::Error::other(format!("{key} must be a boolean"))),
        };
        let light = match get("theme.mode").map(Value::as_str) {
            Some(Some("light")) => true,
            Some(Some("dark" | "auto")) | None => false,
            _ => return Err(io::Error::other("invalid theme.mode")),
        };
        let pinned = match get("dock.pinned") {
            None => vec!["kitty".into(), "firefox".into(), "org.gnome.Nautilus".into()],
            Some(v) => v.clone().try_into::<Vec<String>>().map_err(io::Error::other)?,
        };
        let palette = get("theme.builtin").and_then(Value::as_str)
            .and_then(|name| palette(name).ok());
        let osd_delay_ms = match get("osd.hide_delay_ms") {
            Some(value) => value.as_integer().filter(|n| (250..=10000).contains(n))
                .ok_or_else(|| io::Error::other("osd.hide_delay_ms must be 250 to 10000"))? as u64,
            None => 1400,
        };
        let volume = flag("osd.kinds.volume", true)?;
        Ok(Self {
            monitor: flag("system.monitor.enabled", true)?,
            osd_delay_ms,
            osd_kinds: [
                volume && flag("osd.kinds.volume_output", true)?,
                volume && flag("osd.kinds.volume_input", true)?,
                flag("osd.kinds.brightness", true)?,
            ],
            dock: flag("dock.enabled", true)?,
            reserve: flag("dock.reserve_space", true)?,
            bar: flag("bar.default.enabled", true)?,
            show_running: flag("dock.show_running", true)?,
            active_monitor_only: flag("dock.active_monitor_only", false)?,
            light, pinned, palette,
            wallpaper: get("wallpaper.default.path").and_then(Value::as_str)
                .filter(|s| !s.is_empty()).map(PathBuf::from),
        })
    }

    pub fn color(&self, key: &str, fallback: u32) -> u32 {
        let Some(palette) = &self.palette else { return fallback };
        let mode = if self.light { "light" } else { "dark" };
        palette[mode][key].as_str()
            .and_then(|s| s.strip_prefix('#'))
            .and_then(|s| u32::from_str_radix(s, 16).ok())
            .map_or(fallback, |rgb| 0xff000000 | rgb)
    }
}

#[test]
fn overrides_preserve_siblings() {
    let mut v = toml::from_str("dock.enabled=false\ndock.pinned=['kitty']").unwrap();
    merge(&mut v, toml::from_str("dock.enabled=true\ntheme.mode='light'").unwrap());
    let s = Settings::from_values(&v).unwrap();
    assert!(s.light && s.dock);
    assert_eq!(s.pinned, ["kitty"]);
    assert!(Settings::from_values(&toml::from_str("dock.enabled=2").unwrap()).is_err());
}

#[test]
fn reads_bundled_palette() {
    let s = Settings::from_values(&toml::from_str("theme.builtin='One'").unwrap()).unwrap();
    assert_eq!(s.color("mPrimary", 0), 0xff61afef);
}

pub fn list_templates() -> super::Result<()> {
    let file = fs::read_to_string(asset("templates/builtin.toml"))?;
    let doc: Value = toml::from_str(&file)?;
    let catalog = doc.get("catalog").and_then(Value::as_table).ok_or("missing catalog")?;
    for (id, template) in catalog {
        let category = template.get("category").and_then(Value::as_str).unwrap_or("-");
        let name = template.get("name").and_then(Value::as_str).unwrap_or(id);
        println!("{id:24}  {category:12}  {name}");
    }
    Ok(())
}

pub fn palette(name: &str) -> io::Result<serde_json::Value> {
    if name.contains('/') || name.is_empty() {
        return Err(io::Error::other("invalid palette name"));
    }
    let data = fs::read(asset(&format!("palettes/{name}.json")))?;
    Ok(serde_json::from_slice(&data)?)
}

#[test]
fn osd_preferences_preserve_per_device_switches() {
    let config = toml::from_str("osd.kinds.volume_input=false\nosd.hide_delay_ms=900\nsystem.monitor.enabled=false").unwrap();
    let settings = Settings::from_values(&config).unwrap();
    assert_eq!(settings.osd_kinds, [true, false, true]);
    assert_eq!(settings.osd_delay_ms, 900);
    assert!(!settings.monitor);
    assert!(Settings::from_values(&toml::from_str("osd.hide_delay_ms=-1").unwrap()).is_err());
}
