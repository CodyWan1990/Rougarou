use super::{Device, Level, Shell};
use std::{
    fs, io::{Read, Write}, os::unix::net::UnixStream, path::Path,
    process::{Command, Stdio}, thread, time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, PartialEq)]
pub enum Panel { Power, Keyboard, Media }

impl Panel {
    pub fn for_command(name: &str) -> Option<Self> {
        match name {
            "power-cycle" | "power-set" => Some(Self::Power),
            "keyboard-backlight-up" | "keyboard-backlight-down" | "keyboard-backlight-toggle" |
            "keyboard-backlight-set" => Some(Self::Keyboard),
            "media" => Some(Self::Media),
            _ => None,
        }
    }

    pub fn for_panel(name: &str) -> Option<Self> {
        match name {
            "power" => Some(Self::Power),
            "keyboard" => Some(Self::Keyboard),
            "media" | "control-center" => Some(Self::Media),
            _ => None,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Power => "Power profiles",
            Self::Keyboard => "Keyboard backlight",
            Self::Media => "Media player",
        }
    }
}

pub struct Job {
    panel: Panel,
    probe: bool,
    stale: bool,
    worker: thread::JoinHandle<Result<Reading>>,
    client: Option<UnixStream>,
}

enum Reading {
    Profile(String),
    Keyboard(i32),
    Media(String, String),
}

fn run(program: &str, args: &[&str], deadline: Instant) -> Result<String> {
    if Instant::now() >= deadline { return Err(format!("{program} timed out")); }
    let mut child = Command::new(program).args(args).env("LC_ALL", "C")
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|e| format!("{program}: {e}"))?;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return Err(format!("{program} failed or device unavailable")),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(15)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{program} timed out"));
            }
        }
    }
    let mut text = String::new();
    if let Some(out) = child.stdout {
        out.take(8192).read_to_string(&mut text).map_err(|e| e.to_string())?;
    }
    Ok(text.trim().to_owned())
}

fn next<'a>(items: &[&'a str], current: &str, previous: bool) -> Result<&'a str> {
    let count = items.len();
    if count == 0 { return Err("no available choices".into()); }
    let pos = items.iter().position(|item| *item == current);
    Ok(items[if previous { (pos.unwrap_or(0) + count - 1) % count }
        else { pos.map_or(0, |i| (i + 1) % count) }])
}

fn profiles(list: &str) -> Vec<&'static str> {
    ["power-saver", "balanced", "performance"].into_iter().filter(|name| {
        list.lines().any(|line| line.trim().trim_start_matches('*').trim().strip_suffix(':') == Some(*name))
    }).collect()
}

fn target(words: &[&str], value: u32, max: u32) -> Result<u32> {
    match words {
        ["keyboard-backlight-up"] => Ok(value.saturating_add(1).min(max)),
        ["keyboard-backlight-down"] => Ok(value.saturating_sub(1)),
        ["keyboard-backlight-toggle"] => Ok(if value == 0 { max } else { 0 }),
        ["keyboard-backlight-set", pct] => pct.parse::<u32>().ok().filter(|p| *p <= 100)
            .map(|p| ((u64::from(max) * u64::from(p) + 50) / 100) as u32)
            .ok_or_else(|| "expected a keyboard backlight percentage from 0 to 100".into()),
        _ => Err("invalid keyboard backlight arguments".into()),
    }
}

fn number(path: &Path, name: &str) -> Result<u32> {
    fs::read_to_string(path.join(name)).ok().and_then(|s| s.trim().parse().ok())
        .ok_or_else(|| format!("could not read {name}"))
}

pub fn backlights() -> String {
    let mut names: Vec<_> = fs::read_dir("/sys/class/backlight").into_iter().flatten().flatten()
        .filter_map(|entry| entry.file_name().into_string().ok()).collect();
    names.sort();
    if names.is_empty() { "error: no backlight devices available".into() }
    else { names.join("\n") + "\n" }
}

