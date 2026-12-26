//! USB sticks, memory cards and other drives that come and go, through UDisks2.
use super::{
    feed::{args, exec},
    *,
};

/// `[drives]`
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Config {
    /// Says so when one is plugged in.
    pub notify: bool,
    pub mount_automatically: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drive {
    /// `/dev/sdb1`
    pub device: String,
    /// The device it unlocks to, once it is unlocked.
    inside: String,
    /// The hardware it is on, which is ejected as a whole.
    drive: String,
    pub name: String,
    pub size: u64,
    pub mount: Option<String>,
    pub locked: bool,
}

/// UDisks sends paths as bytes that end with a zero.
fn bytes(v: &Value) -> String {
    let list: Vec<u8> = v
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| u8::try_from(n.as_u64()?).ok())
        .take_while(|b| *b != 0)
        .collect();
    String::from_utf8_lossy(&list).into_owned()
}

pub fn size(bytes: u64) -> String {
    let mut n = bytes as f64;
    for unit in ["B", "kB", "MB", "GB"] {
        if n < 1000. {
            return format!("{n:.0} {unit}");
        }
        n /= 1000.;
    }
    format!("{n:.1} TB")
}

fn parse(objects: &Value) -> Vec<Drive> {
    const UDISKS: &str = "org.freedesktop.UDisks2";
    let get =
        |path: &str, part: &str, key: &str| objects[path][format!("{UDISKS}.{part}")][key]["data"].clone();
    let text = |v: Value| v.as_str().unwrap_or_default().to_owned();
    let has = |path: &str, part: &str| objects[path].get(format!("{UDISKS}.{part}")).is_some();
    let mount = |path: &str| {
        let points = get(path, "Filesystem", "MountPoints");
        points.as_array().and_then(|l| l.first()).map(bytes)
    };
    let mut out: Vec<Drive> = objects
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(path, _)| {
            let block = |key: &str| get(path, "Block", key);
            let drive = text(block("Drive"));
            let external = get(&drive, "Drive", "Removable") == true
                || ["usb", "sdio"].contains(&text(get(&drive, "Drive", "ConnectionBus")).as_str());
            let crypto = has(path, "Encrypted");
            if !external
                || block("HintIgnore") == true
                || block("HintSystem") == true
                || !(has(path, "Filesystem") || crypto)
            {
                return None;
            }
            let clear = text(get(path, "Encrypted", "CleartextDevice"));
            let locked = crypto && !has(&clear, "Block");
            let inner = if crypto { clear.as_str() } else { path };
            let label = text(get(inner, "Block", "IdLabel"));
            let model = text(get(&drive, "Drive", "Model"));
            Some(Drive {
                device: bytes(&block("Device")),
                inside: bytes(&get(inner, "Block", "Device")),
                name: [label, model]
                    .into_iter()
                    .find(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "USB drive".into()),
                size: block("Size").as_u64().unwrap_or(0),
                mount: mount(inner),
                locked,
                drive,
            })
        })
        .collect();
    out.sort_by(|a, b| a.device.cmp(&b.device));
    out
}

fn read() -> Vec<Drive> {
    let reply = bus::busctl(
        &[
            "call",
            "org.freedesktop.UDisks2",
            "/org/freedesktop/UDisks2",
            "org.freedesktop.DBus.ObjectManager",
            "GetManagedObjects",
        ],
        10,
    );
    reply.map(|v| parse(&v["data"][0])).unwrap_or_default()
}

fn udisks(words: &[&str], input: Option<&str>) -> std::result::Result<String, String> {
    exec(&args(&[&["udisksctl"], words].concat()), input, 60)
}

/// Mounts a drive that is not, and says where it is.
fn mount(drive: &Drive) -> std::result::Result<String, String> {
    if let Some(path) = &drive.mount {
        return Ok(path.clone());
    }
    udisks(&["mount", "-b", &drive.inside], None)?;
    read()
        .into_iter()
        .find(|d| d.device == drive.device)
        .and_then(|d| d.mount)
        .ok_or_else(|| "It is mounted, but not where files can be opened.".into())
}

/// Writes out everything on the hardware `drive` is on and turns it off.
fn eject(drive: &Drive, all: &[Drive]) -> std::result::Result<(), String> {
    for d in all.iter().filter(|d| d.drive == drive.drive) {
        if d.mount.is_some() {
            udisks(&["unmount", "-b", &d.inside], None)?;
        }
        if d.inside != d.device && !d.inside.is_empty() {
            udisks(&["lock", "-b", &d.device], None)?;
        }
    }
    // Card readers cannot be turned off, and are safe once nothing is mounted.
    if let Err(error) = udisks(&["power-off", "-b", &drive.device], None) {
        tracing::info!(%error, "the drive stays on");
    }
    Ok(())
}

impl Shell {
    pub fn poll_drives(&mut self) {
        let listener = self.drive_news.get_or_insert_with(listen::Listener::drives);
        if listener.due(false) {
            self.work(read, Self::drives_changed);
        }
    }

    fn drives_changed(&mut self, now: Vec<Drive>) {
        let first = !std::mem::replace(&mut self.status.drives_known, true);
        if now == self.status.drives {
            return;
        }
        let old = std::mem::replace(&mut self.status.drives, now.clone());
        self.refresh_status();
        for d in old.iter().filter(|o| now.iter().all(|n| n.device != o.device)) {
            self.unask(&d.device);
        }
        let cfg = self.settings.drives.clone();
        for d in now.iter().filter(|n| old.iter().all(|o| o.device != n.device)) {
            // Those that were there before the shell are no news.
            if !first && cfg.mount_automatically && self.status.direct && !d.locked {
                self.open_drive(&d.device, false);
            }
            if !first && cfg.notify {
                self.offer_drive(d);
            }
        }
    }

