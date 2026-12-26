//! What changed since a moment ago: runs the commands set for it, plays its sound and shows it on screen.
use super::{preferences::catalog::tr, *};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// The popups without a level, as they are called under `osd.kinds`.
pub const KINDS: [&str; 10] = [
    "wifi",
    "bluetooth",
    "power_profile",
    "caffeine",
    "nightlight",
    "dnd",
    "media",
    "lock_keys",
    "keyboard_layout",
    "privacy",
];

/// Everything that something may happen to.
#[derive(Clone, Default, PartialEq)]
pub struct Moment {
    radios: [Option<bool>; 2],
    profile: Option<String>,
    caffeine: bool,
    dnd: bool,
    /// Night light, and whether it stays on all day.
    night: [bool; 2],
    keys: Option<[bool; 3]>,
    layout: Option<String>,
    track: Option<String>,
    light: bool,
    colors: String,
    wall: PathBuf,
    walls: BTreeMap<String, PathBuf>,
    /// Percent, and what the kernel calls its state.
    battery: Option<(u64, String)>,
    /// Whether it is running out. Stays set until it is charged, so that it warns once.
    low: bool,
    locked: bool,
}

type Env = Vec<(&'static str, String)>;

#[derive(Debug, PartialEq)]
enum Event {
    Hook(&'static str, Env),
    Show(Shown),
    Sound(&'static str),
    /// The battery is this low, or no longer.
    Low(Option<u64>),
}

/// The hook for a battery state, whether the charger is in, and the name commands get to see.
fn charge(state: &str) -> Option<(&'static str, bool, &'static str)> {
    Some(match state {
        "Charging" => ("battery_charging", true, "charging"),
        "Discharging" => ("battery_discharging", false, "discharging"),
        "Full" => ("battery_plugged", true, "fully_charged"),
        "Not charging" => ("battery_plugged", true, "pending_charge"),
        _ => return None,
    })
}

impl Moment {
    /// Keeps what was known where nothing is known now, so that a device that is briefly away did not change.
    fn carry(mut self, old: &Self) -> Self {
        for (new, old) in self.radios.iter_mut().zip(old.radios) {
            *new = new.or(old);
        }
        self.profile = self.profile.or_else(|| old.profile.clone());
        self.keys = self.keys.or(old.keys);
        self.layout = self.layout.or_else(|| old.layout.clone());
        self.track = self.track.or_else(|| old.track.clone());
        if let (Some(new), Some(old)) = (&mut self.battery, &old.battery)
            && charge(&new.1).is_none()
        {
            new.1.clone_from(&old.1);
        }
        self
    }

    /// Notes whether the battery is low, at `limit` percent. `was` keeps it so until it has gained a little.
    fn drained(mut self, limit: u64, was: bool) -> Self {
        self.low = self.battery.as_ref().is_some_and(|(percent, state)| {
            limit > 0
                && *percent <= limit + if was { 5 } else { 0 }
                && charge(state).is_some_and(|c| !c.1)
        });
        self
    }

    fn since(&self, old: &Self) -> Vec<Event> {
        use Event::{Hook, Show, Sound};
        let mut out = vec![];
        let show = |kind: &str, glyph, text: &str, lit| {
            Show(Shown::Text {
                kind: KINDS.iter().position(|k| *k == kind).unwrap(),
                glyph,
                text: text.into(),
                lit,
            })
        };
        let word = |key: &str, on: bool| {
            tr(&format!("osd.{key}.{}", if on { "on" } else { "off" })).to_owned()
        };
        for (i, kind, hooks, glyphs) in [
            (
                0,
                "wifi",
                ["wifi_disabled", "wifi_enabled"],
                ["wifi-off", "wifi"],
            ),
            (
                1,
                "bluetooth",
                ["bluetooth_disabled", "bluetooth_enabled"],
                ["bluetooth-off", "bluetooth"],
            ),
        ] {
            if let (Some(was), Some(on)) = (old.radios[i], self.radios[i])
                && was != on
            {
                out.extend([
                    Hook(hooks[usize::from(on)], vec![]),
                    show(kind, glyphs[usize::from(on)], &word(kind, on), on),
                ]);
            }
        }
        if let (Some(was), Some(now)) = (&old.profile, &self.profile)
            && was != now
        {
            let (glyph, name) = match now.as_str() {
                "performance" => ("performance", "Performance"),
                "power-saver" => ("powersaver", "Power Saver"),
                "balanced" => ("balanced", "Balanced"),
                other => ("balanced", other),
            };
            out.extend([
                Hook(
                    "power_profile_changed",
                    vec![
                        ("ROUGAROU_POWER_PROFILE", now.clone()),
                        ("ROUGAROU_POWER_PROFILE_PREVIOUS", was.clone()),
                    ],
                ),
                show("power_profile", glyph, name, true),
            ]);
        }
        if old.caffeine != self.caffeine {
            out.push(show(
                "caffeine",
                if self.caffeine {
                    "caffeine-on"
                } else {
                    "caffeine-off"
                },
                &word("caffeine", self.caffeine),
                self.caffeine,
            ));
        }
        if old.dnd != self.dnd {
            out.push(show(
                "dnd",
                if self.dnd { "bell-off" } else { "bell" },
                &word("dnd", self.dnd),
                self.dnd,
            ));
        }
        if old.night != self.night {
            out.push(match self.night {
                [_, true] => show(
                    "nightlight",
                    "nightlight-forced",
                    tr("osd.nightlight.forced"),
                    true,
                ),
                [true, _] => show(
                    "nightlight",
                    "nightlight-on",
                    tr("osd.nightlight.scheduled"),
                    true,
                ),
                _ => show(
                    "nightlight",
                    "nightlight-off",
                    tr("osd.nightlight.off"),
                    false,
                ),
            });
        }
        if let (Some(was), Some(now)) = (old.keys, self.keys)
            && let Some(i) = (0..3).find(|i| was[*i] != now[*i])
        {
            let (name, glyph) = [
                ("caps", "capslock"),
                ("num", "numlock"),
                ("scroll", "scrolllock"),
            ][i];
            out.push(show(
                "lock_keys",
                glyph,
                tr(&format!(
                    "osd.lock-keys.{name}-{}",
                    if now[i] { "on" } else { "off" }
                )),
                now[i],
            ));
        }
        if let (Some(was), Some(now)) = (&old.layout, &self.layout)
            && was != now
        {
            out.push(show("keyboard_layout", "keyboard", now, true));
        }
        if let (Some(was), Some(now)) = (&old.track, &self.track)
            && was != now
        {
            out.push(show("media", "disc", now, true));
        }
        if old.light != self.light {
            let name = |light: bool| if light { "light" } else { "dark" }.to_owned();
            out.push(Hook(
                "theme_mode_changed",
                vec![
                    ("ROUGAROU_THEME_MODE", name(self.light)),
                    ("ROUGAROU_THEME_MODE_PREVIOUS", name(old.light)),
                ],
            ));
        }
        if (&old.colors, old.light) != (&self.colors, self.light) {
            out.push(Hook("colors_changed", vec![]));
        }
        let wall = |path: &Path, output: &str| {
            Hook(
                "wallpaper_changed",
                vec![
                    (
                        "ROUGAROU_WALLPAPER_PATH",
                        path.to_string_lossy().into_owned(),
                    ),
                    ("ROUGAROU_WALLPAPER_CONNECTOR", output.into()),
                ],
            )
        };
        if old.wall != self.wall {
            out.push(wall(&self.wall, ""));
        }
        out.extend(
            self.walls
                .iter()
                .filter(|(name, path)| old.walls.get(*name) != Some(path))
                .map(|(name, path)| wall(path, name)),
        );
        if let (Some((was, before)), Some((percent, state))) = (&old.battery, &self.battery) {
            let (before, now) = (charge(before), charge(state));
            if let (Some(before), Some(now)) = (before, now) {
                if before.0 != now.0 {
                    out.push(Hook(now.0, vec![]));
                }
                if before.1 != now.1 {
                    out.push(Sound(if now.1 { "power-plug" } else { "power-unplug" }));
                }
            }
            if was != percent {
                out.push(Hook(
                    "battery_percentage_changed",
                    vec![
                        (
                            "ROUGAROU_BATTERY_STATE",
                            now.map_or("unknown", |n| n.2).into(),
                        ),
                        ("ROUGAROU_BATTERY_PERCENT", percent.to_string()),
                    ],
                ));
            }
        }
        if old.low != self.low {
            let percent = self.battery.as_ref().map(|b| b.0);
            out.push(Event::Low(percent.filter(|_| self.low)));
        }
        if old.locked != self.locked {
            out.push(Hook(
                if self.locked {
                    "session_locked"
                } else {
                    "session_unlocked"
                },
                vec![],
            ));
        }
        out
    }
}

/// A sound's file, from the theme, those it builds on, or the common one.
fn sound_file(dirs: &[PathBuf], theme: &str, name: &str) -> Option<PathBuf> {
    type Cache = std::collections::HashMap<(Vec<PathBuf>, String, String), Option<PathBuf>>;
    static CACHE: std::sync::Mutex<Option<Cache>> = std::sync::Mutex::new(None);
    let key = (dirs.to_vec(), theme.to_owned(), name.to_owned());
    if let Ok(guard) = CACHE.lock()
        && let Some(cached) = guard.as_ref().and_then(|map| map.get(&key))
    {
        return cached.clone();
    }
    let found = find_sound_file(dirs, theme, name);
    if let Ok(mut guard) = CACHE.lock() {
        let map = guard.get_or_insert_with(Default::default);
        if map.len() >= 128 {
            map.clear();
        }
        map.insert(key, found.clone());
    }
    found
}

fn find_sound_file(dirs: &[PathBuf], theme: &str, name: &str) -> Option<PathBuf> {
    let (mut left, mut seen) = (vec!["freedesktop".to_owned(), theme.to_owned()], vec![]);
    while let Some(theme) = left.pop() {
        if theme.is_empty() || theme.contains('/') || seen.contains(&theme) {
            continue;
        }
        for dir in dirs.iter().map(|d| d.join("sounds").join(&theme)) {
            for folder in ["stereo", ""] {
                if let Some(file) = ["oga", "ogg", "wav"]
                    .iter()
                    .map(|end| dir.join(folder).join(format!("{name}.{end}")))
                    .find(|f| f.is_file())
                {
                    return Some(file);
                }
            }
            let index = std::fs::read_to_string(dir.join("index.theme")).unwrap_or_default();
            if let Some(more) = index.lines().find_map(|l| l.strip_prefix("Inherits=")) {
                let at = left.len();
                left.splice(at..at, more.split(',').rev().map(|s| s.trim().to_owned()));
            }
        }
        seen.push(theme);
    }
    None
}

impl Shell {
    /// Acts on whatever is different from the last time.
    pub fn poll_events(&mut self) {
        let keyboard = &self.snapshot["keyboard"];
        let old = self.moment.as_ref();
        let playing = self
            .status
            .media
            .as_ref()
            .filter(|t| t.playing && !t.title.is_empty())
            .map(|t| t.label(false, false));
        // Players name other tracks for an instant while they seek.
        const SETTLED: Duration = Duration::from_millis(400);
        let track = playing.filter(|label| {
            if old.is_none_or(|o| o.track.as_ref().is_none_or(|t| t == label)) {
                self.upcoming = None;
                return true;
            }
            if self.upcoming.as_ref().is_none_or(|(next, _)| next != label) {
                self.upcoming = Some((label.clone(), Instant::now()));
            }
            self.upcoming
                .as_ref()
                .is_some_and(|(_, since)| since.elapsed() >= SETTLED)
        });
        let s = &self.settings;
        let now = Moment {
            radios: self.status.radios,
            profile: self.status.profile.clone(),
            caffeine: self.status.caffeine,
            dnd: self.status.dnd,
            night: s.night,
            keys: keyboard["caps_lock"]
                .is_boolean()
                .then(|| ["caps_lock", "num_lock", "scroll_lock"].map(|k| keyboard[k] == true)),
            layout: keyboard["layout"].as_str().map(Into::into),
            track,
            light: s.light,
            colors: format!(
                "{} {:x} {:x}",
                s.palette_name,
                s.role("primary"),
                s.role("surface")
            ),
            wall: s
                .wallpaper
                .clone()
                .unwrap_or_else(|| settings::asset("rougarou-default-bg.png")),
            walls: s.walls.clone(),
            battery: self.status.battery.map(|n| (n, self.status.charge.clone())),
            low: false,
            locked: self.lock.as_ref().is_some_and(lock::Lock::locked),
        };
        let limit = s.battery_low;
        let Some(old) = old else {
            let now = now.drained(limit, false);
            // Unlike the rest, this matters even if it was so before the shell started.
            let low = now.battery.as_ref().map(|b| b.0).filter(|_| now.low);
            self.moment = Some(now);
            if low.is_some() {
                self.warn_battery(low);
            }
            return;
        };
        let now = now.carry(old).drained(limit, old.low);
        if now == *old {
            return;
        }
        let events = now.since(old);
        // A picture chosen by hand stays for as long as any other.
        if (&now.wall, &now.walls) != (&old.wall, &old.walls) {
            self.turned = Some(Instant::now());
        }
        self.moment = Some(now);
        for event in events {
            match event {
                Event::Hook(name, env) => self.hook(name, &env),
                Event::Sound(name) => self.play(name),
                Event::Low(percent) => self.warn_battery(percent),
                // Control Center shows these itself.
                Event::Show(Shown::Text { kind, .. })
                    if kind < 7 && self.panel.as_deref().and_then(center::tab).is_some() => {}
                Event::Show(shown) => self.show_osd(shown),
            }
        }
    }

    /// Says that the battery is low until it is closed or charging, or takes that back.
    fn warn_battery(&mut self, percent: Option<u64>) {
        const TAG: &str = "battery-low";
        self.unask(TAG);
        let Some(percent) = percent else { return };
        self.push_toast(popups::Toast {
            app: "Rougarou".into(),
            title: tr("notifications.internal.battery-low-title").into(),
            body: tr("notifications.internal.battery-low-body")
                .replace("{device}", tr("notifications.internal.battery"))
                .replace("{percent}", &percent.to_string()),
            urgency: 2,
            tag: TAG.into(),
            ..Default::default()
        });
    }

    /// Runs the commands set for an event, without waiting for them.
    pub fn hook(&self, name: &str, env: &[(&'static str, String)]) {
        for line in self.settings.hooks.get(name).into_iter().flatten() {
            match Command::new("sh")
                .args(["-lc", line])
                .envs(env.iter().map(|(k, v)| (k, v)))
                .stdin(Stdio::null())
                .spawn()
            {
                Ok(child) => crate::children().push(child),
                Err(error) => tracing::warn!(%error, name, "hook"),
            }
        }
    }

    /// Runs the commands set for the end of the session one after another. Each gets ten seconds.
    pub fn last_hook(&self, name: &str) {
        for line in self.settings.hooks.get(name).into_iter().flatten() {
            match Command::new("timeout")
                .args(["10", "sh", "-lc", line])
                .stdin(Stdio::null())
                .status()
            {
                Ok(status) if status.success() => (),
                result => tracing::warn!(?result, name, "hook"),
            }
        }
    }

    /// Plays one of the shell's sounds, unless it is turned off.
    pub fn play(&self, name: &str) {
        let cfg = &self.settings.sounds;
        let on = match name {
            "audio-volume-change" => cfg.enable_volume_sounds,
            "message-new-instant" => cfg.enable_notification_sounds,
            "screen-capture" => cfg.enable_screenshot_sounds,
            _ => cfg.enable_power_sounds,
        };
        if !cfg.enable_sounds || !on || cfg.sound_volume <= 0. {
            return;
        }
        let Some(file) = sound_file(&crate::dirs::data(), &cfg.sound_theme, name) else {
            return tracing::debug!(name, "no such sound");
        };
        match Command::new("pw-play")
            .arg("--media-role=Notification")
            .arg(format!("--volume={}", cfg.sound_volume.min(1.)))
            .arg(file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => crate::children().push(child),
            Err(error) => tracing::warn!(%error, "pw-play"),
        }
    }
}

#[test]
fn only_known_changes_are_events() {
    let start = Moment {
        radios: [Some(true), None],
        battery: Some((50, "Charging".into())),
        track: Some("a".into()),
        ..Default::default()
    };
    let next = |change: fn(&mut Moment)| {
        let mut m = start.clone();
        change(&mut m);
        m.carry(&start).since(&start)
    };
    let hooks = |events: &[Event]| {
        events
            .iter()
            .filter_map(|e| {
                if let Event::Hook(name, _) = e {
                    Some(*name)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    assert!(next(|_| ()).is_empty());
    // Seen for the first time, or gone for a while.
    assert!(
        next(|m| {
            m.radios = [None, Some(true)];
            m.profile = Some("balanced".into());
            m.keys = Some([true; 3]);
            m.track = None;
            m.battery = None;
        })
        .is_empty()
    );
    assert!(next(|m| m.battery = Some((50, "Unknown".into()))).is_empty());
    let off = next(|m| m.radios[0] = Some(false));
    assert_eq!(
        off,
        [
            Event::Hook("wifi_disabled", vec![]),
            Event::Show(Shown::Text {
                kind: 0,
                glyph: "wifi-off",
                text: "Wi-Fi Off".into(),
                lit: false
            })
        ]
    );
    let out = next(|m| m.battery = Some((49, "Discharging".into())));
    assert_eq!(
        hooks(&out),
        ["battery_discharging", "battery_percentage_changed"]
    );
    assert!(out.contains(&Event::Sound("power-unplug")));
    assert_eq!(
        hooks(&next(|m| m.light = true)),
        ["theme_mode_changed", "colors_changed"]
    );
    assert_eq!(
        next(|m| {
            m.walls.insert("DP-2".into(), "/b.png".into());
        }),
        [Event::Hook(
            "wallpaper_changed",
            vec![
                ("ROUGAROU_WALLPAPER_PATH", "/b.png".into()),
                ("ROUGAROU_WALLPAPER_CONNECTOR", "DP-2".into())
            ]
        )]
    );
}

#[test]
fn a_low_battery_warns_once_until_it_is_charged() {
    let limit = Settings::read("battery.warning_threshold=20").battery_low;
    let mut last = Moment::default();
    let mut step = |percent, state: &str, limit| {
        let mut next = last.clone();
        next.battery = Some((percent, state.into()));
        let next = next.carry(&last).drained(limit, last.low);
        let events = next.since(&last);
        last = next;
        events.into_iter().find_map(|e| match e {
            Event::Low(n) => Some(n),
            _ => None,
        })
    };
    assert_eq!(step(21, "Discharging", limit), None);
    assert_eq!(step(20, "Discharging", limit), Some(Some(20)));
    // Neither going on down, wavering around the limit nor an unknown state warns again.
    for (percent, state) in [(19, "Discharging"), (21, "Discharging"), (20, "Unknown")] {
        assert_eq!(step(percent, state, limit), None);
    }
    assert_eq!(step(20, "Charging", limit), Some(None));
    assert_eq!(step(19, "Discharging", limit), Some(Some(19)));
    // Charged while the computer slept.
    assert_eq!(step(80, "Discharging", limit), Some(None));
    assert_eq!(step(5, "Charging", limit), None);
    assert_eq!(step(0, "Discharging", 0), None);
}

#[test]
fn sounds_come_from_the_theme_then_what_it_builds_on() {
    let root = crate::dirs::Tree::new("sounds");
    let put = |path: &str, text: &str| {
        let path = root.join("sounds").join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    put("mine/index.theme", "[Sound Theme]\nInherits=base,mine\n");
    put("mine/stereo/a.oga", "");
    put("base/b.wav", "");
    put("freedesktop/stereo/a.oga", "");
    put("freedesktop/stereo/c.oga", "");
    let dirs = [root.join("")];
    let found = |theme: &str, name: &str| {
        sound_file(&dirs, theme, name).map(|f| {
            f.strip_prefix(root.join("sounds"))
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
    };
    assert_eq!(
        ["a", "b", "c", "d"].map(|n| found("mine", n)),
        [
            Some("mine/stereo/a.oga".into()),
            Some("base/b.wav".into()),
            Some("freedesktop/stereo/c.oga".into()),
            None
        ]
    );
    assert_eq!(
        found("../mine", "a").as_deref(),
        Some("freedesktop/stereo/a.oga")
    );
}
