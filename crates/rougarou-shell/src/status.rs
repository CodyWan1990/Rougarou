use std::{fs, time::Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Device {
    Speakers,
    Microphone,
    Brightness,
    Keyboard,
}

impl Device {
    pub fn label(self) -> &'static str {
        match self {
            Self::Speakers => "Volume",
            Self::Microphone => "Microphone",
            Self::Brightness => "Brightness",
            Self::Keyboard => "Keyboard backlight",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    pub percent: i32,
    pub muted: bool,
}

/// What the popup in the middle of a screen's edge says.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    Level(Device, Level),
    /// `kind` counts in `events::KINDS`.
    Text {
        kind: usize,
        glyph: &'static str,
        text: String,
        lit: bool,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub art: Option<std::path::PathBuf>,
    /// Art that has to be downloaded first.
    pub url: String,
    pub id: String,
    /// Seconds.
    pub length: f64,
    pub position: f64,
    pub at: Option<Instant>,
    /// `None`, `Track` or `Playlist`.
    pub repeat: String,
    pub shuffle: bool,
    pub can_next: bool,
    pub can_previous: bool,
    pub can_seek: bool,
    /// The player's own name, and every player there is.
    pub player: String,
    pub players: Vec<String>,
}

/// A path from a `file://` address.
fn local_path(url: &str) -> Option<std::path::PathBuf> {
    let mut bytes = url.strip_prefix("file://")?.as_bytes().iter();
    let mut out = vec![];
    while let Some(&b) = bytes.next() {
        let rest = bytes.as_slice();
        let hex = (b == b'%')
            .then(|| rest.get(..2))
            .flatten()
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b));
        if hex.is_some() {
            bytes.nth(1);
        }
    }
    let path: std::ffi::OsString = std::os::unix::ffi::OsStringExt::from_vec(out);
    Some(path.into())
}

impl Track {
    /// Reads a player's MPRIS properties, as `busctl --json` prints them.
    pub fn parse(p: &serde_json::Value) -> Self {
        let meta = |key: &str| &p["Metadata"]["data"][key]["data"];
        let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().trim().to_owned();
        let on = |key: &str| p[key]["data"] == true;
        let url = text(meta("mpris:artUrl"));
        Self {
            playing: p["PlaybackStatus"]["data"] == "Playing",
            title: text(meta("xesam:title")),
            album: text(meta("xesam:album")),
            artist: meta("xesam:artist")
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| a.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            art: local_path(&url),
            url: if url.starts_with("https://") || url.starts_with("http://") {
                url
            } else {
                String::new()
            },
            id: text(meta("mpris:trackid")),
            length: meta("mpris:length").as_f64().unwrap_or(0.) / 1e6,
            position: p["Position"]["data"].as_f64().unwrap_or(0.) / 1e6,
            at: Some(Instant::now()),
            repeat: text(&p["LoopStatus"]["data"]),
            shuffle: on("Shuffle"),
            can_next: on("CanGoNext"),
            can_previous: on("CanGoPrevious"),
            can_seek: on("CanSeek"),
            ..Self::default()
        }
    }

    /// Where playback is now, in seconds.
    pub fn elapsed(&self) -> f64 {
        let moved = self
            .at
            .filter(|_| self.playing)
            .map_or(0., |at| at.elapsed().as_secs_f64());
        (self.position + moved).clamp(
            0.,
            if self.length > 0. {
                self.length
            } else {
                f64::MAX
            },
        )
    }

    pub fn label(&self, hide_artist: bool, artist_first: bool) -> String {
        if hide_artist || self.artist.is_empty() {
            return self.title.clone();
        }
        if self.title.is_empty() {
            return self.artist.clone();
        }
        if artist_first {
            format!("{} - {}", self.artist, self.title)
        } else {
            format!("{} - {}", self.title, self.artist)
        }
    }
}

