use std::{
    env, fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};
use toml::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub center: super::center::Config,
    pub themes: super::appearance::Themes,
    pub palette_name: String,
    pub theme: super::look::Theme,
    pub wall_dirs: [Option<PathBuf>; 3],
    pub bars: super::look::PerOutput<super::look::Bar>,
    pub docks: super::look::PerOutput<super::look::Dock>,
    pub shadow: super::look::Shadow,
    pub shell: super::look::Shell,
    pub lockscreen: super::lock::Config,
    pub login_boxes: Vec<super::lock::Place>,
    pub weather: super::look::Weather,
    pub calendar: super::calendar::Config,
    pub desktop_icons: super::desk::Icons,
    pub desktop_widgets: super::desk::Widgets,
    pub idle: super::idle::Config,
    pub osd: super::look::Osd,
    pub notification: super::look::Notification,
    pub auto_locate: bool,
    pub address: String,
    pub minimum_brightness: f64,
    /// Whether `ddcutil` sets the brightness of monitors with a cable.
    pub ddcutil: bool,
    pub sync_monitors: bool,
    pub ignore_mmids: Vec<String>,
    pub drives: super::drives::Config,
    pub overdrive: bool,
    pub font_family: String,
    pub animation_speed: f64,
    pub widgets: toml::Table,
    pub bar_id: String,
    pub launcher: super::launcher::Options,
    pub launcher_width: u32,
    pub launcher_grid: bool,
    pub search_bottom: bool,
    pub launcher_pins: Vec<String>,
    pub launcher_simple: bool,
    pub auto_mode: bool,
    pub animations: bool,
    pub transition_ms: u64,
    pub coordinates: [Option<f64>; 2],
    pub custom_schedule: bool,
    pub sun: [String; 2],
    pub night: [bool; 2],
    pub kelvin: [u16; 2],
    pub bar_overlay: bool,
    pub bar_reserve: bool,
    pub bar_hide: AutoHide,
    pub dock: bool,
    pub light: bool,
    pub wallpaper: Option<PathBuf>,
    /// Pictures of single monitors, which take the place of the one above.
    pub walls: std::collections::BTreeMap<String, PathBuf>,
    pub wall: super::look::Wall,
    pub sounds: super::look::Sounds,
    pub hot_corners: super::look::HotCorners,
    /// Commands to run when something happens.
    pub hooks: std::collections::BTreeMap<String, Vec<String>>,
    /// Favourite wallpapers as they are stored: a path, and perhaps the look to use with it.
    pub favorites: Vec<toml::Table>,
    pub bar: bool,
    pub daemon: bool,
    pub monitor: bool,
    /// Percent at which the battery counts as low, or 0 for never.
    pub battery_low: u64,
    /// Where a reading starts to change color, and where it has changed.
    pub limits: std::collections::BTreeMap<String, (f64, f64)>,
    /// Media players to leave alone.
    pub ignored_players: Vec<String>,
    pub pure_black: bool,
    pub high_contrast: bool,
    pub osd_delay_ms: u64,
    pub osd_kinds: [bool; 4],
    /// The popups in `events::KINDS`.
    pub osd_texts: [bool; super::events::KINDS.len()],
    pub palette: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AutoHide {
    Off,
    On,
    Smart,
}

impl AutoHide {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "on" | "true" | "1" => Some(Self::On),
            "off" | "false" | "0" => Some(Self::Off),
            "smart" => Some(Self::Smart),
            _ => None,
        }
    }

    pub fn hidden(self, hovered: bool, occupied: bool) -> bool {
        !hovered && (self == Self::On || self == Self::Smart && occupied)
    }
}

pub(super) fn root(kind: &str, fallback: &str) -> io::Result<PathBuf> {
    let path = crate::dirs::base(
        &[
            &format!("ROUGAROU_{kind}_HOME"),
            &format!("XDG_{kind}_HOME"),
        ],
        fallback,
    )
    .ok_or_else(|| io::Error::other("no home directory"))?;
    // The compositor's own files are in the folder above.
    Ok(path.join(if kind == "CONFIG" {
        "rougarou/shell"
    } else {
        "rougarou"
    }))
}

/// Tests and debug builds go with the files beside them, not with those of an installed release.
pub const INSTALLED: &str = if cfg!(any(test, debug_assertions)) {
    concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/shell")
} else {
    "/usr/share/rougarou"
};

pub fn asset(name: &str) -> PathBuf {
    let installed = Path::new(INSTALLED).join(name);
    if installed.is_file() {
        installed
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/shell")
            .join(name)
    }
}

