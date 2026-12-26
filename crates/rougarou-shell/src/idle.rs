//! What happens while nobody is there: lock, switch the screens off, sleep or run a command.
//! The compositor does the timing (ext-idle-notify), and holds it back for windows that inhibit it.
use super::{bus::*, *};
use smithay_client_toolkit::reexports::protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::{Event, ExtIdleNotificationV1 as Note},
    ext_idle_notifier_v1::ExtIdleNotifierV1 as Notifier,
};
use std::{
    collections::BTreeMap,
    ffi::CStr,
    ptr,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};
use wayland_client::{Dispatch, globals::GlobalList};

#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Behavior {
    #[serde(skip)]
    name: String,
    enabled: bool,
    /// `lock`, `screen_off`, `suspend`, `lock_and_suspend` or `command`.
    action: String,
    command: String,
    resume_command: String,
    /// In seconds; 0 is never.
    timeout: f64,
    /// Counts instead of `timeout` while the session is locked, unless it is 0.
    locked_timeout: f64,
}

impl Behavior {
    fn after(&self, locked: bool) -> Option<u32> {
        let seconds = if locked && self.locked_timeout > 0. {
            self.locked_timeout
        } else {
            self.timeout
        };
        (self.enabled && seconds > 0.).then_some((seconds * 1000.) as u32)
    }
}

#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Config {
    behavior_order: Vec<String>,
    pre_action_fade_seconds: f64,
    behavior: BTreeMap<String, Behavior>,
}