/// A notification that was shown.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct Note {
    pub key: u64,
    /// The id its sender knows it by, while it can still be acted on.
    #[serde(skip)]
    pub id: Option<u32>,
    pub app: String,
    pub icon: String,
    pub title: String,
    pub body: String,
    #[serde(skip)]
    pub buttons: Vec<String>,
    /// Seconds since 1970.
    pub at: i64,
}

/// One reading for the graphs. Everything but the traffic is a percentage or °C.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sample {
    pub cpu: f64,
    pub temp: Option<f64>,
    pub memory: f64,
    pub gpu: Option<f64>,
    pub vram: Option<f64>,
    pub gpu_temp: Option<f64>,
    pub down: f64,
    pub up: f64,
}

/// The graphics card with the most memory.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gpu {
    pub busy: Option<f64>,
    pub temp: Option<f64>,
    pub vram: Option<(u64, u64)>,
}

type Counts = std::collections::BTreeMap<String, (u64, u64)>;
type Speeds = std::collections::BTreeMap<String, (f64, f64)>;

/// The readings that are only taken while something shows them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wanted {
    pub gpu: bool,
    pub clock: bool,
    /// How fast the battery fills or empties.
    pub flow: bool,
    /// A path on each disk.
    pub disks: std::collections::BTreeSet<String>,
}

#[derive(Default)]
pub struct Status {
    pub direct: bool,
    pub launcher: super::launcher::Browser,
    pub den: super::den::Menu,
    pub player: String,
    pub devices: [String; 3],
    pub alerts: std::collections::BTreeSet<usize>,
    pub history: std::collections::VecDeque<Note>,
    pub noted: u64,
    /// The newest one and how many there were when they were last saved.
    kept: (u64, usize),
    pub browser: Vec<super::appearance::Choice>,
    previous: Option<(u64, u64)>,
    pub cpu: Option<u64>,
    pub memory: Option<u64>,
    /// MiB in use.
    pub memory_used: Option<u64>,
    pub swap: Option<u64>,
    pub cpu_temp: Option<f64>,
    /// MHz now, averaged over the cores, and at most.
    pub cpu_clock: Option<(f64, f64)>,
    /// Bytes in total and free, by path.
    pub disks: std::collections::BTreeMap<String, (f64, f64)>,
    /// MiB in total: memory, then swap used and available.
    pub memory_total: u64,
    pub swap_used: (u64, u64),
    pub load: String,
    pub gpu: Gpu,
    pub samples: std::collections::VecDeque<Sample>,
    /// Bytes per second, down and up.
    pub network: Option<(f64, f64)>,
    /// The same for each interface.
    pub interfaces: Speeds,
    traffic: Option<(Counts, Instant)>,
    pub media: Option<Track>,
    pub unread: usize,
    pub battery: Option<u64>,
    pub uptime: Option<u64>,
    pub levels: [Option<Level>; 3],
    pub osd: Option<(Shown, Instant)>,
    /// The active power profile, once it is known.
    pub profile: Option<String>,
    /// What the kernel says the battery does.
    pub charge: String,
    pub flow: Option<Flow>,
    pub caffeine: bool,
    pub dnd: bool,
    pub radios: [Option<bool>; 2],
    pub switching: [bool; 2],
    /// What the bar names, while a widget on it is about them.
    pub online: Option<super::feed::Network>,
    pub paired: Option<super::feed::Bluetooth>,
    pub drives: Vec<super::drives::Drive>,
    /// How many things were copied, and the last one if it is a colour.
    pub clips: (usize, Option<u32>),
    /// What the visualizer hears, while it listens.
    pub sound: Option<[f64; super::spectrum::BANDS]>,
    /// Whether they were asked for at all.
    pub drives_known: bool,
    /// Who uses the microphone, the camera and the screen.
    pub privacy: [Vec<String>; 3],
    pub recording: Option<super::record::Recording>,
    pub external: Vec<super::external::Monitor>,
}

