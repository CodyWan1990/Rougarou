//! Waiting for changes instead of asking for them every few seconds.
use super::bus::{
    Bus, Message, first_string, sd_bus_call_method, sd_bus_message_get_member,
    sd_bus_message_get_path, sd_bus_process, sd_bus_wait, text,
};
use smithay_client_toolkit::reexports::calloop::ping::Ping;
use std::{
    ffi::CStr,
    io::{BufRead, BufReader},
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    ptr,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};

pub static WAKE: OnceLock<Ping> = OnceLock::new();

/// Has the main loop look at what a thread left for it.
pub fn wake() {
    if let Some(ping) = WAKE.get() {
        ping.ping();
    }
}

/// A thread that notes when something changed.
#[derive(Clone)]
pub struct Listener {
    fresh: Arc<AtomicBool>,
    live: Arc<AtomicBool>,
}

impl Listener {
    /// `follow` calls its argument once it is listening and then after every change. It returns whether to try again.
    fn start(follow: impl Fn(&dyn Fn()) -> bool + Send + 'static) -> Self {
        let listener = Self {
            fresh: Arc::new(AtomicBool::new(true)),
            live: Arc::default(),
        };
        let own = listener.clone();
        std::thread::spawn(move || {
            loop {
                let again = follow(&|| {
                    own.live.store(true, Relaxed);
                    own.fresh.store(true, Relaxed);
                    wake();
                });
                own.live.store(false, Relaxed);
                if !again {
                    return;
                }
                std::thread::sleep(Duration::from_secs(5));
            }
        });
        listener
    }

    /// Whether to read again: after a change, or every time the `clock` says so while nobody is listening.
    pub fn due(&self, clock: bool) -> bool {
        self.fresh.swap(false, Relaxed) || clock && !self.live.load(Relaxed)
    }
    pub fn refresh(&self) {
        self.fresh.store(true, Relaxed);
    }

    /// Volume, mute and the choice of device.
    pub fn sound() -> Self {
        pulse_hub().sound.clone()
    }

    /// Applications starting and stopping to record.
    pub fn recorders() -> Self {
        pulse_hub().recorders.clone()
    }

    /// Programs opening or closing `/dev/video*`, or cameras being plugged in.
    pub fn cameras() -> Self {
        Self::start(|changed| {
            // SAFETY: creates a new inotify descriptor closed on exec.
            let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
            if fd < 0 {
                return false;
            }
            struct Guard(libc::c_int);
            impl Drop for Guard {
                fn drop(&mut self) {
                    unsafe {
                        libc::close(self.0);
                    }
                }
            }
            let _guard = Guard(fd);
            let add_watch = |path: &std::ffi::CStr, mask: u32| {
                unsafe { libc::inotify_add_watch(fd, path.as_ptr(), mask) };
            };
            let watch_videos = || {
                let mask =
                    libc::IN_OPEN | libc::IN_CLOSE_WRITE | libc::IN_CLOSE_NOWRITE;
                if let Ok(entries) = std::fs::read_dir("/dev") {
                    for entry in entries.flatten() {
                        let name = entry.file_name();
                        if name.to_string_lossy().starts_with("video")
                            && let Ok(cpath) = std::ffi::CString::new(
                                entry.path().as_os_str().as_encoded_bytes(),
                            )
                        {
                            add_watch(&cpath, mask);
                        }
                    }
                }
            };
            add_watch(c"/dev", libc::IN_CREATE | libc::IN_DELETE);
            watch_videos();
            changed();
            let mut buf = [0u8; 4096];
            loop {
                // SAFETY: `buf` is valid for writes up to its length.
                let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
                if n <= 0 {
                    if n < 0
                        && std::io::Error::last_os_error().kind()
                            == std::io::ErrorKind::Interrupted
                    {
                        continue;
                    }
                    return true;
                }
                watch_videos();
                changed();
            }
        })
    }