    fn offer_drive(&mut self, d: &Drive) {
        self.ask(popups::Toast {
            tag: d.device.clone(),
            icon: "drive-removable-media".into(),
            title: d.name.clone(),
            body: format!("{} · {}", size(d.size), if d.locked { "Encrypted" } else { "Ready to use" }),
            buttons: popups::choices(&[
                (&format!("drive-open {}", d.device), if d.locked { "Unlock" } else { "Open" }),
                (&format!("drive-eject {}", d.device), "Eject"),
            ]),
            timeout: Some(Duration::from_secs(12)),
            ..Default::default()
        });
    }

    fn drive(&self, device: &str) -> Option<Drive> {
        self.status.drives.iter().find(|d| d.device == device).cloned()
    }

    fn open_drive(&mut self, device: &str, show: bool) {
        let Some(drive) = self.drive(device) else { return };
        if drive.locked {
            return self.ask(popups::Toast {
                tag: device.into(),
                icon: "drive-removable-media".into(),
                title: format!("Unlock {}", drive.name),
                body: "It is encrypted.".into(),
                reply: Some(String::new()),
                prompt: "Password".into(),
                secret: true,
                ..Default::default()
            });
        }
        self.work(
            move || mount(&drive),
            move |shell, result| match result {
                Ok(path) if show => shell.open_file(std::path::Path::new(&path)),
                Ok(_) => (),
                Err(error) => shell.notify("Drive".into(), error),
            },
        );
    }

    /// Takes the password of an encrypted drive.
    pub fn unlock_drive(&mut self, device: &str, password: String) {
        let device = device.to_owned();
        let name = device.clone();
        self.work(
            move || {
                udisks(&["unlock", "-b", &device, "--key-file", "/dev/stdin"], Some(&password))
                    .map(|_| read())
            },
            move |shell, result| match result {
                Ok(drives) => {
                    shell.drives_changed(drives);
                    shell.open_drive(&name, true);
                }
                Err(error) => shell.notify("Could not unlock the drive".into(), error),
            },
        );
    }

    /// `drive-list`, `drive-show`, `drive-open DEVICE` and `drive-eject DEVICE`.
    pub fn drive_command(&mut self, words: &[&str]) -> Option<String> {
        match words {
            ["drive-list"] => {
                let line = |d: &Drive| {
                    format!("{}\t{}\t{}\n", d.device, d.name, d.mount.as_deref().unwrap_or("-"))
                };
                let list: String = self.status.drives.iter().map(line).collect();
                return Some(if list.is_empty() { "none\n".into() } else { list });
            }
            ["drive-show"] => {
                for d in self.status.drives.clone() {
                    self.offer_drive(&d);
                }
                if self.status.drives.is_empty() {
                    self.notify("Drives".into(), "Nothing is plugged in.".into());
                }
            }
            ["drive-open" | "drive-eject", device] => {
                let Some(drive) = self.drive(device) else {
                    return Some("error: no such drive".into());
                };
                if words[0] == "drive-open" {
                    self.open_drive(device, true);
                } else {
                    let all = self.status.drives.clone();
                    let name = drive.name.clone();
                    self.work(
                        move || eject(&drive, &all),
                        move |shell, result| match result {
                            Ok(()) => shell.notify(name, "Safe to unplug now.".into()),
                            Err(error) => shell.notify(format!("Could not eject {name}"), error),
                        },
                    );
                }
            }
            _ => return None,
        }
        Some("ok\n".into())
    }
}

#[test]
fn only_drives_that_can_be_unplugged_are_listed() {
    let name = |s: &str| json!(s.bytes().chain([0]).collect::<Vec<_>>());
    let d = |v: Value| json!({"data": v});
    let list = parse(&json!({
        "/drives/usb": {"org.freedesktop.UDisks2.Drive": {"Removable": d(true.into()), "Model": d("Stick".into())}},
        "/drives/ssd": {"org.freedesktop.UDisks2.Drive": {"Removable": d(false.into()), "ConnectionBus": d("".into())}},
        "/b/sda1": {"org.freedesktop.UDisks2.Block": {"Drive": d("/drives/ssd".into())}, "org.freedesktop.UDisks2.Filesystem": {}},
        "/b/sdb": {"org.freedesktop.UDisks2.Block": {"Drive": d("/drives/usb".into())}},
        "/b/sdb1": {"org.freedesktop.UDisks2.Block": {"Drive": d("/drives/usb".into()), "Device": d(name("/dev/sdb1")), "IdLabel": d("PHOTOS".into()), "Size": d(32_000_000_000u64.into())},
            "org.freedesktop.UDisks2.Filesystem": {"MountPoints": d(json!([name("/run/media/me/PHOTOS")]))}},
        "/b/sdb2": {"org.freedesktop.UDisks2.Block": {"Drive": d("/drives/usb".into()), "Device": d(name("/dev/sdb2"))},
            "org.freedesktop.UDisks2.Encrypted": {"CleartextDevice": d("/".into())}},
    }));
    assert_eq!(list.len(), 2);
    assert_eq!((list[0].name.as_str(), size(list[0].size).as_str()), ("PHOTOS", "32 GB"));
    assert_eq!(list[0].mount.as_deref(), Some("/run/media/me/PHOTOS"));
    assert!(!list[0].locked && list[1].locked && list[1].name == "Stick");
}