fn cpu_ticks(line: &str) -> Option<(u64, u64)> {
    let mut fields = line.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    let mut ticks = [0u64; 8];
    for value in &mut ticks {
        *value = fields.next()?.parse().ok()?;
    }
    // Guest time is already counted in the user and nice columns.
    Some((
        ticks.iter().try_fold(0u64, |a, b| a.checked_add(*b))?,
        ticks[3].checked_add(ticks[4])?,
    ))
}

fn used(total: u64, idle: u64) -> Option<u64> {
    total
        .checked_sub(idle)?
        .checked_mul(100)?
        .checked_div(total)
}

fn field(text: &str, key: &str) -> Option<u64> {
    text.lines()
        .find_map(|s| s.strip_prefix(key))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

fn memory(text: &str) -> Option<u64> {
    used(field(text, "MemTotal:")?, field(text, "MemAvailable:")?)
}

fn cpu_temp() -> Option<f64> {
    fs::read_dir("/sys/class/hwmon")
        .ok()?
        .flatten()
        .find_map(|entry| {
            let read = |name: &str| fs::read_to_string(entry.path().join(name)).ok();
            matches!(
                read("name")?.trim(),
                "k10temp" | "zenpower" | "coretemp" | "cpu_thermal"
            )
            .then_some(())?;
            Some(read("temp1_input")?.trim().parse::<f64>().ok()? / 1000.)
        })
}

fn cpu_clock() -> Option<(f64, f64)> {
    let (mut now, mut most, mut count) = (0., 0_f64, 0.);
    for policy in fs::read_dir("/sys/devices/system/cpu/cpufreq")
        .ok()?
        .flatten()
    {
        let read = |name: &str| {
            let text = fs::read_to_string(policy.path().join(name)).ok()?;
            text.trim().parse::<f64>().ok()
        };
        if let Some(khz) = read("scaling_cur_freq") {
            now += khz / 1000.;
            most = most.max(read("cpuinfo_max_freq").unwrap_or(0.) / 1000.);
            count += 1.;
        }
    }
    (count > 0.).then(|| (now / count, most))
}

/// Bytes in total and free on the disk that holds `path`.
// shortcut: runs on the drawing thread, so a network share that hangs stalls the bar; move it to a thread if someone watches one
pub fn space(path: &str) -> Option<(f64, f64)> {
    let name = std::ffi::CString::new(path).ok()?;
    // SAFETY: statvfs fills the struct it is given.
    let info = unsafe {
        let mut info: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(name.as_ptr(), &mut info) != 0 {
            return None;
        }
        info
    };
    let block = info.f_frsize as f64;
    let (all, free) = (info.f_blocks as f64 * block, info.f_bavail as f64 * block);
    (all > 0.).then_some((all, free))
}

fn gpu() -> Gpu {
    let number =
        |path: std::path::PathBuf| fs::read_to_string(path).ok()?.trim().parse::<u64>().ok();
    let cards = fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().contains('-'));
    let card = cards
        .map(|e| e.path().join("device"))
        .filter(|d| d.join("gpu_busy_percent").exists() || d.join("mem_info_vram_total").exists())
        .max_by_key(|d| number(d.join("mem_info_vram_total")));
    let Some(d) = card else { return Gpu::default() };
    let temp = fs::read_dir(d.join("hwmon"))
        .into_iter()
        .flatten()
        .flatten()
        .find_map(|e| number(e.path().join("temp1_input")));
    Gpu {
        busy: number(d.join("gpu_busy_percent")).map(|n| n as f64),
        temp: temp.map(|n| n as f64 / 1000.),
        vram: number(d.join("mem_info_vram_used")).zip(number(d.join("mem_info_vram_total"))),
    }
}

/// Bytes received and sent on every interface but loopback.
fn traffic(text: &str) -> Counts {
    text.lines()
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.trim() != "lo")
        .map(|(name, counts)| {
            let n = |i| {
                counts
                    .split_whitespace()
                    .nth(i)
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0)
            };
            (name.trim().into(), (n(0), n(8)))
        })
        .collect()
}

