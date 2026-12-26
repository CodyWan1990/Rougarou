//! sd-bus bindings shared by the services the shell offers and talks to.
use serde_json::{Value as Json, json};
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    ptr,
    sync::{Arc, Mutex, mpsc},
};

pub type Ptr = *mut c_void;
pub type Str = *const c_char;

#[link(name = "systemd")]
unsafe extern "C" {
    fn sd_bus_open_system(bus: *mut Ptr) -> c_int;
    fn sd_bus_open_user(bus: *mut Ptr) -> c_int;
    fn sd_bus_flush_close_unref(bus: Ptr) -> Ptr;
    fn sd_bus_message_unref(msg: Ptr) -> Ptr;
    fn sd_bus_message_new_method_call(
        bus: Ptr,
        msg: *mut Ptr,
        name: Str,
        path: Str,
        interface: Str,
        member: Str,
    ) -> c_int;
    fn sd_bus_message_append_basic(msg: Ptr, kind: c_char, value: *const c_void) -> c_int;
    fn sd_bus_message_set_allow_interactive_authorization(msg: Ptr, on: c_int) -> c_int;
    fn sd_bus_call(bus: Ptr, msg: Ptr, usec: u64, error: *mut Failure, reply: *mut Ptr) -> c_int;
    fn sd_bus_error_free(error: *mut Failure);
    fn sd_bus_message_read_basic(msg: Ptr, kind: c_char, value: *mut c_void) -> c_int;
    fn sd_bus_message_read_array(
        msg: Ptr,
        kind: c_char,
        data: *mut *const c_void,
        size: *mut usize,
    ) -> c_int;
    fn sd_bus_message_peek_type(msg: Ptr, kind: *mut c_char, contents: *mut Str) -> c_int;
    pub fn sd_bus_request_name(bus: Ptr, name: Str, flags: u64) -> c_int;
    pub fn sd_bus_process(bus: Ptr, msg: *mut Ptr) -> c_int;
    fn sd_bus_get_fd(bus: Ptr) -> c_int;
    fn sd_bus_get_events(bus: Ptr) -> c_int;
    fn sd_bus_get_timeout(bus: Ptr, timeout_usec: *mut u64) -> c_int;
    pub fn sd_bus_wait(bus: Ptr, timeout: u64) -> c_int;
    pub fn sd_bus_set_method_call_timeout(bus: Ptr, usec: u64) -> c_int;
    pub fn sd_bus_message_get_path(msg: Ptr) -> Str;
    pub fn sd_bus_message_get_sender(msg: Ptr) -> Str;
    #[cfg(test)]
    pub fn sd_bus_get_unique_name(bus: Ptr, name: *mut Str) -> c_int;
    pub fn sd_bus_message_get_member(msg: Ptr) -> Str;
    pub fn sd_bus_message_get_interface(msg: Ptr) -> Str;
    pub fn sd_bus_message_is_method_call(msg: Ptr, interface: Str, member: Str) -> c_int;
    pub fn sd_bus_message_read(msg: Ptr, types: Str, ...) -> c_int;
    pub fn sd_bus_message_enter_container(msg: Ptr, kind: c_char, contents: Str) -> c_int;
    pub fn sd_bus_message_exit_container(msg: Ptr) -> c_int;
    pub fn sd_bus_message_new_method_return(call: Ptr, msg: *mut Ptr) -> c_int;
    pub fn sd_bus_message_open_container(msg: Ptr, kind: c_char, contents: Str) -> c_int;
    pub fn sd_bus_message_close_container(msg: Ptr) -> c_int;
    pub fn sd_bus_message_append(msg: Ptr, types: Str, ...) -> c_int;
    pub fn sd_bus_send(bus: Ptr, msg: Ptr, cookie: *mut u64) -> c_int;
    pub fn sd_bus_reply_method_return(msg: Ptr, types: Str, ...) -> c_int;
    pub fn sd_bus_reply_method_errorf(msg: Ptr, name: Str, fmt: Str, ...) -> c_int;
    pub fn sd_bus_emit_signal(
        bus: Ptr,
        path: Str,
        interface: Str,
        member: Str,
        types: Str,
        ...
    ) -> c_int;
    pub fn sd_bus_call_method(
        bus: Ptr,
        name: Str,
        path: Str,
        interface: Str,
        member: Str,
        error: Ptr,
        reply: *mut Ptr,
        types: Str,
        ...
    ) -> c_int;
    pub fn sd_bus_call_method_async(
        bus: Ptr,
        slot: Ptr,
        name: Str,
        path: Str,
        interface: Str,
        member: Str,
        done: Ptr,
        data: Ptr,
        types: Str,
        ...
    ) -> c_int;
}