    /// Signals that match one of the rules.
    fn signals(open: fn() -> Option<Bus>, rules: &'static [&'static CStr]) -> Self {
        Self::start(move |changed| {
            let Some(bus) = open() else { return true };
            for rule in rules {
                // SAFETY: the argument matches its type code and outlives the call.
                if unsafe {
                    sd_bus_call_method(
                        bus.0,
                        c"org.freedesktop.DBus".as_ptr(),
                        c"/org/freedesktop/DBus".as_ptr(),
                        c"org.freedesktop.DBus".as_ptr(),
                        c"AddMatch".as_ptr(),
                        ptr::null_mut(),
                        ptr::null_mut(),
                        c"s".as_ptr(),
                        rule.as_ptr(),
                    )
                } < 0
                {
                    return true;
                }
            }
            changed();
            loop {
                let mut raw = ptr::null_mut();
                let progress = unsafe { sd_bus_process(bus.0, &mut raw) };
                if progress < 0 {
                    return true;
                }
                if !raw.is_null() {
                    drop(Message(raw));
                    changed();
                }
                if progress == 0 && unsafe { sd_bus_wait(bus.0, u64::MAX) } < 0 {
                    return true;
                }
            }
        })
    }

    /// Players coming, going and changing tracks.
    pub fn players() -> Self {
        Self::signals(Bus::user, &[c"type='signal',path='/org/mpris/MediaPlayer2'", c"type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0namespace='org.mpris.MediaPlayer2'"])
    }

    /// Drives coming, going and being mounted.
    pub fn drives() -> Self {
        system_hub().drives.clone()
    }

    /// Bluetooth devices connecting and leaving.
    pub fn paired() -> Self {
        system_hub().paired.clone()
    }

    /// Wi-Fi, Bluetooth and the power profile, and the services behind them coming and going.
    pub fn devices() -> Self {
        system_hub().devices.clone()
    }
}

struct SystemHub {
    drives: Listener,
    paired: Listener,
    devices: Listener,
}

/// Shares one system D-Bus connection and thread across UDisks2, BlueZ,
/// NetworkManager, and PowerProfiles signal listeners.
fn system_hub() -> &'static SystemHub {
    static HUB: OnceLock<SystemHub> = OnceLock::new();
    HUB.get_or_init(|| {
        let new = || Listener {
            fresh: Arc::new(AtomicBool::new(true)),
            live: Arc::default(),
        };
        let (drives, paired, devices) = (new(), new(), new());
        let (dr, pa, dv) = (drives.clone(), paired.clone(), devices.clone());
        std::thread::spawn(move || {
            const RULES: &[&CStr] = &[
                // UDisks2 (drives)
                c"type='signal',sender='org.freedesktop.UDisks2',member='InterfacesAdded'",
                c"type='signal',sender='org.freedesktop.UDisks2',member='InterfacesRemoved'",
                c"type='signal',sender='org.freedesktop.UDisks2',member='PropertiesChanged',arg0='org.freedesktop.UDisks2.Filesystem'",
                c"type='signal',sender='org.freedesktop.UDisks2',member='PropertiesChanged',arg0='org.freedesktop.UDisks2.Encrypted'",
                // BlueZ Device1 (paired)
                c"type='signal',sender='org.bluez',member='PropertiesChanged',arg0='org.bluez.Device1'",
                // NetworkManager, BlueZ Adapter1, PowerProfiles (devices)
                c"type='signal',sender='org.freedesktop.NetworkManager',path='/org/freedesktop/NetworkManager',member='PropertiesChanged'",
                c"type='signal',sender='org.bluez',member='PropertiesChanged',arg0='org.bluez.Adapter1'",
                c"type='signal',path='/org/freedesktop/UPower/PowerProfiles',member='PropertiesChanged'",
                c"type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='org.freedesktop.NetworkManager'",
                c"type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='org.bluez'",
                c"type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='org.freedesktop.UPower.PowerProfiles'",
            ];
            let mark = |l: &Listener| {
                l.live.store(true, Relaxed);
                l.fresh.store(true, Relaxed);
                wake();
            };
            let set_live = |on: bool| {
                dr.live.store(on, Relaxed);
                pa.live.store(on, Relaxed);
                dv.live.store(on, Relaxed);
            };
            loop {
                let Some(bus) = Bus::system() else {
                    set_live(false);
                    std::thread::sleep(Duration::from_secs(5));
                    continue;
                };
                let mut ok = true;
                for rule in RULES {
                    // SAFETY: `rule` is a valid NUL-terminated string outliving the call.
                    if unsafe {
                        sd_bus_call_method(
                            bus.0,
                            c"org.freedesktop.DBus".as_ptr(),
                            c"/org/freedesktop/DBus".as_ptr(),
                            c"org.freedesktop.DBus".as_ptr(),
                            c"AddMatch".as_ptr(),
                            ptr::null_mut(),
                            ptr::null_mut(),
                            c"s".as_ptr(),
                            rule.as_ptr(),
                        )
                    } < 0
                    {
                        ok = false;
                        break;
                    }
                }
                if !ok {
                    set_live(false);
                    std::thread::sleep(Duration::from_secs(5));
                    continue;
                }
                mark(&dr);
                mark(&pa);
                mark(&dv);
                loop {
                    let mut raw = ptr::null_mut();
                    let progress = unsafe { sd_bus_process(bus.0, &mut raw) };
                    if progress < 0 {
                        break;
                    }
                    if !raw.is_null() {
                        let msg = Message(raw);
                        let path = text(unsafe { sd_bus_message_get_path(msg.0) });
                        let member = text(unsafe { sd_bus_message_get_member(msg.0) });
                        let arg0 = first_string(&msg).unwrap_or_default();
                        if path.starts_with("/org/freedesktop/UDisks2")
                            || arg0.starts_with("org.freedesktop.UDisks2.")
                        {
                            mark(&dr);
                        } else if arg0 == "org.bluez.Device1" {
                            mark(&pa);
                        } else if path == "/org/freedesktop/NetworkManager"
                            || path == "/org/freedesktop/UPower/PowerProfiles"
                            || arg0 == "org.bluez.Adapter1"
                            || (member == "NameOwnerChanged"
                                && matches!(
                                    arg0.as_str(),
                                    "org.freedesktop.NetworkManager"
                                        | "org.bluez"
                                        | "org.freedesktop.UPower.PowerProfiles"
                                ))
                        {
                            mark(&dv);
                        }
                    }
                    if progress == 0 && unsafe { sd_bus_wait(bus.0, u64::MAX) } < 0 {
                        break;
                    }
                }
                set_live(false);
                std::thread::sleep(Duration::from_secs(5));
            }
        });
        SystemHub {
            drives,
            paired,
            devices,
        }
    })
}

