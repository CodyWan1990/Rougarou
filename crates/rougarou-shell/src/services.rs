use super::status::{Device, Level};
use std::{
    io::Read,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

pub fn percent(input: &str) -> Option<i32> {
    let number = input
        .strip_suffix('%')
        .unwrap_or(input)
        .parse::<f64>()
        .ok()?;
    if !number.is_finite() || number < 0.0 {
        return None;
    }
    let value = if number <= 1.0 && !input.ends_with('%') {
        number * 100.0
    } else {
        number
    };
    Some(value.round().min(100.0) as i32)
}

/// What `brightnessctl` is told, so that the screen never gets darker than `least`.
fn brightness(name: &str, step: i32, now: Option<i32>, least: i32) -> String {
    match (name, now) {
        ("brightness-up", _) => format!("+{step}%"),
        // Somewhere below already: it stays there.
        ("brightness-down", Some(now)) if now - step < least => format!("{}%", least.min(now)),
        ("brightness-down", _) => format!("{step}%-"),
        _ => format!("{}%", step.max(least)),
    }
}

fn command(words: &[&str], least: i32) -> Option<Command> {
    let name = *words.first()?;
    let device = if name.starts_with("mic-") {
        "@DEFAULT_AUDIO_SOURCE@"
    } else {
        "@DEFAULT_AUDIO_SINK@"
    };
    let mut cmd = match words {
        ["volume-mute" | "mic-mute"] => {
            let mut cmd = Command::new("wpctl");
            cmd.args(["set-mute", device, "toggle"]);
            cmd
        }
        [name] | [name, _]
            if matches!(
                *name,
                "volume-up"
                    | "volume-down"
                    | "volume-set"
                    | "mic-volume-up"
                    | "mic-volume-down"
                    | "mic-volume-set"
                    | "brightness-up"
                    | "brightness-down"
                    | "brightness-set"
            ) =>
        {
            let step = match words.get(1) {
                Some(input) => percent(input)?,
                None if name.ends_with("-set") => return None,
                None => 5,
            };
            let sign = if name.ends_with("-up") {
                "+"
            } else if name.ends_with("-down") {
                "-"
            } else {
                ""
            };
            if name.starts_with("brightness") {
                let mut cmd = Command::new("brightnessctl");
                let now = backlight().map(|l| l.percent);
                cmd.args(["set", &brightness(name, step, now, least)]);
                cmd
            } else {
                let mut cmd = Command::new("wpctl");
                cmd.args([
                    "set-volume",
                    "--limit",
                    "1.0",
                    device,
                    &format!("{step}%{sign}"),
                ]);
                cmd
            }
        }
        _ => return None,
    };
    cmd.stdin(std::process::Stdio::null());
    Some(cmd)
}

fn read_level(output: &str) -> Option<Level> {
    let volume = output
        .strip_prefix("Volume:")?
        .split_whitespace()
        .next()?
        .parse::<f64>()
        .ok()?;
    if !volume.is_finite() || volume < 0. {
        return None;
    }
    Some(Level {
        percent: ((volume * 100.).round() as i32).clamp(0, 100),
        muted: output.contains("[MUTED]"),
    })
}

pub struct Job {
    child: Child,
    started: Instant,
    device: Device,
    reading: bool,
    show: bool,
}

pub enum Update {
    Reading(Device, Option<Level>, bool),
    Failed(Device),
}

/// The screen's own backlight, in percent.
pub fn backlight() -> Option<Level> {
    let mut found: Vec<_> = std::fs::read_dir("/sys/class/backlight")
        .ok()?
        .flatten()
        .map(|e| e.path())
        .collect();
    found.sort();
    let read = |name: &str| {
        std::fs::read_to_string(found.first()?.join(name))
            .ok()?
            .trim()
            .parse::<f64>()
            .ok()
    };
    let most = read("max_brightness").filter(|n| *n > 0.)?;
    Some(Level {
        percent: (read("brightness")? * 100. / most).round().clamp(0., 100.) as i32,
        muted: false,
    })
}

impl Job {
    /// Whether it only reads a level, rather than changing it.
    pub fn reading(&self) -> bool {
        self.reading
    }

    fn new(child: Child, device: Device, reading: bool, show: bool) -> Self {
        Self {
            child,
            started: Instant::now(),
            device,
            reading,
            show,
        }
    }

    fn probe(device: Device, show: bool) -> std::io::Result<Self> {
        let mut cmd = Command::new("wpctl");
        cmd.args([
            "get-volume",
            if device == Device::Microphone {
                "@DEFAULT_AUDIO_SOURCE@"
            } else {
                "@DEFAULT_AUDIO_SINK@"
            },
        ]);
        let child = cmd
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        Ok(Self::new(child, device, true, show))
    }

    pub fn refresh(jobs: &mut Vec<Self>) {
        for device in [Device::Speakers, Device::Microphone] {
            if !jobs.iter().any(|job| job.device == device)
                && let Ok(job) = Self::probe(device, false)
            {
                jobs.push(job);
            }
        }
    }

    pub fn poll(&mut self) -> Option<Update> {
        let success = match self.child.try_wait() {
            Ok(None) if self.started.elapsed() < Duration::from_secs(3) => return None,
            Ok(Some(status)) => status.success(),
            Ok(None) => {
                let _ = self.child.kill();
                return None;
            }
            Err(_) => false,
        };
        if !self.reading {
            if !success {
                return Some(Update::Failed(self.device));
            }
            if self.device == Device::Brightness {
                return Some(Update::Reading(self.device, backlight(), true));
            }
            match Self::probe(self.device, true) {
                Ok(next) => {
                    *self = next;
                    return None;
                }
                Err(_) => return Some(Update::Reading(self.device, None, true)),
            }
        }
        let mut text = String::new();
        let level = if success {
            self.child
                .stdout
                .take()
                .and_then(|out| out.take(4096).read_to_string(&mut text).ok())
                .and_then(|_| read_level(&text))
        } else {
            None
        };
        Some(Update::Reading(self.device, level, self.show))
    }
}

pub fn start(words: &[&str], jobs: &mut Vec<Job>, least: i32) -> String {
    if jobs.len() >= 32 {
        return "error: too many pending controls".into();
    }
    if let [name @ ("volume-osd" | "mic-volume-osd")] = words {
        let device = if *name == "volume-osd" {
            Device::Speakers
        } else {
            Device::Microphone
        };
        return match Job::probe(device, true) {
            Ok(job) => {
                jobs.push(job);
                "ok\n".into()
            }
            Err(e) => format!("error: wpctl: {e}"),
        };
    }
    let Some(mut cmd) = command(words, least) else {
        return "error: unsupported shell command or invalid arguments".into();
    };
    match cmd.stdout(Stdio::null()).spawn() {
        Ok(child) => {
            let name = words[0];
            let device = if name.starts_with("volume-") {
                Device::Speakers
            } else if name.starts_with("mic-") {
                Device::Microphone
            } else if name.starts_with("brightness-") {
                Device::Brightness
            } else {
                crate::children().push(child);
                return "ok\n".into();
            };
            jobs.push(Job::new(child, device, false, true));
            "ok\n".into()
        }
        Err(error) => format!("error: {}: {error}", cmd.get_program().to_string_lossy()),
    }
}

pub fn display_level(name: &str, input: &str) -> Option<(Device, Level)> {
    let device = match name {
        "volume-osd" => Device::Speakers,
        "mic-volume-osd" => Device::Microphone,
        "brightness-osd" => Device::Brightness,
        "keyboard-backlight-osd" => Device::Keyboard,
        _ => return None,
    };
    Some((
        device,
        Level {
            percent: percent(input)?,
            muted: false,
        },
    ))
}

#[test]
fn parses_readings_and_display_only_values() {
    let muted = read_level("Volume: 0.67 [MUTED]\n").unwrap();
    assert!(muted.muted);
    assert_eq!(muted.percent, 67);
    assert!(read_level("Volume: NaN").is_none());
    assert_eq!(
        display_level("mic-volume-osd", "0.62").unwrap().1.percent,
        62
    );
    assert!(command(&["volume-osd", "35"], 5).is_none());
    assert!(display_level("brightness-osd", "bad").is_none());
    assert_eq!(
        display_level("keyboard-backlight-osd", "0.5")
            .unwrap()
            .1
            .percent,
        50
    );
}

#[test]
fn service_arguments_are_bounded() {
    assert_eq!(percent("0.65"), Some(65));
    assert_eq!(percent("1%"), Some(1));
    assert_eq!(percent("150"), Some(100));
    assert!(command(&["brightness-set", "NaN"], 5).is_none());
    assert!(command(&["volume-up", "--help"], 5).is_none());
    assert!(command(&["media", "arbitrary"], 5).is_none());
    let cmd = command(&["mic-volume-down", "10"], 5).unwrap();
    assert_eq!(cmd.get_args().last().unwrap(), "10%-");
}

#[test]
fn the_screen_never_goes_dark() {
    assert_eq!(brightness("brightness-set", 0, Some(50), 5), "5%");
    assert_eq!(brightness("brightness-set", 40, None, 5), "40%");
    assert_eq!(brightness("brightness-down", 5, Some(50), 5), "5%-");
    assert_eq!(brightness("brightness-down", 5, Some(8), 5), "5%");
    assert_eq!(brightness("brightness-down", 5, Some(2), 5), "2%");
    assert_eq!(brightness("brightness-up", 5, Some(2), 5), "+5%");
}