pub struct Bus(pub Ptr);
impl Bus {
    pub fn user() -> Option<Self> {
        let mut raw = ptr::null_mut();
        (unsafe { sd_bus_open_user(&mut raw) } >= 0).then_some(Self(raw))
    }

    pub fn system() -> Option<Self> {
        let mut raw = ptr::null_mut();
        (unsafe { sd_bus_open_system(&mut raw) } >= 0).then_some(Self(raw))
    }
}
impl Drop for Bus {
    fn drop(&mut self) {
        unsafe {
            sd_bus_flush_close_unref(self.0);
        }
    }
}

impl Bus {
    /// Whether a message comes from the program that owns `name`. A match rule does not tell: anybody
    /// may send a signal straight to a connection, whatever it listens for.
    pub fn sent_by(&self, msg: &Message, name: &CStr) -> bool {
        // SAFETY: the message is valid, and the arguments match their type codes.
        unsafe {
            let sender = text(sd_bus_message_get_sender(msg.0));
            let mut reply = ptr::null_mut();
            let code = sd_bus_call_method(
                self.0,
                c"org.freedesktop.DBus".as_ptr(),
                c"/org/freedesktop/DBus".as_ptr(),
                c"org.freedesktop.DBus".as_ptr(),
                c"GetNameOwner".as_ptr(),
                ptr::null_mut(),
                &mut reply,
                c"s".as_ptr(),
                name.as_ptr(),
            );
            if code < 0 || reply.is_null() {
                return false;
            }
            let reply = Message(reply);
            !sender.is_empty() && Value::read(&reply).is_some_and(|owner| owner.text() == sender)
        }
    }
}

/// A channel to a thread that serves a bus: a message interrupts its waiting.
pub struct Outbox<T> {
    tx: mpsc::Sender<T>,
    bell: Arc<OwnedFd>,
}
pub struct Inbox<T> {
    rx: mpsc::Receiver<T>,
    bell: Arc<OwnedFd>,
}

pub fn channel<T>() -> std::io::Result<(Outbox<T>, Inbox<T>)> {
    // SAFETY: a new descriptor that nothing else owns.
    let bell = unsafe {
        match libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) {
            -1 => return Err(std::io::Error::last_os_error()),
            fd => Arc::new(OwnedFd::from_raw_fd(fd)),
        }
    };
    let (tx, rx) = mpsc::channel();
    Ok((
        Outbox {
            tx,
            bell: bell.clone(),
        },
        Inbox { rx, bell },
    ))
}

impl<T> Outbox<T> {
    pub fn send(&self, message: T) {
        if self.tx.send(message).is_ok() {
            self.ring();
        }
    }
    fn ring(&self) {
        let one = 1u64;
        unsafe {
            libc::write(self.bell.as_raw_fd(), (&raw const one).cast(), 8);
        }
    }
}
// The thread notices that nobody is left.
impl<T> Drop for Outbox<T> {
    fn drop(&mut self) {
        self.tx = mpsc::channel().0;
        self.ring();
    }
}

impl<T> Inbox<T> {
    pub fn try_recv(&self) -> Result<T, mpsc::TryRecvError> {
        self.rx.try_recv()
    }

    /// Waits for a message or for something on the bus.
    pub fn wait(&self, bus: &Bus) -> bool {
        // SAFETY: both descriptors stay open for the length of the call.
        unsafe {
            let events = sd_bus_get_events(bus.0);
            let fd = sd_bus_get_fd(bus.0);
            if events < 0 || fd < 0 {
                return false;
            }
            let mut fds = [
                libc::pollfd {
                    fd,
                    events: events as i16,
                    revents: 0,
                },
                libc::pollfd {
                    fd: self.bell.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            let mut timeout_usec = u64::MAX;
            let timeout_ms = if sd_bus_get_timeout(bus.0, &mut timeout_usec) < 0 {
                return false;
            } else if timeout_usec == u64::MAX {
                -1
            } else {
                let mut now: libc::timespec = std::mem::zeroed();
                libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now);
                let now_usec = (now.tv_sec as u64)
                    .saturating_mul(1_000_000)
                    .saturating_add((now.tv_nsec as u64) / 1_000);
                let rem_ms = timeout_usec.saturating_sub(now_usec).div_ceil(1_000);
                rem_ms.min(c_int::MAX as u64) as c_int
            };
            if libc::poll(fds.as_mut_ptr(), 2, timeout_ms) < 0
                && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted
            {
                return false;
            }
            let mut count = 0u64;
            libc::read(self.bell.as_raw_fd(), (&raw mut count).cast(), 8);
        }
        true
    }
}

pub struct Message(pub Ptr);
impl Drop for Message {
    fn drop(&mut self) {
        unsafe {
            sd_bus_message_unref(self.0);
        }
    }
}

/// A borrowed C string from a message, empty when the field is missing.
pub fn text(s: Str) -> String {
    if s.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned()
    }
}

