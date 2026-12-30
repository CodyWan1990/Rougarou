use super::*;
use bus::*;
use std::{
    ffi::{CStr, CString, c_char},
    ptr,
    sync::mpsc,
};

const NAME: &CStr = c"org.freedesktop.Notifications";
const PATH: &CStr = c"/org/freedesktop/Notifications";

/// A notification as it arrives. Pictures become icons on the shell's own thread.
#[derive(Default)]
struct Notice {
    id: u32,
    app: String,
    icon: String,
    title: String,
    body: String,
    action: Option<CString>,
    buttons: Vec<(CString, String)>,
    timeout: Option<Duration>,
    urgency: u8,
    image: Option<wallpaper::Image>,
    category: String,
    entry: String,
    /// What the field for an answer says while it is empty.
    prompt: String,
}

enum Incoming {
    Show(Box<Notice>),
    Close(u32),
}
enum Reply {
    Closed(u32, u32),
    Invoke(u32, CString),
    Text(u32, CString),
}

/// The button that asks for an answer, as KDE and the apps that follow it name it.
pub const REPLY: &CStr = c"inline-reply";

fn timeout(ms: i32) -> Option<Duration> {
    match ms {
        0 => None,
        n if n < 0 => Some(Duration::from_secs(5)),
        n => Some(Duration::from_millis(n as u64)),
    }
}

/// The `image-data` hint: width, height, row length, alpha, bits, channels and the pixels.
fn picture(value: &bus::Value) -> Option<wallpaper::Image> {
    let [w, h, stride, _, bits, channels, bus::Value::Bytes(data)] = value.list() else {
        return None;
    };
    let [w, h, stride, bits, channels] = [w, h, stride, bits, channels].map(|n| {
        n.number()
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(0)
    });
    if !(1..=2048).contains(&w)
        || !(1..=2048).contains(&h)
        || bits != 8
        || !(3..=4).contains(&channels)
        || stride < w * channels
        || data.len() < stride.checked_mul(h - 1)?.checked_add(w * channels)?
    {
        return None;
    }
    let pixels = (0..h)
        .flat_map(|y| (0..w).map(move |x| y * stride + x * channels))
        .map(|at| {
            let alpha = if channels == 4 {
                u32::from(data[at + 3])
            } else {
                255
            };
            // Cairo wants the colours multiplied by the opacity.
            let [r, g, b] = [0, 1, 2].map(|i| u32::from(data[at + i]) * alpha / 255);
            alpha << 24 | r << 16 | g << 8 | b
        })
        .collect();
    Some(wallpaper::Image {
        w: w as i32,
        h: h as i32,
        pixels,
    })
}

