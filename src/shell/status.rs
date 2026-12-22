use std::{fs, time::Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Device {
    Speakers,
    Microphone,
    Brightness,
}

impl Device {
    pub const ALL: [Self; 3] = [Self::Speakers, Self::Microphone, Self::Brightness];

    pub fn label(self) -> &'static str {
        match self {
            Self::Speakers => "Volume",
            Self::Microphone => "Microphone",
            Self::Brightness => "Brightness",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    pub percent: i32,
    pub muted: bool,
}

impl Level {
    pub fn label(self) -> String {
        if self.muted { "Muted".into() } else { format!("{}%", self.percent) }
    }
}

#[derive(Default)]
pub struct Status {
    previous: Option<(u64, u64)>,
    pub cpu: Option<u64>,
    pub memory: Option<u64>,
    pub battery: Option<u64>,
    pub uptime: Option<u64>,
    pub levels: [Option<Level>; 3],
    pub osd: Option<(Device, Level, Instant)>,
    pub dnd: bool,
    pub month: i32,
    pub radios: [Option<bool>; 2],
    pub switching: [bool; 2],
}

fn cpu_ticks(line: &str) -> Option<(u64, u64)> {
    let mut fields = line.split_whitespace();
    if fields.next()? != "cpu" { return None; }
    let mut ticks = [0u64; 8];
    for value in &mut ticks {
        *value = fields.next()?.parse().ok()?;
    }
    // Guest time is already counted in the user and nice columns.
    Some((ticks.iter().try_fold(0u64, |a,b| a.checked_add(*b))?, ticks[3].checked_add(ticks[4])?))
}

fn used(total: u64, idle: u64) -> Option<u64> {
    total.checked_sub(idle)?.checked_mul(100)?.checked_div(total)
}

fn memory(text: &str) -> Option<u64> {
    let field = |key| text.lines().find_map(|s| s.strip_prefix(key))?
        .split_whitespace().next()?.parse::<u64>().ok();
    used(field("MemTotal:")?, field("MemAvailable:")?)
}

fn battery() -> Option<u64> {
    fs::read_dir("/sys/class/power_supply").ok()?.flatten().find_map(|entry| {
        let path = entry.path();
        let read = |name: &str| fs::read_to_string(path.join(name)).ok();
        if read("type")?.trim() != "Battery" || read("scope").is_some_and(|s| s.trim() == "Device") {
            return None;
        }
        read("capacity")?.trim().parse().ok().filter(|n| *n <= 100)
    })
}

impl Status {
    fn sample_cpu(&mut self, now: Option<(u64, u64)>) {
        self.cpu = now.zip(self.previous).and_then(|((t, i), (pt, pi))| {
            used(t.checked_sub(pt)?, i.checked_sub(pi)?)
        });
        self.previous = now;
    }

    pub fn sample(&mut self, enabled: bool) {
        if enabled {
            self.sample_cpu(fs::read_to_string("/proc/stat").ok().and_then(|s| cpu_ticks(s.lines().next()?)));
            self.memory = fs::read_to_string("/proc/meminfo").ok().and_then(|s| memory(&s));
            self.uptime = fs::read_to_string("/proc/uptime").ok()
                .and_then(|s| s.split('.').next()?.parse::<u64>().ok()).map(|s| s / 60);
        } else {
            self.sample_cpu(None);
            self.memory = None;
            self.uptime = None;
        }
        self.battery = battery();
    }

    pub fn tiles(&self, sound: bool) -> [(String, Option<i32>); 3] {
        if sound {
            return Device::ALL.map(|device| {
                let level = self.levels[device as usize];
                let value = level.map_or_else(|| "—".into(), Level::label);
                let label = if device == Device::Microphone { "Mic" } else { device.label() };
                (format!("{label}  {value}"), level.map(|v| if v.muted {0} else {v.percent}))
            });
        }
        let metric = |label: &str, value: Option<u64>| {
            let text = value.map_or_else(|| "—".into(), |n| format!("{n}%"));
            (format!("{label}  {text}"), value.map(|v| v as i32))
        };
        let third = match (self.battery, self.uptime) {
            (None, Some(minutes)) => (format!("Up  {}h {}m", minutes/60, minutes%60), None),
            _ => metric("Battery", self.battery),
        };
        [metric("CPU", self.cpu), metric("RAM", self.memory), third]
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
    assert_eq!(memory("MemTotal: 1000 kB\nMemFree: 5 kB\nMemAvailable: 420 kB"), Some(58));
    assert_eq!(memory("MemTotal: 0\nMemAvailable: 0"), None);
    assert_eq!(memory("MemTotal: 5"), None);
}