/// `sd_bus_error`
#[repr(C)]
struct Failure {
    name: Str,
    message: Str,
    free: c_int,
}

fn check(code: c_int) -> Result<c_int, String> {
    if code < 0 {
        Err(std::io::Error::from_raw_os_error(-code).to_string())
    } else {
        Ok(code)
    }
}

/// Returns the first string argument of a message, if present.
pub fn first_string(msg: &Message) -> Option<String> {
    let mut raw: Str = ptr::null();
    // SAFETY: `raw` receives a borrowed pointer valid while `msg` lives.
    if unsafe { sd_bus_message_read_basic(msg.0, b's' as c_char, (&raw mut raw).cast()) } > 0
        && !raw.is_null()
    {
        Some(text(raw))
    } else {
        None
    }
}

struct SharedBus(Bus);
// SAFETY: whoever takes it out of its slot is the only one using it.
unsafe impl Send for SharedBus {}

static USER_BUS: Mutex<Option<SharedBus>> = Mutex::new(None);
static SYSTEM_BUS: Mutex<Option<SharedBus>> = Mutex::new(None);

fn with_shared_bus<R>(
    user: bool,
    f: impl Fn(&Bus) -> Result<R, (c_int, String)>,
) -> Result<R, String> {
    let slot = if user { &USER_BUS } else { &SYSTEM_BUS };
    let slot = || slot.lock().unwrap_or_else(|e| e.into_inner());
    // Taken out, not locked: pairing or a password prompt keeps a call waiting for minutes, and
    // answering it takes other calls. Those open a connection of their own meanwhile.
    let mut kept = slot().take();
    loop {
        let reused = kept.is_some();
        let bus = match kept.take() {
            Some(bus) => bus,
            None => SharedBus(
                if user { Bus::user() } else { Bus::system() }
                    .ok_or("the message bus is not available")?,
            ),
        };
        let result = f(&bus.0);
        if let Err((code, _)) = &result
            && matches!(
                -code,
                libc::ECONNRESET | libc::EPIPE | libc::ENOTCONN | libc::ESHUTDOWN | libc::EBADF
            )
        {
            // The bus went away since the last call.
            if reused {
                continue;
            }
        } else {
            *slot() = Some(bus);
        }
        return result.map_err(|(_, message)| message);
    }
}

/// What `busctl --json=short` does with these words, without starting it: `call` and
/// `set-property` on the system bus, or with `--user` on the session's.
pub fn busctl(words: &[&str], seconds: u64) -> Result<Json, String> {
    let (options, words): (Vec<&str>, Vec<&str>) =
        words.iter().partition(|word| word.starts_with("--"));
    let (name, path, interface, member, args) = match words[..] {
        ["call", name, path, interface, member, ref args @ ..] => {
            (name, path, interface, member, args.to_vec())
        }
        ["set-property", name, path, interface, key, kind, value] => (
            name,
            path,
            "org.freedesktop.DBus.Properties",
            "Set",
            vec!["ssv", interface, key, kind, value],
        ),
        _ => return Err("unknown bus call".into()),
    };
    let user = options.contains(&"--user");
    let c = |word: &str| CString::new(word).map_err(|err| err.to_string());
    let (name, path, interface, member) = (c(name)?, c(path)?, c(interface)?, c(member)?);
    with_shared_bus(user, |bus| {
        let mut raw = ptr::null_mut();
        // SAFETY: the strings outlive every call, `raw` is only owned once it was created, and
        // `append` passes storage of the type sd-bus documents for each kind.
        unsafe {
            check(sd_bus_message_new_method_call(
                bus.0,
                &mut raw,
                name.as_ptr(),
                path.as_ptr(),
                interface.as_ptr(),
                member.as_ptr(),
            ))
            .map_err(|e| (0, e))?;
            let call = Message(raw);
            check(sd_bus_message_set_allow_interactive_authorization(
                call.0, 1,
            ))
            .map_err(|e| (0, e))?;
            let append = |kind: u8, word: &str| -> Result<(), String> {
                let bad = |_| format!("bad argument {word}");
                let (text, flag, number);
                let value: *const c_void = match kind {
                    b'b' => {
                        flag = c_int::from(word.parse::<bool>().map_err(|_| bad(()))?);
                        (&raw const flag).cast()
                    }
                    b'x' => {
                        number = word.parse::<i64>().map_err(|_| bad(()))?;
                        (&raw const number).cast()
                    }
                    b's' | b'o' => {
                        text = c(word)?;
                        text.as_ptr().cast()
                    }
                    _ => return Err(bad(())),
                };
                check(sd_bus_message_append_basic(call.0, kind as c_char, value)).map(drop)
            };
            let mut args = args.iter().copied();
            let kinds = args.next().unwrap_or_default();
            let mut next = || args.next().ok_or_else(|| "too few arguments".to_string());
            for kind in kinds.bytes() {
                if kind != b'v' {
                    append(kind, next().map_err(|e| (0, e))?).map_err(|e| (0, e))?;
                    continue;
                }
                let (inner, value) = (
                    next().map_err(|e| (0, e))?,
                    next().map_err(|e| (0, e))?,
                );
                let contents = c(inner).map_err(|e| (0, e))?;
                check(sd_bus_message_open_container(
                    call.0,
                    b'v' as c_char,
                    contents.as_ptr(),
                ))
                .map_err(|e| (0, e))?;
                append(inner.bytes().next().unwrap_or_default(), value).map_err(|e| (0, e))?;
                check(sd_bus_message_close_container(call.0)).map_err(|e| (0, e))?;
            }
            let mut failure = Failure {
                name: ptr::null(),
                message: ptr::null(),
                free: 0,
            };
            let mut raw = ptr::null_mut();
            let code = sd_bus_call(
                bus.0,
                call.0,
                seconds.max(1) * 1_000_000,
                &mut failure,
                &mut raw,
            );
            let said = text(failure.message);
            sd_bus_error_free(&mut failure);
            check(code).map_err(|err| (code, if said.is_empty() { err } else { said }))?;
            let reply = Message(raw);
            Ok(json!({"data": std::iter::from_fn(|| json(reply.0)).collect::<Vec<_>>()}))
        }
    })
}