/// Percent, what it is doing and, if that is `wanted`, how fast.
pub fn battery(wanted: bool) -> Option<(u64, String, Option<Flow>)> {
    fs::read_dir("/sys/class/power_supply")
        .ok()?
        .flatten()
        .find_map(|entry| {
            let path = entry.path();
            let read = |name: &str| fs::read_to_string(path.join(name)).ok();
            if read("type")?.trim() != "Battery"
                || read("scope").is_some_and(|s| s.trim() == "Device")
            {
                return None;
            }
            let percent = read("capacity")?
                .trim()
                .parse()
                .ok()
                .filter(|n| *n <= 100)?;
            let charge = read("status").unwrap_or_default().trim().to_string();
            let flow = wanted
                .then(|| Flow::read(charge == "Charging", |name| read(name)?.trim().parse().ok()))
                .flatten();
            Some((percent, charge, flow))
        })
}

/// How fast the battery fills or empties, and the minutes until it is done.
#[derive(Clone, Debug, PartialEq)]
pub struct Flow {
    pub watts: f64,
    pub minutes: Option<u64>,
}

impl Flow {
    /// From what the kernel has in the battery's folder, in millionths.
    fn read(charging: bool, read: impl Fn(&str) -> Option<f64>) -> Option<Self> {
        // Some batteries count amperes, others watts.
        let volts = || read("voltage_now").map(|v| v / 1e6);
        let (rate, now, full, watts) = match read("power_now") {
            Some(rate) => (rate, read("energy_now"), read("energy_full"), rate / 1e6),
            None => {
                let rate = read("current_now")?;
                (rate, read("charge_now"), read("charge_full"), rate / 1e6 * volts()?)
            }
        };
        let (rate, watts) = (rate.abs(), watts.abs());
        let left = now.zip(full).map(|(now, full)| if charging { full - now } else { now });
        let minutes = left
            .filter(|left| rate > 0. && *left > 0.)
            .map(|left| (left / rate * 60.).round() as u64)
            .filter(|m| *m < 100 * 60);
        (rate > 0.).then_some(Self {
            watts: (watts * 10.).round() / 10.,
            minutes,
        })
    }
}

#[test]
fn a_battery_says_how_long_it_lasts() {
    let of = |all: &'static [(&str, f64)]| {
        move |name: &str| all.iter().find(|a| a.0 == name).map(|a| a.1)
    };
    let watts = of(&[("power_now", 1e7), ("energy_now", 2.5e7), ("energy_full", 5.5e7)]);
    let flow = |minutes| {
        Some(Flow {
            watts: 10.,
            minutes: Some(minutes),
        })
    };
    assert_eq!(Flow::read(false, watts), flow(150));
    assert_eq!(Flow::read(true, watts), flow(180));
    // Some drivers count down with a sign.
    let amperes = of(&[
        ("current_now", -1e6),
        ("voltage_now", 1e7),
        ("charge_now", 3e6),
        ("charge_full", 4e6),
    ]);
    assert_eq!(Flow::read(false, amperes), flow(180));
    assert_eq!(Flow::read(false, of(&[("power_now", 0.), ("energy_now", 1e6)])), None);
}

fn notes_file() -> std::io::Result<std::path::PathBuf> {
    Ok(super::settings::root("STATE", ".local/state")?.join("notifications.json"))
}

/// The notifications an earlier shell kept in a file.
fn read_notes(text: &str) -> std::collections::VecDeque<Note> {
    serde_json::from_str(text).unwrap_or_else(|error| {
        tracing::warn!(%error, "the saved notifications cannot be read");
        Default::default()
    })
}

impl Status {
    /// Brings the notifications of the last session back, or forgets them for good.
    pub fn load_notes(&mut self, keep: bool) {
        let Ok(path) = notes_file() else { return };
        if !keep {
            let _ = std::fs::remove_file(path);
            return;
        }
        if let Ok(text) = std::fs::read_to_string(path) {
            self.history = read_notes(&text);
            self.noted = self.history.iter().map(|n| n.key).max().unwrap_or(0);
            self.kept = self.keys();
        }
    }