/// A configured path, with a leading `~/` meaning the home directory.
pub fn expand(text: &str) -> PathBuf {
    text.strip_prefix("~/")
        .and_then(|tail| env::home_dir().map(|home| home.join(tail)))
        .unwrap_or_else(|| text.into())
}

pub(super) use crate::config::merge;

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

/// Whether nothing was ever set, by hand or in Settings, for the shell or the compositor.
pub fn untouched() -> bool {
    files(None).is_ok_and(|files| files.is_empty()) && crate::config::editor::untouched()
}

pub fn revision() -> io::Result<Vec<(PathBuf, SystemTime)>> {
    files(None)?
        .into_iter()
        .map(|p| {
            let modified = fs::metadata(&p)?.modified()?;
            Ok((p, modified))
        })
        .collect()
}

/// Watches the shell config and state override directories via Linux inotify so
/// idle shells do not `read_dir`/`stat` on a timer while edits still reload at once.
pub struct Watcher {
    fd: std::os::fd::OwnedFd,
    dirs: [Option<PathBuf>; 2],
    watched: [bool; 2],
}

impl Watcher {
    pub fn new() -> Option<Self> {
        use std::os::fd::FromRawFd;
        // SAFETY: inotify_init1 with valid flags returns a new fd or -1.
        let raw = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if raw < 0 {
            return None;
        }
        let dirs = [root("CONFIG", ".config").ok(), root("STATE", ".local/state").ok()];
        let mut watcher = Self {
            // SAFETY: `raw` is a fresh valid fd owned exclusively by `Self`.
            fd: unsafe { std::os::fd::OwnedFd::from_raw_fd(raw) },
            dirs,
            watched: [false; 2],
        };
        watcher.arm();
        Some(watcher)
    }

    pub fn raw_fd(&self) -> std::os::fd::RawFd {
        use std::os::fd::AsRawFd;
        self.fd.as_raw_fd()
    }

    /// Tries to attach watches to both directories (idempotent for existing watches)
    /// and returns `true` when inotify covers every shell config file without symlinks.
    pub fn arm(&mut self) -> bool {
        use std::{ffi::CString, os::fd::AsRawFd};
        const MASK: u32 = libc::IN_CLOSE_WRITE
            | libc::IN_MOVED_TO
            | libc::IN_MOVED_FROM
            | libc::IN_CREATE
            | libc::IN_DELETE
            | libc::IN_DELETE_SELF
            | libc::IN_MOVE_SELF;
        for (dir, watched) in self.dirs.iter().zip(&mut self.watched) {
            let Some(path) = dir else {
                *watched = false;
                continue;
            };
            if let Ok(cpath) = CString::new(path.as_os_str().as_encoded_bytes()) {
                // SAFETY: `self.fd` is a valid inotify fd and `cpath` is NUL-terminated.
                *watched = unsafe { libc::inotify_add_watch(self.fd.as_raw_fd(), cpath.as_ptr(), MASK) } >= 0;
            } else {
                *watched = false;
            }
        }
        self.covered()
    }

    /// Drains queued inotify events and re-arms watches (in case a directory was recreated).
    pub fn drain_and_arm(&mut self) -> bool {
        use std::os::fd::AsRawFd;
        let mut buf = [0u8; 4096];
        loop {
            // SAFETY: non-blocking read into stack buffer from valid inotify fd.
            let n = unsafe { libc::read(self.fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                break;
            }
        }
        self.arm()
    }

    /// Whether both config directories are actively watched and no symlinks could
    /// bypass directory-level inotify notifications.
    pub fn covered(&self) -> bool {
        if !self.watched.iter().all(|w| *w) {
            return false;
        }
        if self.dirs.iter().flatten().any(|d| {
            fs::symlink_metadata(d)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(true)
        }) {
            return false;
        }
        match files(None) {
            Ok(list) => !list.iter().any(|p| {
                fs::symlink_metadata(p)
                    .map(|m| m.file_type().is_symlink())
                    .unwrap_or(true)
            }),
            Err(_) => false,
        }
    }
}

pub fn read_values(path: Option<&Path>) -> io::Result<Value> {
    let mut values = Value::Table(Default::default());
    for file in files(path)? {
        let layer = toml::from_str::<Value>(&fs::read_to_string(&file)?).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: {e}", file.display()),
            )
        })?;
        merge(&mut values, layer);
    }
    Ok(values)
}

/// `defaults.toml`, the only place that holds what a setting is until it is changed.
pub fn built_in() -> &'static Value {
    static DEFAULTS: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    DEFAULTS.get_or_init(|| {
        toml::from_str(include_str!("../../../assets/shell/defaults.toml"))
            .expect("built-in settings")
    })
}

