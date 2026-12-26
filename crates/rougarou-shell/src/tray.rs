//! StatusNotifier tray items and their menus, over the session bus.
use super::{
    Kind, Settings, Shell,
    bus::*,
    draw::{Canvas, Icon, Rect},
    icons, listen, popup, style,
    ui::Action,
    wallpaper::Image,
};
use std::{
    collections::BTreeMap,
    ffi::{CStr, CString, c_char},
    path::Path,
    ptr,
    sync::{Arc, mpsc},
};

const WATCHER: &CStr = c"org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &CStr = c"/StatusNotifierWatcher";
const ITEM: &CStr = c"org.kde.StatusNotifierItem";
const MENU: &CStr = c"com.canonical.dbusmenu";
const PROPERTIES: &CStr = c"org.freedesktop.DBus.Properties";
const DRIVER: &CStr = c"org.freedesktop.DBus";
const DRIVER_PATH: &CStr = c"/org/freedesktop/DBus";
/// More than any real tray; keeps one client from registering items without end.
const MOST: usize = 64;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Item {
    /// Bus name and object path, joined.
    pub id: String,
    bus: String,
    path: String,
    name: String,
    title: String,
    tip: String,
    status: String,
    theme: String,
    /// Icon names: normal, attention, overlay; and the largest pixmap of each.
    icons: [String; 3],
    pixmaps: [Option<Arc<Pixmap>>; 3],
    menu: String,
}

#[derive(Debug, PartialEq)]
pub struct Pixmap {
    w: i32,
    h: i32,
    argb: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    pub separator: bool,
    pub submenu: bool,
    pub glyph: &'static str,
}

enum Command {
    Activate(String, i32, i32),
    Context(String, i32, i32),
    Menu(String, i32, bool),
    Click(String, i32),
    Close(String, i32),
}
enum Event {
    Items(Vec<Item>),
    Menu(String, i32, Vec<Entry>),
    Stale(String),
}

/// `bus` or `bus/path` or `/path`, as items and watchers name themselves.
fn address(service: &str, sender: &str) -> (String, String) {
    match service.find('/') {
        Some(0) => (sender.into(), service.into()),
        Some(at) => (service[..at].into(), service[at..].into()),
        None => (
            if service.starts_with(':') || sender.is_empty() {
                service
            } else {
                sender
            }
            .into(),
            "/StatusNotifierItem".into(),
        ),
    }
}

fn pixmap(value: Option<&Value>) -> Option<Arc<Pixmap>> {
    value?
        .list()
        .iter()
        .filter_map(|entry| match entry.list() {
            [w, h, Value::Bytes(argb)] => {
                let (w, h) = (
                    i32::try_from(w.number()?).ok()?,
                    i32::try_from(h.number()?).ok()?,
                );
                let size = usize::try_from(w)
                    .ok()?
                    .checked_mul(usize::try_from(h).ok()?)?
                    .checked_mul(4)?;
                (size > 0 && argb.len() >= size && w <= 1024 && h <= 1024)
                    .then_some((size, w, h, argb))
            }
            _ => None,
        })
        .max_by_key(|(size, ..)| *size)
        .map(|(size, w, h, argb)| {
            Arc::new(Pixmap {
                w,
                h,
                argb: argb[..size].to_vec(),
            })
        })
}

impl Item {
    fn read(bus: &str, path: &str, props: &Value) -> Self {
        let text = |key: &str| {
            props
                .get(key)
                .map(Value::text)
                .unwrap_or_default()
                .to_owned()
        };
        let tip = props.get("ToolTip").map(Value::list).unwrap_or_default();
        let tip = [3, 2]
            .into_iter()
            .filter_map(|i| tip.get(i))
            .map(Value::text)
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        Self {
            id: format!("{bus}{path}"),
            bus: bus.into(),
            path: path.into(),
            name: text("Id"),
            title: text("Title"),
            tip: tip.into(),
            status: text("Status"),
            theme: text("IconThemePath"),
            icons: ["IconName", "AttentionIconName", "OverlayIconName"].map(text),
            pixmaps: ["IconPixmap", "AttentionIconPixmap", "OverlayIconPixmap"]
                .map(|key| pixmap(props.get(key))),
            menu: text("Menu"),
        }
    }

