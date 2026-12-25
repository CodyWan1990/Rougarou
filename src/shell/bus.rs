//! sd-bus bindings shared by the services the shell offers and talks to.
use std::{
    ffi::{CStr, c_char, c_int, c_void},
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    ptr,
    sync::{Arc, mpsc},
};

pub type Ptr = *mut c_void;
pub type Str = *const c_char;

#[link(name = "systemd")]
unsafe extern "C" {
    fn sd_bus_open_system(bus: *mut Ptr) -> c_int;
    fn sd_bus_open_user(bus: *mut Ptr) -> c_int;
    fn sd_bus_flush_close_unref(bus: Ptr) -> Ptr;
    fn sd_bus_message_unref(msg: Ptr) -> Ptr;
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
    pub fn sd_bus_wait(bus: Ptr, timeout: u64) -> c_int;
    pub fn sd_bus_set_method_call_timeout(bus: Ptr, usec: u64) -> c_int;
    pub fn sd_bus_message_get_path(msg: Ptr) -> Str;
    pub fn sd_bus_message_get_sender(msg: Ptr) -> Str;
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
            // Now and then anyway, for calls nobody answers.
            if libc::poll(fds.as_mut_ptr(), 2, 1000) < 0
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
