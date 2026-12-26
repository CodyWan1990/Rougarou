//! What Control Center shows about the system, read by background threads from its own tools.
use super::{settings::Settings, style};
use serde_json::Value;
use std::{
    io::Write,
    process::{Command, Stdio},
    sync::mpsc,
    time::Instant,
};

pub type Args = Vec<String>;
type Result<T> = std::result::Result<T, String>;

pub fn args(words: &[&str]) -> Args {
    words.iter().map(|w| (*w).to_owned()).collect()
}

/// Runs a program to its end, for at most `seconds`, and returns what it printed.
pub fn exec(args: &[String], input: Option<&str>, seconds: u64) -> Result<String> {
    let name = args.first().ok_or("nothing to run")?;
    if name == "busctl" {
        let words: Vec<_> = args[1..].iter().map(String::as_str).collect();
        return super::bus::busctl(&words, seconds).map(|reply| reply.to_string());
    }
    let mut child = Command::new("timeout")
        .arg(seconds.max(1).to_string())
        .args(args)
        .env("LC_ALL", "C.UTF-8")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{name}: {e}"))?;
    if let (Some(text), Some(mut pipe)) = (input, child.stdin.take()) {
        let _ = pipe.write_all(text.as_bytes());
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("{name}: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_owned());
    }
    let error = String::from_utf8_lossy(&out.stderr);
    Err(
        match (
            out.status.code(),
            error.lines().rfind(|l| !l.trim().is_empty()),
        ) {
            (Some(124), _) => format!("{name} timed out"),
            (_, Some(line)) => line.trim().chars().take(200).collect(),
            _ => format!("{name} failed"),
        },
    )
}

/// Set by the Offline Mode setting. Nothing here goes online while it is.
pub static OFFLINE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Runs curl, over HTTPS unless the words say otherwise.
pub fn download(words: &[&str], seconds: u64) -> Result<String> {
    if OFFLINE.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("Offline Mode is on".into());
    }
    exec(
        &args(&[&["curl", "-sSfL", "--proto", "=https"], words].concat()),
        None,
        seconds,
    )
}

fn run(words: &[&str]) -> Result<String> {
    exec(&args(words), None, 8)
}

fn json(words: &[&str]) -> Option<Value> {
    if words.first() == Some(&"busctl") {
        return super::bus::busctl(&words[1..], 8).ok();
    }
    serde_json::from_str(&run(words).ok()?).ok()
}