/// The built-in values at `path`, with the user's own for it on top.
pub fn section<T: serde::de::DeserializeOwned>(user: Option<&Value>, path: &str) -> io::Result<T> {
    let mut values = path
        .split('.')
        .try_fold(built_in(), |v, k| v.get(k))
        .cloned()
        .unwrap_or_else(|| Value::Table(Default::default()));
    if let Some(user) = user {
        merge(&mut values, user.clone());
    }
    values.try_into().map_err(io::Error::other)
}

/// Where colors come from for a user who chose a palette when that alone was enough.
fn kept_source(user: &Value) -> Option<&'static str> {
    let theme = user.get("theme")?;
    (theme.get("source").is_none() && theme.get("builtin").is_some()).then_some("builtin")
}

/// The name of the built-in bar among the saved ones.
const PRESET: &str = "Default";

/// Every setting's built-in value, for the bars `user` names.
pub fn defaults(user: &Value) -> Value {
    let mut doc = built_in().clone();
    if let Some(source) = kept_source(user)
        && let Some(theme) = doc.get_mut("theme").and_then(Value::as_table_mut)
    {
        theme.insert("source".into(), source.into());
    }
    // The bar that comes with Rougarou, to go back to, until one is saved in its place.
    if user.get("bar_presets").and_then(|p| p.get(PRESET)).is_none()
        && let Some(bar) = bar_in(&doc, "bar.default")
    {
        let presets = toml::Table::from_iter([(PRESET.to_owned(), bar)]);
        merge(&mut doc, Value::Table(toml::Table::from_iter([("bar_presets".into(), presets.into())])));
    }
    let names: Vec<&String> = user
        .get("bar")
        .and_then(Value::as_table)
        .into_iter()
        .flatten()
        .filter(|(_, bar)| bar.is_table())
        .map(|(name, _)| name)
        .collect();
    if !names.is_empty()
        && let Some(bars) = doc.get_mut("bar").and_then(Value::as_table_mut)
        && let Some(bar) = bars.remove("default")
    {
        for name in names {
            bars.insert(name.clone(), bar.clone());
        }
        bars.remove("order");
    }
    doc
}

/// The user's settings files, and what this shell saved over them.
pub fn layers() -> io::Result<(Value, Value)> {
    let state = root("STATE", ".local/state")?.join("settings.toml");
    let (mut base, mut saved) = (
        Value::Table(Default::default()),
        Value::Table(Default::default()),
    );
    for file in files(None)? {
        let layer = toml::from_str::<Value>(&fs::read_to_string(&file)?)
            .map_err(|e| io::Error::other(format!("{}: {e}", file.display())))?;
        if file == state {
            saved = layer;
        } else {
            merge(&mut base, layer);
        }
    }
    Ok((base, saved))
}

pub fn export(full: bool) -> super::Result<String> {
    let user = read_values(None)?;
    Settings::from_values(&user)?;
    let mut doc = if full {
        let mut all = defaults(&user);
        // Written out, it would keep the welcome screen away wherever this is used.
        crate::config::editor::put(&mut all, &["shell", "setup_wizard_enabled"], None)?;
        all
    } else {
        Value::Table(Default::default())
    };
    merge(&mut doc, user);
    Ok(toml::to_string_pretty(&doc)?)
}

/// The palette for when no other can be had.
pub const DEFAULT_PALETTE: &str = "Tokyo-Night";

impl Settings {
    /// The darkest a screen may get, in percent.
    pub fn least_brightness(&self) -> i32 {
        (self.minimum_brightness * 100.).round() as i32
    }

    pub fn load(path: Option<&Path>) -> io::Result<Self> {
        let mut settings = Self::from_values(&read_values(path)?)?;
        if path.is_none() {
            let themes_path = root("STATE", ".local/state")?.join("themes.json");
            let doc = match fs::read(&themes_path) {
                Ok(data) => serde_json::from_slice(&data).unwrap_or_else(|err| {
                    tracing::warn!(%err, path = %themes_path.display(), "could not parse themes.json");
                    Default::default()
                }),
                Err(err) if err.kind() == io::ErrorKind::NotFound => Default::default(),
                Err(err) => {
                    tracing::warn!(%err, path = %themes_path.display(), "could not read themes.json");
                    Default::default()
                }
            };
            settings.themes = super::appearance::Themes::read(&doc);
            let untouched =
                settings.wallpaper.is_none() && settings.theme.colors() == super::appearance::Colors::first();
            settings
                .themes
                .offer_default(untouched && doc["lastAppliedId"].is_null());
        }
        Ok(settings)
    }

