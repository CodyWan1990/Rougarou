//! The lock screen: a surface over every output that takes a password.
//!
//! The compositor does the locking. It shows nothing but these surfaces until this client asks it to unlock,
//! which happens only after PAM accepted the password, or during the grace period after locking on its own. If the shell dies meanwhile the session stays locked,
//! and the next shell takes the lock over.
use super::*;
use bus::{
    Bus, Message, sd_bus_call_method, sd_bus_message_get_interface, sd_bus_message_get_member,
    sd_bus_message_get_path, sd_bus_message_read, sd_bus_process, sd_bus_wait, text,
};
use draw::Rect;
use preferences::catalog::tr;
use smithay_client_toolkit::{
    seat::pointer::{CursorIcon, PointerEvent, PointerEventKind},
    session_lock::{
        SessionLock, SessionLockHandler, SessionLockSurface, SessionLockSurfaceConfigure,
    },
};
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    io::Read,
    os::fd::{BorrowedFd, OwnedFd},
    process::{Child, Command, Stdio},
    ptr,
    sync::{Arc, Mutex, mpsc},
    thread::JoinHandle,
};
use style::{FONT_BODY, FONT_CAPTION, SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XS};
use ui::Action;
use view::{Variant, View};
use wayland_client::protocol::wl_surface::WlSurface;

/// The PAM service to ask. Every distribution has it, and an unknown one would refuse every password.
const SERVICE: &CStr = c"login";
const LONGEST: usize = 512;
/// How much a picture of the desktop is blurred at least.
const LEAST_BLUR: f64 = 0.375;

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct Config {
    pub enabled: bool,
    pub allow_empty_password: bool,
    pub lock_before_suspend: bool,
    pub blur_intensity: f64,
    pub tint_intensity: f64,
    /// Shows a blurred picture of the desktop instead of the wallpaper.
    pub blurred_desktop: bool,
    pub grace_period_seconds: f64,
    pub wallpaper: String,
    /// Outputs that show the login box, the others stay black. Empty means all.
    pub monitors: Vec<String>,
}

/// The login box of one output, from `[lockscreen_widgets]`.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Place {
    #[serde(rename = "type")]
    kind: String,
    output: String,
    cx: f64,
    cy: f64,
    box_width: f64,
    settings: Look,
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(default)]
struct Look {
    layout: String,
    background_color: String,
    background_opacity: f64,
    background_radius: f64,
    input_opacity: f64,
    input_radius: f64,
    show_caps_lock: bool,
    show_keyboard_layout: bool,
    show_login_button: bool,
    show_media: bool,
    show_password_reveal: bool,
    show_session_buttons: bool,
    show_unlock_hint: bool,
    show_weather: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            layout: "regular".into(),
            background_color: "surface_variant".into(),
            background_opacity: 0.88,
            background_radius: 12.,
            input_opacity: 1.,
            input_radius: 6.,
            show_caps_lock: true,
            show_keyboard_layout: true,
            show_login_button: true,
            show_media: true,
            show_password_reveal: true,
            show_session_buttons: true,
            show_unlock_hint: true,
            show_weather: true,
        }
    }
}

/// The login boxes in `[lockscreen_widgets.widget]`. A broken entry must not cost the user the lock screen.
pub fn places(value: Option<&toml::Value>) -> Vec<Place> {
    value
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
        .filter_map(|(_, v)| v.clone().try_into::<Place>().ok())
        .filter(|p| p.kind == "login_box")
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Submit,
    Reveal,
    Session(usize),
}