fn read_notice(msg: Ptr, next: &mut u32) -> Option<Notice> {
    let (mut app, mut icon, mut title, mut body): (Str, Str, Str, Str) =
        (ptr::null(), ptr::null(), ptr::null(), ptr::null());
    let mut id = 0u32;
    let mut ms = 0i32;
    let mut action = None;
    let mut buttons = vec![];
    unsafe {
        if sd_bus_message_read(
            msg,
            c"susss".as_ptr(),
            &mut app,
            &mut id,
            &mut icon,
            &mut title,
            &mut body,
        ) <= 0
            || sd_bus_message_enter_container(msg, b'a' as c_char, c"s".as_ptr()) <= 0
        {
            return None;
        }
        loop {
            let (mut key, mut label): (Str, Str) = (ptr::null(), ptr::null());
            match sd_bus_message_read(msg, c"ss".as_ptr(), &mut key, &mut label) {
                0 => break,
                n if n < 0 => return None,
                _ => {
                    if key.is_null() {
                        continue;
                    }
                    let key = CStr::from_ptr(key);
                    if key.to_bytes().len() > 1024 {
                        continue;
                    }
                    if key == c"default" {
                        action = Some(key.to_owned());
                    } else if buttons.len() < 3 && !label.is_null() {
                        buttons.push((
                            key.to_owned(),
                            CStr::from_ptr(label)
                                .to_string_lossy()
                                .chars()
                                .take(60)
                                .collect(),
                        ));
                    }
                }
            }
        }
        if sd_bus_message_exit_container(msg) < 0 {
            return None;
        }
        // Only a borrowed view of the caller's message.
        let hints = bus::Value::read(&std::mem::ManuallyDrop::new(Message(msg)))?;
        if sd_bus_message_read(msg, c"i".as_ptr(), &mut ms) <= 0 {
            return None;
        }
        if id == 0 {
            *next = next.wrapping_add(1).max(1);
            id = *next;
        }
        let short = |s: Str| {
            if s.is_null() {
                String::new()
            } else {
                CStr::from_ptr(s)
                    .to_string_lossy()
                    .chars()
                    .take(1024)
                    .collect::<String>()
            }
        };
        let (name, mut icon) = (short(app), short(icon));
        if let Some(path) = ["image-path", "image_path"]
            .iter()
            .find_map(|k| hints.get(k))
        {
            icon = path.text().chars().take(1024).collect();
        }
        if icon.is_empty()
            && let Some(entry) = hints.get("desktop-entry")
        {
            icon = entry.text().chars().take(1024).collect();
        }
        let image = ["image-data", "image_data", "icon_data"]
            .iter()
            .find_map(|k| hints.get(k))
            .and_then(picture);
        let urgency = hints
            .get("urgency")
            .and_then(bus::Value::number)
            .map_or(1, |n| n.clamp(0, 2) as u8);
        let hint = |key: &str| {
            hints
                .get(key)
                .map(|v| v.text().chars().take(256).collect::<String>())
                .unwrap_or_default()
        };
        let title_str = if title.is_null() {
            c""
        } else {
            CStr::from_ptr(title)
        };
        let title = if title_str.is_empty() {
            if app.is_null() {
                c""
            } else {
                CStr::from_ptr(app)
            }
        } else {
            title_str
        };
        let body_str = if body.is_null() {
            String::new()
        } else {
            CStr::from_ptr(body)
                .to_string_lossy()
                .chars()
                .take(2048)
                .collect()
        };
        Some(Notice {
            id,
            app: name,
            icon,
            title: title.to_string_lossy().chars().take(256).collect(),
            category: hint("category"),
            entry: hint("desktop-entry"),
            prompt: hint("x-kde-reply-placeholder-text"),
            body: plain(&body_str),
            action,
            buttons,
            timeout: timeout(ms),
            urgency,
            image,
        })
    }
}

fn receive(msg: Ptr, next: &mut u32, tx: &mpsc::SyncSender<Incoming>) {
    unsafe {
        let path = sd_bus_message_get_path(msg);
        if path.is_null() || CStr::from_ptr(path) != PATH {
            return;
        }
        let called =
            |member: &CStr| sd_bus_message_is_method_call(msg, NAME.as_ptr(), member.as_ptr()) > 0;
        if sd_bus_message_is_method_call(
            msg,
            c"org.freedesktop.DBus.Introspectable".as_ptr(),
            c"Introspect".as_ptr(),
        ) > 0
        {
            let xml = c"<node><interface name='org.freedesktop.Notifications'>
<method name='GetCapabilities'><arg type='as' direction='out'/></method>
<method name='GetServerInformation'><arg type='s' direction='out'/><arg type='s' direction='out'/><arg type='s' direction='out'/><arg type='s' direction='out'/></method>
<method name='Notify'><arg type='s'/><arg type='u'/><arg type='s'/><arg type='s'/><arg type='s'/><arg type='as'/><arg type='a{sv}'/><arg type='i'/><arg type='u' direction='out'/></method>
<method name='CloseNotification'><arg type='u'/></method>
<signal name='NotificationClosed'><arg type='u'/><arg type='u'/></signal>
<signal name='ActionInvoked'><arg type='u'/><arg type='s'/></signal>
<signal name='NotificationReplied'><arg type='u'/><arg type='s'/></signal>
</interface></node>";
            sd_bus_reply_method_return(msg, c"s".as_ptr(), xml.as_ptr());
        } else if called(c"GetCapabilities") {
            sd_bus_reply_method_return(
                msg,
                c"as".as_ptr(),
                3i32,
                c"body".as_ptr(),
                c"actions".as_ptr(),
                REPLY.as_ptr(),
            );
        } else if called(c"GetServerInformation") {
            sd_bus_reply_method_return(
                msg,
                c"ssss".as_ptr(),
                c"Rougarou".as_ptr(),
                c"Rougarou".as_ptr(),
                concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr(),
                c"1.2".as_ptr(),
            );
        } else if called(c"Notify") {
            if let Some(notice) = read_notice(msg, next) {
                let id = notice.id;
                if tx.try_send(Incoming::Show(Box::new(notice))).is_ok() {
                    sd_bus_reply_method_return(msg, c"u".as_ptr(), id);
                    return;
                }
            }
            sd_bus_reply_method_errorf(
                msg,
                c"org.freedesktop.DBus.Error.Failed".as_ptr(),
                c"Notification unavailable".as_ptr(),
            );
        } else if called(c"CloseNotification") {
            let mut id = 0u32;
            if sd_bus_message_read(msg, c"u".as_ptr(), &mut id) > 0 {
                let _ = tx.try_send(Incoming::Close(id));
                sd_bus_reply_method_return(msg, c"".as_ptr());
            } else {
                sd_bus_reply_method_errorf(
                    msg,
                    c"org.freedesktop.DBus.Error.InvalidArgs".as_ptr(),
                    c"Expected notification id".as_ptr(),
                );
            }
        } else {
            sd_bus_reply_method_errorf(
                msg,
                c"org.freedesktop.DBus.Error.UnknownMethod".as_ptr(),
                c"Unknown method".as_ptr(),
            );
        }
    }
}