    fn keys(&self) -> (u64, usize) {
        (self.noted, self.history.len())
    }

    /// Saves them when some came or went. Only the user can read the file.
    pub fn save_notes(&mut self, keep: bool) {
        if !keep || self.keys() == self.kept {
            return;
        }
        self.kept = self.keys();
        let saved = notes_file().and_then(|path| {
            std::fs::create_dir_all(path.parent().unwrap_or(&path))?;
            crate::config::editor::write(&path, &serde_json::to_string(&self.history)?)
        });
        if let Err(error) = saved {
            tracing::warn!(%error, "could not save the notifications");
        }
    }

    pub fn remember(&mut self, title: &str, body: &str) {
        self.noted += 1;
        self.history.push_front(Note {
            key: self.noted,
            app: "Rougarou".into(),
            at: super::style::now(),
            title: title.chars().take(256).collect(),
            body: body.chars().take(2048).collect(),
            ..Note::default()
        });
        self.history.truncate(50);
        self.unread += 1;
    }

    pub fn visit(&mut self, old: &serde_json::Value, new: &serde_json::Value) {
        for output in new["outputs"].as_array().into_iter().flatten() {
            let prior = old["outputs"]
                .as_array()
                .and_then(|list| list.iter().find(|o| o["name"] == output["name"]));
            if let Some(index) = output["active"].as_u64()
                && prior.is_some_and(|o| o["active"] != index)
            {
                self.alerts.remove(&(index as usize));
            }
        }
    }

    pub fn alert(&mut self, state: &serde_json::Value, words: &[&str]) -> String {
        let index = match words {
            ["workspace-alert-status"] => {
                if self.alerts.is_empty() {
                    return "(no workspace alerts)\n".into();
                }
                return self.alerts.iter().map(|i| format!("{}\n", i + 1)).collect();
            }
            ["workspace-alert-clear-all"] => {
                self.alerts.clear();
                return "ok\n".into();
            }
            ["workspace-alert-add-window", id] => state["windows"]
                .as_array()
                .and_then(|windows| {
                    windows.iter().find(|w| {
                        w["identifier"] == *id
                            || w["id"].as_u64().is_some_and(|n| n.to_string() == *id)
                    })
                })
                .and_then(|w| w["workspace"].as_u64())
                .map(|i| i as usize),
            ["workspace-alert-add" | "workspace-alert-clear", number] => {
                number.parse::<usize>().ok().and_then(|n| n.checked_sub(1))
            }
            _ => return "error: invalid workspace alert command".into(),
        };
        let Some(i) = index else {
            return "error: unknown workspace or window".into();
        };
        if words[0] == "workspace-alert-clear" {
            self.alerts.remove(&i);
        } else if state["outputs"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|o| o["occupied"].get(i).is_some())
        {
            self.alerts.insert(i);
        } else {
            return "error: unknown workspace".into();
        }
        "ok\n".into()
    }

    fn sample_cpu(&mut self, now: Option<(u64, u64)>) {
        self.cpu = now
            .zip(self.previous)
            .and_then(|((t, i), (pt, pi))| used(t.checked_sub(pt)?, i.checked_sub(pi)?));
        self.previous = now;
    }