/// Every property of a D-Bus object's interface on the system bus.
fn properties(name: &str, path: &str, interface: &str) -> Option<Value> {
    json(&[
        "busctl",
        "--json=short",
        "call",
        name,
        path,
        "org.freedesktop.DBus.Properties",
        "GetAll",
        "s",
        interface,
    ])
    .map(|v| v["data"][0].clone())
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Audio,
    Network,
    Bluetooth,
    Power,
    Weather,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Node {
    pub id: u64,
    pub name: String,
    pub label: String,
    pub detail: String,
    pub icon: String,
    pub percent: f64,
    pub muted: bool,
    pub target: u64,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Audio {
    pub ok: bool,
    pub outputs: Vec<Node>,
    pub inputs: Vec<Node>,
    pub streams: Vec<Node>,
    pub chosen: [String; 2],
}

impl Audio {
    pub fn current(&self, input: bool) -> Option<&Node> {
        let list = if input { &self.inputs } else { &self.outputs };
        list.iter()
            .find(|n| n.name == self.chosen[usize::from(input)])
    }

    fn parse(list: &Value, info: &Value) -> Self {
        let node = |v: &Value| {
            let volumes: Vec<f64> = v["volume"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(_, c)| {
                    c["value_percent"]
                        .as_str()?
                        .trim_end_matches('%')
                        .parse()
                        .ok()
                })
                .collect();
            let text = |key: &str| v["properties"][key].as_str().unwrap_or_default().to_owned();
            Node {
                id: v["index"].as_u64().unwrap_or(0),
                name: v["name"].as_str().unwrap_or_default().into(),
                label: v["description"]
                    .as_str()
                    .map_or_else(|| text("application.name"), Into::into),
                detail: text("media.name"),
                icon: [
                    text("application.icon_name"),
                    text("application.process.binary"),
                ]
                .into_iter()
                .find(|s| !s.is_empty())
                .unwrap_or_default(),
                percent: volumes.iter().copied().fold(0., f64::max),
                muted: v["mute"] == true,
                target: v["sink"].as_u64().unwrap_or(0),
            }
        };
        let all = |key: &str| list[key].as_array().into_iter().flatten().map(node);
        let name = |key: &str| info[key].as_str().unwrap_or_default().to_owned();
        Self {
            ok: true,
            outputs: all("sinks").collect(),
            streams: all("sink_inputs").collect(),
            // What a speaker plays is listed as a source too.
            inputs: all("sources")
                .filter(|n| !n.name.ends_with(".monitor"))
                .collect(),
            chosen: [name("default_sink_name"), name("default_source_name")],
        }
    }

    fn read() -> Self {
        match (
            json(&["pactl", "-f", "json", "list"]),
            json(&["pactl", "-f", "json", "info"]),
        ) {
            (Some(list), Some(info)) => Self::parse(&list, &info),
            _ => Self::default(),
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Ap {
    pub ssid: String,
    pub signal: u8,
    pub secure: bool,
    pub enterprise: bool,
    pub active: bool,
    pub saved: Option<String>,
    pub mhz: u32,
}

/// Why a radio cannot be switched on, and what to do about it.
pub type Trouble = (&'static str, &'static str);

const FIRMWARE: &str = "Install the firmware package for it, then restart.";

/// `seen` is whether the kernel knows of a Wi-Fi card, also one whose driver did not start.
fn wifi_trouble(manager: Option<&Value>, seen: bool) -> Option<Trouble> {
    let Some(manager) = manager else {
        return Some(("NetworkManager is not running", "Install or start it."));
    };
    // Not every version tells: 1 is that there is an adapter.
    let absent = manager["RadioFlags"]["data"]
        .as_u64()
        .is_some_and(|f| f & 1 == 0);
    if absent && seen {
        Some(("The Wi-Fi adapter did not start", FIRMWARE))
    } else if absent {
        Some((
            "No Wi-Fi adapter found",
            "If you have one, its driver or firmware may be missing.",
        ))
    } else if manager["WirelessHardwareEnabled"]["data"] == false {
        Some((
            "Wi-Fi is switched off by the hardware",
            "Use its switch or key, or look in the BIOS.",
        ))
    } else {
        None
    }
}

/// `seen` is whether the kernel has an adapter; `blocked` is by software and by hardware.
fn bluetooth_trouble(b: &Bluetooth, seen: bool, blocked: [bool; 2]) -> Option<Trouble> {
    match () {
        _ if !b.ok => Some((
            "The Bluetooth service is not running",
            "Install or start bluez.",
        )),
        _ if b.adapter.is_empty() && seen => {
            Some(("The Bluetooth adapter did not start", FIRMWARE))
        }
        _ if b.adapter.is_empty() => Some((
            "No Bluetooth adapter found",
            "If you have one, its driver or firmware may be missing.",
        )),
        _ if blocked[1] => Some((
            "Bluetooth is switched off by the hardware",
            "Use its switch or key, or look in the BIOS.",
        )),
        _ if blocked[0] => Some((
            "Bluetooth is blocked",
            "Run “rfkill unblock bluetooth” in a terminal.",
        )),
        _ => None,
    }
}

fn entries(path: &str) -> impl Iterator<Item = std::path::PathBuf> {
    std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Network {
    pub trouble: Option<Trouble>,
    pub ok: bool,
    pub wifi: bool,
    pub title: String,
    pub detail: String,
    /// The connection to close, or the wired device to bring back up.
    pub active: Option<String>,
    pub idle: Option<String>,
    pub aps: Vec<Ap>,
    pub vpns: Vec<(String, String, bool)>,
    pub modem: Option<Modem>,
}

/// A modem for mobile data.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Modem {
    pub device: String,
    pub on: bool,
    /// There is a profile to connect with.
    pub saved: bool,
    pub operator: String,
    pub signal: Option<i64>,
    /// ModemManager's number for what it is doing.
    pub state: i64,
}

impl Modem {
    pub fn detail(&self) -> String {
        let state = match self.state {
            -1 => "The SIM card is missing or not accepted",
            2 => "The SIM card is locked",
            7 => "Searching…",
            9 | 10 => "Connecting…",
            _ if self.on => "Connected",
            _ => "Not connected",
        };
        let signal = self.signal.map(|s| format!("{s}%")).unwrap_or_default();
        [state, &self.operator, &signal]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("  •  ")
    }

    /// Adds what ModemManager knows. The first modem is as many as this follows.
    fn asked(mut self, objects: &Value) -> Self {
        const MODEM: &str = "org.freedesktop.ModemManager1.Modem";
        let modem = objects
            .as_object()
            .and_then(|all| all.values().find(|o| !o[MODEM].is_null()));
        if let Some(modem) = modem {
            self.state = modem[MODEM]["State"]["data"].as_i64().unwrap_or(0);
            self.signal = modem[MODEM]["SignalQuality"]["data"][0].as_i64();
            let gsm = &modem["org.freedesktop.ModemManager1.Modem.Modem3gpp"];
            self.operator = gsm["OperatorName"]["data"]
                .as_str()
                .unwrap_or_default()
                .into();
        }
        self
    }
}

/// Splits a line of `nmcli --terse`, where `\` protects a separator.
fn fields(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            ':' => out.push(String::new()),
            '\\' => out.last_mut().unwrap().extend(chars.next()),
            _ => out.last_mut().unwrap().push(c),
        }
    }
    out
}

impl Network {
    /// Why Wi-Fi cannot be switched on.
    pub fn trouble() -> Option<Trouble> {
        let manager = "org.freedesktop.NetworkManager";
        // shortcut: finds PCI cards only, USB ones get the more general advice
        let seen = entries("/sys/bus/pci/devices").any(|card| {
            std::fs::read_to_string(card.join("class")).is_ok_and(|c| c.starts_with("0x0280"))
        });
        wifi_trouble(
            properties(manager, "/org/freedesktop/NetworkManager", manager).as_ref(),
            seen,
        )
    }

    pub fn wired(&self) -> bool {
        self.active.is_some()
            && !self.aps.iter().any(|a| a.active)
            && !self.modem.as_ref().is_some_and(|m| m.on)
    }

    /// The name to show for it: a cable has only that of its device.
    pub fn label(&self) -> &str {
        if self.wired() { "Wired" } else { &self.title }
    }

    /// Whether Wi-Fi is on, after switching it if asked to.
    pub fn radio(set: Option<bool>) -> Result<bool> {
        const MANAGER: &str = "org.freedesktop.NetworkManager";
        const PATH: &str = "/org/freedesktop/NetworkManager";
        if let Some(on) = set {
            let on = if on { "true" } else { "false" };
            let words = [MANAGER, PATH, MANAGER, "WirelessEnabled", "b", on];
            run(&[&["busctl", "set-property"][..], &words].concat())?;
        }
        properties(MANAGER, PATH, MANAGER)
            .and_then(|p| p["WirelessEnabled"]["data"].as_bool())
            .ok_or_else(|| "NetworkManager is not running".into())
    }

    fn parse(
        devices: &str,
        connections: &str,
        aps: &str,
        wifi: bool,
        ip: impl Fn(&str) -> String,
    ) -> Self {
        let rows = |text: &str, n: usize| {
            text.lines()
                .map(fields)
                .filter(|f| f.len() >= n)
                .collect::<Vec<_>>()
        };
        let saved = rows(connections, 4);
        let mut list: Vec<Ap> = vec![];
        for f in rows(aps, 5) {
            if f[1].is_empty() {
                continue;
            }
            let ap = Ap {
                active: f[0] == "*",
                signal: f[2].parse().unwrap_or(0),
                secure: !f[3].is_empty() && f[3] != "--",
                enterprise: f[3].contains("802.1X"),
                mhz: f[4]
                    .split(' ')
                    .next()
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(0),
                // shortcut: matches saved networks by name, which NetworkManager sets to the SSID; read each profile's SSID if renamed ones matter
                saved: saved
                    .iter()
                    .find(|s| s[2] == "802-11-wireless" && s[0] == f[1])
                    .map(|s| s[1].clone()),
                ssid: f[1].clone(),
            };
            match list.iter_mut().find(|a| a.ssid == ap.ssid) {
                Some(old) if ap.active || !old.active && ap.signal > old.signal => *old = ap,
                Some(_) => (),
                None => list.push(ap),
            }
        }
        list.sort_by_key(|a| (!a.active, std::cmp::Reverse(a.signal)));
        let devices = rows(devices, 5);
        let real = |f: &&Vec<String>| matches!(f[1].as_str(), "ethernet" | "wifi" | "gsm");
        let mut out = Self {
            ok: true,
            wifi,
            vpns: saved
                .iter()
                .filter(|s| matches!(s[2].as_str(), "vpn" | "wireguard"))
                .map(|s| (s[0].clone(), s[1].clone(), s[3] == "yes"))
                .collect(),
            idle: devices
                .iter()
                .find(|f| f[1] == "ethernet" && f[2] == "disconnected")
                .map(|f| f[0].clone()),
            modem: devices.iter().find(|f| f[1] == "gsm").map(|f| Modem {
                device: f[0].clone(),
                on: f[2].starts_with("connected"),
                saved: saved.iter().any(|s| s[2] == "gsm"),
                ..Modem::default()
            }),
            ..Self::default()
        };
        if let Some(f) = devices
            .iter()
            .filter(real)
            .find(|f| f[2].starts_with("connected"))
        {
            let mut detail = vec![ip(&f[0])];
            out.title.clone_from(&f[0]);
            if f[1] != "ethernet" {
                out.title.clone_from(&f[3]);
            }
            if let Some(ap) = list.iter().find(|a| a.active && f[1] == "wifi") {
                out.title.clone_from(&ap.ssid);
                detail.push(format!("{}%", ap.signal));
                detail.push(
                    match ap.mhz {
                        2400..=2500 => "2.4 GHz",
                        4900..=5924 => "5 GHz",
                        5925..=7125 => "6 GHz",
                        _ => "",
                    }
                    .into(),
                );
            }
            detail.retain(|s| !s.is_empty());
            out.detail = detail.join("  •  ");
            out.active = Some(f[4].clone());
        } else {
            out.title = "Not connected".into();
            out.detail = if wifi { "Wi-Fi is on" } else { "Wi-Fi is off" }.into();
        }
        out.aps = list;
        out
    }

    fn read() -> Self {
        let Ok(devices) = run(&[
            "nmcli",
            "-t",
            "-f",
            "DEVICE,TYPE,STATE,CONNECTION,CON-UUID",
            "device",
        ]) else {
            return Self::default();
        };
        let connections = run(&[
            "nmcli",
            "-t",
            "-f",
            "NAME,UUID,TYPE,ACTIVE",
            "connection",
            "show",
        ])
        .unwrap_or_default();
        let aps = run(&[
            "nmcli",
            "-t",
            "-f",
            "IN-USE,SSID,SIGNAL,SECURITY,FREQ",
            "device",
            "wifi",
            "list",
            "--rescan",
            "no",
        ])
        .unwrap_or_default();
        let wifi = Self::radio(None).unwrap_or(false);
        let mut out = Self::parse(&devices, &connections, &aps, wifi, |device| {
            let text =
                run(&["nmcli", "-g", "IP4.ADDRESS", "device", "show", device]).unwrap_or_default();
            text.split(['/', ' ', '|'])
                .next()
                .unwrap_or_default()
                .to_owned()
        });
        out.modem = out.modem.map(|modem| {
            let objects = json(&[
                "busctl",
                "--json=short",
                "call",
                "org.freedesktop.ModemManager1",
                "/org/freedesktop/ModemManager1",
                "org.freedesktop.DBus.ObjectManager",
                "GetManagedObjects",
            ]);
            modem.asked(&objects.map_or(Value::Null, |v| v["data"][0].clone()))
        });
        out.trouble = Self::trouble();
        out
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Device {
    pub path: String,
    pub name: String,
    pub address: String,
    pub icon: String,
    pub paired: bool,
    pub connected: bool,
    pub trusted: bool,
    pub battery: Option<i64>,
    pub signal: Option<i64>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Bluetooth {
    pub trouble: Option<Trouble>,
    pub ok: bool,
    pub adapter: String,
    pub powered: bool,
    pub visible: bool,
    pub scanning: bool,
    pub devices: Vec<Device>,
}

impl Bluetooth {
    /// Why it cannot be switched on.
    pub fn trouble() -> Option<Trouble> {
        Self::read().trouble
    }

    /// Whether the first adapter is on, after switching it if asked to.
    pub fn radio(set: Option<bool>) -> Result<bool> {
        let now = Self::read();
        if now.adapter.is_empty() {
            return Err("no adapter".into());
        }
        let Some(on) = set else {
            return Ok(now.powered);
        };
        run(&[
            "busctl",
            "set-property",
            "org.bluez",
            &now.adapter,
            "org.bluez.Adapter1",
            "Powered",
            "b",
            if on { "true" } else { "false" },
        ])?;
        Ok(Self::read().powered)
    }

    fn parse(objects: &Value) -> Self {
        let mut out = Self {
            ok: true,
            ..Self::default()
        };
        for (path, interfaces) in objects.as_object().into_iter().flatten() {
            let get = |interface: &str, key: &str| interfaces[interface][key]["data"].clone();
            let on = |interface: &str, key: &str| get(interface, key) == true;
            if out.adapter.is_empty() && interfaces.get("org.bluez.Adapter1").is_some() {
                let on = |key| on("org.bluez.Adapter1", key);
                (out.adapter, out.powered, out.visible, out.scanning) = (
                    path.clone(),
                    on("Powered"),
                    on("Discoverable"),
                    on("Discovering"),
                );
            }
            if interfaces.get("org.bluez.Device1").is_none() {
                continue;
            }
            let text = |key: &str| {
                get("org.bluez.Device1", key)
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            };
            let on = |key| on("org.bluez.Device1", key);
            out.devices.push(Device {
                path: path.clone(),
                name: text("Alias"),
                address: text("Address"),
                icon: text("Icon"),
                paired: on("Paired"),
                connected: on("Connected"),
                trusted: on("Trusted"),
                battery: get("org.bluez.Battery1", "Percentage").as_i64(),
                signal: get("org.bluez.Device1", "RSSI")
                    .as_i64()
                    .map(|rssi| ((rssi + 100) * 100 / 60).clamp(0, 100)),
            });
        }
        out.devices.sort_by_key(|d| {
            (
                !d.connected,
                !d.paired,
                std::cmp::Reverse(d.signal),
                d.name.to_lowercase(),
            )
        });
        out
    }

    fn read() -> Self {
        let mut out = json(&[
            "busctl",
            "--json=short",
            "call",
            "org.bluez",
            "/",
            "org.freedesktop.DBus.ObjectManager",
            "GetManagedObjects",
        ])
        .map(|v| Self::parse(&v["data"][0]))
        .unwrap_or_default();
        let seen = entries("/sys/class/bluetooth").next().is_some();
        let own = out.adapter.rsplit('/').next().unwrap_or_default();
        let blocked = ["soft", "hard"].map(|by| {
            entries(&format!("/sys/class/bluetooth/{own}"))
                .filter(|p| p.to_string_lossy().contains("/rfkill"))
                .any(|p| std::fs::read_to_string(p.join(by)).is_ok_and(|n| n.trim() == "1"))
        });
        out.trouble = bluetooth_trouble(&out, seen, blocked);
        out
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Battery {
    pub path: String,
    pub name: String,
    pub kind: u64,
    pub percent: f64,
    pub state: u64,
    pub left: i64,
    pub watts: f64,
    pub health: f64,
    pub limit: Option<bool>,
    pub ends: [i64; 2],
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Power {
    pub batteries: Vec<Battery>,
    pub devices: Vec<Battery>,
    pub profiles: Vec<String>,
    pub profile: String,
    pub degraded: String,
}

impl Power {
    fn read() -> Self {
        let mut out = Self::default();
        let upower = "org.freedesktop.UPower";
        let list = json(&[
            "busctl",
            "--json=short",
            "call",
            upower,
            "/org/freedesktop/UPower",
            upower,
            "EnumerateDevices",
        ])
        .unwrap_or_default();
        for path in list["data"][0]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            let Some(p) = properties(upower, path, "org.freedesktop.UPower.Device") else {
                continue;
            };
            let get = |key: &str| &p[key]["data"];
            let number = |key: &str| get(key).as_f64().unwrap_or(0.);
            let kind = get("Type").as_u64().unwrap_or(0);
            // 1 is a power adapter.
            if kind <= 1 || get("IsPresent") == false {
                continue;
            }
            let state = get("State").as_u64().unwrap_or(0);
            let battery = Battery {
                path: path.into(),
                name: get("Model").as_str().unwrap_or_default().into(),
                kind,
                percent: number("Percentage"),
                state,
                left: get(if state == 1 {
                    "TimeToFull"
                } else {
                    "TimeToEmpty"
                })
                .as_i64()
                .unwrap_or(0),
                watts: number("EnergyRate"),
                health: number("Capacity"),
                limit: (get("ChargeThresholdSupported") == true)
                    .then(|| get("ChargeThresholdEnabled") == true),
                ends: ["ChargeStartThreshold", "ChargeEndThreshold"]
                    .map(|key| get(key).as_i64().unwrap_or(0)),
            };
            if get("PowerSupply") == true && kind == 2 {
                out.batteries.push(battery)
            } else {
                out.devices.push(battery)
            }
        }
        if let Some(p) = properties(PROFILES.0, PROFILES.1, PROFILES.0) {
            out.profile = p["ActiveProfile"]["data"]
                .as_str()
                .unwrap_or_default()
                .into();
            out.degraded = p["PerformanceDegraded"]["data"]
                .as_str()
                .unwrap_or_default()
                .into();
            out.profiles = profile_names(&p["Profiles"]);
        }
        out
    }
}

/// Where power-profiles-daemon and tuned-ppd both answer.
pub const PROFILES: (&str, &str) = (
    "org.freedesktop.UPower.PowerProfiles",
    "/org/freedesktop/UPower/PowerProfiles",
);

pub fn profile_names(profiles: &Value) -> Vec<String> {
    profiles["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["Profile"]["data"].as_str().map(Into::into))
        .collect()
}

/// An Open-Meteo forecast and the place it is for.
#[derive(Debug, Clone, PartialEq)]
pub struct Weather {
    pub place: String,
    pub doc: Value,
}

impl Weather {
    fn get(url: &str, query: &[String]) -> Result<Value> {
        let mut words = vec!["--max-filesize", "2000000", "-G", url];
        for pair in query {
            words.extend(["--data-urlencode", pair]);
        }
        serde_json::from_str(&download(&words, 20)?)
            .map_err(|_| "Could not parse weather response".into())
    }

    fn read((auto, address, point): (bool, String, Option<(f64, f64)>)) -> Result<Self> {
        let (place, lat, lon) = if auto {
            let v = Self::get("https://ipapi.co/json/", &[])?;
            (
                v["city"].as_str().unwrap_or("Current location").to_owned(),
                v["latitude"].as_f64(),
                v["longitude"].as_f64(),
            )
        } else if !address.is_empty() {
            let mut parts = address.split(',').map(str::trim);
            let v = Self::get(
                "https://geocoding-api.open-meteo.com/v1/search",
                &[
                    format!("name={}", parts.next().unwrap_or_default()),
                    "count=10".into(),
                ],
            )?;
            let found = v["results"]
                .as_array()
                .filter(|r| !r.is_empty())
                .ok_or("Address lookup failed")?;
            // The rest of the address picks between places of the same name.
            let rest: Vec<_> = parts.collect();
            let fits = |r: &&Value| {
                rest.iter().any(|part| {
                    ["admin1", "country", "country_code"]
                        .iter()
                        .any(|k| r[*k].as_str().is_some_and(|s| s.eq_ignore_ascii_case(part)))
                })
            };
            let r = found.iter().find(fits).unwrap_or(&found[0]);
            (
                r["name"].as_str().unwrap_or(&address).to_owned(),
                r["latitude"].as_f64(),
                r["longitude"].as_f64(),
            )
        } else {
            (
                point.map_or_else(String::new, |(a, b)| format!("{a:.4}, {b:.4}")),
                point.map(|p| p.0),
                point.map(|p| p.1),
            )
        };
        let (lat, lon) = lat.zip(lon).ok_or("Location unavailable")?;
        let doc = Self::get("https://api.open-meteo.com/v1/forecast", &[
            format!("latitude={lat:.4}"), format!("longitude={lon:.4}"),
            "current=temperature_2m,apparent_temperature,wind_speed_10m,wind_direction_10m,weather_code,is_day,uv_index".into(),
            "hourly=temperature_2m,precipitation_probability,weather_code,is_day".into(),
            "daily=temperature_2m_max,temperature_2m_min,weather_code,sunrise,sunset".into(),
            "forecast_days=7".into(), "forecast_hours=8".into(), "timezone=auto".into(),
        ])?;
        if doc["current"]["temperature_2m"].is_number() {
            Ok(Self { place, doc })
        } else {
            Err("Could not parse weather response".into())
        }
    }

    pub fn glyph(code: i64, day: bool) -> &'static str {
        match code {
            0 => {
                if day {
                    "weather-sun"
                } else {
                    "weather-moon"
                }
            }
            1 | 2 => {
                if day {
                    "weather-cloud-sun"
                } else {
                    "weather-moon-stars"
                }
            }
            45..=48 => "weather-cloud-haze",
            51..=67 | 80..=82 => "weather-cloud-rain",
            71..=77 | 85..=86 => "weather-cloud-snow",
            95..=99 => "weather-cloud-lightning",
            _ => "weather-cloud",
        }
    }

    pub fn describe(code: i64, short: bool) -> &'static str {
        let (long, brief) = match code {
            0 => ("Clear sky", "Clear"),
            1 => ("Mainly clear", "Mostly clear"),
            2 => ("Partly cloudy", "Cloudy"),
            3 => ("Overcast", "Overcast"),
            45 | 48 => ("Fog", "Fog"),
            51..=67 => ("Drizzle", "Drizzle"),
            71..=77 => ("Snow", "Snow"),
            80..=82 => ("Rain showers", "Showers"),
            85..=86 => ("Snow showers", "Snow showers"),
            95..=99 => ("Thunderstorm", "Storm"),
            _ => ("Unknown", "Weather"),
        };
        if short { brief } else { long }
    }

    /// A Celsius reading in the configured unit, without the unit.
    pub fn degrees(value: &Value, settings: &Settings) -> Option<i64> {
        let c = value.as_f64()?;
        Some(if imperial(settings) { c * 1.8 + 32. } else { c }.round() as i64)
    }

    pub fn now(&self, settings: &Settings) -> (&'static str, String) {
        let now = &self.doc["current"];
        let degrees = Self::degrees(&now["temperature_2m"], settings)
            .map_or_else(|| "--".into(), |n| n.to_string());
        (
            Self::glyph(
                now["weather_code"].as_i64().unwrap_or(-1),
                now["is_day"] != 0,
            ),
            format!("{degrees}{}", unit(settings)),
        )
    }
}

pub fn imperial(settings: &Settings) -> bool {
    settings.weather.unit == "imperial"
}
pub fn unit(settings: &Settings) -> &'static str {
    if imperial(settings) { "°F" } else { "°C" }
}
pub fn located(s: &Settings) -> bool {
    s.auto_locate || !s.address.is_empty() || s.coordinates.iter().all(Option::is_some)
}

pub enum Update {
    Audio(Audio),
    Network(Network),
    Bluetooth(Bluetooth),
    Power(Power),
    Weather(Result<Weather>),
    Failed(String),
    Done,
}

pub struct Feed {
    tx: mpsc::Sender<Update>,
    rx: mpsc::Receiver<Update>,
    reading: Vec<Kind>,
    /// What to read once more, because it changed in the meantime.
    owed: Vec<Kind>,
    /// Changes under way.
    pub busy: usize,
    pub audio: Option<Audio>,
    pub network: Option<Network>,
    pub bluetooth: Option<Bluetooth>,
    pub power: Option<Power>,
    pub weather: Option<Weather>,
    pub weather_error: String,
    /// When to look again, and for which place.
    next: Option<(Instant, String)>,
}

impl Default for Feed {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            reading: vec![],
            owed: vec![],
            busy: 0,
            audio: None,
            network: None,
            bluetooth: None,
            power: None,
            weather: None,
            weather_error: String::new(),
            next: None,
        }
    }
}

fn read(kind: Kind) -> Update {
    match kind {
        Kind::Audio => Update::Audio(Audio::read()),
        Kind::Network => Update::Network(Network::read()),
        Kind::Bluetooth => Update::Bluetooth(Bluetooth::read()),
        Kind::Power => Update::Power(Power::read()),
        Kind::Weather => Update::Done,
    }
}

impl Feed {
    pub fn loading(&self, kind: Kind) -> bool {
        self.reading.contains(&kind)
    }

    pub fn request(&mut self, kind: Kind) {
        if self.busy > 0 || self.loading(kind) {
            return;
        }
        self.reading.push(kind);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(read(kind));
            super::listen::wake();
        });
    }

    /// Reads again now, or as soon as what is under way has finished.
    pub fn renew(&mut self, kind: Kind) {
        if self.busy == 0 && !self.loading(kind) {
            self.request(kind);
        } else if !self.owed.contains(&kind) {
            self.owed.push(kind);
        }
    }

    /// Makes changes one after another, then reads the result back.
    pub fn run(&mut self, steps: Vec<Args>, input: Option<String>, kind: Kind) {
        self.busy += 1;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            for step in &steps {
                if let Err(e) = exec(step, input.as_deref(), 45) {
                    let _ = tx.send(Update::Failed(e));
                    break;
                }
            }
            let _ = tx.send(Update::Done);
            let _ = tx.send(read(kind));
            super::listen::wake();
        });
    }

    /// Fetches the forecast when it is due.
    pub fn update_weather(&mut self, settings: &Settings) {
        if !settings.weather.enabled || !located(settings) {
            (self.weather, self.next) = (None, None);
            return;
        }
        let place = (
            settings.auto_locate,
            settings.address.clone(),
            settings.coordinates[0].zip(settings.coordinates[1]),
        );
        let key = format!("{place:?}{}", settings.shell.offline_mode);
        if self.loading(Kind::Weather)
            || self
                .next
                .as_ref()
                .is_some_and(|(at, old)| *old == key && *at > Instant::now())
        {
            return;
        }
        self.next = Some((
            Instant::now()
                + std::time::Duration::from_secs(
                    settings.weather.refresh_minutes.clamp(5, 1440) as u64 * 60,
                ),
            key,
        ));
        self.reading.push(Kind::Weather);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Update::Weather(Weather::read(place)));
            super::listen::wake();
        });
    }

    /// Takes in finished work. Returns what changed and any error to report.
    pub fn poll(&mut self) -> (Vec<Kind>, Option<String>) {
        let (mut changed, mut failed) = (vec![], None);
        while let Ok(update) = self.rx.try_recv() {
            let kind = match update {
                Update::Failed(e) => {
                    failed = Some(e);
                    continue;
                }
                Update::Done => {
                    self.busy = self.busy.saturating_sub(1);
                    continue;
                }
                Update::Audio(v) => {
                    self.audio = Some(v);
                    Kind::Audio
                }
                Update::Network(v) => {
                    self.network = Some(v);
                    Kind::Network
                }
                Update::Bluetooth(v) => {
                    self.bluetooth = Some(v);
                    Kind::Bluetooth
                }
                Update::Power(v) => {
                    self.power = Some(v);
                    Kind::Power
                }
                Update::Weather(v) => {
                    self.weather_error.clear();
                    match v {
                        Ok(w) => self.weather = Some(w),
                        Err(e) => {
                            self.weather_error = e;
                            if let Some((at, _)) = &mut self.next {
                                *at =
                                    (*at).min(Instant::now() + std::time::Duration::from_secs(120));
                            }
                        }
                    }
                    Kind::Weather
                }
            };
            self.reading.retain(|k| *k != kind);
            changed.push(kind);
        }
        for kind in std::mem::take(&mut self.owed) {
            self.renew(kind);
        }
        (changed, failed)
    }
}