    pub fn has_menu(&self) -> bool {
        !self.menu.is_empty() && self.menu != "/NO_DBUSMENU"
    }
    fn attention(&self) -> bool {
        self.status.eq_ignore_ascii_case("needsattention")
    }

    fn matches(&self, token: &str) -> bool {
        let plain = |s: &str| {
            s.rsplit('/')
                .next()
                .unwrap_or(s)
                .to_lowercase()
                .replace('_', "-")
        };
        let token = plain(token);
        !token.is_empty()
            && [
                &self.id,
                &self.bus,
                &self.path,
                &self.name,
                &self.title,
                &self.icons[0],
                &self.icons[1],
            ]
            .iter()
            .any(|s| plain(s) == token)
    }

    pub fn tooltip(&self) -> String {
        let mut chars = self.title.chars();
        let title: String = chars
            .next()
            .into_iter()
            .flat_map(char::to_uppercase)
            .chain(chars)
            .collect();
        if self.tip.is_empty() || self.title.is_empty() {
            return if self.tip.is_empty() {
                title
            } else {
                self.tip.clone()
            };
        }
        if self
            .tip
            .to_lowercase()
            .replace(' ', "")
            .contains(&self.title.to_lowercase())
        {
            self.tip.clone()
        } else {
            format!("{title} - {}", self.tip)
        }
    }
}

/// The visible rows under one `(ia{sv}av)` menu node.
fn entries(node: &Value) -> Vec<Entry> {
    let [_, _, children] = node.list() else {
        return vec![];
    };
    children
        .list()
        .iter()
        .filter_map(|child| {
            let [id, props, nested] = child.list() else {
                return None;
            };
            let text = |key: &str| props.get(key).map(Value::text).unwrap_or_default();
            let on = |key: &str| props.get(key).and_then(Value::number) != Some(0);
            let state = props.get("toggle-state").and_then(Value::number);
            let entry = Entry {
                id: id.number()? as i32,
                // A single underscore marks the access key.
                label: text("label")
                    .replace("__", "\0")
                    .replace('_', "")
                    .replace('\0', "_"),
                enabled: on("enabled"),
                separator: text("type") == "separator",
                submenu: text("children-display") == "submenu" || !nested.list().is_empty(),
                glyph: match (text("toggle-type"), state) {
                    ("", _) => "",
                    ("radio", Some(1)) => "circle-dot",
                    ("radio", _) => "circle",
                    (_, Some(1)) => "check",
                    (_, Some(0) | None) => "",
                    _ => "minus",
                },
            };
            (entry.id > 0
                && on("visible")
                && (entry.separator || entry.submenu || !entry.label.is_empty()))
            .then_some(entry)
        })
        .collect()
}

struct Watcher {
    bus: Bus,
    /// Whether this shell runs the watcher, rather than following another one.
    owner: bool,
    items: BTreeMap<String, Item>,
    tx: mpsc::Sender<Event>,
}

fn c(s: &str) -> CString {
    CString::new(s).unwrap_or_default()
}

macro_rules! call {
    ($bus:expr, $name:expr, $path:expr, $interface:expr, $member:expr, $types:expr $(, $arg:expr)*) => {{
        let mut reply = ptr::null_mut();
        // SAFETY: every argument matches its type code and outlives the call.
        let result = unsafe { sd_bus_call_method($bus.0, $name.as_ptr(), $path.as_ptr(), $interface.as_ptr(), $member.as_ptr(),
            ptr::null_mut(), &mut reply, $types.as_ptr() $(, $arg)*) };
        (result >= 0 && !reply.is_null()).then(|| Message(reply))
    }};
}
/// Sends a call without waiting for its answer.
macro_rules! tell {
    ($bus:expr, $name:expr, $path:expr, $interface:expr, $member:expr, $types:expr $(, $arg:expr)*) => {
        // SAFETY: as above; no callback, so nothing outlives the call.
        unsafe { sd_bus_call_method_async($bus.0, ptr::null_mut(), $name.as_ptr(), $path.as_ptr(), $interface.as_ptr(), $member.as_ptr(),
            ptr::null_mut(), ptr::null_mut(), $types.as_ptr() $(, $arg)*); }
    };
}