/// Applications starting and stopping to play are listed too, and change no level.
fn about_levels(line: &str) -> bool {
    ["on sink #", "on source #", "on server"]
        .iter()
        .any(|what| line.contains(what))
}

struct PulseHub {
    sound: Listener,
    recorders: Listener,
}

/// Shares one `pactl subscribe` process between volume/device listeners and
/// microphone-recorder listeners.
fn pulse_hub() -> &'static PulseHub {
    static HUB: OnceLock<PulseHub> = OnceLock::new();
    HUB.get_or_init(|| {
        let sound = Listener {
            fresh: Arc::new(AtomicBool::new(true)),
            live: Arc::default(),
        };
        let recorders = Listener {
            fresh: Arc::new(AtomicBool::new(true)),
            live: Arc::default(),
        };
        let s = sound.clone();
        let r = recorders.clone();
        std::thread::spawn(move || {
            let mark = |l: &Listener| {
                l.live.store(true, Relaxed);
                l.fresh.store(true, Relaxed);
                wake();
            };
            loop {
                let mut command = Command::new("pactl");
                command
                    .arg("subscribe")
                    .env("LC_ALL", "C")
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null());
                // SAFETY: only a system call between fork and exec. It ends with this thread, however the shell goes.
                unsafe {
                    command.pre_exec(|| {
                        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                        Ok(())
                    });
                }
                let mut child = match command.spawn() {
                    Ok(child) => child,
                    Err(error) => {
                        s.live.store(false, Relaxed);
                        r.live.store(false, Relaxed);
                        if error.kind() == std::io::ErrorKind::NotFound {
                            return;
                        }
                        std::thread::sleep(Duration::from_secs(5));
                        continue;
                    }
                };
                if let Some(out) = child.stdout.take() {
                    mark(&s);
                    mark(&r);
                    for line in BufReader::new(out).lines().map_while(Result::ok) {
                        if about_levels(&line) {
                            mark(&s);
                        }
                        if line.contains("on source-output #") {
                            mark(&r);
                        }
                    }
                }
                let _ = child.kill();
                let _ = child.wait();
                s.live.store(false, Relaxed);
                r.live.store(false, Relaxed);
                std::thread::sleep(Duration::from_secs(5));
            }
        });
        PulseHub { sound, recorders }
    })
}

#[test]
fn changes_are_reported_once_and_silence_means_asking() {
    assert!(
        about_levels("Event 'change' on sink #56")
            && about_levels("Event 'change' on server")
            && !about_levels("Event 'new' on sink-input #7")
    );
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let listener = Listener::start(move |changed| {
        changed();
        let _ = wait.recv();
        false
    });
    while !listener.live.load(Relaxed) {
        std::thread::yield_now();
    }
    while !listener.due(false) {
        std::thread::yield_now();
    }
    assert!(!listener.due(true), "nothing changed while listening");
    drop(go);
    while listener.live.load(Relaxed) {
        std::thread::yield_now();
    }
    assert!(listener.due(true) && !listener.due(false));
}