fn zeroize_bytes(bytes: &mut [u8]) {
    for byte in bytes {
        // SAFETY: `byte` is a valid, aligned mutable byte reference.
        unsafe {
            ptr::write_volatile(byte, 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// The login and the full name line of who runs this.
pub fn account() -> Option<(CString, CString)> {
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut result: *mut libc::passwd = ptr::null_mut();
    let mut buf = vec![0u8; 4096];
    loop {
        // SAFETY: `pwd`, `buf`, and `result` are valid writable buffers for `getpwuid_r`.
        let rc = unsafe {
            libc::getpwuid_r(
                libc::getuid(),
                &mut pwd,
                buf.as_mut_ptr().cast(),
                buf.len(),
                &mut result,
            )
        };
        if rc == libc::ERANGE && buf.len() < 1024 * 1024 {
            buf.resize(buf.len() * 2, 0);
            continue;
        }
        if rc != 0 || result.is_null() || pwd.pw_name.is_null() {
            return None;
        }
        let text = |p: *const c_char| {
            if p.is_null() {
                CString::default()
            } else {
                // SAFETY: `getpwuid_r` wrote NUL-terminated strings inside `buf`.
                unsafe { CStr::from_ptr(p) }.to_owned()
            }
        };
        return Some((text(pwd.pw_name), text(pwd.pw_gecos)));
    }
}

/// What was typed, wiped from memory when it is no longer needed.
pub(super) struct Secret(String);

impl Secret {
    // Never grows, so no copies are left behind.
    pub fn new() -> Self {
        Self(String::with_capacity(LONGEST))
    }
    pub fn text(&self) -> &str {
        &self.0
    }
    pub fn cut(&mut self, at: usize) {
        // SAFETY: zeros are valid UTF-8, and `at` is a character boundary.
        zeroize_bytes(unsafe { &mut self.0.as_mut_vec()[at..] });
        self.0.truncate(at);
    }
    pub fn push(&mut self, text: &str) {
        if self.0.len() + text.len() <= LONGEST && !text.chars().any(char::is_control) {
            self.0.push_str(text);
        }
    }
    pub fn pop(&mut self) {
        if let Some((at, _)) = self.0.char_indices().next_back() {
            self.cut(at);
        }
    }
}
impl Drop for Secret {
    fn drop(&mut self) {
        self.cut(0);
    }
}

struct Screen {
    // First, so its protocol objects go before the surface they belong to.
    extra: wayland::Extra,
    surface: SessionLockSurface,
    output: WlOutput,
    size: (u32, u32),
    scale: f64,
    dirty: bool,
    pointer: Option<(f64, f64)>,
    hits: Vec<ui::Hit>,
}

/// How a lock that waits for a picture of the desktop is to start.
#[derive(Clone, Copy, Default)]
pub struct Wish {
    suspend: bool,
    /// Nobody asked for it: it came from being away.
    idle: bool,
}

/// The time during which moving or typing is enough to unlock.
struct Grace {
    until: Duration,
    /// Where the pointer was at first. A nudge does not count.
    rest: Option<(f64, f64)>,
}

impl Grace {
    fn new(seconds: f64) -> Option<Self> {
        // Not `min`, which would make the most of a value that is no number.
        let long = Duration::try_from_secs_f64(seconds.clamp(0., 60.)).ok()?;
        (!long.is_zero()).then(|| Self {
            until: awake() + long,
            rest: None,
        })
    }
    fn holds(&self) -> bool {
        awake() < self.until
    }
    /// Whether what the pointer did means that somebody is there.
    fn woken(&mut self, kind: &PointerEventKind, (x, y): (f64, f64)) -> bool {
        match kind {
            // The pointer enters by itself as the lock screen appears below it.
            PointerEventKind::Enter { .. } => {
                self.rest = Some((x, y));
                false
            }
            PointerEventKind::Motion { .. } => {
                let (from, to) = *self.rest.get_or_insert((x, y));
                (x - from).hypot(y - to) > 8.
            }
            PointerEventKind::Press { .. } | PointerEventKind::Axis { .. } => true,
            _ => false,
        }
    }
}

/// Time since the start, also what the system slept through: nobody may wake it into an old grace period.
fn awake() -> Duration {
    // SAFETY: `now` is a valid place for the answer, and all zeros is a valid `timespec`.
    let now = unsafe {
        let mut now: libc::timespec = std::mem::zeroed();
        libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now);
        now
    };
    Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
}

type Pictures = (
    Option<wallpaper::Image>,
    Vec<(WlOutput, wallpaper::Image)>,
);

pub struct Lock {
    session: SessionLock,
    screens: Vec<Screen>,
    password: Secret,
    compose: Option<xkb::compose::State>,
    reveal: bool,
    checking: Option<(Child, Instant)>,
    error: String,
    /// Suspend as soon as the screen is locked.
    suspend: bool,
    grace: Option<Grace>,
    loading: Option<JoinHandle<Pictures>>,
    /// The wallpaper, and the desktop of the monitors that were captured.
    pictures: Pictures,
}

impl Lock {
    fn dirty(&mut self) {
        for s in &mut self.screens {
            s.dirty = true;
        }
    }
    /// Whether a thread or process is at work for it.
    pub fn busy(&self) -> bool {
        self.loading.is_some() || self.checking.is_some() || self.grace.is_some()
    }
    /// Whether the compositor has confirmed that nothing else is on screen.
    pub fn locked(&self) -> bool {
        self.session.is_locked()
    }
}

/// Shrinks a picture and blurs it in O(W*H) using a sliding-window box blur.
fn soften(image: wallpaper::Image, intensity: f64) -> wallpaper::Image {
    let radius = (intensity.clamp(0., 1.) * 8.).round() as usize;
    let by = (image.h as usize / 360).max(1);
    if radius == 0 {
        return image;
    }
    let down = image.downsample(by);
    let (w, h, mut pixels) = (down.w as usize, down.h as usize, down.pixels);
    let mut scratch = vec![0u32; w * h];
    for _ in 0..3 {
        // Horizontal sliding window
        for y in 0..h {
            let row = y * w;
            let mut sum = [0u32; 4];
            let hi0 = radius.min(w - 1);
            for x in 0..=hi0 {
                let b = pixels[row + x].to_be_bytes();
                for i in 0..4 {
                    sum[i] += u32::from(b[i]);
                }
            }
            let mut count = (hi0 + 1) as u32;
            scratch[row] = u32::from_be_bytes(sum.map(|s| (s / count) as u8));
            for x in 1..w {
                if x + radius < w {
                    let b = pixels[row + x + radius].to_be_bytes();
                    for i in 0..4 {
                        sum[i] += u32::from(b[i]);
                    }
                    count += 1;
                }
                if x > radius {
                    let b = pixels[row + x - radius - 1].to_be_bytes();
                    for i in 0..4 {
                        sum[i] -= u32::from(b[i]);
                    }
                    count -= 1;
                }
                scratch[row + x] = u32::from_be_bytes(sum.map(|s| (s / count) as u8));
            }
        }
        // Vertical sliding window
        for x in 0..w {
            let mut sum = [0u32; 4];
            let hi0 = radius.min(h - 1);
            for y in 0..=hi0 {
                let b = scratch[y * w + x].to_be_bytes();
                for i in 0..4 {
                    sum[i] += u32::from(b[i]);
                }
            }
            let mut count = (hi0 + 1) as u32;
            pixels[x] = u32::from_be_bytes(sum.map(|s| (s / count) as u8));
            for y in 1..h {
                if y + radius < h {
                    let b = scratch[(y + radius) * w + x].to_be_bytes();
                    for i in 0..4 {
                        sum[i] += u32::from(b[i]);
                    }
                    count += 1;
                }
                if y > radius {
                    let b = scratch[(y - radius - 1) * w + x].to_be_bytes();
                    for i in 0..4 {
                        sum[i] -= u32::from(b[i]);
                    }
                    count -= 1;
                }
                pixels[y * w + x] = u32::from_be_bytes(sum.map(|s| (s / count) as u8));
            }
        }
    }
    wallpaper::Image {
        pixels,
        w: w as i32,
        h: h as i32,
    }
}

// ---- Password check, in a process of its own: PAM modules may block, crash or leave state behind. ----

#[repr(C)]
struct PamMessage {
    style: c_int,
    text: *const c_char,
}
#[repr(C)]
struct PamResponse {
    text: *mut c_char,
    code: c_int,
}
#[repr(C)]
struct PamConv {
    talk:
        extern "C" fn(c_int, *const *const PamMessage, *mut *mut PamResponse, *mut c_void) -> c_int,
    data: *mut c_void,
}

#[link(name = "pam")]
unsafe extern "C" {
    fn pam_start_confdir(
        service: *const c_char,
        user: *const c_char,
        conv: *const PamConv,
        dir: *const c_char,
        pam: *mut *mut c_void,
    ) -> c_int;
    fn pam_authenticate(pam: *mut c_void, flags: c_int) -> c_int;
    fn pam_acct_mgmt(pam: *mut c_void, flags: c_int) -> c_int;
    fn pam_setcred(pam: *mut c_void, flags: c_int) -> c_int;
    fn pam_strerror(pam: *mut c_void, code: c_int) -> *const c_char;
    fn pam_end(pam: *mut c_void, status: c_int) -> c_int;
}
const PAM_SUCCESS: c_int = 0;
const PAM_BUF_ERR: c_int = 5;
const PAM_AUTH_ERR: c_int = 7;
const PAM_AUTHINFO_UNAVAIL: c_int = 9;
const PAM_CONV_ERR: c_int = 19;
const PAM_REFRESH_CRED: c_int = 0x10;

struct Talk {
    password: Option<CString>,
    sent: bool,
    said: String,
}

impl Drop for Talk {
    fn drop(&mut self) {
        if let Some(password) = self.password.take() {
            let mut bytes = password.into_bytes();
            zeroize_bytes(&mut bytes);
        }
    }
}

/// Answers one password prompt. A second one would be for something else, such as a new password.
extern "C" fn talk(
    count: c_int,
    messages: *const *const PamMessage,
    out: *mut *mut PamResponse,
    data: *mut c_void,
) -> c_int {
    if count <= 0 || messages.is_null() || out.is_null() || data.is_null() {
        return PAM_CONV_ERR;
    }
    // SAFETY: PAM passes `count` messages and the `Talk` given to it, and frees the answers itself.
    unsafe {
        let talk = &mut *data.cast::<Talk>();
        let answers = libc::calloc(count as usize, size_of::<PamResponse>()).cast::<PamResponse>();
        if answers.is_null() {
            return PAM_BUF_ERR;
        }
        let fail = |code| {
            for i in 0..count as usize {
                let p = (*answers.add(i)).text;
                if !p.is_null() {
                    let len = libc::strlen(p);
                    zeroize_bytes(std::slice::from_raw_parts_mut(p.cast::<u8>(), len));
                    libc::free(p.cast());
                }
            }
            libc::free(answers.cast());
            code
        };
        for i in 0..count as usize {
            let Some(message) = (*messages.add(i)).as_ref() else {
                return fail(PAM_CONV_ERR);
            };
            let answer = match message.style {
                1 if !talk.sent => {
                    talk.sent = true;
                    match talk.password.as_ref() {
                        Some(p) => p.as_ptr(),
                        None => return fail(PAM_CONV_ERR),
                    }
                }
                2 => c"".as_ptr(),
                3 | 4 => {
                    talk.said = text(message.text);
                    continue;
                }
                _ => return fail(PAM_CONV_ERR),
            };
            let copy = libc::strdup(answer);
            if copy.is_null() {
                return fail(PAM_BUF_ERR);
            }
            (*answers.add(i)).text = copy;
        }
        *out = answers;
    }
    PAM_SUCCESS
}

/// Whether this is the current user's password, or why not. `dir` replaces the system's PAM configuration in tests.
fn authenticate(password: CString, dir: Option<&CStr>) -> std::result::Result<(), String> {
    let mut talking = Talk {
        password: Some(password),
        sent: false,
        said: String::new(),
    };
    let conv = PamConv {
        talk,
        data: (&raw mut talking).cast(),
    };
    let mut pam = ptr::null_mut();
    let Some((user, _)) = account() else {
        return Err(tr("auth.pam.user-unavailable").into());
    };
    // SAFETY: `conv` and `talking` outlive the handle, which is closed below.
    let (code, reason) = unsafe {
        if pam_start_confdir(
            SERVICE.as_ptr(),
            user.as_ptr(),
            &conv,
            dir.map_or(ptr::null(), CStr::as_ptr),
            &mut pam,
        ) != PAM_SUCCESS
            || pam.is_null()
        {
            return Err(tr("auth.pam.start-failed").into());
        }
        let mut code = pam_authenticate(pam, 0);
        if code == PAM_SUCCESS {
            // Without root the account data may be out of reach. The password was right all the same.
            let account = pam_acct_mgmt(pam, 0);
            if account != PAM_AUTHINFO_UNAVAIL {
                code = account;
            }
        }
        if code == PAM_SUCCESS {
            let cred = pam_setcred(pam, PAM_REFRESH_CRED);
            if cred != PAM_SUCCESS {
                tracing::warn!(cred, "pam_setcred failed");
            }
        }
        let reason = text(pam_strerror(pam, code));
        let end = pam_end(pam, code);
        if end != PAM_SUCCESS {
            tracing::warn!(end, "pam_end returned error");
        }
        (code, reason)
    };
    let said = std::mem::take(&mut talking.said);
    drop(talking);
    match code {
        PAM_SUCCESS => Ok(()),
        _ if !said.is_empty() => Err(said),
        PAM_AUTH_ERR => Err(tr("auth.pam.authentication-failed").into()),
        _ => Err(reason),
    }
}

/// `rougarou check-password`: reads a password and exits with 0 only if it is right.
pub fn helper() -> ! {
    crate::restrict_process_memory_strict();
    let mut buf = [0u8; LONGEST + 1];
    let mut len = 0usize;
    let read_ok = loop {
        match std::io::stdin().read(&mut buf[len..]) {
            Ok(0) => break true,
            Ok(n) => {
                len += n;
                if len > LONGEST {
                    break false;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break false,
        }
    };
    let result = if read_ok && len <= LONGEST {
        match CString::new(&buf[..len]) {
            Ok(password) => {
                zeroize_bytes(&mut buf);
                authenticate(password, None)
            }
            Err(_) => {
                zeroize_bytes(&mut buf);
                Err(String::new())
            }
        }
    } else {
        zeroize_bytes(&mut buf);
        Err(String::new())
    };
    if let Err(reason) = &result {
        print!("{reason}");
        let _ = std::io::stdout().flush();
    }
    std::process::exit(i32::from(result.is_err()))
}

fn check(password: &str) -> std::io::Result<Child> {
    // This link leads to the running program even after an update has replaced the file.
    let mut child = Command::new("/proc/self/exe")
        .arg("check-password")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    // Closing the pipe marks the end. A password always fits into it.
    let sent = child
        .stdin
        .take()
        .map_or(Ok(()), |mut pipe| pipe.write_all(password.as_bytes()));
    if let Err(error) = sent {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    Ok(child)
}

// ---- logind: the system going to sleep, and `loginctl lock-session`. ----

enum Event {
    Sleep(bool),
    Lock,
    Unlock,
}

/// Holds sleep back until the screen is locked.
#[derive(Default)]
pub struct Guard {
    rx: Option<mpsc::Receiver<Event>>,
    delay: Arc<Mutex<Option<OwnedFd>>>,
    sleeping: bool,
}

const LOGIND: &CStr = c"org.freedesktop.login1";
const LOGIND_PATH: &CStr = c"/org/freedesktop/login1";
const MANAGER: &CStr = c"org.freedesktop.login1.Manager";

fn delay_sleep(bus: &Bus) -> Option<OwnedFd> {
    let (mut reply, mut fd) = (ptr::null_mut(), -1 as c_int);
    // SAFETY: the arguments match their type codes. The descriptor belongs to the reply, so it is duplicated.
    unsafe {
        if sd_bus_call_method(
            bus.0,
            LOGIND.as_ptr(),
            LOGIND_PATH.as_ptr(),
            MANAGER.as_ptr(),
            c"Inhibit".as_ptr(),
            ptr::null_mut(),
            &mut reply,
            c"ssss".as_ptr(),
            c"sleep".as_ptr(),
            c"Rougarou".as_ptr(),
            c"Lock the screen first".as_ptr(),
            c"delay".as_ptr(),
        ) < 0
        {
            return None;
        }
        let reply = Message(reply);
        if sd_bus_message_read(reply.0, c"h".as_ptr(), &mut fd) <= 0 || fd < 0 {
            return None;
        }
        BorrowedFd::borrow_raw(fd).try_clone_to_owned().ok()
    }
}

/// The session this process is in, as logind calls it.
fn own_session(bus: &Bus) -> Option<String> {
    let mut reply = ptr::null_mut();
    // SAFETY: the arguments match their type codes and outlive the call.
    unsafe {
        if sd_bus_call_method(
            bus.0,
            LOGIND.as_ptr(),
            LOGIND_PATH.as_ptr(),
            MANAGER.as_ptr(),
            c"GetSessionByPID".as_ptr(),
            ptr::null_mut(),
            &mut reply,
            c"u".as_ptr(),
            0u32,
        ) < 0
        {
            return None;
        }
    }
    Some(bus::Value::read(&Message(reply))?.text().to_owned())
}

/// Whether the end of the session leads to a login screen. One that was started from a console
/// leads back to that console, where the user is still logged in.
pub fn ends_at_login() -> bool {
    static ANSWER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ANSWER.get_or_init(|| {
        let read = || {
            let bus = Bus::system()?;
            // SAFETY: the arguments match their type codes and outlive the calls.
            unsafe {
                bus::sd_bus_set_method_call_timeout(bus.0, 500_000);
                let path = CString::new(own_session(&bus)?).ok()?;
                let mut reply = ptr::null_mut();
                if sd_bus_call_method(
                    bus.0,
                    LOGIND.as_ptr(),
                    path.as_ptr(),
                    c"org.freedesktop.DBus.Properties".as_ptr(),
                    c"Get".as_ptr(),
                    ptr::null_mut(),
                    &mut reply,
                    c"ss".as_ptr(),
                    c"org.freedesktop.login1.Session".as_ptr(),
                    c"Service".as_ptr(),
                ) < 0
                {
                    return None;
                }
                Some(bus::Value::read(&Message(reply))?.text().to_owned())
            }
        };
        login_screen(&read().unwrap_or_default())
    })
}

/// Whether the PAM service that opened a session is that of a login screen.
fn login_screen(service: &str) -> bool {
    !matches!(service, "" | "login" | "remote" | "sshd" | "su" | "su-l")
}

fn watch(bus: &Bus, delay: &Mutex<Option<OwnedFd>>, tx: &mpsc::Sender<Event>) -> Option<()> {
    let hold = || {
        let next = delay_sleep(bus);
        if next.is_none() {
            tracing::warn!("cannot delay sleep; the screen may lock late");
        }
        *delay.lock().unwrap_or_else(|e| e.into_inner()) = next;
    };
    let session = own_session(bus).unwrap_or_default();
    // SAFETY: the arguments match their type codes and outlive the calls.
    unsafe {
        for rule in [c"type='signal',sender='org.freedesktop.login1',member='PrepareForSleep'", c"type='signal',sender='org.freedesktop.login1',interface='org.freedesktop.login1.Session'"] {
            if sd_bus_call_method(bus.0, c"org.freedesktop.DBus".as_ptr(), c"/org/freedesktop/DBus".as_ptr(), c"org.freedesktop.DBus".as_ptr(), c"AddMatch".as_ptr(),
                ptr::null_mut(), ptr::null_mut(), c"s".as_ptr(), rule.as_ptr()) < 0 { return None; }
        }
    }
    hold();
    loop {
        let mut raw = ptr::null_mut();
        let progress = unsafe { sd_bus_process(bus.0, &mut raw) };
        if progress < 0 {
            return None;
        }
        if !raw.is_null() {
            let msg = Message(raw);
            let (interface, member, path) = unsafe {
                (
                    text(sd_bus_message_get_interface(raw)),
                    text(sd_bus_message_get_member(raw)),
                    text(sd_bus_message_get_path(raw)),
                )
            };
            if !matches!(member.as_str(), "PrepareForSleep" | "Lock" | "Unlock") || !bus.sent_by(&msg, LOGIND) {
                continue;
            }
            let event = match (interface.as_str(), member.as_str()) {
                ("org.freedesktop.login1.Manager", "PrepareForSleep") => {
                    let start = bus::Value::read(&msg)?.number() == Some(1);
                    if !start {
                        hold();
                    }
                    Event::Sleep(start)
                }
                ("org.freedesktop.login1.Session", "Lock") if path == session => Event::Lock,
                ("org.freedesktop.login1.Session", "Unlock") if path == session => Event::Unlock,
                _ => continue,
            };
            tx.send(event).ok()?;
            listen::wake();
        }
        if progress == 0 && unsafe { sd_bus_wait(bus.0, u64::MAX) } < 0 {
            return None;
        }
    }
}

impl Guard {
    pub fn start() -> Self {
        let (tx, rx) = mpsc::channel();
        let delay = Arc::new(Mutex::new(None));
        let held = delay.clone();
        std::thread::spawn(move || {
            loop {
                if let Some(bus) = Bus::system() {
                    watch(&bus, &held, &tx);
                }
                tracing::warn!("lost logind; trying again");
                std::thread::sleep(Duration::from_secs(5));
            }
        });
        Self {
            rx: Some(rx),
            delay,
            sleeping: false,
        }
    }

    /// Lets the system sleep.
    fn release(&mut self) {
        self.sleeping = false;
        self.delay.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

// ---- The shell's side. ----

/// The session actions offered while locked. Custom commands need an unlocked session, and logging out
/// needs a login screen to end at.
fn actions(settings: &Settings) -> Vec<session::Entry> {
    allowed(settings, ends_at_login())
}

fn allowed(settings: &Settings, logout: bool) -> Vec<session::Entry> {
    let list = session::entries(settings);
    let suspends = list.iter().any(|e| e.action == "suspend");
    list.into_iter()
        .filter(|e| {
            !matches!(e.action.as_str(), "lock" | "command")
                && (logout || e.action != "logout")
                && !(e.action == "lock_and_suspend" && (suspends || !e.command.trim().is_empty()))
        })
        .map(|e| {
            let mut entry = e.clone();
            // Locked it is already.
            if entry.action == "lock_and_suspend" {
                entry.action = "suspend".into();
            }
            if entry.variant == Variant::Default {
                entry.variant = Variant::Outline;
            }
            entry
        })
        .collect()
}

/// What the login box shows besides the settings.
struct Page<'a> {
    name: &'a str,
    typed: &'a str,
    reveal: bool,
    busy: bool,
    ready: bool,
    /// No password is needed yet.
    grace: bool,
    caps: bool,
    layout: Option<String>,
    error: &'a str,
    media: Option<(&'a str, &'a str)>,
    weather: Option<(&'static str, String)>,
}

impl Page<'_> {
    /// Draws the login box and the message above it.
    fn draw(&self, v: &mut View, (w, h): (f64, f64)) {
        let settings = v.settings;
        let place = settings.login_boxes.iter().find(|p| p.output == self.name);
        let plain = Look::default();
        let look = place.map_or(&plain, |p| &p.settings);
        let regular = look.layout != "compact";
        let buttons = if regular && look.show_session_buttons {
            actions(settings)
        } else {
            vec![]
        };
        let info = regular && (look.show_media || look.show_weather);
        // Heights are those of the original: the rows share what is left of the panel.
        let floors = 38. + if info { 60. } else { 0. } + if buttons.is_empty() { 0. } else { 38. };
        let gaps = SPACE_SM * f64::from(u8::from(info) + u8::from(!buttons.is_empty()));
        let tall = floors + gaps + 2. * SPACE_LG + if regular { SPACE_MD } else { 0. };
        let scale = (tall - gaps - 2. * SPACE_LG) / floors;
        let most = (w - 2. * SPACE_LG).max(1.);
        let wide = match place {
            Some(p) if p.box_width > 0. => p.box_width.max(320.),
            _ => 810.,
        }
        .min(most);
        let (x, y) = match place {
            Some(p) if p.cx > 0. && p.cy > 0. => (p.cx - wide / 2., p.cy - tall / 2.),
            _ => ((w - wide) / 2., h - tall - 84.),
        };
        let (x, y) = (
            x.min(w - wide - SPACE_LG).max(SPACE_LG).round(),
            y.min(h - tall - SPACE_LG).max(SPACE_LG).round(),
        );
        let (body, small, row) = (FONT_BODY * scale, FONT_CAPTION * scale, 38. * scale);
        let role = |name: &str| settings.role(name);
        let opacity = look.background_opacity.clamp(0., 1.);
        let panel = |v: &View, rect: Rect| {
            let round = [settings.radius(look.background_radius.clamp(0., 32.)); 4];
            v.c.fill(
                rect,
                round,
                style::alpha(
                    settings
                        .spec(&look.background_color)
                        .unwrap_or_else(|| role("surface_variant")),
                    opacity,
                ),
            );
            v.c.border(rect, round, 1., style::alpha(role("outline"), opacity));
        };
        panel(v, [x, y, wide, tall]);

        let (message, wrong) = match () {
            _ if self.busy => (tr("lockscreen.authenticating"), false),
            _ if !self.error.is_empty() => (self.error, true),
            _ if self.ready && self.grace => ("Move the mouse or press a key to unlock.", false),
            _ if self.caps && look.show_caps_lock => (tr("lockscreen.caps-lock-on"), false),
            _ if !self.ready => (tr("lockscreen.waiting"), false),
            _ if look.show_unlock_hint => (tr("lockscreen.ready"), false),
            _ => ("", false),
        };
        if !message.is_empty() {
            let high = 2. * SPACE_MD * scale + small + scale;
            let top = if y - SPACE_SM - high >= SPACE_LG {
                y - SPACE_SM - high
            } else {
                y + tall + SPACE_SM
            };
            panel(v, [x, top, wide, high]);
            let line = v.c.line(
                v.font(small + scale, if wrong { 700 } else { 500 }),
                message,
                Some(wide - 2. * SPACE_MD),
            );
            v.c.write(
                &line,
                x + (wide - line.w) / 2.,
                top + (high - line.h) / 2.,
                role(if wrong { "error" } else { "on_surface" }),
            );
        }

        let (left, room) = (x + SPACE_LG, wide - 2. * SPACE_LG);
        let mut top = y + SPACE_LG;
        if info {
            let middle = top + 30. * scale;
            let weather = self.weather.as_ref().filter(|_| look.show_weather);
            let mut right = left + room;
            if let Some((glyph, degrees)) = weather {
                let line = v.c.line(v.font(body, 700), degrees, None);
                right -= line.w;
                v.c.write(&line, right, middle - line.h / 2., role("on_surface"));
                right -= SPACE_SM + 12. * scale;
                v.c.glyph(
                    style::glyph(glyph),
                    24. * scale,
                    right,
                    middle,
                    role("primary"),
                );
                right -= 12. * scale + SPACE_MD;
            }
            if look.show_media {
                let (title, artist) = self
                    .media
                    .unwrap_or((tr("desktop-widgets.media.nothing-playing"), ""));
                let off = if artist.is_empty() {
                    0.
                } else {
                    (small + SPACE_XS) / 2.
                };
                v.text(
                    title,
                    (body, 700),
                    left,
                    middle - off,
                    right - left,
                    role("on_surface"),
                );
                if off > 0. {
                    v.text(
                        artist,
                        (small, 400),
                        left,
                        middle + off,
                        right - left,
                        role("on_surface_variant"),
                    );
                }
            }
            top += 60. * scale + SPACE_SM;
        }

        let middle = top + row / 2.;
        let round = [settings.radius(look.input_radius.clamp(0., 32.)); 4];
        let dim = if self.busy { 0.55 } else { 1. };
        let mut from = left;
        if let Some(name) = self.layout.as_deref().filter(|_| look.show_keyboard_layout) {
            let chip = v.c.line(v.font(small, 400), name, Some(160.));
            let across = chip.w + small + SPACE_XS + 2. * SPACE_SM;
            v.c.fill([from, top, across, row], round, role("surface"));
            v.c.glyph(
                style::glyph("keyboard"),
                small,
                from + SPACE_SM + small / 2.,
                middle,
                role("on_surface"),
            );
            v.c.write(
                &chip,
                from + SPACE_SM + small + SPACE_XS,
                middle - chip.h / 2.,
                role("on_surface"),
            );
            from += across + SPACE_SM;
        }
        let mut end = left + room;
        for (shown, glyph, variant, act) in [
            (
                look.show_login_button,
                "check",
                Variant::Primary,
                Act::Submit,
            ),
            (
                look.show_password_reveal,
                if self.reveal { "eye-off" } else { "eye" },
                Variant::Ghost,
                Act::Reveal,
            ),
        ] {
            if !shown {
                continue;
            }
            let rect = [end - row, top, row, row];
            let (fill, ink) = v.colors(variant, !self.busy && v.over(rect), false);
            v.c.fill(rect, round, style::alpha(fill, dim));
            v.c.glyph(
                style::glyph(glyph),
                16. * scale,
                rect[0] + row / 2.,
                middle,
                style::alpha(ink, dim),
            );
            if !self.busy {
                v.hits.push(bar::hit(rect, Action::Lock(act)));
            }
            end -= row + SPACE_SM;
        }
        v.c.private.set(self.reveal);
        let dots = if self.reveal {
            None
        } else {
            Some("•".repeat(self.typed.chars().count()))
        };
        v.field(
            [from, top, end - from, row],
            dots.as_deref().unwrap_or(self.typed),
            tr("lockscreen.password-placeholder"),
            look.input_opacity.clamp(0., 1.),
            !self.typed.is_empty(),
        );

        top += row + SPACE_SM;
        let each =
            (room - SPACE_SM * (buttons.len().max(1) - 1) as f64) / buttons.len().max(1) as f64;
        for (i, entry) in buttons.iter().enumerate() {
            let rect = [left + i as f64 * (each + SPACE_SM), top, each, row];
            let (fill, ink) = v.colors(entry.variant, !self.busy && v.over(rect), false);
            v.c.fill(rect, round, style::alpha(fill, dim));
            let line = v.c.line(
                v.font(small, 400),
                entry.label(),
                Some(each - 2. * SPACE_SM - small - SPACE_XS),
            );
            let start = rect[0] + (each - line.w - small - SPACE_XS) / 2.;
            v.c.glyph(
                style::glyph(entry.glyph()),
                small,
                start + small / 2.,
                top + row / 2.,
                style::alpha(ink, dim),
            );
            v.c.write(
                &line,
                start + small + SPACE_XS,
                top + (row - line.h) / 2.,
                style::alpha(ink, dim),
            );
            if !self.busy {
                v.hits.push(bar::hit(rect, Action::Lock(Act::Session(i))));
            }
        }
    }
}

impl Shell {
    /// Locks the session. With `suspend` the system sleeps once nothing else is visible.
    pub fn lock_session(&mut self, suspend: bool) -> Result<()> {
        if !self.settings.lockscreen.enabled {
            return Err("The lock screen is turned off in Settings.".into());
        }
        self.lock_with(Wish {
            suspend,
            idle: false,
        })
    }

    /// Locks because nobody is there. For a while, whoever comes right back needs no password.
    pub fn lock_idle(&mut self) -> Result<()> {
        if !self.settings.lockscreen.enabled {
            return Err("The lock screen is turned off in Settings.".into());
        }
        self.lock_with(Wish {
            suspend: false,
            idle: true,
        })
    }

    /// Locks, after taking a picture of the desktop if that is to be its background.
    fn lock_with(&mut self, wish: Wish) -> Result<()> {
        if let Some(old) = &mut self.locking {
            old.suspend |= wish.suspend;
            old.idle &= wish.idle;
            return Ok(());
        }
        if self.lock.is_none() && self.settings.lockscreen.blurred_desktop {
            // Neither the menu this came from nor the dark of the idle fade belongs in it.
            self.close();
            self.end_fade();
            match self.grab_for_lock() {
                Ok(()) => {
                    self.locking = Some(wish);
                    return Ok(());
                }
                Err(error) => tracing::warn!(%error, "no picture of the desktop to lock with"),
            }
        }
        self.lock_now(wish, vec![])
    }

    /// The pictures are there, or as many as came in time.
    pub fn start_lock(&mut self, pictures: Vec<(WlOutput, wallpaper::Image)>) {
        if let Some(wish) = self.locking.take()
            && let Err(error) = self.lock_now(wish, pictures)
        {
            tracing::error!(%error, "session lock action failed");
            self.notify("Lock unavailable".into(), error.to_string());
        }
    }

    fn lock_now(
        &mut self,
        Wish { suspend, idle }: Wish,
        pictures: Vec<(WlOutput, wallpaper::Image)>,
    ) -> Result<()> {
        let fresh = self.lock.is_none();
        self.begin_lock(pictures)?;
        let Some(lock) = &mut self.lock else {
            return Ok(());
        };
        if !idle {
            // Somebody wants it locked, or it is about to sleep.
            lock.grace = None;
            lock.dirty();
        } else if fresh {
            lock.grace = Grace::new(self.settings.lockscreen.grace_period_seconds);
        }
        if suspend && lock.locked() {
            return self.leave(&session::Entry {
                action: "suspend".into(),
                ..Default::default()
            });
        }
        lock.suspend |= suspend;
        Ok(())
    }

    /// Locks whatever the settings say: also used to take over the lock of a shell that died.
    pub fn begin_lock(&mut self, desktops: Vec<(WlOutput, wallpaper::Image)>) -> Result<()> {
        if self.lock.is_some() {
            return Ok(());
        }
        let session = self
            .locks
            .lock(&self.qh)
            .map_err(|_| "The compositor cannot lock the session.")?;
        self.close();
        self.close_popups(0);
        let path = Some(settings::expand(&self.settings.lockscreen.wallpaper))
            .filter(|p| p.is_file())
            .or_else(|| self.settings.wallpaper.clone())
            .unwrap_or_else(wallpaper::default_asset);
        let blur = self.settings.lockscreen.blur_intensity;
        let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
            .iter()
            .filter_map(std::env::var_os)
            .find(|v| !v.is_empty())
            .unwrap_or_else(|| "C".into());
        let compose = xkb::compose::Table::new_from_locale(
            &xkb::Context::new(xkb::CONTEXT_NO_FLAGS),
            &locale,
            xkb::compose::COMPILE_NO_FLAGS,
        )
        .ok()
        .map(|table| xkb::compose::State::new(&table, xkb::compose::STATE_NO_FLAGS));
        self.lock = Some(Lock {
            session,
            screens: vec![],
            password: Secret::new(),
            compose,
            reveal: false,
            checking: None,
            error: String::new(),
            suspend: false,
            grace: None,
            loading: Some(std::thread::spawn(move || {
                // What was on the screen must not be readable, however little blur is set.
                let desktops = desktops
                    .into_iter()
                    .map(|(output, image)| (output, soften(image, blur.max(LEAST_BLUR))))
                    .collect();
                let picture = wallpaper::Image::load(&path).map(|image| soften(image, blur));
                (picture, desktops)
            })),
            pictures: (None, vec![]),
        });
        for output in self.outputs.outputs().collect::<Vec<_>>() {
            self.lock_output(output);
        }
        if let Some(players) = &self.players {
            players.refresh();
        }
        Ok(())
    }

    /// Covers an output, also one plugged in while locked.
    pub fn lock_output(&mut self, output: WlOutput) {
        let Some(lock) = self
            .lock
            .as_mut()
            .filter(|l| !l.screens.iter().any(|s| s.output == output))
        else {
            return;
        };
        let surface = self.compositor.create_surface(&self.qh);
        let extra = self.extras.attach(&surface, false, &self.qh);
        let surface = lock.session.create_lock_surface(surface, &output, &self.qh);
        lock.screens.push(Screen {
            extra,
            surface,
            output,
            size: (0, 0),
            scale: 1.,
            dirty: false,
            pointer: None,
            hits: vec![],
        });
    }

    pub fn unlock_output(&mut self, output: &WlOutput) {
        if let Some(lock) = &mut self.lock {
            lock.screens.retain(|s| &s.output != output);
        }
    }

    pub fn lock_rescale(&mut self, surface: &WlSurface, scale: f64, exact: bool) {
        let Some(s) = self.lock.as_mut().and_then(|l| {
            l.screens
                .iter_mut()
                .find(|s| s.surface.wl_surface() == surface)
        }) else {
            return;
        };
        if exact || s.extra.viewport.is_none() {
            s.scale = scale;
        }
        s.dirty = true;
    }

    pub fn redraw_lock(&mut self) {
        if let Some(lock) = &mut self.lock {
            lock.dirty();
        }
    }

    fn unlock(&mut self) {
        let Some(lock) = self.lock.take_if(|l| l.locked()) else {
            return;
        };
        lock.session.unlock();
        self.trim_pool();
        self.redraw();
    }

    /// Whether the grace period lasts, in which case whoever is there gets in.
    fn welcome(&mut self) -> bool {
        let still = self
            .lock
            .as_ref()
            .is_some_and(|l| l.grace.as_ref().is_some_and(Grace::holds));
        if still {
            self.unlock();
        }
        still
    }

    pub fn lock_key(&mut self, key: xkb::Keysym, text: String) {
        use xkb::{Keysym as K, compose::Status};
        if self.welcome() {
            return;
        }
        let ctrl = self
            .keys
            .as_ref()
            .is_some_and(|k| k.mod_name_is_active(xkb::MOD_NAME_CTRL, xkb::STATE_MODS_EFFECTIVE));
        let Some(lock) = self.lock.as_mut().filter(|l| l.checking.is_none()) else {
            return;
        };
        // Accents typed with dead keys.
        let mut typed = Secret(text);
        if let Some(compose) = &mut lock.compose {
            compose.feed(key);
            match compose.status() {
                Status::Composing => return,
                Status::Cancelled => {
                    compose.reset();
                    return;
                }
                Status::Composed => {
                    typed = Secret(compose.utf8().unwrap_or_default());
                    compose.reset();
                }
                Status::Nothing => (),
            }
        }
        match key {
            K::Return | K::KP_Enter => return self.lock_act(Act::Submit),
            K::BackSpace if !ctrl => lock.password.pop(),
            K::Escape | K::BackSpace => lock.password.cut(0),
            K::u | K::U if ctrl => lock.password.cut(0),
            _ if ctrl => return,
            _ => lock.password.push(&typed.0),
        }
        lock.error.clear();
        lock.dirty();
    }

    pub fn lock_pointer(&mut self, conn: &Connection, event: &PointerEvent) {
        if let (PointerEventKind::Enter { .. }, Some(p)) = (&event.kind, &self.pointer) {
            let _ = p.set_cursor(conn, CursorIcon::Default);
        }
        if let Some(grace) = self.lock.as_mut().and_then(|l| l.grace.as_mut())
            && grace.woken(&event.kind, event.position)
            && self.welcome()
        {
            return;
        }
        let Some(s) = self.lock.as_mut().and_then(|l| {
            l.screens
                .iter_mut()
                .find(|s| s.surface.wl_surface() == &event.surface)
        }) else {
            return;
        };
        let (x, y) = event.position;
        let at = |s: &Screen, p: Option<(f64, f64)>| {
            p.and_then(|(x, y)| s.hits.iter().position(|h| h.contains(x as i32, y as i32)))
        };
        let next = (!matches!(event.kind, PointerEventKind::Leave { .. })).then_some((x, y));
        s.dirty |= at(s, s.pointer) != at(s, next);
        s.pointer = next;
        if let (PointerEventKind::Press { button: 0x110, .. }, Some(i)) = (&event.kind, at(s, next))
            && let Action::Lock(act) = s.hits[i].action
        {
            self.lock_act(act);
        }
    }

    pub fn lock_act(&mut self, act: Act) {
        let Some(lock) = self.lock.as_mut().filter(|l| l.checking.is_none()) else {
            return;
        };
        match act {
            Act::Submit => {
                if !lock.locked()
                    || lock.password.0.is_empty() && !self.settings.lockscreen.allow_empty_password
                {
                    return;
                }
                match check(&lock.password.0) {
                    Ok(child) => {
                        lock.checking = Some((child, Instant::now()));
                        lock.error.clear();
                    }
                    Err(error) => lock.error = error.to_string(),
                }
                (lock.reveal, _) = (false, lock.password.cut(0));
            }
            Act::Reveal => lock.reveal = !lock.reveal,
            Act::Session(i) => {
                let Some(entry) = actions(&self.settings).get(i).cloned() else {
                    return;
                };
                if let Err(error) = self.leave(&entry)
                    && let Some(lock) = &mut self.lock
                {
                    lock.error = error.to_string();
                }
            }
        }
        self.redraw_lock();
    }

    pub fn poll_lock(&mut self) {
        let mut lock_failed = false;
        while let Some(Ok(event)) = self.guard.rx.as_ref().map(mpsc::Receiver::try_recv) {
            let result = match event {
                Event::Sleep(false) => {
                    self.idle.restart();
                    self.control
                        .action(serde_json::json!({"cmd":"set-screens","on":true}));
                    Ok(())
                }
                Event::Sleep(true) => {
                    self.guard.sleeping = true;
                    if self.settings.lockscreen.enabled
                        && self.settings.lockscreen.lock_before_suspend
                    {
                        let res = self.lock_with(Wish::default());
                        if res.is_err() {
                            lock_failed = true;
                        }
                        res
                    } else {
                        Ok(())
                    }
                }
                Event::Lock => self.lock_session(false),
                // logind sends it for root and this user only, for instance from another console.
                Event::Unlock => {
                    self.locking = None;
                    self.capture.skip_lock();
                    self.unlock();
                    Ok(())
                }
            };
            if let Err(error) = result {
                tracing::error!(%error, "session lock action failed");
                self.notify("Lock unavailable".into(), error.to_string());
            }
        }
        // Only release the sleep inhibitor once the lock is confirmed (or locking was not requested).
        if self.guard.sleeping
            && !lock_failed
            && self.locking.is_none()
            && self.lock.as_ref().is_none_or(Lock::locked)
        {
            self.guard.release();
        }
        let Some(lock) = &mut self.lock else { return };
        if let Some(job) = lock.loading.take_if(|job| job.is_finished()) {
            lock.pictures = job.join().unwrap_or_default();
            lock.dirty();
        }
        if lock.grace.take_if(|g| !g.holds()).is_some() {
            lock.dirty();
        }
        const PAM_TIMEOUT: Duration = Duration::from_secs(30);
        let timed_out = lock
            .checking
            .as_ref()
            .is_some_and(|(_, started)| started.elapsed() >= PAM_TIMEOUT);
        if timed_out {
            if let Some((mut child, _)) = lock.checking.take() {
                tracing::warn!("password check helper timed out; terminating");
                let _ = child.kill();
                let _ = child.wait();
            }
            lock.error = tr("auth.pam.authentication-failed").into();
            lock.dirty();
            return;
        }
        let status = match lock.checking.as_mut().map(|(child, _)| child.try_wait()) {
            None | Some(Ok(None)) => return,
            Some(Ok(Some(status))) => status.success(),
            Some(Err(err)) => {
                tracing::warn!(%err, "password check helper wait failed");
                if let Some((mut child, _)) = lock.checking.take() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                lock.error = tr("auth.pam.authentication-failed").into();
                lock.dirty();
                return;
            }
        };
        let child = lock.checking.take().map(|(c, _)| c);
        if status {
            return self.unlock();
        }
        let mut reason = String::new();
        if let Some(out) = child.and_then(|c| c.stdout) {
            let _ = out.take(300).read_to_string(&mut reason);
        }
        lock.error = if reason.trim().is_empty() {
            tr("auth.pam.authentication-failed").into()
        } else {
            reason.lines().next().unwrap_or_default().into()
        };
        lock.dirty();
    }

    pub fn paint_lock(&mut self) -> Result<()> {
        let Some(lock) = &mut self.lock else {
            return Ok(());
        };
        let settings = &self.settings;
        let (caps, layout) = self.keys.as_ref().map_or((false, None), |k| {
            let map = k.get_keymap();
            (
                k.mod_name_is_active(xkb::MOD_NAME_CAPS, xkb::STATE_MODS_EFFECTIVE),
                (map.num_layouts() > 1).then(|| {
                    map.layout_get_name(k.serialize_layout(xkb::STATE_LAYOUT_EFFECTIVE))
                        .to_owned()
                }),
            )
        });
        let names: Vec<String> = lock
            .screens
            .iter()
            .map(|s| output_name(&self.outputs, &s.output))
            .collect();
        // Never leave every output black because of a monitor that is not connected.
        let chosen = |name: &String| settings.lockscreen.monitors.contains(name);
        let all = !names.iter().any(chosen);
        let (ready, busy) = (lock.locked(), lock.checking.is_some());
        for (s, name) in lock.screens.iter_mut().zip(&names) {
            if !s.dirty || s.size.0 == 0 || s.size.1 == 0 {
                continue;
            }
            let device = |n: u32| (f64::from(n) * s.scale).round().max(1.);
            if device(s.size.0) * device(s.size.1) > 64. * 1024. * 1024. {
                return Err("invalid surface size".into());
            }
            let (w, h) = (device(s.size.0) as i32, device(s.size.1) as i32);
            let (buffer, data) = self
                .pool
                .create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)?;
            let mut hits = vec![];
            Canvas::paint(data, w, h, s.scale, |c| {
                let (w, h) = (f64::from(s.size.0), f64::from(s.size.1));
                if !all && !chosen(name) {
                    return c.fill([0., 0., w, h], [0.; 4], 0xff000000);
                }
                let surface = settings.role("surface") | 0xff000000;
                c.fill([0., 0., w, h], [0.; 4], surface);
                let (wall, desktops) = &lock.pictures;
                let desktop = desktops.iter().find(|(o, _)| *o == s.output);
                if let Some(image) = desktop.map(|d| &d.1).or(wall.as_ref()) {
                    c.background(image, 1.);
                    c.fill(
                        [0., 0., w, h],
                        [0.; 4],
                        style::alpha(surface, settings.lockscreen.tint_intensity.clamp(0., 1.)),
                    );
                }
                let page = Page {
                    name,
                    typed: &lock.password.0,
                    reveal: lock.reveal,
                    busy,
                    ready,
                    grace: lock.grace.is_some(),
                    caps,
                    layout: layout.clone(),
                    error: &lock.error,
                    media: self
                        .status
                        .media
                        .as_ref()
                        .map(|t| (t.title.as_str(), t.artist.as_str())),
                    weather: self
                        .center
                        .feed
                        .weather
                        .as_ref()
                        .filter(|_| settings.weather.enabled)
                        .map(|w| {
                            let now = w.now(settings);
                            (now.0, now.1)
                        }),
                };
                page.draw(
                    &mut View {
                        c,
                        settings,
                        pointer: s.pointer,
                        hits: &mut hits,
                    },
                    (w, h),
                );
            });
            s.extra
                .present(s.surface.wl_surface(), s.size, s.scale, &buffer)?;
            (s.dirty, s.hits) = (false, hits);
        }
        Ok(())
    }
}

impl SessionLockHandler for Shell {
    fn locked(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        let Some(lock) = &mut self.lock else { return };
        lock.dirty();
        if std::mem::take(&mut lock.suspend)
            && let Err(error) = self.leave(&session::Entry {
                action: "suspend".into(),
                ..Default::default()
            })
            && let Some(lock) = &mut self.lock
        {
            lock.error = error.to_string();
        }
    }
    fn finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        self.lock = None;
        // The screen is black and waits for this lock: let the compositor start a fresh shell.
        if std::env::var_os(crate::LOCKED).is_some() {
            std::process::exit(1);
        }
        self.notify(
            "Lock unavailable".into(),
            "Another program is locking the session.".into(),
        );
    }
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: SessionLockSurface,
        configure: SessionLockSurfaceConfigure,
        _: u32,
    ) {
        if let Some(s) = self.lock.as_mut().and_then(|l| {
            l.screens
                .iter_mut()
                .find(|s| s.surface.wl_surface() == surface.wl_surface())
        }) {
            (s.size, s.dirty) = (configure.new_size, true);
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_right_password_is_accepted() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::dirs::Tree::new("pam");
        let script = dir.join("check");
        std::fs::write(
            &script,
            "#!/bin/sh\n[ \"$(tr -d '\\0')\" = 'pässword 1' ]\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        let path = CString::new(dir.as_os_str().as_encoded_bytes()).unwrap();
        let ask = |rules: &str, password: &str| {
            std::fs::write(dir.join("login"), rules).unwrap();
            authenticate(CString::new(password).unwrap(), Some(&path))
        };
        let rules = format!(
            "auth required pam_exec.so quiet expose_authtok {}\naccount required pam_permit.so\n",
            script.display()
        );
        assert_eq!(ask(&rules, "pässword 1"), Ok(()));
        for wrong in ["", "pässword", "pässword 1 "] {
            assert!(ask(&rules, wrong).is_err(), "{wrong:?}");
        }
        // A closed account stays locked out, whatever the password.
        assert!(ask(&rules.replace("pam_permit", "pam_deny"), "pässword 1").is_err());
        // Nothing configured, or nothing that works, never means yes.
        assert!(ask("", "pässword 1").is_err());
        assert!(ask("auth required pam_missing_module.so\n", "pässword 1").is_err());
    }

    /// Needs the system bus, which a build machine may not have.
    #[test]
    fn a_forged_unlock_is_told_from_one_of_logind() {
        let Some(bus) = Bus::system() else { return };
        let mut name = ptr::null();
        // SAFETY: storage for one string the bus keeps.
        if unsafe { bus::sd_bus_get_unique_name(bus.0, &mut name) } < 0 {
            return;
        }
        let name = text(name);
        let sent = Command::new("busctl")
            .args(["--system", "emit", &format!("--destination={name}")])
            .args(["/org/freedesktop/login1/session/_test", "org.freedesktop.login1.Session", "Unlock"])
            .stderr(Stdio::null())
            .status();
        if !sent.is_ok_and(|s| s.success()) {
            return;
        }
        for _ in 0..50 {
            let mut raw = ptr::null_mut();
            // SAFETY: a message that comes back is ours to release.
            let progress = unsafe { sd_bus_process(bus.0, &mut raw) };
            assert!(progress >= 0);
            if raw.is_null() {
                unsafe { sd_bus_wait(bus.0, 100_000) };
                continue;
            }
            let msg = Message(raw);
            if unsafe { text(sd_bus_message_get_member(raw)) } == "Unlock" {
                assert!(!bus.sent_by(&msg, LOGIND));
                return;
            }
            // The greeting of the bus itself.
            assert!(bus.sent_by(&msg, c"org.freedesktop.DBus"));
        }
        panic!("the signal did not arrive");
    }

    #[test]
    fn grace_ends_and_needs_more_than_a_nudge() {
        for none in [0., -5., f64::NAN] {
            assert!(Grace::new(none).is_none());
        }
        let mut grace = Grace::new(5.).unwrap();
        assert!(grace.holds() && grace.until - awake() <= Duration::from_secs(5));
        let (enter, motion) = (
            PointerEventKind::Enter { serial: 0 },
            PointerEventKind::Motion { time: 0 },
        );
        // It enters wherever it was, and a table that shakes is nobody.
        assert!(!grace.woken(&enter, (500., 300.)));
        assert!(!grace.woken(&motion, (503., 304.)));
        assert!(grace.woken(&motion, (512., 300.)));
        let press = PointerEventKind::Press {
            time: 0,
            button: 0x110,
            serial: 0,
        };
        assert!(grace.woken(&press, (500., 300.)));
        grace.until = awake();
        assert!(!grace.holds());
    }

    #[test]
    fn typed_passwords_are_bounded_and_wiped() {
        let mut secret = Secret::new();
        let start = secret.0.as_ptr();
        for part in ["a", "é", "\u{1b}", "\n", "b"] {
            secret.push(part);
        }
        assert_eq!(secret.0, "aéb");
        secret.pop();
        secret.pop();
        assert_eq!(secret.0, "a");
        for _ in 0..2 * LONGEST {
            secret.push("x");
        }
        assert_eq!((secret.0.len(), secret.0.as_ptr()), (LONGEST, start));
        secret.cut(0);
        // SAFETY: the memory is still allocated, and was written before.
        assert!(
            unsafe { std::slice::from_raw_parts(start, LONGEST) }
                .iter()
                .all(|b| *b == 0)
        );
    }

    #[test]
    fn login_box_fits_and_offers_only_safe_actions() {
        let read = |toml: &str| Settings::read(toml);
        let settings = read(
            "[shell.session]\nactions=[{action='lock'},{action='logout'},{action='lock_and_suspend'},{action='command',command='kitty'},{action='shutdown'}]",
        );
        let names = |logout| {
            allowed(&settings, logout)
                .into_iter()
                .map(|e| e.action)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(true), ["logout", "suspend", "shutdown"]);
        // It would end at a console where the user is still logged in.
        assert_eq!(names(false), ["suspend", "shutdown"]);
        assert!(login_screen("lightdm") && login_screen("greetd"));
        assert!(!login_screen("login") && !login_screen(""));
        assert!(
            settings.lockscreen.enabled
                && settings.lockscreen.lock_before_suspend
                && !settings.lockscreen.allow_empty_password
        );
        let placed = read(
            "[lockscreen_widgets.widget.a]\ntype='login_box'\noutput='X'\ncx=9000.0\ncy=5.0\nbox_width=400.0\nsettings={layout='compact',show_password_reveal=false}\n[lockscreen_widgets.widget.b]\ntype='clock'\n[lockscreen_widgets.widget.c]\ntype='login_box'\ncx='broken'",
        );
        assert_eq!(placed.login_boxes.len(), 1);
        for (settings, busy, count) in [
            (&settings, false, 4 + usize::from(ends_at_login())),
            (&settings, true, 0),
            (&placed, false, 1),
        ] {
            for (w, h) in [(1280, 800), (360, 400)] {
                let (mut data, mut hits) = (vec![0; (w * h * 4) as usize], vec![]);
                let page = Page {
                    name: "X",
                    typed: "secret",
                    reveal: false,
                    busy,
                    ready: true,
                    grace: false,
                    caps: true,
                    layout: Some("English (US)".into()),
                    error: "Wrong",
                    media: Some(("Song", "Band")),
                    weather: Some(("weather-cloud", "7°C".into())),
                };
                Canvas::paint(&mut data, w, h, 1, |c| {
                    page.draw(
                        &mut View {
                            c,
                            settings,
                            pointer: None,
                            hits: &mut hits,
                        },
                        (w.into(), h.into()),
                    )
                });
                assert_eq!(hits.len(), count);
                ui::assert_separate(&hits, w, h);
            }
        }
        let image = soften(
            wallpaper::Image {
                pixels: (0..720 * 720)
                    .map(|i| {
                        if i % 720 < 360 {
                            0xff000000
                        } else {
                            0xffffffff
                        }
                    })
                    .collect(),
                w: 720,
                h: 720,
            },
            0.5,
        );
        assert_eq!(
            (image.w, image.h, image.pixels[0], image.pixels[359]),
            (360, 360, 0xff000000, 0xffffffff)
        );
        assert!((100..156).contains(&(image.pixels[180] & 0xff)));
    }
}

#[test]
fn sliding_window_soften_preserves_dimensions_and_solid_color() {
    let img = wallpaper::Image {
        pixels: vec![0xff336699; 80 * 40],
        w: 80,
        h: 40,
    };
    let out = soften(img, 0.5);
    assert_eq!((out.w, out.h), (80, 40));
    assert!(out.pixels.iter().all(|&p| p == 0xff336699));
}