impl Watcher {
    fn acquire(&mut self) {
        self.owner = unsafe { sd_bus_request_name(self.bus.0, WATCHER.as_ptr(), 0) } >= 0;
        if self.owner {
            unsafe {
                sd_bus_emit_signal(
                    self.bus.0,
                    WATCHER_PATH.as_ptr(),
                    WATCHER.as_ptr(),
                    c"StatusNotifierHostRegistered".as_ptr(),
                    c"".as_ptr(),
                );
            }
            return;
        }
        let host = c(&format!(
            "org.kde.StatusNotifierHost-{}",
            std::process::id()
        ));
        unsafe {
            sd_bus_request_name(self.bus.0, host.as_ptr(), 0);
        }
        call!(
            self.bus,
            WATCHER,
            WATCHER_PATH,
            WATCHER,
            c"RegisterStatusNotifierHost",
            c"s",
            host.as_ptr()
        );
        let list = call!(
            self.bus,
            WATCHER,
            WATCHER_PATH,
            PROPERTIES,
            c"Get",
            c"ss",
            WATCHER.as_ptr(),
            c"RegisteredStatusNotifierItems".as_ptr()
        )
        .and_then(|reply| Value::read(&reply));
        for name in list.iter().flat_map(Value::list) {
            self.refresh(address(name.text(), ""));
        }
    }

    fn refresh(&mut self, (name, path): (String, String)) {
        let id = format!("{name}{path}");
        let known = self.items.contains_key(&id);
        if !known && self.items.len() >= MOST {
            return;
        }
        let props = call!(
            self.bus,
            c(&name),
            c(&path),
            PROPERTIES,
            c"GetAll",
            c"s",
            ITEM.as_ptr()
        )
        .and_then(|reply| Value::read(&reply));
        let Some(props) = props else { return };
        let item = Item::read(&name, &path, &props);
        if self.items.get(&id) == Some(&item) {
            return;
        }
        self.items.insert(id.clone(), item);
        if !known {
            self.announce(c"StatusNotifierItemRegistered", &id);
        }
        self.changed();
    }

    fn announce(&self, signal: &CStr, id: &str) {
        if self.owner {
            unsafe {
                sd_bus_emit_signal(
                    self.bus.0,
                    WATCHER_PATH.as_ptr(),
                    WATCHER.as_ptr(),
                    signal.as_ptr(),
                    c"s".as_ptr(),
                    c(id).as_ptr(),
                );
            }
        }
    }

    fn send(&self, event: Event) {
        if self.tx.send(event).is_ok() {
            listen::wake();
        }
    }
    fn changed(&self) {
        self.send(Event::Items(self.items.values().cloned().collect()));
    }