    pub fn sample(&mut self, enabled: bool, wanted: &Wanted) {
        if enabled {
            self.sample_cpu(
                fs::read_to_string("/proc/stat")
                    .ok()
                    .and_then(|s| cpu_ticks(s.lines().next()?)),
            );
            let info = fs::read_to_string("/proc/meminfo").unwrap_or_default();
            self.memory = memory(&info);
            self.memory_used = field(&info, "MemTotal:")
                .zip(field(&info, "MemAvailable:"))
                .map(|(t, a)| t.saturating_sub(a) / 1024);
            self.memory_total = field(&info, "MemTotal:").unwrap_or(0) / 1024;
            let swap = field(&info, "SwapTotal:").unwrap_or(0) / 1024;
            self.swap_used = (
                swap.saturating_sub(field(&info, "SwapFree:").unwrap_or(0) / 1024),
                swap,
            );
            self.load = fs::read_to_string("/proc/loadavg")
                .unwrap_or_default()
                .split_whitespace()
                .take(3)
                .collect::<Vec<_>>()
                .join(" / ");
            // Reading a card keeps it awake, so only while something shows it.
            self.gpu = if wanted.gpu { gpu() } else { Gpu::default() };
            self.cpu_clock = wanted.clock.then(cpu_clock).flatten();
            self.disks = wanted
                .disks
                .iter()
                .filter_map(|path| Some((path.clone(), space(path)?)))
                .collect();
            self.swap = field(&info, "SwapTotal:")
                .zip(field(&info, "SwapFree:"))
                .and_then(|(t, f)| used(t, f));
            self.cpu_temp = cpu_temp();
            let counts = traffic(&fs::read_to_string("/proc/net/dev").unwrap_or_default());
            let now = Instant::now();
            let before = self.traffic.replace((counts.clone(), now));
            self.interfaces = before
                .iter()
                .flat_map(|(old, then)| {
                    let seconds = (now - *then).as_secs_f64().max(0.001);
                    counts.iter().filter_map(move |(name, (down, up))| {
                        // One that just appeared did not send all of it now.
                        let (d, u) = old.get(name)?;
                        let speed =
                            |now: &u64, old: &u64| now.saturating_sub(*old) as f64 / seconds;
                        Some((name.clone(), (speed(down, d), speed(up, u))))
                    })
                })
                .collect();
            self.network = before.map(|_| {
                self.interfaces
                    .values()
                    .fold((0., 0.), |a, b| (a.0 + b.0, a.1 + b.1))
            });
            let (down, up) = self.network.unwrap_or_default();
            let sample = Sample {
                cpu: self.cpu.unwrap_or(0) as f64,
                temp: self.cpu_temp,
                memory: self.memory.unwrap_or(0) as f64,
                down,
                up,
                gpu: self.gpu.busy,
                gpu_temp: self.gpu.temp,
                vram: self
                    .gpu
                    .vram
                    .map(|(used, all)| used as f64 * 100. / all.max(1) as f64),
            };
            // Starts as a level line rather than an empty graph.
            if self.samples.is_empty() {
                self.samples.resize(119, sample);
            }
            self.samples.push_back(sample);
            if self.samples.len() > 120 {
                self.samples.pop_front();
            }
            self.uptime = fs::read_to_string("/proc/uptime")
                .ok()
                .and_then(|s| s.split('.').next()?.parse::<u64>().ok())
                .map(|s| s / 60);
        } else {
            self.sample_cpu(None);
            self.memory = None;
            (
                self.memory_used,
                self.swap,
                self.cpu_temp,
                self.network,
                self.traffic,
            ) = (None, None, None, None, None);
            self.uptime = None;
            self.gpu = Gpu::default();
            self.cpu_clock = None;
            self.interfaces.clear();
            self.disks.clear();
            self.samples.clear();
        }
        let (percent, charge, flow) = battery(wanted.flow)
            .map_or_else(Default::default, |(n, charge, flow)| (Some(n), charge, flow));
        (self.battery, self.charge, self.flow) = (percent, charge, flow);
    }
}

#[test]
fn cpu_uses_intervals_and_memory_uses_available_pages() {
    let mut s = Status::default();
    s.sample_cpu(cpu_ticks("cpu  10 0 10 70 10 0 0 0 5 0"));
    assert_eq!(s.cpu, None);
    s.sample_cpu(cpu_ticks("cpu  30 0 20 130 20 0 0 0 15 0"));
    assert_eq!(s.cpu, Some(30));
    s.sample_cpu(Some((1, 1)));
    assert_eq!(s.cpu, None);
    assert_eq!(
        memory("MemTotal: 1000 kB\nMemFree: 5 kB\nMemAvailable: 420 kB"),
        Some(58)
    );
    assert_eq!(memory("MemTotal: 0\nMemAvailable: 0"), None);
    assert_eq!(memory("MemTotal: 5"), None);
}

