use super::{
    Device, Shell, Value,
    status::{Level, Shown, Track},
};
use std::{
    fs,
    io::Write,
    os::unix::net::UnixStream,
    path::Path,
    thread,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, PartialEq)]
pub enum Panel {
    Power,
    Keyboard,
    Media,
}

impl Panel {
    pub fn for_command(name: &str) -> Option<Self> {
        match name {
            "power-cycle" | "power-set" => Some(Self::Power),
            "keyboard-backlight-up"
            | "keyboard-backlight-down"
            | "keyboard-backlight-toggle"
            | "keyboard-backlight-set" => Some(Self::Keyboard),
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
    pub panel: Panel,
    probe: bool,
    stale: bool,
    worker: thread::JoinHandle<Result<Reading>>,
    client: Option<UnixStream>,
}

enum Reading {
    Profile(String),
    Keyboard(i32),
    Media(String, Box<Track>),
}

fn run(program: &str, args: &[&str], deadline: Instant) -> Result<String> {
    let mut words = vec![program.to_owned()];
    words.extend(args.iter().map(|a| (*a).to_owned()));
    super::feed::exec(
        &words,
        None,
        deadline.saturating_duration_since(Instant::now()).as_secs(),
    )
}

/// Calls D-Bus directly via `sd-bus` and returns the raw JSON reply value.
fn bus_call(args: &[&str], deadline: Instant) -> Result<Value> {
    super::bus::busctl(
        args,
        deadline.saturating_duration_since(Instant::now()).as_secs(),
    )
}

fn next<'a>(items: &[&'a str], current: &str, previous: bool) -> Result<&'a str> {
    let count = items.len();
    if count == 0 {
        return Err("no available choices".into());
    }
    let pos = items.iter().position(|item| *item == current);
    Ok(items[if previous {
        (pos.unwrap_or(0) + count - 1) % count
    } else {
        pos.map_or(0, |i| (i + 1) % count)
    }])
}

/// The first value a D-Bus reply carries.
fn first_data(value: Value) -> Value {
    value["data"][0].clone()
}

const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const PLAYER: &str = "org.mpris.MediaPlayer2";
const TRACK: &str = "org.mpris.MediaPlayer2.Player";

/// Downloads cover art once and returns the file, pruning the oldest cached art past 50 MiB.
fn fetch_art(url: &str) -> Option<std::path::PathBuf> {
    use std::hash::{Hash, Hasher};
    let mut hash = std::hash::DefaultHasher::new();
    url.hash(&mut hash);
    let dir = super::settings::root("CACHE", ".cache").ok()?.join("art");
    let file = dir.join(format!("{:016x}", hash.finish()));
    if !file.is_file() {
        fs::create_dir_all(&dir).ok()?;
        let part = dir.join(format!("{:016x}.part", hash.finish()));
        super::feed::download(
            &[
                "--proto",
                "=http,https",
                "--max-filesize",
                "10000000",
                "-o",
                part.to_str()?,
                "--",
                url,
            ],
            10,
        )
        .ok()?;
        fs::rename(&part, &file).ok()?;
        prune_art_cache(&dir, 50 * 1024 * 1024);
    }
    Some(file)
}