    fn forget(&mut self, gone: impl Fn(&Item) -> bool) {
        let ids: Vec<String> = self
            .items
            .values()
            .filter(|i| gone(i))
            .map(|i| i.id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        for id in ids {
            self.items.remove(&id);
            self.announce(c"StatusNotifierItemUnregistered", &id);
        }
        self.changed();
    }

    fn command(&mut self, command: Command) {
        let (Command::Activate(id, ..)
        | Command::Context(id, ..)
        | Command::Menu(id, ..)
        | Command::Click(id, _)
        | Command::Close(id, _)) = &command;
        let Some(item) = self.items.get(id) else {
            return;
        };
        let (bus, path, menu) = (c(&item.bus), c(&item.path), c(&item.menu));
        match &command {
            Command::Activate(_, x, y) => {
                tell!(self.bus, bus, path, ITEM, c"Activate", c"ii", *x, *y)
            }
            Command::Context(_, x, y) => {
                tell!(self.bus, bus, path, ITEM, c"ContextMenu", c"ii", *x, *y)
            }
            Command::Menu(_, parent, opening) => {
                // Some applications only fill a menu in once it is about to show. Asking again on
                // every update would make them send another update.
                if *opening {
                    call!(self.bus, bus, menu, MENU, c"AboutToShow", c"i", *parent);
                    self.event(&bus, &menu, *parent, c"opened");
                }
                let layout = call!(
                    self.bus,
                    bus,
                    menu,
                    MENU,
                    c"GetLayout",
                    c"iias",
                    *parent,
                    1i32,
                    0i32
                )
                .and_then(|reply| {
                    Value::read(&reply)?;
                    Value::read(&reply)
                });
                self.send(Event::Menu(
                    id.clone(),
                    *parent,
                    layout.as_ref().map(entries).unwrap_or_default(),
                ));
            }
            Command::Click(_, entry) => self.event(&bus, &menu, *entry, c"clicked"),
            Command::Close(_, parent) => self.event(&bus, &menu, *parent, c"closed"),
        }
    }

    fn event(&self, bus: &CStr, menu: &CStr, id: i32, name: &CStr) {
        let time = style::now() as u32;
        tell!(
            self.bus,
            bus,
            menu,
            MENU,
            c"Event",
            c"isvu",
            id,
            name.as_ptr(),
            c"s".as_ptr(),
            c"".as_ptr(),
            time
        );
    }

    fn receive(&mut self, msg: &Message) {
        let (interface, member, sender, path) = unsafe {
            (
                text(sd_bus_message_get_interface(msg.0)),
                text(sd_bus_message_get_member(msg.0)),
                text(sd_bus_message_get_sender(msg.0)),
                text(sd_bus_message_get_path(msg.0)),
            )
        };
        if unsafe { sd_bus_message_is_method_call(msg.0, ptr::null(), ptr::null()) } > 0 {
            return self.answer(
                msg,
                &interface,
                &member,
                &sender,
                path.as_bytes() == WATCHER_PATH.to_bytes(),
            );
        }
        match (interface.as_str(), member.as_str()) {
            ("org.freedesktop.DBus", "NameOwnerChanged") if sender == "org.freedesktop.DBus" => {
                let args: Vec<Value> = std::iter::from_fn(|| Value::read(msg)).collect();
                let [name, _, owner] = args.as_slice() else {
                    return;
                };
                if !owner.text().is_empty() {
                    return;
                }
                if name.text().as_bytes() == WATCHER.to_bytes() && !self.owner {
                    self.items.clear();
                    self.acquire();
                    self.changed();
                }
                self.forget(|i| i.bus == name.text());
            }
            ("org.kde.StatusNotifierWatcher", "StatusNotifierItemRegistered") if !self.owner => {
                if let Some(name) = Value::read(msg) {
                    self.refresh(address(name.text(), ""));
                }
            }
            ("org.kde.StatusNotifierWatcher", "StatusNotifierItemUnregistered") if !self.owner => {
                if let Some(name) = Value::read(msg) {
                    let (bus, path) = address(name.text(), "");
                    self.forget(|i| i.bus == bus && i.path == path);
                }
            }
            ("org.kde.StatusNotifierItem", _)
            | ("org.freedesktop.DBus.Properties", "PropertiesChanged") => {
                // Items registered under a well-known name still signal from their unique one.
                let known: Vec<_> = self
                    .items
                    .values()
                    .filter(|i| i.path == path && (i.bus == sender || !i.bus.starts_with(':')))
                    .map(|i| (i.bus.clone(), i.path.clone()))
                    .collect();
                for address in known {
                    self.refresh(address);
                }
            }
            ("com.canonical.dbusmenu", "LayoutUpdated" | "ItemsPropertiesUpdated") => {
                for item in self
                    .items
                    .values()
                    .filter(|i| i.menu == path && (i.bus == sender || !i.bus.starts_with(':')))
                {
                    self.send(Event::Stale(item.id.clone()));
                }
            }
            _ => (),
        }
    }

    /// Answers calls to the watcher object.
    fn answer(&mut self, msg: &Message, interface: &str, member: &str, sender: &str, ours: bool) {
        let list = |types: &CStr, value: bool| unsafe {
            // The item ids as `as`, wrapped in a variant for `Properties.Get`.
            let mut reply = ptr::null_mut();
            if sd_bus_message_new_method_return(msg.0, &mut reply) < 0 {
                return;
            }
            let reply = Message(reply);
            if value {
                sd_bus_message_open_container(reply.0, b'v' as c_char, types.as_ptr());
            }
            sd_bus_message_open_container(reply.0, b'a' as c_char, c"s".as_ptr());
            for id in self.items.keys() {
                sd_bus_message_append(reply.0, c"s".as_ptr(), c(id).as_ptr());
            }
            sd_bus_message_close_container(reply.0);
            if value {
                sd_bus_message_close_container(reply.0);
            }
            sd_bus_send(self.bus.0, reply.0, ptr::null_mut());
        };
        match (interface, member) {
            _ if !ours => (),
            ("org.freedesktop.DBus.Introspectable", "Introspect") => {
                let xml = c"<node><interface name='org.kde.StatusNotifierWatcher'>
<method name='RegisterStatusNotifierItem'><arg type='s' direction='in'/></method>
<method name='RegisterStatusNotifierHost'><arg type='s' direction='in'/></method>
<property name='RegisteredStatusNotifierItems' type='as' access='read'/>
<property name='IsStatusNotifierHostRegistered' type='b' access='read'/>
<property name='ProtocolVersion' type='i' access='read'/>
<signal name='StatusNotifierItemRegistered'><arg type='s'/></signal>
<signal name='StatusNotifierItemUnregistered'><arg type='s'/></signal>
<signal name='StatusNotifierHostRegistered'/>
</interface></node>";
                unsafe {
                    sd_bus_reply_method_return(msg.0, c"s".as_ptr(), xml.as_ptr());
                }
                return;
            }
            ("org.freedesktop.DBus.Properties", "Get") => {
                Value::read(msg);
                match Value::read(msg).as_ref().map(Value::text) {
                    Some("RegisteredStatusNotifierItems") => return list(c"as", true),
                    Some("IsStatusNotifierHostRegistered") => {
                        unsafe {
                            sd_bus_reply_method_return(msg.0, c"v".as_ptr(), c"b".as_ptr(), 1i32);
                        }
                        return;
                    }
                    Some("ProtocolVersion") => {
                        unsafe {
                            sd_bus_reply_method_return(msg.0, c"v".as_ptr(), c"i".as_ptr(), 0i32);
                        }
                        return;
                    }
                    _ => (),
                }
            }
            ("org.freedesktop.DBus.Properties", "GetAll") => {
                // The items themselves are left to `Get`; toolkits only ask for the host flag here.
                unsafe {
                    sd_bus_reply_method_return(
                        msg.0,
                        c"a{sv}".as_ptr(),
                        2i32,
                        c"IsStatusNotifierHostRegistered".as_ptr(),
                        c"b".as_ptr(),
                        1i32,
                        c"ProtocolVersion".as_ptr(),
                        c"i".as_ptr(),
                        0i32,
                    );
                }
                return;
            }
            ("org.kde.StatusNotifierWatcher" | "", "GetRegisteredItems") => {
                return list(c"as", false);
            }
            ("org.kde.StatusNotifierWatcher" | "", "RegisterStatusNotifierHost") => {
                unsafe {
                    sd_bus_reply_method_return(msg.0, c"".as_ptr());
                }
                return;
            }
            ("org.kde.StatusNotifierWatcher" | "", "RegisterStatusNotifierItem") => {
                if let Some(service) = Value::read(msg) {
                    // Answer first: the item may be waiting for this before it serves its properties.
                    unsafe {
                        sd_bus_reply_method_return(msg.0, c"".as_ptr());
                    }
                    self.refresh(address(service.text(), sender));
                    return;
                }
            }
            _ => (),
        }
        unsafe {
            sd_bus_reply_method_errorf(
                msg.0,
                c"org.freedesktop.DBus.Error.UnknownMethod".as_ptr(),
                c"Not supported".as_ptr(),
            );
        }
    }
}

fn serve(tx: mpsc::Sender<Event>, rx: Inbox<Command>) {
    let Some(bus) = Bus::user() else {
        tracing::warn!("tray service could not open user D-Bus");
        return;
    };
    // shortcut: calls block this thread, so one stuck application delays the others by up to this long
    unsafe {
        sd_bus_set_method_call_timeout(bus.0, 1_500_000);
    }
    for rule in [
        c"type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged'",
        c"type='signal',interface='org.kde.StatusNotifierWatcher'",
        c"type='signal',interface='org.kde.StatusNotifierItem'",
        c"type='signal',interface='org.freedesktop.DBus.Properties',arg0='org.kde.StatusNotifierItem'",
        c"type='signal',interface='com.canonical.dbusmenu'",
    ] { call!(bus, DRIVER, DRIVER_PATH, DRIVER, c"AddMatch", c"s", rule.as_ptr()); }
    let mut watcher = Watcher {
        bus,
        owner: false,
        items: BTreeMap::new(),
        tx,
    };
    watcher.acquire();
    loop {
        loop {
            match rx.try_recv() {
                Ok(command) => watcher.command(command),
                Err(mpsc::TryRecvError::Disconnected) => return,
                Err(_) => break,
            }
        }
        let mut msg = ptr::null_mut();
        let progress = unsafe { sd_bus_process(watcher.bus.0, &mut msg) };
        if progress < 0 {
            tracing::warn!(progress, "tray D-Bus loop failed");
            return;
        }
        if !msg.is_null() {
            watcher.receive(&Message(msg));
        }
        if progress == 0 && !rx.wait(&watcher.bus) {
            tracing::warn!("tray D-Bus poll failed");
            return;
        }
    }
}

pub struct Tray {
    rx: mpsc::Receiver<Event>,
    tx: Outbox<Command>,
    /// Each item with its icon and overlay.
    pub items: Vec<(Item, [Option<Icon>; 2])>,
}

fn icon(item: &Item, which: usize) -> Option<Icon> {
    let name = &item.icons[which];
    let themed = || {
        (!name.is_empty())
            .then(|| {
                ["svg", "png"]
                    .iter()
                    .find_map(|ext| {
                        (!item.theme.is_empty() && !name.contains('/'))
                            .then(|| {
                                Icon::load(&Path::new(&item.theme).join(format!("{name}.{ext}")))
                            })
                            .flatten()
                    })
                    .or_else(|| icons::load(name, name))
            })
            .flatten()
    };
    themed().or_else(|| {
        let p = item.pixmaps[which].as_ref()?;
        let pixels = p
            .argb
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&[a, r, g, b]| {
                let premul = |v: u8| ((u16::from(v) * u16::from(a) + 127) / 255) as u8;
                u32::from_be_bytes([a, premul(r), premul(g), premul(b)])
            })
            .collect();
        Icon::from_image(&Image {
            pixels,
            w: p.w,
            h: p.h,
        })
    })
}