fn serve(tx: mpsc::SyncSender<Incoming>, rx: Inbox<Reply>) {
    let Some(bus) = Bus::user() else {
        tracing::warn!("notification service could not open user D-Bus");
        return;
    };
    if unsafe { sd_bus_request_name(bus.0, NAME.as_ptr(), 0) } < 0 {
        tracing::warn!("Notification service already owned or unavailable");
        return;
    }
    let mut next = 0;
    loop {
        loop {
            match rx.try_recv() {
                Ok(reply) => unsafe {
                    match reply {
                        Reply::Closed(id, reason) => sd_bus_emit_signal(
                            bus.0,
                            PATH.as_ptr(),
                            NAME.as_ptr(),
                            c"NotificationClosed".as_ptr(),
                            c"uu".as_ptr(),
                            id,
                            reason,
                        ),
                        Reply::Invoke(id, key) => sd_bus_emit_signal(
                            bus.0,
                            PATH.as_ptr(),
                            NAME.as_ptr(),
                            c"ActionInvoked".as_ptr(),
                            c"us".as_ptr(),
                            id,
                            key.as_ptr(),
                        ),
                        Reply::Text(id, text) => sd_bus_emit_signal(
                            bus.0,
                            PATH.as_ptr(),
                            NAME.as_ptr(),
                            c"NotificationReplied".as_ptr(),
                            c"us".as_ptr(),
                            id,
                            text.as_ptr(),
                        ),
                    };
                },
                Err(mpsc::TryRecvError::Disconnected) => return,
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        let mut msg = ptr::null_mut();
        let progress = unsafe { sd_bus_process(bus.0, &mut msg) };
        if progress < 0 {
            tracing::warn!(progress, "notification D-Bus loop failed");
            return;
        }
        if !msg.is_null() {
            let msg = Message(msg);
            receive(msg.0, &mut next, &tx);
            listen::wake();
        }
        if progress == 0 && !rx.wait(&bus) {
            tracing::warn!("notification D-Bus poll failed");
            return;
        }
    }
}

pub struct Service {
    rx: mpsc::Receiver<Incoming>,
    tx: Outbox<Reply>,
}

impl Service {
    pub fn start(enabled: bool) -> Option<Self> {
        if !enabled
            || std::env::var_os("ROUGAROU_DIRECT").as_deref() != Some(std::ffi::OsStr::new("1"))
        {
            return None;
        }
        let (send, rx) = mpsc::sync_channel(64);
        let (tx, recv) = channel().ok()?;
        std::thread::spawn(move || serve(send, recv));
        Some(Self { rx, tx })
    }

    pub fn closed(&self, id: u32, reason: u32) {
        self.tx.send(Reply::Closed(id, reason));
    }
    pub fn invoke(&self, id: u32, key: CString) {
        self.tx.send(Reply::Invoke(id, key));
    }
    pub fn answer(&self, id: u32, text: CString) {
        self.tx.send(Reply::Text(id, text));
    }
}

impl Shell {
    pub fn poll_notifications(&mut self) {
        for _ in 0..8 {
            let Some(Ok(event)) = self.notifications.as_ref().map(|s| s.rx.try_recv()) else {
                break;
            };
            match event {
                Incoming::Close(id) => self.toast_withdraw(id),
                Incoming::Show(n) => {
                    self.toast_replace(n.id);
                    self.push_toast(popups::Toast {
                        id: Some(n.id),
                        app: n.app,
                        icon: n.icon,
                        image: n.image.as_ref().and_then(draw::Icon::from_image),
                        title: n.title,
                        body: n.body,
                        action: n.action,
                        buttons: n.buttons,
                        timeout: n.timeout,
                        urgency: n.urgency,
                        category: n.category,
                        entry: n.entry,
                        prompt: n.prompt,
                        ..Default::default()
                    });
                }
            }
        }
        self.poll_toasts();
    }
}

#[test]
fn sent_pictures_are_checked_before_use() {
    use bus::Value::{Bytes, List, Number};
    let hint = |w, stride, data| {
        List(vec![
            Number(w),
            Number(1),
            Number(stride),
            Number(1),
            Number(8),
            Number(4),
            Bytes(data),
        ])
    };
    let image = picture(&hint(2, 8, vec![255, 0, 0, 255, 0, 255, 0, 0])).unwrap();
    assert_eq!(
        (image.w, image.h, image.pixels),
        (2, 1, vec![0xffff0000, 0])
    );
    assert!(
        picture(&hint(2, 8, vec![0; 7])).is_none()
            && picture(&hint(-2, 8, vec![0; 8])).is_none()
            && picture(&hint(2, 4, vec![0; 8])).is_none()
    );
}

#[test]
fn persistent_and_server_selected_timeouts() {
    assert_eq!(timeout(0), None);
    assert_eq!(timeout(-1), Some(Duration::from_secs(5)));
    assert_eq!(timeout(400), Some(Duration::from_millis(400)));
}

/// Text without the markup notifications may contain. Anything else in angle brackets stays.
fn plain(mut text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    while let Some(at) = text.find(['<', '&']) {
        out.push_str(&text[..at]);
        text = &text[at..];
        if let Some(end) = text.find('>').filter(|_| text.starts_with('<')) {
            let tag = text[1..end].trim().to_lowercase();
            if matches!(
                tag.as_str(),
                "b" | "/b" | "i" | "/i" | "u" | "/u" | "br" | "br/" | "br /" | "/br" | "/a"
            ) || tag.starts_with("a href=")
                || tag.starts_with("img src=")
            {
                if tag.starts_with("br") {
                    out.push('\n');
                }
                text = &text[end + 1..];
                continue;
            }
        }
        let (from, to) = [
            ("&lt;", "<"),
            ("&gt;", ">"),
            ("&amp;", "&"),
            ("&quot;", "\""),
            ("&apos;", "'"),
        ]
        .into_iter()
        .find(|(name, _)| text.starts_with(name))
        .unwrap_or((&text[..1], &text[..1]));
        out.push_str(to);
        text = &text[from.len()..];
    }
    out + text
}

#[test]
fn markup_is_removed_and_other_brackets_stay() {
    assert_eq!(
        plain("<b>Hi</b> &amp;lt; <A HREF=\"x\">you</a><br/>é < 3 <you@example> &c"),
        "Hi &lt; you\né < 3 <you@example> &c"
    );
    assert_eq!(plain("a <b"), "a <b");
}

#[test]
fn picture_rejects_overflowing_stride() {
    use bus::Value::{Bytes, List, Number};
    let overflow = List(vec![
        Number(1),
        Number(3),
        Number(i64::MAX),
        Number(1),
        Number(8),
        Number(4),
        Bytes(vec![0; 4]),
    ]);
    assert!(picture(&overflow).is_none());
}