impl Config {
    /// In the order they run in when several are due at once.
    fn list(&self) -> impl Iterator<Item = Behavior> {
        let place = |name: &String| {
            self.behavior_order
                .iter()
                .position(|n| n == name)
                .unwrap_or(usize::MAX)
        };
        let mut names: Vec<_> = self.behavior.keys().collect();
        names.sort_by_key(|name| place(name));
        names.into_iter().map(|name| Behavior {
            name: name.clone(),
            ..self.behavior[name].clone()
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Waiting,
    Fading,
    Idled,
}

struct Watch {
    behavior: Behavior,
    after: u32,
    note: Note,
    phase: Phase,
}

pub struct Idle {
    notifier: Option<Notifier>,
    watches: Vec<Watch>,
    /// Since when the screens are getting dark, and whether what they do so for has run.
    fade: Option<(Instant, bool)>,
    /// How many programs asked over D-Bus to keep the session awake.
    holds: Arc<AtomicUsize>,
}

impl Idle {
    pub fn new(globals: &GlobalList, qh: &QueueHandle<Shell>, direct: bool) -> Self {
        let holds = Arc::<AtomicUsize>::default();
        if direct {
            let holds = holds.clone();
            std::thread::spawn(move || {
                if serve(&holds).is_none() {
                    holds.store(0, Relaxed);
                    tracing::warn!("the screen saver service is unavailable or already owned");
                }
            });
        }
        Self {
            notifier: globals.bind(qh, 1..=1, ()).ok(),
            watches: vec![],
            fade: None,
            holds,
        }
    }

    pub fn fading(&self) -> bool {
        self.fade.is_some()
    }

    /// Starts counting anew.
    pub fn restart(&mut self) {
        for watch in self.watches.drain(..) {
            watch.note.destroy();
        }
    }
}

impl Shell {
    pub fn poll_idle(&mut self) {
        let locked = self.lock.is_some();
        let idle = &mut self.idle;
        let wanted: Vec<_> = if idle.holds.load(Relaxed) > 0 {
            vec![]
        } else {
            self.settings
                .idle
                .list()
                .filter_map(|b| Some((b.after(locked)?, b)))
                .collect()
        };
        // One that has run stays until there is input, whatever changed meanwhile.
        idle.watches.retain(|w| {
            let keep = w.phase == Phase::Idled
                || wanted
                    .iter()
                    .any(|(after, b)| (*after, b) == (w.after, &w.behavior));
            if !keep {
                w.note.destroy();
            }
            keep
        });
        if let (Some(notifier), Some(seat)) = (&idle.notifier, self.seats.seats().next()) {
            for (after, behavior) in wanted {
                if idle.watches.iter().any(|w| w.behavior == behavior) {
                    continue;
                }
                let note = notifier.get_idle_notification(after, &seat, &self.qh, ());
                idle.watches.push(Watch {
                    behavior,
                    after,
                    note,
                    phase: Phase::Waiting,
                });
            }
        }
        let Some((since, done)) = idle.fade else {
            return;
        };
        let left = self.settings.idle.pre_action_fade_seconds - since.elapsed().as_secs_f64();
        if done {
            // Until the lock screen has taken over, or whatever else there is to hide.
            if left < -1. || self.lock.as_ref().is_some_and(lock::Lock::locked) {
                self.end_fade();
            }
        } else if left <= 0. {
            idle.fade = Some((since, true));
            let due: Vec<_> = idle
                .watches
                .iter_mut()
                .filter(|w| w.phase == Phase::Fading)
                .map(|w| {
                    w.phase = Phase::Idled;
                    w.behavior.clone()
                })
                .collect();
            for behavior in due {
                self.idle_run(&behavior);
            }
        } else if !idle.watches.iter().any(|w| w.phase == Phase::Fading) {
            self.end_fade();
        }
    }

    pub fn end_fade(&mut self) {
        self.idle.fade = None;
        self.surfaces.retain(|s| s.kind != Kind::Fade);
    }

    /// How dark the screens are.
    pub fn darkness(&self) -> f64 {
        self.idle.fade.map_or(0., |(since, _)| {
            (since.elapsed().as_secs_f64() / self.settings.idle.pre_action_fade_seconds.max(0.01))
                .min(1.)
        })
    }

    fn idle_run(&mut self, behavior: &Behavior) {
        tracing::info!(name = behavior.name, action = behavior.action, "idle");
        match behavior.action.as_str() {
            "screen_off" => self.control.action(json!({"cmd":"set-screens","on":false})),
            "command" => self.idle_command(&behavior.command),
            "lock" | "suspend" | "lock_and_suspend" => {
                let left = if behavior.action == "lock" {
                    self.lock_idle()
                } else {
                    self.leave(&session::Entry {
                        action: behavior.action.clone(),
                        ..Default::default()
                    })
                };
                if let Err(error) = left {
                    self.notify("Idle".into(), error.to_string());
                }
            }
            other => tracing::warn!(other, "unknown idle action"),
        }
    }

    fn idle_command(&mut self, command: &str) {
        if !command.trim().is_empty() {
            self.command(&format!("exec {command}"), None);
        }
    }
}

wayland_client::delegate_noop!(Shell: ignore Notifier);

impl Dispatch<Note, ()> for Shell {
    fn event(
        state: &mut Self,
        note: &Note,
        event: Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let Some(i) = state.idle.watches.iter().position(|w| &w.note == note) else {
            return;
        };
        match event {
            Event::Idled if state.idle.watches[i].phase == Phase::Waiting => {
                if inhibited() {
                    // Asks again after the same time.
                    if let (Some(notifier), Some(seat)) =
                        (&state.idle.notifier, state.seats.seats().next())
                    {
                        let watch = &mut state.idle.watches[i];
                        std::mem::replace(
                            &mut watch.note,
                            notifier.get_idle_notification(watch.after, &seat, qh, ()),
                        )
                        .destroy();
                    }
                    return;
                }
                if state.settings.idle.pre_action_fade_seconds > 0. && state.lock.is_none() {
                    state.idle.watches[i].phase = Phase::Fading;
                    if state.idle.fade.is_some_and(|(_, done)| !done) {
                        return;
                    }
                    state.end_fade();
                    state.idle.fade = Some((Instant::now(), false));
                    for output in state.outputs.outputs().collect::<Vec<_>>() {
                        state.add(output, Kind::Fade);
                    }
                    return;
                }
                state.idle.watches[i].phase = Phase::Idled;
                let behavior = state.idle.watches[i].behavior.clone();
                state.idle_run(&behavior);
            }
            Event::Resumed => {
                let watch = &mut state.idle.watches[i];
                let was = std::mem::replace(&mut watch.phase, Phase::Waiting);
                let behavior = watch.behavior.clone();
                if !state.idle.watches.iter().any(|w| w.phase == Phase::Fading) {
                    state.end_fade();
                }
                if was != Phase::Idled {
                    return;
                }
                if behavior.action == "screen_off" {
                    state.control.action(json!({"cmd":"set-screens","on":true}));
                }
                state.idle_command(&behavior.resume_command);
            }
            _ => (),
        }
    }
}

/// Whether something holds an idle lock with logind, such as `systemd-inhibit --what=idle`.
fn inhibited() -> bool {
    let Some(bus) = Bus::system() else {
        return false;
    };
    let mut reply = ptr::null_mut();
    // SAFETY: the arguments match their type codes.
    unsafe {
        sd_bus_set_method_call_timeout(bus.0, 500_000);
        if sd_bus_call_method(
            bus.0,
            c"org.freedesktop.login1".as_ptr(),
            c"/org/freedesktop/login1".as_ptr(),
            c"org.freedesktop.DBus.Properties".as_ptr(),
            c"Get".as_ptr(),
            ptr::null_mut(),
            &mut reply,
            c"ss".as_ptr(),
            c"org.freedesktop.login1.Manager".as_ptr(),
            c"BlockInhibited".as_ptr(),
        ) < 0
            || reply.is_null()
        {
            return false;
        }
    }
    blocks(
        &bus::Value::read(&Message(reply))
            .map(|v| v.text().to_owned())
            .unwrap_or_default(),
    )
}

fn blocks(what: &str) -> bool {
    what.split(':').any(|w| w == "idle")
}

const NAME: &CStr = c"org.freedesktop.ScreenSaver";

/// What keeps the session awake: the number each program was given, and its name on the bus.
#[derive(Default)]
struct Holds {
    list: Vec<(u32, String)>,
    next: u32,
}

impl Holds {
    fn add(&mut self, owner: String) -> u32 {
        self.next = self.next.wrapping_add(1).max(1);
        self.list.push((self.next, owner));
        self.next
    }
    fn remove(&mut self, id: u32, owner: &str) {
        self.list.retain(|(n, o)| (*n, o.as_str()) != (id, owner));
    }
    fn gone(&mut self, owner: &str) {
        self.list.retain(|(_, o)| o != owner);
    }
}

/// The service browsers and players ask to keep the screen on.
fn serve(count: &AtomicUsize) -> Option<()> {
    let bus = Bus::user()?;
    // SAFETY: the arguments match their type codes.
    unsafe {
        if sd_bus_request_name(bus.0, NAME.as_ptr(), 0) < 0 {
            return None;
        }
        // A program that quits or crashes no longer counts.
        if sd_bus_call_method(
            bus.0,
            c"org.freedesktop.DBus".as_ptr(),
            c"/org/freedesktop/DBus".as_ptr(),
            c"org.freedesktop.DBus".as_ptr(),
            c"AddMatch".as_ptr(),
            ptr::null_mut(),
            ptr::null_mut(),
            c"s".as_ptr(),
            c"type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged'".as_ptr(),
        ) < 0
        {
            return None;
        }
    }
    let mut holds = Holds::default();
    loop {
        let mut raw = ptr::null_mut();
        let progress = unsafe { sd_bus_process(bus.0, &mut raw) };
        if progress < 0 {
            return None;
        }
        if !raw.is_null() {
            let msg = Message(raw);
            answer(&msg, &mut holds);
            if count.swap(holds.list.len(), Relaxed) != holds.list.len() {
                listen::wake();
            }
        }
        if progress == 0 && unsafe { sd_bus_wait(bus.0, u64::MAX) } < 0 {
            return None;
        }
    }
}

fn answer(msg: &Message, holds: &mut Holds) {
    // SAFETY: the message is valid, and storage has the type the codes ask for.
    unsafe {
        let member = text(sd_bus_message_get_member(msg.0));
        if member == "NameOwnerChanged" {
            let (mut name, mut old, mut new): (Str, Str, Str) =
                (ptr::null(), ptr::null(), ptr::null());
            if sd_bus_message_read(msg.0, c"sss".as_ptr(), &mut name, &mut old, &mut new) > 0
                && text(new).is_empty()
            {
                holds.gone(&text(name));
            }
            return;
        }
        let called = |member: &CStr| {
            sd_bus_message_is_method_call(msg.0, NAME.as_ptr(), member.as_ptr()) > 0
        };
        let owner = text(sd_bus_message_get_sender(msg.0));
        if called(c"Inhibit") {
            sd_bus_reply_method_return(msg.0, c"u".as_ptr(), holds.add(owner));
        } else if called(c"UnInhibit") {
            let mut id = 0u32;
            if sd_bus_message_read(msg.0, c"u".as_ptr(), &mut id) > 0 {
                holds.remove(id, &owner);
            }
            sd_bus_reply_method_return(msg.0, c"".as_ptr());
        } else if sd_bus_message_is_method_call(msg.0, ptr::null(), ptr::null()) > 0 {
            sd_bus_reply_method_errorf(
                msg.0,
                c"org.freedesktop.DBus.Error.UnknownMethod".as_ptr(),
                c"Only Inhibit and UnInhibit are supported".as_ptr(),
            );
        }
    }
}

#[test]
fn behaviors_keep_their_order_and_the_time_that_counts() {
    let config: Config = toml::from_str("behavior_order = ['off', 'lock']\npre_action_fade_seconds = 2\n[behavior.lock]\nenabled = true\naction = 'lock'\ntimeout = 600
[behavior.also]\nenabled = false\ntimeout = 5\n[behavior.off]\nenabled = true\naction = 'screen_off'\ntimeout = 660.5\nlocked_timeout = 30\n[behavior.never]\nenabled = true").unwrap();
    let list: Vec<_> = config
        .list()
        .map(|b| (b.name.clone(), b.after(false), b.after(true)))
        .collect();
    let row = |name: &str, free, locked| (name.to_string(), free, locked);
    assert_eq!(
        list,
        [
            row("off", Some(660_500), Some(30_000)),
            row("lock", Some(600_000), Some(600_000)),
            row("also", None, None),
            row("never", None, None)
        ]
    );
    assert!(blocks("shutdown:idle") && !blocks("handle-lid-switch:sleep") && !blocks(""));
}

#[test]
fn only_a_program_itself_or_its_end_lets_go_of_a_hold() {
    let mut holds = Holds::default();
    let (a, b) = (holds.add(":1.1".into()), holds.add(":1.2".into()));
    holds.remove(a, ":1.2");
    assert_eq!(holds.list.len(), 2);
    holds.remove(a, ":1.1");
    holds.gone(":1.2");
    assert!(holds.list.is_empty() && a != b);
}