fn execute(panel: Panel, line: &str, player: &str,
    run: impl Fn(&str, &[&str], Instant) -> Result<String>) -> Result<Reading> {
    let deadline = Instant::now() + Duration::from_secs(4);
    let words = line.split_whitespace().collect::<Vec<_>>();
    match panel {
        Panel::Keyboard => {
            let mut result = None;
            for entry in fs::read_dir("/sys/class/leds").map_err(|e| e.to_string())?.flatten() {
                let Some(name) = entry.file_name().into_string().ok() else { continue };
                if !name.ends_with(":kbd_backlight") && name != "kbd_backlight" { continue; }
                let path = entry.path();
                let max = number(&path, "max_brightness")?;
                if max == 0 { continue; }
                let mut value = number(&path, "brightness")?.min(max);
                if !words.is_empty() {
                    let desired = target(&words, value, max)?;
                    run("brightnessctl", &["-c", "leds", "-d", &name, "set", &desired.to_string()], deadline)?;
                    value = number(&path, "brightness")?;
                    if value != desired { return Err("keyboard brightness did not change".into()); }
                }
                result = Some(Reading::Keyboard(((100 * u64::from(value) + u64::from(max)/2) / u64::from(max)) as i32));
            }
            result.ok_or_else(|| "keyboard backlight unavailable".into())
        }
        Panel::Power => {
            let power = |args: &[&str]| run("powerprofilesctl", args, deadline);
            let desired = match words.as_slice() {
                [] => return Ok(Reading::Profile(power(&["get"])?)),
                ["power-set", name @ ("power-saver" | "balanced" | "performance")] => *name,
                ["power-cycle"] | ["power-cycle", "next" | "prev"] => {
                    let names = profiles(&power(&["list"])?);
                    next(&names, &power(&["get"])?, words.last() == Some(&"prev"))?
                }
                _ => return Err("invalid power profile arguments".into()),
            };
            power(&["set", desired])?;
            let actual = power(&["get"])?;
            if actual != desired { return Err("power profile did not change".into()); }
            Ok(Reading::Profile(actual))
        }
        Panel::Media => {
            let list = run("playerctl", &["--list-all"], deadline)?;
            let names: Vec<_> = list.lines().filter(|s| !s.is_empty()).collect();
            let mut selected = names.iter().copied().find(|s| *s == player)
                .or_else(|| names.first().copied()).ok_or("no media player available")?;
            match words.as_slice() {
                [] => (),
                ["media", dir @ ("next-player" | "previous-player")] => {
                    selected = next(&names, selected, *dir == "previous-player")?;
                }
                ["media", action @ ("previous" | "next" | "toggle" | "play" | "pause" | "stop")] => {
                    let action = if *action == "toggle" { "play-pause" } else { action };
                    run("playerctl", &["--player", selected, action], deadline)?;
                }
                _ => return Err("invalid media action".into()),
            }
            let title = run("playerctl", &["--player", selected, "metadata", "--format", "{{artist}} — {{title}}"], deadline)
                .unwrap_or_default();
            Ok(Reading::Media(selected.into(), title))
        }
    }
}

impl Shell {
    pub fn request_device(&mut self, panel: Panel, line: &str, mut client: Option<UnixStream>) {
        let probe = line.is_empty();
        let result = if self.devices.iter().any(|job| job.panel == panel && (probe || !job.probe)) {
            if probe { return; }
            Err("device busy".to_owned())
        } else {
            let player = self.status.player.clone();
            let line = line.to_owned();
            thread::Builder::new().spawn(move || execute(panel, &line, &player, run)).map_err(|e| e.to_string())
        };
        match result {
            Ok(worker) => {
                for older in self.devices.iter_mut().filter(|j| j.panel == panel) { older.stale = true; }
                self.devices.push(Job { panel, probe, stale: false, worker, client });
            }
            Err(e) => if let Some(stream) = &mut client {
                let _ = writeln!(stream, "error: {e}");
            } else if !probe { self.notify(panel.title().into(), e); },
        }
    }