/// The next value as `busctl` prints it: dictionaries are objects, variants `{"data": …}`.
fn json(msg: Ptr) -> Option<Json> {
    let (mut kind, mut contents): (c_char, Str) = (0, ptr::null());
    // SAFETY: a container that was entered is left again, and `contents` belongs to the message.
    unsafe {
        if sd_bus_message_peek_type(msg, &mut kind, &mut contents) <= 0 {
            return None;
        }
        let kind = kind as u8;
        if !matches!(kind, b'a' | b'r' | b'e' | b'v') {
            // Borrowed, like the containers `Value::read` goes into.
            let msg = std::mem::ManuallyDrop::new(Message(msg));
            if kind == b'd' {
                let mut n = 0f64;
                return (sd_bus_message_read_basic(msg.0, b'd' as c_char, (&raw mut n).cast()) > 0)
                    .then(|| n.into());
            }
            return Some(match Value::read(&msg)? {
                Value::Number(n) if kind == b'b' => (n != 0).into(),
                Value::Number(n) => n.into(),
                Value::Text(s) => s.into(),
                _ => return None,
            });
        }
        let dictionary = kind == b'a' && *contents as u8 == b'{';
        if sd_bus_message_enter_container(msg, kind as c_char, contents) <= 0 {
            return None;
        }
        let mut items: Vec<Json> = std::iter::from_fn(|| json(msg)).collect();
        if sd_bus_message_exit_container(msg) < 0 {
            return None;
        }
        Some(match kind {
            b'v' => json!({"data": items.pop()?}),
            _ if dictionary => items
                .into_iter()
                .filter_map(|mut entry| {
                    let value = entry.get_mut(1)?.take();
                    let key = &entry[0];
                    Some((
                        key.as_str().map_or_else(|| key.to_string(), Into::into),
                        value,
                    ))
                })
                .collect::<serde_json::Map<_, _>>()
                .into(),
            _ => items.into(),
        })
    }
}

#[test]
fn bus_calls_answer_in_the_shape_of_busctl() {
    const DBUS: &str = "org.freedesktop.DBus";
    assert!(busctl(&["monitor"], 1).is_err());
    // A build host may have no session bus.
    let Ok(names) = busctl(&["--user", "call", DBUS, "/", DBUS, "ListNames"], 5) else {
        return;
    };
    assert!(names["data"][0].as_array().unwrap().contains(&json!(DBUS)));
    let has = |name| {
        busctl(
            &["--user", "call", DBUS, "/", DBUS, "NameHasOwner", "s", name],
            5,
        )
    };
    assert_eq!(has(DBUS).unwrap(), json!({"data": [true]}));
    assert_eq!(has("org.example.Nobody").unwrap(), json!({"data": [false]}));
    let properties = "org.freedesktop.DBus.Properties";
    let path = "/org/freedesktop/DBus";
    let all = busctl(
        &[
            "--user", "call", DBUS, path, properties, "GetAll", "s", DBUS,
        ],
        5,
    )
    .unwrap();
    assert!(all["data"][0]["Interfaces"]["data"].is_array());
    let failed = busctl(&["--user", "call", DBUS, "/", DBUS, "Nothing"], 5).unwrap_err();
    assert!(!failed.is_empty());
}

