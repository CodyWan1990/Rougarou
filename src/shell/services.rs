use super::status::{Device, Level};
use std::{io::Read, process::{Child, Command, Stdio}, time::{Duration, Instant}};

fn percent(input: &str) -> Option<i32> {
    let number = input.strip_suffix('%').unwrap_or(input).parse::<f64>().ok()?;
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

fn command(words: &[&str]) -> Option<Command> {
    let name = *words.first()?;
    let device = if name.starts_with("mic-") { "@DEFAULT_AUDIO_SOURCE@" } else { "@DEFAULT_AUDIO_SINK@" };
    let mut cmd = match words {
        ["media", action @ ("previous" | "next" | "toggle" | "play" | "pause" | "stop")] => {
            let mut cmd = Command::new("playerctl");
            cmd.arg(if *action == "toggle" { "play-pause" } else { action });
            cmd
        }
        ["power-set", profile @ ("balanced" | "performance" | "power-saver")] => {
            let mut cmd = Command::new("powerprofilesctl");
            cmd.args(["set", profile]);
            cmd
        }
        ["volume-mute" | "mic-mute"] => {
            let mut cmd = Command::new("wpctl");
            cmd.args(["set-mute", device, "toggle"]);
            cmd
        }
        [name] | [name, _] if matches!(*name,
            "volume-up" | "volume-down" | "volume-set" |
            "mic-volume-up" | "mic-volume-down" | "mic-volume-set" |
            "brightness-up" | "brightness-down" | "brightness-set") => {
            let step = match words.get(1) {
                Some(input) => percent(input)?,
                None if name.ends_with("-set") => return None,
                None => 5,
            };
            let sign = if name.ends_with("-up") { "+" } else if name.ends_with("-down") { "-" } else { "" };
            if name.starts_with("brightness") {
                let mut cmd = Command::new("brightnessctl");
                let value = if sign == "+" { format!("+{step}%") } else { format!("{step}%{sign}") };
                cmd.args(["set", &value]);
                cmd
            } else {
                let mut cmd = Command::new("wpctl");
                cmd.args(["set-volume", "--limit", "1.0", device, &format!("{step}%{sign}")]);
                cmd
            }
        }
        _ => return None,
    };
    cmd.stdin(std::process::Stdio::null());
    Some(cmd)
}

fn read_level(device: Device, output: &str) -> Option<Level> {
    let (value, muted) = match device {
        Device::Brightness => (output.trim().split(',').nth(3)?.strip_suffix('%')?.parse::<i32>().ok()?, false),
        _ => {
            let volume = output.strip_prefix("Volume:")?.split_whitespace().next()?.parse::<f64>().ok()?;
            if !volume.is_finite() || volume < 0. { return None; }
            ((volume * 100.).round() as i32, output.contains("[MUTED]"))
        }
    };
    Some(Level { percent: value.clamp(0, 100), muted })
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

impl Job {
    fn new(child: Child, device: Device, reading: bool, show: bool) -> Self {
        Self { child, started: Instant::now(), device, reading, show }
    }

    fn probe(device: Device, show: bool) -> std::io::Result<Self> {
        let mut cmd = match device {
            Device::Brightness => {
                let mut cmd = Command::new("brightnessctl");
                cmd.args(["-m", "info"]);
                cmd
            }
            _ => {
                let mut cmd = Command::new("wpctl");
                let target = if device == Device::Microphone { "@DEFAULT_AUDIO_SOURCE@" } else { "@DEFAULT_AUDIO_SINK@" };
                cmd.args(["get-volume", target]);
                cmd
            }
        };
        let child = cmd.env("LC_ALL", "C").stdin(Stdio::null())
            .stderr(Stdio::null()).stdout(Stdio::piped()).spawn()?;
        Ok(Self::new(child, device, true, show))
    }

    pub fn refresh(jobs: &mut Vec<Self>) {
        for device in Device::ALL {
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
            if !success { return Some(Update::Failed(self.device)); }
            match Self::probe(self.device, true) {
                Ok(next) => { *self = next; return None; }
                Err(_) => return Some(Update::Reading(self.device, None, true)),
            }
        }
        let mut text = String::new();
        let level = if success {
            self.child.stdout.take().and_then(|out| out.take(4096).read_to_string(&mut text).ok())
                .and_then(|_| read_level(self.device, &text))
        } else { None };
        Some(Update::Reading(self.device, level, self.show))
    }
}

pub fn start(words: &[&str], jobs: &mut Vec<Job>) -> String {
    if jobs.len() >= 32 { return "error: too many pending controls".into(); }
    if let [name @ ("volume-osd" | "mic-volume-osd")] = words {
        let device = if *name == "volume-osd" { Device::Speakers } else { Device::Microphone };
        return match Job::probe(device, true) {
            Ok(job) => { jobs.push(job); "ok\n".into() }
            Err(e) => format!("error: wpctl: {e}"),
        };
    }
    let Some(mut cmd) = command(words) else {
        return "error: unsupported shell command or invalid arguments".into();
    };
    match cmd.stdout(Stdio::null()).spawn() {
        Ok(child) => {
            let name = words[0];
            let device = if name.starts_with("volume-") { Device::Speakers }
                else if name.starts_with("mic-") { Device::Microphone }
                else if name.starts_with("brightness-") { Device::Brightness }
                else {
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
        _ => return None,
    };
    Some((device, Level { percent: percent(input)?, muted: false }))
}

#[test]
fn parses_readings_and_display_only_values() {
    let muted = read_level(Device::Speakers, "Volume: 0.67 [MUTED]\n").unwrap();
    assert!(muted.muted);
    assert_eq!(muted.percent, 67);
    assert_eq!(read_level(Device::Brightness, "intel_backlight,backlight,500,50%,1000").unwrap().percent, 50);
    assert!(read_level(Device::Microphone, "Volume: NaN").is_none());
    assert_eq!(display_level("mic-volume-osd", "0.62").unwrap().1.percent, 62);
    assert!(command(&["volume-osd", "35"]).is_none());
    assert!(display_level("brightness-osd", "bad").is_none());
}

#[test]
fn service_arguments_are_bounded() {
    assert_eq!(percent("0.65"), Some(65));
    assert_eq!(percent("1%"), Some(1));
    assert_eq!(percent("150"), Some(100));
    assert!(command(&["brightness-set", "NaN"]).is_none());
    assert!(command(&["volume-up", "--help"]).is_none());
    assert!(command(&["media", "arbitrary"]).is_none());
    let cmd = command(&["mic-volume-down", "10"]).unwrap();
    assert_eq!(cmd.get_args().last().unwrap(), "10%-");
}