impl Tray {
    /// One with nothing in it, that nothing arrives in.
    pub fn idle() -> Self {
        Self {
            rx: mpsc::channel().1,
            tx: channel().unwrap().0,
            items: vec![],
        }
    }

    pub fn start() -> std::io::Result<Self> {
        let (send, rx) = mpsc::channel();
        let (tx, recv) = channel()?;
        std::thread::spawn(move || serve(send, recv));
        Ok(Self {
            rx,
            tx,
            items: vec![],
        })
    }

    /// The items a tray widget shows, by its `hidden` and `hide_passive` options.
    /// shortcut: `drawer` items stay on the bar, add the drawer panel when someone turns it on
    pub fn shown(
        &self,
        hidden: &[&str],
        passive: bool,
    ) -> impl Iterator<Item = &(Item, [Option<Icon>; 2])> {
        self.items.iter().filter(move |(item, _)| {
            (passive || !item.status.eq_ignore_ascii_case("passive"))
                && !hidden.iter().any(|token| item.matches(token))
        })
    }

    pub fn find(&self, id: &str) -> Option<&Item> {
        self.items.iter().map(|(item, _)| item).find(|i| i.id == id)
    }

    pub fn draw(&self, c: &Canvas, settings: &Settings, id: &str, [x, y, w, h]: Rect, ink: u32) {
        let Some((item, [icon, overlay])) = self.items.iter().find(|(i, _)| i.id == id) else {
            return;
        };
        let symbolic = item.icons[usize::from(item.attention())].ends_with("-symbolic");
        match icon {
            Some(icon) if symbolic => c.tinted(icon, x, y, w, ink),
            Some(icon) => c.picture(icon, x, y, w, 1.),
            None => {
                c.glyph(
                    style::glyph(if item.attention() {
                        "warning"
                    } else {
                        "menu-2"
                    }),
                    w,
                    x + w / 2.,
                    y + h / 2.,
                    if item.attention() {
                        settings.role("error")
                    } else {
                        ink
                    },
                );
            }
        }
        if let Some(overlay) = overlay.as_ref().filter(|_| !item.attention()) {
            c.picture(overlay, x, y, w, 1.);
        }
    }