/// A local ISO time such as `2026-12-22T07:41` in the configured format.
pub fn clock(iso: &str, format: &str) -> String {
    let n: Vec<i32> = iso
        .split(['-', 'T', ':'])
        .filter_map(|s| s.parse().ok())
        .collect();
    let [year, month, day, hour, minute, ..] = n[..] else {
        return "--".into();
    };
    style::time_at(
        format,
        style::noon(year, month - 1, day) + i64::from((hour - 12) * 3600 + minute * 60),
    )
}

#[test]
fn network_lines_become_a_connection_and_grouped_networks() {
    let devices = "wlan0:wifi:connected:Cafe\\: 5G:u1\nenp1s0:ethernet:unavailable::\nlo:loopback:connected (externally):lo:u9";
    let saved = "Cafe\\: 5G:u1:802-11-wireless:yes\nWork:u2:wireguard:no";
    let aps = " :Cafe\\: 5G:40:WPA2:5180 MHz\n*:Cafe\\: 5G:72:WPA2:5180 MHz\n :Open::--:2412 MHz\n ::9:WPA2:2412 MHz";
    let n = Network::parse(devices, saved, aps, true, |d| {
        assert_eq!(d, "wlan0");
        "10.0.0.4".into()
    });
    assert_eq!(
        (n.title.as_str(), n.detail.as_str()),
        ("Cafe: 5G", "10.0.0.4  •  72%  •  5 GHz")
    );
    assert_eq!(n.active.as_deref(), Some("u1"));
    assert_eq!(n.label(), "Cafe: 5G");
    let cable = Network::parse("enp5s0:ethernet:connected:Wired 1:u1", "", "", true, |_| {
        String::new()
    });
    assert_eq!((cable.title.as_str(), cable.label()), ("enp5s0", "Wired"));
    assert_eq!(n.aps.len(), 2);
    assert!(n.aps[0].active && n.aps[0].secure && n.aps[0].saved.as_deref() == Some("u1"));
    assert!(!n.aps[1].secure && n.aps[1].saved.is_none());
    assert_eq!(n.vpns, [("Work".into(), "u2".into(), false)]);
    assert_eq!(
        Network::parse("", "", "", false, |_| unreachable!()).detail,
        "Wi-Fi is off"
    );
}