    pub fn update_devices(&mut self) {
        let mut i = 0;
        while i < self.devices.len() {
            if !self.devices[i].worker.is_finished() { i += 1; continue; }
            let job = self.devices.remove(i);
            let panel = job.panel;
            let result = job.worker.join().unwrap_or_else(|_| Err("device check failed".into()));
            if let Some(mut client) = job.client {
                let _ = match &result {
                    Ok(_) => writeln!(client, "ok"),
                    Err(e) => writeln!(client, "error: {e}"),
                };
            }
            if job.stale { continue; }
            self.status.devices[panel as usize] = match result {
                Ok(Reading::Keyboard(percent)) => {
                    if !job.probe { self.show_osd(Device::Keyboard, Level { percent, muted: false }); }
                    format!("{percent}%")
                }
                Ok(Reading::Profile(name)) => {
                    if !job.probe && self.osd_enabled { self.notify(panel.title().into(), name.clone()); }
                    name
                }
                Ok(Reading::Media(name, title)) => {
                    self.status.player.clone_from(&name);
                    if title.is_empty() { name } else { format!("{name}   {title}") }
                }
                Err(e) => {
                    if panel==Panel::Media && job.probe { self.status.player.clear(); }
                    if !job.probe { self.notify(panel.title().into(), e.clone()); }
                    e
                }
            };
            if self.panel.as_deref()==Some("control-center") || self.panel.as_deref().and_then(Panel::for_panel) == Some(panel)
                || self.preferences.as_ref().and_then(|w| w.device()) == Some(panel) { self.redraw(); }
        }
    }
}

#[test]
fn cycles_only_available_profiles_and_players() {
    let names = profiles("  performance:\n    Driver: cpu\n* balanced:\n    Driver: generic");
    assert_eq!(names, ["balanced", "performance"]);
    assert_eq!(next(&names, "performance", false).unwrap(), "balanced");
    assert_eq!(next(&names, "balanced", true).unwrap(), "performance");
    assert_eq!(next(&["first", "second"], "missing", false).unwrap(), "first");
    assert!(next(&[], "", true).is_err());
}

#[test]
fn keyboard_steps_are_raw_but_set_is_percentage() {
    assert_eq!(target(&["keyboard-backlight-up"], 3, 3).unwrap(), 3);
    assert_eq!(target(&["keyboard-backlight-down"], 0, 3).unwrap(), 0);
    assert_eq!(target(&["keyboard-backlight-toggle"], 0, 3).unwrap(), 3);
    assert_eq!(target(&["keyboard-backlight-toggle"], 1, 3).unwrap(), 0);
    assert_eq!(target(&["keyboard-backlight-set","50"], 0, 3).unwrap(), 2);
    assert!(target(&["keyboard-backlight-set","101"], 0, 3).is_err());
}

#[test]
fn power_cycle_reads_back_the_selected_profile() {
    let changed = std::cell::Cell::new(false);
    let fake = |program: &str, args: &[&str], _: Instant| {
        assert_eq!(program, "powerprofilesctl");
        match args {
            ["list"] => Ok("performance:\n* balanced:".into()),
            ["get"] => Ok(if changed.get() { "performance" } else { "balanced" }.into()),
            ["set", "performance"] => { changed.set(true); Ok(String::new()) }
            _ => panic!("unexpected command {args:?}"),
        }
    };
    assert!(matches!(execute(Panel::Power, "power-cycle", "", fake), Ok(Reading::Profile(s)) if s == "performance"));
    assert!(execute(Panel::Power, "power-set balanced", "", |_,_,_| Ok("performance".into())).is_err());
    assert!(execute(Panel::Power, "power-set --help", "", |_,_,_| panic!()).is_err());
}

#[test]
fn media_uses_selected_player_and_rejects_unknown_commands() {
    let fake = |program: &str, args: &[&str], _: Instant| {
        assert_eq!(program, "playerctl");
        match args {
            ["--list-all"] => Ok("music\nvideo".into()),
            ["--player", "video", "play-pause"] => Ok(String::new()),
            ["--player", "video", "metadata", ..] => Ok("A track".into()),
            _ => panic!("unexpected command {args:?}"),
        }
    };
    assert!(matches!(execute(Panel::Media, "media next-player", "music", fake),
        Ok(Reading::Media(player, title)) if player == "video" && title == "A track"));
    assert!(execute(Panel::Media, "media toggle", "video", fake).is_ok());
    assert!(execute(Panel::Media, "media arbitrary", "", fake).is_err());
    assert!(execute(Panel::Media, "", "", |_,_,_| Err("missing playerctl".into())).is_err());
}