#[test]
fn a_call_that_waits_does_not_hold_up_others() {
    let (started, inside) = mpsc::channel();
    let (release, wait) = mpsc::channel::<()>();
    let slow = std::thread::spawn(move || {
        with_shared_bus(true, |_| {
            started.send(()).unwrap();
            wait.recv().unwrap();
            Ok(())
        })
    });
    // A build host may have no session bus.
    if inside.recv().is_err() {
        return;
    }
    let (done, second) = mpsc::channel();
    std::thread::spawn(move || done.send(with_shared_bus(true, |_| Ok(())).is_ok()));
    let answered = second.recv_timeout(std::time::Duration::from_secs(5));
    release.send(()).unwrap();
    slow.join().unwrap().unwrap();
    assert_eq!(answered, Ok(true));
}

/// Any D-Bus value. Variants are unwrapped; structs, arrays and dict entries are all lists.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Text(String),
    Number(i64),
    Bytes(Vec<u8>),
    List(Vec<Value>),
}

impl Value {
    /// Reads the next value, or `None` at the end of a container or on malformed data.
    pub fn read(msg: &Message) -> Option<Self> {
        let msg = msg.0;
        let (mut kind, mut contents): (c_char, Str) = (0, ptr::null());
        // SAFETY: each branch passes storage of the type sd-bus documents for `kind`.
        unsafe {
            if sd_bus_message_peek_type(msg, &mut kind, &mut contents) <= 0 {
                return None;
            }
            macro_rules! number {
                ($t:ty) => {{
                    let mut n: $t = Default::default();
                    if sd_bus_message_read_basic(msg, kind, (&raw mut n).cast()) <= 0 {
                        return None;
                    }
                    Some(Self::Number(n as i64))
                }};
            }
            match kind as u8 {
                b'y' => number!(u8),
                b'b' => number!(c_int),
                b'n' => number!(i16),
                b'q' => number!(u16),
                b'i' => number!(i32),
                b'u' => number!(u32),
                b'x' => number!(i64),
                b't' => number!(u64),
                b'd' => number!(f64),
                b's' | b'o' | b'g' => {
                    let mut s: Str = ptr::null();
                    if sd_bus_message_read_basic(msg, kind, (&raw mut s).cast()) <= 0 {
                        return None;
                    }
                    Some(Self::Text(text(s)))
                }
                b'a' if CStr::from_ptr(contents) == c"y" => {
                    let (mut data, mut size) = (ptr::null(), 0);
                    if sd_bus_message_read_array(msg, b'y' as c_char, &mut data, &mut size) < 0 {
                        return None;
                    }
                    Some(Self::Bytes(if size == 0 {
                        vec![]
                    } else {
                        std::slice::from_raw_parts(data.cast(), size).to_vec()
                    }))
                }
                b'a' | b'r' | b'e' | b'v' => {
                    if sd_bus_message_enter_container(msg, kind, contents) <= 0 {
                        return None;
                    }
                    // Borrowed view: ManuallyDrop prevents double-unref even on unwind.
                    let inner = std::mem::ManuallyDrop::new(Message(msg));
                    let mut list: Vec<Self> = std::iter::from_fn(|| Self::read(&inner)).collect();
                    if sd_bus_message_exit_container(msg) < 0 {
                        return None;
                    }
                    if kind as u8 == b'v' {
                        list.pop()
                    } else {
                        Some(Self::List(list))
                    }
                }
                _ => None,
            }
        }
    }

    pub fn list(&self) -> &[Self] {
        if let Self::List(l) = self { l } else { &[] }
    }
    pub fn number(&self) -> Option<i64> {
        if let Self::Number(n) = self {
            Some(*n)
        } else {
            None
        }
    }
    pub fn text(&self) -> &str {
        if let Self::Text(s) = self { s } else { "" }
    }

    /// Looks a key up in a dictionary.
    pub fn get(&self, key: &str) -> Option<&Self> {
        self.list().iter().find_map(|entry| match entry.list() {
            [k, v] if k.text() == key => Some(v),
            _ => None,
        })
    }
}