    /// The settings a file with this text gives.
    #[cfg(test)]
    pub fn read(text: &str) -> Self {
        Self::from_values(&toml::from_str(text).unwrap()).unwrap()
    }

    pub fn from_values(v: &Value) -> io::Result<Self> {
        let get = |key: &str| key.split('.').try_fold(v, |v, k| v.get(k));
        let flag = |key: &str, default| match get(key) {
            None => Ok(default),
            Some(v) => v
                .as_bool()
                .ok_or_else(|| io::Error::other(format!("{key} must be a boolean"))),
        };
        let bar = if get("bar.default").is_none() && get("bar.main").is_some() {
            "bar.main"
        } else {
            "bar.default"
        };
        let bar_flag = |key: &str, default| flag(&format!("{bar}.{key}"), default);
        let path = |key: &str| {
            get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(expand)
        };
        let light = match get("theme.mode").map(Value::as_str) {
            Some(Some("light")) => true,
            Some(Some("dark" | "auto")) | None => false,
            _ => return Err(io::Error::other("invalid theme.mode")),
        };
        let mut theme: super::look::Theme = section(get("theme"), "theme")?;
        if let Some(source) = kept_source(v) {
            theme.source = source.into();
        }
        // Colours taken from a picture come later, and a palette of the user's own can be gone.
        let own = Some(theme.colors())
            .filter(|c| c.source == "custom")
            .and_then(|c| Some((c.palette(None)?, c.name)));
        let (palette, palette_name) = match own {
            Some((palette, name)) => (Some(palette), name),
            None => palette_from("builtin", &theme.builtin).map_or((None, "default".into()), |p| {
                (Some(p), theme.builtin.clone())
            }),
        };
        let osd_delay_ms = match get("osd.hide_delay_ms") {
            Some(value) => value
                .as_integer()
                .filter(|n| (250..=10000).contains(n))
                .ok_or_else(|| io::Error::other("osd.hide_delay_ms must be 250 to 10000"))?
                as u64,
            None => 1400,
        };
        let number = |key: &str, default: i64, min: i64, max: i64| match get(key) {
            Some(value) => value
                .as_integer()
                .filter(|v| (min..=max).contains(v))
                .ok_or_else(|| io::Error::other(format!("{key} must be {min} to {max}"))),
            None => Ok(default),
        };
        let bars = super::look::bar(get(bar))?;
        let docks = super::look::dock(get("dock"))?;
        let show_bar = bars.all().any(|b| b.enabled);
        let show_dock = docks.all().any(|d| d.enabled);
        let mut widgets = Value::Table(super::look::widgets());
        if let Some(user) = get("widget") {
            merge(&mut widgets, user.clone());
        }
        let coord = |key: &str, limit: f64| -> io::Result<Option<f64>> {
            let Some(value) = get(key) else {
                return Ok(None);
            };
            let number = value
                .as_float()
                .or_else(|| value.as_integer().map(|n| n as f64));
            number
                .filter(|f| f.abs() <= limit)
                .map(Some)
                .ok_or_else(|| io::Error::other(format!("Invalid {key}")))
        };
        let volume = flag("osd.kinds.volume", true)?;
        let mut osd_texts = [true; super::events::KINDS.len()];
        for (on, name) in osd_texts.iter_mut().zip(super::events::KINDS) {
            *on = flag(&format!("osd.kinds.{name}"), true)?;
        }
        fn plain<T: Default + serde::de::DeserializeOwned>(value: Option<&Value>) -> io::Result<T> {
            value.map_or_else(
                || Ok(T::default()),
                |v| v.clone().try_into().map_err(io::Error::other),
            )
        }
        let mut settings = Self {
            center: super::center::Config::read(get("control_center"))?,
            themes: Default::default(),
            bar: show_bar,
            limits: limits(&section(get("system.monitor"), "system.monitor")?),
            ignored_players: plain(get("shell.mpris.blacklist"))?,
            pure_black: flag("theme.pure_black_dark", false)?,
            high_contrast: flag("accessibility.high_contrast", false)?,
            battery_low: number("battery.warning_threshold", 10, 0, 100)? as u64,
            dock: show_dock,
            bars,
            docks,
            shell: section(get("shell"), "shell")?,
            lockscreen: section(get("lockscreen"), "lockscreen")?,
            login_boxes: super::lock::places(get("lockscreen_widgets.widget")),
            weather: section(get("weather"), "weather")?,
            calendar: section(get("calendar"), "calendar")?,
            desktop_icons: section(get("desktop_icons"), "desktop_icons")?,
            desktop_widgets: section(get("desktop_widgets"), "desktop_widgets")?,
            idle: plain(get("idle"))?,
            osd: section(get("osd"), "osd")?,
            notification: section(get("notification"), "notification")?,
            auto_locate: flag("location.auto_locate", false)?,
            address: get("location.address")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .into(),
            minimum_brightness: get("brightness.minimum_brightness")
                .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|n| n as f64)))
                .filter(|f| f.is_finite())
                .unwrap_or(0.05)
                .clamp(0., 1.),
            ddcutil: flag("brightness.enable_ddcutil", false)?,
            sync_monitors: flag("brightness.sync_all_monitors", false)?,
            ignore_mmids: plain(get("brightness.ignore_mmids"))?,
            drives: section(get("drives"), "drives")?,
            overdrive: flag("audio.enable_overdrive", false)?,
            shadow: section(get("shell.shadow"), "shell.shadow")?,
            font_family: get("shell.font_family")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("sans-serif")
                .into(),
            animation_speed: get("shell.animation.speed")
                .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|n| n as f64)))
                .filter(|f| f.is_finite())
                .or_else(|| built_in()["shell"]["animation"]["speed"].as_float())
                .unwrap_or(1.)
                .clamp(0.1, 4.),
            widgets: widgets.as_table().cloned().unwrap_or_default(),
            bar_id: bar.into(),
            launcher: super::launcher::Options::read(get("shell.launcher"))?,
            launcher_width: number("shell.launcher.width", 760, 560, 1200)? as u32,
            launcher_grid: flag("shell.launcher.app_grid", false)?,
            search_bottom: get("shell.launcher.search_position").and_then(Value::as_str)
                != Some("top"),
            launcher_pins: plain(get("shell.launcher.pinned"))?,
            launcher_simple: get("shell.launcher.layout").and_then(Value::as_str) == Some("simple"),
            auto_mode: get("theme.mode").and_then(Value::as_str) == Some("auto"),
            transition_ms: if get("wallpaper.transition")
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty)
            {
                0
            } else {
                number("wallpaper.transition_duration", 1500, 0, 60000)? as u64
            },
            animations: flag("shell.animation.enabled", true)?,
            coordinates: [
                coord("location.latitude", 90.)?,
                coord("location.longitude", 180.)?,
            ],
            custom_schedule: flag("location.custom_schedule", false)?,
            sun: [
                get("location.sunrise")
                    .and_then(Value::as_str)
                    .unwrap_or("07:30")
                    .into(),
                get("location.sunset")
                    .and_then(Value::as_str)
                    .unwrap_or("20:30")
                    .into(),
            ],
            night: [
                flag("nightlight.enabled", false)?,
                flag("nightlight.force", false)?,
            ],
            kelvin: [
                number("nightlight.temperature_day", 6500, 1000, 10000)? as u16,
                number("nightlight.temperature_night", 4000, 1000, 10000)? as u16,
            ],
            palette_name,
            theme,
            wall_dirs: [
                "wallpaper.directory",
                "wallpaper.directory_light",
                "wallpaper.directory_dark",
            ]
            .map(path),
            bar_overlay: get(&format!("{bar}.layer")).and_then(Value::as_str) == Some("overlay"),
            bar_reserve: bar_flag("reserve_space", true)?,
            bar_hide: if bar_flag("smart_auto_hide", false)? {
                AutoHide::Smart
            } else if bar_flag("auto_hide", false)? {
                AutoHide::On
            } else {
                AutoHide::Off
            },
            daemon: flag("notification.enable_daemon", true)?,
            monitor: flag("system.monitor.enabled", true)?,
            osd_delay_ms,
            osd_kinds: [
                volume && flag("osd.kinds.volume_output", true)?,
                volume && flag("osd.kinds.volume_input", true)?,
                flag("osd.kinds.brightness", true)?,
                flag("osd.kinds.keyboard_backlight", true)?,
            ],
            osd_texts,
            walls: Default::default(),
            wall: section(get("wallpaper"), "wallpaper")?,
            sounds: section(get("audio"), "audio")?,
            hot_corners: plain(get("hot_corners"))?,
            hooks: plain(get("hooks"))?,
            light,
            palette,
            wallpaper: path("wallpaper.default.path"),
            favorites: get("wallpaper.favorite")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|f| {
                    f.as_table()
                        .filter(|t| t.get("path").is_some_and(Value::is_str))
                        .cloned()
                })
                .collect(),
        };
        // Events look like the clock unless they have a format of their own.
        let (events, shell) = (&mut settings.calendar, &settings.shell);
        for (own, system) in [
            (&mut events.event_time_format, &shell.time_format),
            (&mut events.event_date_format, &shell.date_format),
        ] {
            if own.trim().is_empty() {
                own.clone_from(system);
            }
        }
        settings.walls = settings
            .wall
            .outputs
            .iter()
            .filter(|(_, m)| !m.path.is_empty())
            .map(|(name, m)| (name.clone(), expand(&m.path)))
            .collect();
        if settings.auto_mode {
            settings.light = super::light::daylight(&settings);
        }
        Ok(settings)
    }

    pub fn color(&self, key: &str, fallback: u32) -> u32 {
        let Some(palette) = &self.palette else {
            return self.strengthen(key, fallback);
        };
        self.strengthen(key, color(palette, self.light, key, fallback))
    }

    /// A palette's color with more contrast, or on true black, where that was asked for.
    fn strengthen(&self, key: &str, color: u32) -> u32 {
        use super::style::mix;
        // The colors used without a palette are dark ones.
        let light = self.light && self.palette.is_some();
        let (back, front) = if light {
            (0xffff_ffff, 0xff00_0000)
        } else {
            (0xff00_0000, 0xffff_ffff)
        };
        let apart = |color| match key {
            _ if !self.high_contrast => color,
            "mSurface" | "mSurfaceVariant" => mix(color, back, 0.6),
            "mOnSurface" | "mOnSurfaceVariant" => mix(color, front, 0.6),
            "mOutline" => mix(color, front, 0.4),
            _ => color,
        };
        if !self.pure_black || light {
            return apart(color);
        }
        match key {
            "mSurface" => 0xff00_0000,
            // Cards stay as far above the background as they were.
            "mSurfaceVariant" => {
                let under = match &self.palette {
                    Some(palette) => self::color(palette, false, "mSurface", 0xff19_1c2b),
                    None => 0xff19_1c2b,
                };
                let part = |at: u32| (color >> at & 255).saturating_sub(under >> at & 255) << at;
                apart(0xff00_0000 | part(16) | part(8) | part(0))
            }
            _ => apart(color),
        }
    }
}