fn prune_art_cache(dir: &std::path::Path, limit: u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<_> = entries
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            Some((modified, meta.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|(_, len, _)| *len).sum();
    if total <= limit {
        return;
    }
    files.sort_by_key(|(modified, ..)| *modified);
    for (_, len, path) in files {
        if total <= limit {
            break;
        }
        if fs::remove_file(path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

fn target(words: &[&str], value: u32, max: u32) -> Result<u32> {
    match words {
        ["keyboard-backlight-up"] => Ok(value.saturating_add(1).min(max)),
        ["keyboard-backlight-down"] => Ok(value.saturating_sub(1)),
        ["keyboard-backlight-toggle"] => Ok(if value == 0 { max } else { 0 }),
        ["keyboard-backlight-set", pct] => pct
            .parse::<u32>()
            .ok()
            .filter(|p| *p <= 100)
            .map(|p| ((u64::from(max) * u64::from(p) + 50) / 100) as u32)
            .ok_or_else(|| "expected a keyboard backlight percentage from 0 to 100".into()),
        _ => Err("invalid keyboard backlight arguments".into()),
    }
}

fn number(path: &Path, name: &str) -> Result<u32> {
    fs::read_to_string(path.join(name))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .ok_or_else(|| format!("could not read {name}"))
}

pub fn backlights() -> String {
    let mut names: Vec<_> = fs::read_dir("/sys/class/backlight")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    if names.is_empty() {
        "error: no backlight devices available".into()
    } else {
        names.join("\n") + "\n"
    }
}

/// Whether a player is on the list. One that runs twice adds to its name, as in `firefox.instance_1`.
fn leaves_out(ignored: &[String], player: &str) -> bool {
    let name = player.split_once('.').map_or(player, |p| p.0);
    ignored
        .iter()
        .any(|i| i.eq_ignore_ascii_case(name) || i.eq_ignore_ascii_case(player))
}

fn execute(
    panel: Panel,
    line: &str,
    player: &str,
    ignored: &[String],
    run: impl Fn(&str, &[&str], Instant) -> Result<String>,
    bus_fn: impl Fn(&[&str], Instant) -> Result<Value>,
) -> Result<Reading> {
    let deadline = Instant::now() + Duration::from_secs(4);
    let words = line.split_whitespace().collect::<Vec<_>>();
    match panel {
        Panel::Keyboard => {
            let mut result = None;
            for entry in fs::read_dir("/sys/class/leds")
                .map_err(|e| e.to_string())?
                .flatten()
            {
                let Some(name) = entry.file_name().into_string().ok() else {
                    continue;
                };
                if !name.ends_with(":kbd_backlight") && name != "kbd_backlight" {
                    continue;
                }
                let path = entry.path();
                let max = number(&path, "max_brightness")?;
                if max == 0 {
                    continue;
                }
                let mut value = number(&path, "brightness")?.min(max);
                if !words.is_empty() {
                    let desired = target(&words, value, max)?;
                    run(
                        "brightnessctl",
                        &["-c", "leds", "-d", &name, "set", &desired.to_string()],
                        deadline,
                    )?;
                    value = number(&path, "brightness")?;
                    if value != desired {
                        return Err("keyboard brightness did not change".into());
                    }
                }
                result = Some(Reading::Keyboard(
                    ((100 * u64::from(value) + u64::from(max) / 2) / u64::from(max)) as i32,
                ));
            }
            result.ok_or_else(|| "keyboard backlight unavailable".into())
        }
        Panel::Power => {
            let (name, path) = super::feed::PROFILES;
            let bus = |args: &[&str]| {
                bus_fn(
                    &[&["--json=short", "call", name, path, PROPERTIES], args].concat(),
                    deadline,
                )
            };
            let read = || -> Result<Value> { Ok(first_data(bus(&["GetAll", "s", name])?)) };
            let active = |v: &Value| {
                v["ActiveProfile"]["data"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            };
            let state = read()?;
            let names = super::feed::profile_names(&state["Profiles"]);
            let names: Vec<_> = names.iter().map(String::as_str).collect();
            let desired = match words.as_slice() {
                [] => return Ok(Reading::Profile(active(&state))),
                [
                    "power-set",
                    name @ ("power-saver" | "balanced" | "performance"),
                ] => *name,
                ["power-cycle"] | ["power-cycle", "next" | "prev"] => {
                    next(&names, &active(&state), words.last() == Some(&"prev"))?
                }
                _ => return Err("invalid power profile arguments".into()),
            };
            bus(&["Set", "ssv", name, "ActiveProfile", "s", desired])?;
            let actual = active(&read()?);
            if actual != desired {
                return Err("power profile did not change".into());
            }
            Ok(Reading::Profile(actual))
        }
        Panel::Media => {
            let bus = |args: &[&str]| {
                bus_fn(
                    &[&["--user", "--json=short", "call"], args].concat(),
                    deadline,
                )
            };
            let list = first_data(bus(&[
                "org.freedesktop.DBus",
                "/",
                "org.freedesktop.DBus",
                "ListNames",
            ])?);
            let names: Vec<_> = list
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|n| n.as_str()?.strip_prefix(PLAYER)?.strip_prefix('.'))
                .filter(|n| *n != "playerctld" && !leaves_out(ignored, n))
                .collect();
            let object = |player: &str| format!("{PLAYER}.{player}");
            let get = |player: &str, interface: &str| {
                bus(&[
                    &object(player),
                    "/org/mpris/MediaPlayer2",
                    PROPERTIES,
                    "GetAll",
                    "s",
                    interface,
                ])
                .map(first_data)
            };
            let playing =
                |n: &&str| get(n, TRACK).is_ok_and(|p| p["PlaybackStatus"]["data"] == "Playing");
            let mut selected = names
                .iter()
                .copied()
                .find(|s| *s == player)
                .or_else(|| names.iter().copied().find(playing))
                .or_else(|| names.first().copied())
                .ok_or("no media player available")?;
            let call = |args: &[&str]| {
                bus(&[
                    &[object(selected).as_str(), "/org/mpris/MediaPlayer2"],
                    args,
                ]
                .concat())
            };
            let set = |key: &str, kind: &str, value: &str| {
                call(&[PROPERTIES, "Set", "ssv", TRACK, key, kind, value])
            };
            match words.as_slice() {
                [] => (),
                ["media", dir @ ("next-player" | "previous-player")] => {
                    selected = next(&names, selected, *dir == "previous-player")?;
                }
                ["media", "select", name] => {
                    selected = names
                        .iter()
                        .copied()
                        .find(|n| n == name)
                        .ok_or("that player has closed")?
                }
                [
                    "media",
                    action @ ("previous" | "next" | "toggle" | "play" | "pause" | "stop"),
                ] => {
                    let action = match *action {
                        "previous" => "Previous",
                        "next" => "Next",
                        "toggle" => "PlayPause",
                        "play" => "Play",
                        "pause" => "Pause",
                        _ => "Stop",
                    };
                    call(&[TRACK, action])?;
                }
                ["media", "repeat"] => {
                    let now = get(selected, TRACK)?;
                    let state = match now["LoopStatus"]["data"].as_str() {
                        Some("None") => "Playlist",
                        Some("Playlist") => "Track",
                        _ => "None",
                    };
                    set("LoopStatus", "s", state)?;
                }
                ["media", "shuffle"] => {
                    set(
                        "Shuffle",
                        "b",
                        if get(selected, TRACK)?["Shuffle"]["data"] == true {
                            "false"
                        } else {
                            "true"
                        },
                    )?;
                }
                ["media", "seek", seconds] => {
                    let at = seconds
                        .parse::<f64>()
                        .ok()
                        .filter(|n| n.is_finite() && *n >= 0.)
                        .ok_or("expected a position in seconds")?;
                    let id = Track::parse(&get(selected, TRACK)?).id;
                    call(&[
                        TRACK,
                        "SetPosition",
                        "ox",
                        &id,
                        &((at * 1e6) as i64).to_string(),
                    ])?;
                }
                _ => return Err("invalid media action".into()),
            }
            let mut track = Track::parse(&get(selected, TRACK).unwrap_or_default());
            if !track.url.is_empty() {
                track.art = fetch_art(&track.url);
            }
            track.player = get(selected, PLAYER)
                .ok()
                .and_then(|p| p["Identity"]["data"].as_str().map(Into::into))
                .unwrap_or_else(|| selected.into());
            track.players = names.iter().map(|n| (*n).into()).collect();
            Ok(Reading::Media(selected.into(), Box::new(track)))
        }
    }
}

impl Shell {
    pub fn request_device(&mut self, panel: Panel, line: &str, mut client: Option<UnixStream>) {
        let probe = line.is_empty();
        let result = if self
            .devices
            .iter()
            .any(|job| job.panel == panel && (probe || !job.probe))
        {
            if probe {
                return;
            }
            Err("device busy".to_owned())
        } else {
            let player = self.status.player.clone();
            let ignored = self.settings.ignored_players.clone();
            let line = line.to_owned();
            thread::Builder::new()
                .spawn(move || execute(panel, &line, &player, &ignored, run, bus_call))
                .map_err(|e| e.to_string())
        };
        match result {
            Ok(worker) => {
                for older in self.devices.iter_mut().filter(|j| j.panel == panel) {
                    older.stale = true;
                }
                self.devices.push(Job {
                    panel,
                    probe,
                    stale: false,
                    worker,
                    client,
                });
            }
            Err(e) => {
                if let Some(stream) = &mut client {
                    let _ = writeln!(stream, "error: {e}");
                } else if !probe {
                    self.notify(panel.title().into(), e);
                }
            }
        }
    }

    pub fn update_devices(&mut self) {
        let mut i = 0;
        while i < self.devices.len() {
            if !self.devices[i].worker.is_finished() {
                i += 1;
                continue;
            }
            let job = self.devices.remove(i);
            let panel = job.panel;
            let result = job
                .worker
                .join()
                .unwrap_or_else(|_| Err("device check failed".into()));
            if let Some(mut client) = job.client {
                let _ = match &result {
                    Ok(_) => writeln!(client, "ok"),
                    Err(e) => writeln!(client, "error: {e}"),
                };
            }
            if job.stale {
                continue;
            }
            self.status.devices[panel as usize] = match result {
                Ok(Reading::Keyboard(percent)) => {
                    if !job.probe {
                        self.show_osd(Shown::Level(
                            Device::Keyboard,
                            Level {
                                percent,
                                muted: false,
                            },
                        ));
                    }
                    format!("{percent}%")
                }
                Ok(Reading::Profile(name)) => {
                    self.status.profile = Some(name.clone());
                    name
                }
                Ok(Reading::Media(name, track)) => {
                    let track = *track;
                    self.status.player.clone_from(&name);
                    let title = track.label(false, true);
                    if self.status.media.replace(track.clone()).as_ref() != Some(&track) {
                        self.refresh_status();
                    }
                    if title.is_empty() {
                        name
                    } else {
                        format!("{name}   {title}")
                    }
                }
                Err(e) => {
                    if panel == Panel::Media && job.probe {
                        self.status.player.clear();
                        if self.status.media.take().is_some() {
                            self.refresh_status();
                        }
                    }
                    if !job.probe {
                        self.notify(panel.title().into(), e.clone());
                    }
                    e
                }
            };
            if self.panel.as_deref() == Some("control-center")
                || self.panel.as_deref().and_then(Panel::for_panel) == Some(panel)
            {
                self.redraw();
            }
        }
    }
}

#[test]
fn cycles_only_available_profiles_and_players() {
    let names = super::feed::profile_names(
        &serde_json::json!({"data":[{"Profile":{"data":"balanced"}},{"Profile":{"data":"performance"}}]}),
    );
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    assert_eq!(next(&names, "performance", false).unwrap(), "balanced");
    assert_eq!(next(&names, "balanced", true).unwrap(), "performance");
    assert_eq!(
        next(&["first", "second"], "missing", false).unwrap(),
        "first"
    );
    assert!(next(&[], "", true).is_err());
}

#[test]
fn keyboard_steps_are_raw_but_set_is_percentage() {
    assert_eq!(target(&["keyboard-backlight-up"], 3, 3).unwrap(), 3);
    assert_eq!(target(&["keyboard-backlight-down"], 0, 3).unwrap(), 0);
    assert_eq!(target(&["keyboard-backlight-toggle"], 0, 3).unwrap(), 3);
    assert_eq!(target(&["keyboard-backlight-toggle"], 1, 3).unwrap(), 0);
    assert_eq!(target(&["keyboard-backlight-set", "50"], 0, 3).unwrap(), 2);
    assert!(target(&["keyboard-backlight-set", "101"], 0, 3).is_err());
}

#[test]
fn power_cycle_reads_back_the_selected_profile() {
    let changed = std::cell::Cell::new(false);
    let fake_run = |_: &str, _: &[&str], _: Instant| Ok(String::new());
    let fake = |args: &[&str], _: Instant| match args[5..] {
        ["GetAll", ..] => Ok(serde_json::json!({"data":[{"ActiveProfile":{"data": if changed.get() { "performance" } else { "balanced" }},
            "Profiles":{"data":[{"Profile":{"data":"balanced"}},{"Profile":{"data":"performance"}}]}}]})),
        ["Set", .., "performance"] => {
            changed.set(true);
            Ok(Value::Null)
        }
        ["Set", ..] => Ok(Value::Null),
        _ => panic!("unexpected command {args:?}"),
    };
    assert!(
        matches!(execute(Panel::Power, "", "", &[], fake_run, fake), Ok(Reading::Profile(s)) if s == "balanced")
    );
    assert!(
        matches!(execute(Panel::Power, "power-cycle", "", &[], fake_run, fake), Ok(Reading::Profile(s)) if s == "performance")
    );
    assert!(execute(Panel::Power, "power-set balanced", "", &[], fake_run, fake).is_err());
    assert!(execute(Panel::Power, "power-set --help", "", &[], fake_run, fake).is_err());
}

#[test]
fn media_uses_selected_player_and_rejects_unknown_commands() {
    let calls = std::cell::RefCell::new(vec![]);
    let fake_run = |_: &str, _: &[&str], _: Instant| Ok(String::new());
    let fake = |args: &[&str], _: Instant| {
        assert_eq!(args[0], "--user");
        Ok(match args[3..] {
            ["org.freedesktop.DBus", ..] => serde_json::json!({"data":[[":1.4","org.mpris.MediaPlayer2.music","org.mpris.MediaPlayer2.video"]]}),
            [_, _, PROPERTIES, "GetAll", "s", PLAYER] => serde_json::json!({"data":[{"Identity":{"data":"Video"}}]}),
            [name, _, PROPERTIES, "GetAll", ..] => serde_json::json!({"data":[{"PlaybackStatus":{"data": if name.ends_with("video") { "Playing" } else { "Paused" }},
                "LoopStatus":{"data":"None"},"Metadata":{"data":{"xesam:title":{"data":"A track"},"mpris:trackid":{"data":"/t/1"}}}}]}),
            ref other => {
                calls.borrow_mut().push(other[2..].join(" "));
                Value::Null
            }
        })
    };
    let run = |line: &str, player: &str| execute(Panel::Media, line, player, &[], fake_run, fake);
    assert!(
        matches!(run("media next-player", "music"), Ok(Reading::Media(player, t)) if player == "video" && t.playing && t.title == "A track" && t.player == "Video")
    );
    // Whatever is playing wins until a player is chosen.
    assert!(
        matches!(run("", ""), Ok(Reading::Media(player, t)) if player == "video" && t.players.len() == 2)
    );
    // One on the list is as good as closed, also when it plays.
    let list = ["Video".to_string()];
    assert!(
        matches!(execute(Panel::Media, "", "video", &list, fake_run, fake), Ok(Reading::Media(player, t)) if player == "music" && t.players.len() == 1)
    );
    assert!(leaves_out(&["firefox".into()], "firefox.instance_1_23"));
    assert!(!leaves_out(&["fire".into()], "firefox"));
    for line in ["media toggle", "media repeat", "media seek 2.5"] {
        assert!(run(line, "video").is_ok());
    }
    assert_eq!(
        *calls.borrow(),
        [
            format!("{TRACK} PlayPause"),
            format!("{PROPERTIES} Set ssv {TRACK} LoopStatus s Playlist"),
            format!("{TRACK} SetPosition ox /t/1 2500000")
        ]
    );
    for line in ["media arbitrary", "media seek -1", "media select nobody"] {
        assert!(run(line, "").is_err());
    }
    assert!(
        execute(
            Panel::Media,
            "",
            "",
            &[],
            fake_run,
            |_, _| Err("no bus".into())
        )
        .is_err()
    );
}