    pub fn open(&self, id: &str, parent: i32) {
        self.tx.send(Command::Menu(id.into(), parent, true));
    }
    fn refresh(&self, id: &str, parent: i32) {
        self.tx.send(Command::Menu(id.into(), parent, false));
    }
    pub fn click(&self, id: &str, entry: i32) {
        self.tx.send(Command::Click(id.into(), entry));
    }
    pub fn closed(&self, id: &str, parent: i32) {
        self.tx.send(Command::Close(id.into(), parent));
    }
    pub fn press(&self, id: &str, context: bool, (x, y): (i32, i32)) {
        self.tx.send(if context {
            Command::Context(id.into(), x, y)
        } else {
            Command::Activate(id.into(), x, y)
        });
    }
}

impl Shell {
    pub fn poll_tray(&mut self) {
        while let Ok(event) = self.tray.rx.try_recv() {
            match event {
                Event::Items(items) => {
                    let mut old = std::mem::take(&mut self.tray.items);
                    self.tray.items = items
                        .into_iter()
                        .map(|item| match old.iter().position(|(i, _)| *i == item) {
                            Some(i) => old.swap_remove(i),
                            None => {
                                let main = if item.attention()
                                    && (!item.icons[1].is_empty() || item.pixmaps[1].is_some())
                                {
                                    1
                                } else {
                                    0
                                };
                                let icons = [icon(&item, main), icon(&item, 2)];
                                (item, icons)
                            }
                        })
                        .collect();
                    for s in self.surfaces.iter_mut().filter(|s| s.kind == Kind::Bar) {
                        s.dirty = true;
                    }
                }
                Event::Menu(id, parent, entries) => {
                    let mut rows: Vec<popup::Row> = entries
                        .into_iter()
                        .map(|e| popup::Row {
                            action: (e.enabled && !e.separator).then(|| {
                                if e.submenu {
                                    Action::TrayMenu(id.clone(), e.id)
                                } else {
                                    Action::TrayClick(id.clone(), e.id)
                                }
                            }),
                            label: if e.separator { String::new() } else { e.label },
                            glyph: e.glyph,
                            submenu: e.submenu,
                        })
                        .collect();
                    if rows.is_empty() {
                        rows.push(popup::Row::text("No menu items…", None));
                    }
                    self.fill_menu(&id, parent, rows);
                }
                Event::Stale(id) => {
                    for parent in self.open_menus(&id) {
                        self.tray.refresh(&id, parent);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Value {
        Value::Text(s.into())
    }
    fn dict(entries: Vec<(&str, Value)>) -> Value {
        Value::List(
            entries
                .into_iter()
                .map(|(k, v)| Value::List(vec![text(k), v]))
                .collect(),
        )
    }

    #[test]
    fn items_read_names_tips_and_the_largest_valid_pixmap() {
        assert_eq!(address("/Item", ":1.4"), (":1.4".into(), "/Item".into()));
        assert_eq!(
            address("org.kde.StatusNotifierItem-9-1", ":1.4"),
            (":1.4".into(), "/StatusNotifierItem".into())
        );
        assert_eq!(
            address(":1.7/org/ayatana/app", ""),
            (":1.7".into(), "/org/ayatana/app".into())
        );
        let map = |w, h, len| {
            Value::List(vec![
                Value::Number(w),
                Value::Number(h),
                Value::Bytes(vec![7; len]),
            ])
        };
        let props = dict(vec![
            ("Id", text("demo_client")),
            ("Title", text("demo")),
            ("Status", text("Passive")),
            ("Menu", text("/NO_DBUSMENU")),
            (
                "ToolTip",
                Value::List(vec![
                    text(""),
                    Value::List(vec![]),
                    text("Synced"),
                    text(""),
                ]),
            ),
            // The biggest one claims more pixels than it sent.
            (
                "IconPixmap",
                Value::List(vec![
                    map(1, 1, 4),
                    map(2, 2, 16),
                    map(9, 9, 16),
                    map(-1, 4, 16),
                ]),
            ),
        ]);
        let item = Item::read(":1.4", "/Item", &props);
        assert_eq!(
            item.pixmaps[0].as_ref().map(|p| (p.w, p.argb.len())),
            Some((2, 16))
        );
        assert_eq!(item.tooltip(), "Demo - Synced");
        assert!(!item.has_menu() && item.matches("demo-client") && !item.matches("other"));
        let tray = Tray {
            rx: mpsc::channel().1,
            tx: channel().unwrap().0,
            items: vec![(item, [None, None])],
        };
        assert_eq!(
            (
                tray.shown(&[], false).count(),
                tray.shown(&[], true).count(),
                tray.shown(&["demo"], true).count()
            ),
            (0, 1, 0)
        );
    }

    #[test]
    fn menus_skip_hidden_rows_and_keep_toggles_and_submenus() {
        let node = |id, props, children: Vec<Value>| {
            Value::List(vec![Value::Number(id), dict(props), Value::List(children)])
        };
        let rows = entries(&node(
            0,
            vec![],
            vec![
                node(1, vec![("label", text("_Open a__b"))], vec![]),
                node(
                    2,
                    vec![
                        ("label", text("On")),
                        ("toggle-type", text("radio")),
                        ("toggle-state", Value::Number(1)),
                    ],
                    vec![],
                ),
                node(3, vec![("type", text("separator"))], vec![]),
                node(
                    4,
                    vec![("label", text("Gone")), ("visible", Value::Number(0))],
                    vec![],
                ),
                node(
                    5,
                    vec![("label", text("More")), ("enabled", Value::Number(0))],
                    vec![node(6, vec![], vec![])],
                ),
            ],
        ));
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 2, 3, 5]);
        assert_eq!(
            (rows[0].label.as_str(), rows[1].glyph),
            ("Open a_b", "circle-dot")
        );
        assert!(rows[2].separator && rows[3].submenu && !rows[3].enabled);
        assert!(entries(&Value::Number(1)).is_empty());
    }
}