/// The two thresholds of every stat in `[system.monitor]`.
fn limits(table: &toml::Table) -> std::collections::BTreeMap<String, (f64, f64)> {
    let number = |key: String| {
        let value = table.get(&key)?;
        value
            .as_float()
            .or_else(|| value.as_integer().map(|n| n as f64))
    };
    table
        .keys()
        .filter_map(|key| {
            let stat = key.strip_suffix("_critical_threshold")?;
            let from = number(format!("{stat}_activity_threshold"))?;
            Some((stat.into(), (from, number(key.clone())?)))
        })
        .collect()
}

pub fn color(palette: &serde_json::Value, light: bool, key: &str, fallback: u32) -> u32 {
    let mode = if light { "light" } else { "dark" };
    palette[mode][key]
        .as_str()
        .and_then(super::style::parse_hex)
        .unwrap_or(fallback)
}

#[test]
fn black_and_contrast_move_only_what_they_should() {
    let role = |options: &str, token: &str| {
        Settings::read(&format!("{options}\ntheme.builtin='Nord'")).role(token)
    };
    let (black, contrast) = (
        "theme.pure_black_dark=true",
        "accessibility.high_contrast=true",
    );
    assert_eq!(role(black, "surface"), 0xff00_0000);
    assert!(role(black, "surface_variant") > 0xff00_0000);
    assert!(role(black, "surface_variant") < role("", "surface_variant"));
    for token in ["primary", "on_surface", "outline"] {
        assert_eq!(role(black, token), role("", token));
    }
    // Light looks stay light.
    let light = |options: &str| role(&format!("{options}\ntheme.mode='light'"), "surface");
    assert_eq!(light(black), light(""));
    let apart = |options: &str| {
        super::generate::contrast(
            role(options, "on_surface_variant"),
            role(options, "surface_variant"),
        )
    };
    assert!(apart(contrast) > apart("") + 2.);
    let bright = "theme.mode='light'";
    assert!(apart(&format!("{contrast}\n{bright}")) > apart(bright) + 2.);
    assert_eq!(role(contrast, "primary"), role("", "primary"));
}