#[test]
fn a_radio_that_cannot_start_says_why() {
    let wifi = |flags: u64, on: bool, seen| {
        let manager =
            serde_json::json!({"RadioFlags":{"data":flags},"WirelessHardwareEnabled":{"data":on}});
        wifi_trouble(Some(&manager), seen).map(|t| t.0)
    };
    assert_eq!(wifi(3, true, true), None);
    assert_eq!(wifi(2, true, true), Some("The Wi-Fi adapter did not start"));
    assert_eq!(wifi(0, false, false), Some("No Wi-Fi adapter found"));
    assert_eq!(
        wifi(1, false, true),
        Some("Wi-Fi is switched off by the hardware")
    );
    assert!(wifi_trouble(None, true).is_some());
    // An older version that does not say is believed.
    assert!(wifi_trouble(Some(&serde_json::json!({})), false).is_none());

    let mut b = Bluetooth {
        ok: true,
        ..Default::default()
    };
    let blue = |b: &Bluetooth, seen, blocked| bluetooth_trouble(b, seen, blocked).map(|t| t.0);
    assert_eq!(
        blue(&b, true, [false; 2]),
        Some("The Bluetooth adapter did not start")
    );
    assert_eq!(
        blue(&b, false, [false; 2]),
        Some("No Bluetooth adapter found")
    );
    b.adapter = "/org/bluez/hci0".into();
    assert_eq!(blue(&b, true, [false; 2]), None);
    assert_eq!(blue(&b, true, [true, false]), Some("Bluetooth is blocked"));
}

