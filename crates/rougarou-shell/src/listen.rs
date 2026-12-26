//! Waiting for changes instead of asking for them every few seconds.
use super::bus::{Bus, Message, sd_bus_call_method, sd_bus_process, sd_bus_wait};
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
        Self::pulse(about_levels)
    }

    /// Applications starting and stopping to record.
    pub fn recorders() -> Self {
        Self::pulse(|line| line.contains("on source-output #"))
    }

    /// Lines of the sound server that are `wanted`.
    fn pulse(wanted: fn(&str) -> bool) -> Self {
        Self::start(move |changed| {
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
                Err(error) => return error.kind() != std::io::ErrorKind::NotFound,
            };
            if let Some(out) = child.stdout.take() {
                changed();
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if wanted(&line) {
                        changed();
                    }
                }
            }
            let _ = child.kill();
            let _ = child.wait();
            true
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
        Self::signals(Bus::system, &[
            c"type='signal',sender='org.freedesktop.UDisks2',member='InterfacesAdded'",
            c"type='signal',sender='org.freedesktop.UDisks2',member='InterfacesRemoved'",
            c"type='signal',sender='org.freedesktop.UDisks2',member='PropertiesChanged',arg0='org.freedesktop.UDisks2.Filesystem'",
            c"type='signal',sender='org.freedesktop.UDisks2',member='PropertiesChanged',arg0='org.freedesktop.UDisks2.Encrypted'",
        ])
    }

    /// Bluetooth devices connecting and leaving.
    pub fn paired() -> Self {
        Self::signals(Bus::system, &[
            c"type='signal',sender='org.bluez',member='PropertiesChanged',arg0='org.bluez.Device1'",
        ])
    }

    /// Wi-Fi, Bluetooth and the power profile, and the services behind them coming and going.
    pub fn devices() -> Self {
        Self::signals(Bus::system, &[
            c"type='signal',sender='org.freedesktop.NetworkManager',path='/org/freedesktop/NetworkManager',member='PropertiesChanged'",
            c"type='signal',sender='org.bluez',member='PropertiesChanged',arg0='org.bluez.Adapter1'",
            c"type='signal',path='/org/freedesktop/UPower/PowerProfiles',member='PropertiesChanged'",
            c"type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='org.freedesktop.NetworkManager'",
            c"type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='org.bluez'",
            c"type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='org.freedesktop.UPower.PowerProfiles'",
        ])
    }
}

/// Applications starting and stopping to play are listed too, and change no level.
fn about_levels(line: &str) -> bool {
    ["on sink #", "on source #", "on server"]
        .iter()
        .any(|what| line.contains(what))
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