impl Settings {
    /// Whether the dock of an output has moved into its bar. Without a bar there it stays where it was.
    pub fn dock_in_bar(&self, output: &str) -> bool {
        let dock = self.docks.get(output);
        dock.enabled && dock.in_bar && self.bars.get(output).enabled
    }
}

#[test]
fn the_dock_only_moves_to_a_bar_that_is_there() {
    let moved = |text: &str| Settings::read(text).dock_in_bar("DP-1");
    assert!(!moved(""));
    assert!(moved("dock.in_bar=true"));
    assert!(!moved("dock.in_bar=true\nbar.main.enabled=false"));
    assert!(!moved("dock.in_bar=true\ndock.enabled=false"));
    assert!(moved("dock.monitor.DP-1.in_bar=true") && !moved("dock.monitor.DP-2.in_bar=true"));
}

#[test]
fn overrides_preserve_siblings() {
    let mut v = toml::from_str("dock.enabled=false\ndock.pinned=['kitty']").unwrap();
    merge(
        &mut v,
        toml::from_str("dock.enabled=true\ntheme.mode='light'").unwrap(),
    );
    let s = Settings::from_values(&v).unwrap();
    assert!(s.light && s.dock);
    assert_eq!(s.docks.base.pinned, ["kitty"]);
    assert!(Settings::from_values(&toml::from_str("dock.enabled=2").unwrap()).is_err());
}