#[test]
fn a_modem_tells_its_operator_and_signal() {
    let n = Network::parse(
        "cdc-wdm0:gsm:disconnected::",
        "Mobile data:u1:gsm:no",
        "",
        true,
        |_| unreachable!(),
    );
    let modem = n.modem.unwrap().asked(&serde_json::json!({"/org/freedesktop/ModemManager1/Modem/0":{
        "org.freedesktop.ModemManager1.Modem":{"State":{"data":8},"SignalQuality":{"data":[61,true]}},
        "org.freedesktop.ModemManager1.Modem.Modem3gpp":{"OperatorName":{"data":"Telia"}}}}));
    assert!(modem.saved && !modem.on);
    assert_eq!(modem.detail(), "Not connected  •  Telia  •  61%");
}

#[test]
fn audio_and_bluetooth_documents_parse() {
    let list = serde_json::json!({"sinks":[{"index":4,"name":"a","description":"Speakers","mute":true,"volume":{"l":{"value_percent":"30%"},"r":{"value_percent":"45%"}}}],
        "sources":[{"index":5,"name":"a.monitor"},{"index":6,"name":"mic","description":"Mic"}],
        "sink_inputs":[{"index":9,"sink":4,"properties":{"application.name":"Player","media.name":"Song"}}]});
    let audio = Audio::parse(
        &list,
        &serde_json::json!({"default_sink_name":"a","default_source_name":"gone"}),
    );
    let out = audio.current(false).unwrap();
    assert_eq!(
        (out.percent, out.muted, out.label.as_str()),
        (45., true, "Speakers")
    );
    assert_eq!((audio.inputs.len(), audio.current(true)), (1, None));
    assert_eq!(
        (audio.streams[0].label.as_str(), audio.streams[0].target),
        ("Player", 4)
    );

    let b = Bluetooth::parse(&serde_json::json!({
        "/org/bluez/hci0":{"org.bluez.Adapter1":{"Powered":{"data":true},"Discoverable":{"data":false}}},
        "/org/bluez/hci0/dev_1":{"org.bluez.Device1":{"Alias":{"data":"Zed"},"RSSI":{"data":-70}}},
        "/org/bluez/hci0/dev_2":{"org.bluez.Device1":{"Alias":{"data":"Buds"},"Paired":{"data":true},"Connected":{"data":true}},"org.bluez.Battery1":{"Percentage":{"data":80}}}}));
    assert!(b.powered && !b.visible);
    assert_eq!(
        b.devices
            .iter()
            .map(|d| (d.name.as_str(), d.battery, d.signal))
            .collect::<Vec<_>>(),
        [("Buds", Some(80), None), ("Zed", None, Some(50))]
    );
}

#[test]
fn forecasts_use_the_configured_unit_and_clock() {
    let metric = Settings::read("");
    let us = Settings::read("weather.unit='imperial'\nlocation.address='Oslo'");
    let w = Weather {
        place: "Oslo".into(),
        doc: serde_json::json!({"current":{"temperature_2m":-4.6,"weather_code":71,"is_day":1}}),
    };
    assert_eq!(w.now(&metric), ("weather-cloud-snow", "-5°C".into()));
    assert_eq!(w.now(&us).1, "24°F");
    assert!(located(&us) && !located(&metric));
    assert_eq!(clock("2026-12-22T07:41", "{:%-I:%M %p}"), "7:41 AM");
    assert_eq!(clock("bad", "{:%H}"), "--");
}