#[test]
fn alerts_follow_workspace_transitions_and_resolve_window_ids() {
    let mut s = Status::default();
    let mut state = serde_json::json!({"outputs":[{"name":"A","active":0,"occupied":[true,false]}],
        "windows":[{"id":37,"identifier":"app-1","workspace":1}]});
    for id in ["37", "app-1"] {
        assert_eq!(s.alert(&state, &["workspace-alert-add-window", id]), "ok\n");
    }
    assert_eq!(s.alert(&state, &["workspace-alert-status"]), "2\n");
    assert!(
        s.alert(&state, &["workspace-alert-add", "3"])
            .starts_with("error:")
    );
    assert!(
        s.alert(&state, &["workspace-alert-add", "0"])
            .starts_with("error:")
    );
    s.visit(&state, &state);
    assert_eq!(s.alerts.len(), 1);
    let old = state.clone();
    state["outputs"][0]["active"] = 1.into();
    s.visit(&old, &state);
    assert!(s.alerts.is_empty());
}

#[test]
fn dnd_keeps_bounded_history() {
    let mut status = Status {
        dnd: true,
        ..Default::default()
    };
    for i in 0..60 {
        status.remember(&i.to_string(), "body");
    }
    assert_eq!(status.history.len(), 50);
    assert_eq!(status.history[0].title, "59");
    assert_eq!(status.history[49].title, "10");
}

#[test]
fn tracks_and_traffic_parse() {
    let mut p = serde_json::json!({"PlaybackStatus":{"data":"Playing"},"Position":{"data":12_000_000},"CanSeek":{"data":true},
        "Metadata":{"data":{"mpris:artUrl":{"data":"file:///tmp/a%20b%C3%A9.jpg"},"xesam:title":{"data":"Song"},"xesam:artist":{"data":["Band"]},"mpris:length":{"data":60_000_000}}}});
    let t = Track::parse(&p);
    assert!(t.playing && t.can_seek && !t.can_next);
    assert_eq!(
        t.art.as_deref(),
        Some(std::path::Path::new("/tmp/a bé.jpg"))
    );
    assert!((12. ..13.).contains(&t.elapsed()) && t.length == 60.);
    assert_eq!(
        (
            t.label(false, false),
            t.label(false, true),
            t.label(true, false)
        ),
        ("Song - Band".into(), "Band - Song".into(), "Song".into())
    );
    p["Metadata"]["data"]["mpris:artUrl"]["data"] = "https://x/y".into();
    let t = Track::parse(&p);
    assert_eq!((t.art, t.url.as_str()), (None, "https://x/y"));
    assert_eq!(
        traffic(
            "Inter-| Receive\n face |bytes\n    lo: 5 0 0 0 0 0 0 0 5 0\n  eth0: 100 1 0 0 0 0 0 0 40 2\n wlan0: 1 1 0 0 0 0 0 0 2 2"
        ),
        [("eth0".into(), (100, 40)), ("wlan0".into(), (1, 2))].into()
    );
}

#[test]
fn kept_notifications_lose_what_only_their_sender_could_act_on() {
    let mut status = Status::default();
    status.remember("Title", "Text");
    status.history[0].id = Some(4);
    status.history[0].buttons = vec!["Open".into()];
    let back = read_notes(&serde_json::to_string(&status.history).unwrap());
    assert_eq!((back[0].key, back[0].title.as_str()), (1, "Title"));
    assert!(back[0].id.is_none() && back[0].buttons.is_empty());
    assert!(read_notes("[{").is_empty());
}