pub fn list_templates() -> super::Result<()> {
    let doc: Value = toml::from_str(super::templates::CATALOG)?;
    let catalog = doc
        .get("catalog")
        .and_then(Value::as_table)
        .ok_or("missing catalog")?;
    for (id, template) in catalog {
        let category = template
            .get("category")
            .and_then(Value::as_str)
            .unwrap_or("-");
        let name = template.get("name").and_then(Value::as_str).unwrap_or(id);
        println!("{id:24}  {category:12}  {name}");
    }
    Ok(())
}

/// Where the user's own palettes are.
pub fn own_palettes() -> io::Result<PathBuf> {
    Ok(root("CONFIG", ".config")?.join("palettes"))
}

/// A bundled palette, or with the source `custom` one of the user's own.
pub fn palette_from(source: &str, name: &str) -> io::Result<serde_json::Value> {
    if name.contains('/') || name.is_empty() {
        return Err(io::Error::other("invalid palette name"));
    }
    let file = if source == "custom" {
        own_palettes()?.join(format!("{name}.json"))
    } else {
        asset(&format!("palettes/{name}.json"))
    };
    let palette: serde_json::Value = serde_json::from_slice(&fs::read(file)?)?;
    if palette["dark"].is_object() && palette["light"].is_object() {
        Ok(palette)
    } else {
        Err(io::Error::other("not a palette"))
    }
}

/// The names of the bundled palettes or the user's own, in order.
pub fn palettes(own: bool) -> Vec<String> {
    let dir = if own {
        own_palettes().ok()
    } else {
        asset("palettes/One.json").parent().map(Path::to_owned)
    };
    let mut all: Vec<String> = dir
        .and_then(|d| fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|s| s == "json"))
        .filter_map(|p| Some(p.file_stem()?.to_str()?.into()))
        .collect();
    all.sort_by_key(|name| name.to_lowercase());
    all
}

/// Every setting as it is with these of the user.
pub fn all(user: Value) -> Value {
    let mut all = defaults(&user);
    merge(&mut all, user);
    all
}

/// A copy of the bar's settings as they are, and of the widgets on it that were set up, for a saved look.
pub fn bar_copy(bar_id: &str) -> super::Result<serde_json::Value> {
    let bar = bar_in(&all(read_values(None)?), bar_id).ok_or("The bar has no settings.")?;
    Ok(serde_json::to_value(bar)?)
}

/// The `settings` of a bar among all values, and of the `widgets` on it.
pub fn bar_in(all: &Value, bar_id: &str) -> Option<Value> {
    let bar = crate::config::editor::get(all, bar_id)?;
    let widgets: toml::Table = widgets_on(bar)
        .into_iter()
        .filter_map(|id| Some((id.to_owned(), all.get("widget")?.get(id)?.clone())))
        .collect();
    Some(Value::Table(toml::Table::from_iter([
        ("settings".into(), bar.clone()),
        ("widgets".into(), widgets.into()),
    ])))
}

/// The widgets a bar shows, also those in capsule groups and on single monitors.
pub fn widgets_on(bar: &Value) -> Vec<&str> {
    let monitors = bar.get("monitor").and_then(Value::as_table);
    std::iter::once(bar)
        .chain(monitors.into_iter().flat_map(toml::Table::values))
        .flat_map(|bar| {
            let groups = bar.get("capsule_group").and_then(Value::as_array);
            ["start", "center", "end"]
                .into_iter()
                .filter_map(|lane| bar.get(lane))
                .chain(
                    groups
                        .into_iter()
                        .flatten()
                        .filter_map(|g| g.get("members")),
                )
        })
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(Value::as_str)
        .filter(|id| !id.starts_with("group:"))
        .collect()
}

#[test]
fn osd_preferences_preserve_per_device_switches() {
    let config = toml::from_str(
        "osd.kinds.volume_input=false\nosd.hide_delay_ms=900\nsystem.monitor.enabled=false",
    )
    .unwrap();
    let settings = Settings::from_values(&config).unwrap();
    assert_eq!(settings.osd_kinds, [true, false, true, true]);
    assert_eq!(settings.osd_delay_ms, 900);
    assert!(!settings.monitor);
    assert!(Settings::from_values(&toml::from_str("osd.hide_delay_ms=-1").unwrap()).is_err());
}

#[test]
fn smart_bar_hides_only_on_occupied_workspaces_and_reveals_on_hover() {
    let config =
        toml::from_str("[bar.default]\nsmart_auto_hide=true\nreserve_space=false\nlayer='overlay'")
            .unwrap();
    let s = Settings::from_values(&config).unwrap();
    assert!(s.bar_overlay && !s.bar_reserve);
    assert!(!s.bar_hide.hidden(false, false));
    assert!(s.bar_hide.hidden(false, true));
    assert!(!s.bar_hide.hidden(true, true));
    assert!(AutoHide::parse("on").unwrap().hidden(false, false));
    assert!(AutoHide::parse("sometimes").is_none());
    let main = Settings::read("bar.main.auto_hide=true");
    assert_eq!(main.bar_hide, AutoHide::On);
}

pub fn save(changes: &[(&str, Value)]) -> super::Result<()> {
    let changes: Vec<_> = changes
        .iter()
        .map(|(key, value)| {
            (
                key.split('.').map(String::from).collect(),
                Some(value.clone()),
            )
        })
        .collect();
    edit(&changes)
}

/// Saves or, without a value, takes back settings.
pub fn edit(changes: &[super::preferences::Change]) -> super::Result<()> {
    let path = root("STATE", ".local/state")?.join("settings.toml");
    save_overrides(&path, layers()?.0, changes)
}

/// Whether `edit` would take them.
pub fn check(changes: &[super::preferences::Change]) -> super::Result<()> {
    let (base, saved) = layers()?;
    overridden(saved, base, changes).map(|_| ())
}

fn save_overrides(
    path: &Path,
    base: Value,
    changes: &[super::preferences::Change],
) -> super::Result<()> {
    let overlay = if path.try_exists()? {
        toml::from_str(&fs::read_to_string(path)?)?
    } else {
        Value::Table(Default::default())
    };
    let overlay = overridden(overlay, base, changes)?;
    crate::config::editor::write(path, &toml::to_string_pretty(&overlay)?)?;
    Ok(())
}

fn overridden(mut overlay: Value, mut base: Value, changes: &[super::preferences::Change]) -> super::Result<Value> {
    for (key, value) in changes {
        crate::config::editor::put(&mut overlay, key, value.clone())?;
        // Taking back the last value of a table leaves nothing worth keeping.
        for depth in (1..key.len()).rev() {
            let empty = key[..depth]
                .iter()
                .try_fold(&overlay, |v, k| v.get(k))
                .and_then(Value::as_table)
                .is_some_and(toml::Table::is_empty);
            if value.is_none() && empty {
                crate::config::editor::put(&mut overlay, &key[..depth], None)?;
            }
        }
    }
    merge(&mut base, overlay.clone());
    Settings::from_values(&base)?;
    Ok(overlay)
}

#[test]
fn settings_writes_keep_unrelated_values_and_reject_invalid_changes() {
    let root = crate::dirs::Tree::new("overrides");
    let path = root.join("settings.toml");
    fs::write(&path, "custom.script='test'\n[dock]\npinned=['kitty']\n").unwrap();
    let save = |key: &str, value| {
        save_overrides(
            &path,
            Value::Table(Default::default()),
            &[(key.split('.').map(String::from).collect(), value)],
        )
    };
    save("dock.enabled", Some(false.into())).unwrap();
    let saved = fs::read_to_string(&path).unwrap();
    let doc: Value = toml::from_str(&saved).unwrap();
    assert_eq!(doc["custom"]["script"].as_str(), Some("test"));
    assert_eq!(doc["dock"]["pinned"][0].as_str(), Some("kitty"));
    assert_eq!(doc["dock"]["enabled"].as_bool(), Some(false));
    assert!(save("osd.hide_delay_ms", Some(1.into())).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), saved);
    save("dock.enabled", None).unwrap();
    save("dock.pinned", None).unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap().trim(),
        "[custom]\nscript = \"test\""
    );
}
