//! The settings window.
pub(super) mod catalog;
mod cards;
mod controls;
mod figures;
mod keys;
mod stage;
mod displays;
mod lanes;
mod looks;
pub mod pads;
mod page;
mod popups;
mod store;

use super::*;
use crate::config::shortcuts::Job;
use catalog::{Control, Output, Row, tr};
use lanes::{Layout, Spot};
use popups::{Ask, Open, Sheet};
use smithay_client_toolkit::{
    delegate_xdg_shell, delegate_xdg_window,
    reexports::protocols::{
        wp::keyboard_shortcuts_inhibit::zv1::client::{
            zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1,
            zwp_keyboard_shortcuts_inhibitor_v1::{Event, ZwpKeyboardShortcutsInhibitorV1 as Inhibitor},
        },
        xdg::shell::client::xdg_toplevel::ResizeEdge,
    },
    seat::pointer::{CursorIcon, PointerData, PointerEvent, PointerEventKind},
    shell::xdg::window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
};
use std::{cell::{Cell, RefCell}, collections::{HashMap, HashSet}, rc::Rc};
use store::{Draft, Path, Store};
pub use store::Change;
use toml::Value as Toml;
use ui::Action;
use view::View;
use wayland_client::{Proxy, protocol::wl_pointer::WlPointer};

pub(super) type Manager = ZwpKeyboardShortcutsInhibitManagerV1;
wayland_client::delegate_noop!(Shell: ignore Manager);

pub use catalog::on_path;
pub use keys::{caps_width, draw_caps};

pub struct Recording {
    proxy: Inhibitor,
    pub active: bool,
}

impl Recording {
    pub fn start(manager: &Manager, surface: &wayland_client::protocol::wl_surface::WlSurface, seat: &wayland_client::protocol::wl_seat::WlSeat, qh: &QueueHandle<Shell>) -> Self {
        Self { proxy: manager.inhibit_shortcuts(surface, seat, qh, ()), active: false }
    }
}

impl std::ops::Drop for Recording {
    fn drop(&mut self) { self.proxy.destroy(); }
}

impl wayland_client::Dispatch<Inhibitor, ()> for Shell {
    fn event(state: &mut Self, proxy: &Inhibitor, event: Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let Some((_, record)) = &mut state.shelf.recording && record.proxy == *proxy {
            if matches!(event, Event::Active) { record.active = true; } else { state.shelf.recording = None; }
            return;
        }
        if let Some(w) = &mut state.preferences && let Some((_, Some(record))) = &mut w.page.recording && record.proxy == *proxy {
            if matches!(event, Event::Active) { record.active = true; }
            else {
                w.page.recording = None;
                w.page.notice = Some((false, "Recording stopped.".into()));
            }
            w.dirty = true;
        }
    }
}

pub fn chord(state: &xkb::State, code: xkb::Keycode) -> Option<String> {
    let map = state.get_keymap();
    let base = |layout| map.key_get_syms_by_level(code, layout, 0).first().copied();
    let mut sym = base(state.key_get_layout(code))?;
    if sym.key_char().is_some_and(|ch| !ch.is_ascii()) {
        sym = (0..map.num_layouts()).filter_map(base)
            .find(|s| s.key_char().is_some_and(|ch| ch.is_ascii() && !ch.is_ascii_control()))
            .unwrap_or(sym);
    }
    let name = xkb::keysym_get_name(sym);
    if matches!(name.as_str(), "" | "NoSymbol" | "Shift_L" | "Shift_R" | "Control_L" | "Control_R" |
        "Alt_L" | "Alt_R" | "Super_L" | "Super_R" | "Meta_L" | "Meta_R" | "ISO_Level3_Shift") { return None; }
    let mut text = String::new();
    for (modifier, label) in [(xkb::MOD_NAME_LOGO, "Super+"), (xkb::MOD_NAME_CTRL, "Ctrl+"),
        (xkb::MOD_NAME_ALT, "Alt+"), (xkb::MOD_NAME_SHIFT, "Shift+")] {
        if state.mod_name_is_active(modifier, xkb::STATE_MODS_EFFECTIVE) { text.push_str(label); }
    }
    text.push_str(&name);
    Some(text)
}

/// What a recorded key combination is for. The text is the one it replaces, if any.
#[derive(Clone, PartialEq)]
pub enum Record { Setting(Path, String), Shortcut(usize, String), Pad(String, String), Command(String, Vec<String>) }

/// A text being typed.
#[derive(Clone)]
pub struct Field {
    pub id: String,
    pub text: String,
    pub cursor: usize,
    /// What it held at first.
    pub start: String,
    pub commit: popups::Pick,
}

#[derive(Clone)]
pub struct Slide {
    pub path: Path,
    /// The other end of a range.
    pub high: Option<Path>,
    /// Which value of a list it moves.
    pub item: Option<usize>,
    pub left: f64, pub wide: f64,
    pub min: f64, pub max: f64, pub step: f64,
    pub int: bool,
    /// Where the lower end of a range keeps the upper one from going further.
    pub floor: f64,
}

impl Slide {
    fn at(&self, x: f64) -> f64 {
        let part = ((x - self.left - 2.) / (self.wide - 4.)).clamp(0., 1.);
        let n = self.min + ((part * (self.max - self.min)) / self.step).round() * self.step;
        // Steps such as 0.05 have no exact form.
        (n.clamp(self.min, self.max).max(self.floor) * 1e4).round() / 1e4
    }
}

type DisplayGrab = (String, [i64; 2], f64, (f64, f64));
type ToldBanner = (([f64; 4], [f64; 4]), String);

/// Something picked up with the pointer: a widget, or a display with where it was, its scale and the canvas centre.
#[derive(Clone, Default)]
pub struct Grab { pub pad: Option<pads::Held>, pub spot: Option<Spot>, pub display: Option<DisplayGrab>, pub from: (f64, f64) }

pub struct Drag { pub grab: Grab, pub at: (f64, f64) }

#[derive(Clone)]
pub enum Act {
    Nothing,
    Page(String), Group(String), Tab(String), Layer(String), Reveal(String, Option<usize>), ChangedOnly, Clear, Close, Quiet, More([f64; 4]),
    /// Runs the act when it is asked for a second time.
    Confirm(String, Rc<Act>),
    Set(Vec<Change>), Table(Path, String), Fail(String), Custom(Path), Pending(String, String),
    Focus(Field), Commit,
    Slide(Slide), Step { path: Path, from: i64, by: i64, min: i64, max: i64 },
    Ask(Ask), Open(Rc<dyn Fn() -> Ask>), Source { source: String, title: String, chosen: String, path: Path }, Apps(Option<String>, String), DefaultApp(usize, Option<String>), Pick(String), Dismiss,
    Tint([f64; 4], bool), Hex(String), Category(String), Choose(String), Inspect, Copy(String),
    Record(Record), StopRecording, Keys(usize, Vec<String>), MapKey(String, usize), MapMove(Record), MapTo(String, Option<usize>), PadKeys(String, Vec<String>), Command(Option<String>, String, String), Unbind(String), Release, OpenFolder,
    ResetPad(String), DropPad(String), NewPad(String), ResetUsage, Export(bool), SaveExport(bool, String),
    /// The entries of a list: change one key, open one or a new one, move, remove, add the new one.
    Entry(Path, usize, String, Toml), Edit(Path, Option<usize>), EditGroup(Path, usize), Swap(Path, usize, usize), Remove, Add,
    Look(looks::Act),
    Grab(Grab), Arrange(Layout), PickWidgets(Vec<Spot>), AddWidget(usize), NameWidget(usize, Option<String>), PutWidget(usize, String, Option<String>), DropWidget(String),
    NewMonitor(String), DropMonitor(Path), Unplace, Place(Option<()>),
}

/// What the shell must do for the window.
enum Effect { Look(looks::Act), Reload, Run(String), Copy(String), Record(Record), Control(Value), ClearUsage, Close }

/// Everything the window shows.
#[derive(Default)]
pub struct Page {
    store: Store,
    keys: Option<crate::config::shortcuts::Editor>,
    rows: Vec<Row>,
    nav: Vec<catalog::Nav>,
    outputs: Vec<Output>,
    /// What opens each kind of file, in the order of `defaults::KINDS`.
    apps: Vec<Option<App>>,
    /// A small copy of the wallpaper, for the pictures.
    pub wallpaper: Option<Rc<super::wallpaper::Image>>,
    /// The keyboard layouts in use.
    layouts: Vec<String>,
    page: String,
    query: String,
    changed_only: bool,
    /// Groups that are not in the state they start in.
    flipped: HashSet<String>,
    /// The group each page shows.
    tabs: HashMap<String, String>,
    /// What the page explains, the line for it with the area it is in, and what it says otherwise.
    tips: RefCell<Vec<cards::Tip>>,
    told: RefCell<ToldBanner>,
    /// Whether nothing in the group being drawn works yet, which is said once above it.
    idle: Cell<bool>,
    pub looks: looks::State,
    pub pictures: super::pictures::Pictures,
    notice: Option<(bool, String)>,
    confirm: Option<String>,
    focus: Option<Field>,
    asks: Vec<Open>,
    scroll: f64,
    side: Cell<f64>,
    reveal_page: Cell<bool>,
    /// How far the page, the sidebar and the popup can scroll.
    limits: RefCell<[f64; 3]>,
    /// Where the choices below the keyboard map are, and how many are side by side.
    list: std::cell::Cell<([f64; 4], usize)>,
    tops: RefCell<Vec<(String, f64)>>,
    /// Whether the page is longer than its area and shows a scrollbar.
    long: std::cell::Cell<bool>,
    jump: Option<String>,
    /// The modifiers the keyboard map shows, and the shortcut it led to.
    layer: Option<String>,
    lit: Option<usize>,
    /// The keys being recorded were asked for on the map.
    moving: bool,
    recording: Option<(Record, Option<Recording>)>,
    /// A time format being written by hand, although it matches a usual one.
    custom: Option<Path>,
    /// The name of a new entry in a map, until it has a value.
    pending: Option<(String, String)>,
    slide: Option<Slide>,
    /// A stepper held down, and when it steps next.
    hold: Option<(Act, Instant)>,
    tint: Option<([f64; 4], bool)>,
    drag: Option<Drag>,
    zones: RefCell<Vec<([f64; 4], lanes::Drop)>>,
    picked: Vec<Spot>,
    chosen: Option<String>,
    moved: Vec<(String, [i64; 2])>,
    placing: Option<pads::Placing>,
    /// The control the keyboard is on.
    ring: Option<usize>,
}

/// The page and group a name from the outside asks for.
fn target(context: &str, bar: &str) -> Option<(String, Option<&'static str>)> {
    Some(match context {
        "" => return None,
        "bar" => (format!("bar:{bar}"), None),
        "settings" => (looks::PAGE.into(), None),
        "themes" => (looks::PAGE.into(), Some("looks")),
        "wallpapers" | "wallpaper" => (looks::PAGE.into(), Some("walls")),
        "shortcuts" | "keybinds" => ("rougarou-shortcuts".into(), None),
        "shell-shortcuts" => ("rougarou-shortcuts".into(), Some("shell-shortcuts|shell-keys-panels")),
        "templates" => (looks::PAGE.into(), Some("apps")),
        "control-center" => ("panels".into(), Some("control-center|layout")),
        "osd" => ("notifications".into(), Some("osd|osd")),
        "location" => ("calendar".into(), Some("location|location")),
        "services" => ("system".into(), Some("services|audio")),
        "hooks" => ("system".into(), Some("hooks|lifecycle")),
        "media" => ("system".into(), None),
        "keyboard" => ("rougarou".into(), None),
        other => (other.into(), None),
    })
}

impl Page {
    /// Reads everything again. What is open and typed stays.
    fn reload(&mut self) {
        let (draft, live) = (self.store.draft.take(), self.store.live.take());
        self.store = Store::load();
        (self.store.draft, self.store.live) = (draft, live);
        self.keys = match crate::config::shortcuts::Editor::open() {
            Ok(keys) => Some(keys),
            Err(err) => {
                tracing::warn!(%err, "could not open shortcuts editor");
                if self.store.notice.is_empty() { self.notice = Some((false, err.to_string())); }
                None
            }
        };
        self.looks.reload();
        self.rebuild();
        if !self.store.notice.is_empty() { self.notice = Some((false, self.store.notice.clone())); }
    }

    fn rebuild(&mut self) {
        self.rows = catalog::rows(&self.store, &self.outputs, self.keys.as_ref());
        self.nav = catalog::navigation(&self.store);
        for item in self.nav.iter_mut().filter(|n| n.level == 2) {
            if let Some((_, name)) = item.page.split_once('/') { item.label = self.outputs.iter().find(|o| o.name == name).map_or(name, |o| o.title()).into(); }
        }
        if !self.nav.iter().any(|n| n.level > 0 && n.page == self.page) { self.page = "appearance".into(); }
    }

    fn go(&mut self, page: &str) {
        self.page = page.into();
        self.reveal_page.set(true);
        (self.scroll, self.confirm, self.custom, self.ring, self.lit) = (0., None, None, None, None);
        self.query.clear();
        self.focus = None;
        self.picked.clear();
    }

    /// Whether a popup is over the page.
    fn covered(&self) -> bool { self.asks.last().is_some_and(|open| !matches!(open.ask, Ask::Key { .. })) }

    fn ask(&mut self, ask: Ask) { self.asks.push(Open::new(ask)); self.ring = None; }

    /// Saves changes, if they are any, and tells the shell when its own settings are among them.
    fn save(&mut self, changes: Vec<Change>) -> Option<Effect> {
        let changes = self.store.settle(changes);
        if changes.is_empty() { return None; }
        match self.store.apply(changes) {
            Ok(shell) => {
                self.notice = None;
                if shell { return Some(Effect::Reload); }
                self.rebuild();
            }
            Err(err) => {
                self.reload();
                self.notice = Some((false, format!("{} {err}", tr("settings.errors.write"))));
            }
        }
        None
    }

    /// A change to the compositor's key bindings.
    fn bind(&mut self, change: impl FnOnce(&mut crate::config::shortcuts::Editor) -> Result<()>) -> Option<Effect> {
        let done = match &mut self.keys { Some(keys) => change(keys), None => Err("The shortcuts could not be read.".into()) };
        self.notice = done.err().map(|err| (false, err.to_string()));
        let notice = self.notice.take();
        self.reload();
        self.notice = notice.or(self.notice.take());
        None
    }

    /// Takes what was typed, if it is something else than before.
    fn commit(&mut self) -> Option<Effect> {
        let field = self.focus.take()?;
        if field.id == "search" || field.text == field.start { return None; }
        let next = (field.commit)(&field.text);
        self.run(next)
    }

    fn run(&mut self, act: Act) -> Option<Effect> {
        if !matches!(act, Act::Confirm(..)) { self.confirm = None; }
        // The keys of the map stay in reach while one of them is being set, and anything else ends that.
        if !self.asks.is_empty() && !self.covered() && !matches!(act, Act::Pick(_) | Act::Nothing | Act::Quiet) { self.asks.pop(); }
        match act {
            Act::Nothing => (),
            Act::Page(page) => self.go(&page),
            Act::Group(id) => self.flip(&id),
            Act::Tab(id) => {
                if self.page == looks::PAGE { self.scroll = 0.; }
                self.jump = Some(if self.everything() || self.page == looks::PAGE { id.clone() } else { page::TABS.into() });
                self.tabs.insert(self.page.clone(), id);
            }
            Act::Layer(mods) => self.layer = Some(mods),
            Act::Reveal(group, row) => self.reveal(group, row),
            Act::ChangedOnly => { self.changed_only = !self.changed_only; self.scroll = 0.; }
            Act::Clear => { self.query.clear(); self.focus = None; self.scroll = 0.; }
            Act::Quiet => self.notice = None,
            Act::Close => return Some(Effect::Close),
            Act::More(at) => {
                let label = tr("settings.window.export-config");
                self.ask(Ask::menu(at, vec![popups::Item::new("export", label)], "", Rc::new(|_| Act::Ask(Ask::Sheet(Sheet::Export)))));
            }
            Act::Confirm(id, run) => {
                if self.confirm.as_ref() != Some(&id) { self.confirm = Some(id); return None; }
                self.confirm = None;
                return self.run((*run).clone());
            }
            Act::Set(changes) => {
                if changes.iter().any(|(path, _)| self.custom.as_ref() != Some(path)) { self.custom = None; }
                return self.save(changes);
            }
            Act::Table(path, name) => {
                let at: Path = path.into_iter().chain([name]).collect();
                if !self.store.made_here(&at) { return self.run(Act::Fail("This entry comes from a file of yours. Remove it there.".into())); }
                return self.save(vec![(at, None)]);
            }
            Act::Fail(text) => self.notice = Some((false, text)),
            Act::Custom(path) => self.custom = Some(path),
            Act::Pending(id, name) => self.pending = (!name.is_empty()).then_some((id, name)),
            Act::Focus(field) => self.focus = Some(field),
            Act::Commit => return self.commit(),
            Act::Slide(_) | Act::Tint(..) | Act::Grab(_) => (),
            Act::Look(act) => return Some(Effect::Look(act)),
            Act::Step { path, from, by, min, max } => {
                let next = (from + by).clamp(min, max);
                self.store.live = Some((path.clone(), next.into()));
                self.hold = Some((Act::Step { path, from: next, by, min, max }, Instant::now() + Duration::from_millis(350)));
            }
            Act::Ask(ask) => self.ask(ask),
            Act::Open(ask) => self.ask(ask()),
            Act::DefaultApp(i, Some(id)) => {
                self.notice = defaults::KINDS[i].choose(&id).err().map(|error| (false, error.to_string()));
                self.apps = defaults::KINDS.iter().map(defaults::Kind::current).collect();
            }
            Act::Apps(old, chord) => {
                let items = App::all().iter().map(|a| popups::Item::new(&a.id, &a.name)).collect();
                self.ask(Ask::search(tr("settings.controls.app-picker.title"), items, "", Rc::new(move |id| Act::Command(old.clone(), chord.clone(), keys::launch(id)))));
            }
            // These need the shell.
            Act::Source { .. } | Act::DefaultApp(_, None) | Act::Inspect => (),
            Act::Pick(value) => {
                let open = self.asks.pop()?;
                return self.run(open.pick(&value));
            }
            Act::Dismiss => {
                self.asks.pop();
                if self.asks.is_empty() { self.store.draft = None; }
            }
            Act::Hex(text) => {
                let candidate = text.trim();
                let prefixed = if candidate.starts_with('#') { candidate.to_owned() } else { format!("#{candidate}") };
                match (style::parse_hex(&prefixed), self.asks.last_mut()) {
                    (Some(color), Some(Open { ask: Ask::Color { hsv, .. }, .. })) => *hsv = popups::hsv(color),
                    _ => self.notice = Some((false, format!("\"{text}\" is not a colour."))),
                }
            }
            Act::Category(name) => if let Some(open) = self.asks.last_mut() && let Ask::Glyphs { category, .. } = &mut open.ask { (*category, open.scroll) = (name, 0.); },
            Act::Choose(name) => if let Some(Open { ask: Ask::Glyphs { chosen, .. }, .. }) = self.asks.last_mut() { *chosen = name; },
            Act::Copy(text) => return Some(Effect::Copy(text)),
            Act::Record(record) => { self.moving = false; return Some(Effect::Record(record)); }
            Act::MapMove(record) => { self.moving = true; return Some(Effect::Record(record)); }
            Act::StopRecording => self.recording = None,
            Act::Keys(index, keys) => return self.bind(|e| e.save(index, keys)),
            Act::PadKeys(name, keys) => return self.bind(|e| e.toggle_scratchpad(&name, &keys)),
            Act::Command(old, key, line) => return self.bind(|e| {
                let argv = apps::parse_command(&line)?;
                // The same key gets something else to do, also if that was no command before.
                if old.as_ref() == Some(&key) { return e.assign(&key, |k| keys::same(k, &key), Some(Job::Run(argv))); }
                e.bind(old.as_deref(), Some((&key, &argv)))
            }),
            Act::MapKey(chord, tab) => return self.map_key(chord, tab),
            Act::MapTo(chord, row) => return self.bind(|e| e.assign(&chord, |k| keys::same(k, &chord), row.map(Job::Row))),
            Act::Unbind(key) => return self.bind(|e| e.bind(Some(&key), None)),
            Act::OpenFolder => {
                let folder = self.keys.as_ref()?.folder();
                return Some(Effect::Run(format!("exec {}", store::join(&["xdg-open".into(), folder]))));
            }
            Act::Release => return self.bind(crate::config::shortcuts::Editor::release),
            Act::NewPad(id) => return self.new_pad(&id),
            Act::ResetPad(name) => return Some(Effect::Control(json!({"cmd":"reset-scratchpad","name":name}))),
            Act::DropPad(name) => {
                if let Some(effect) = self.bind(|e| e.toggle_scratchpad(&name, &[])) { return Some(effect); }
                if self.notice.is_some() { return None; }
                return self.save(vec![(vec!["rougarou".into(), "scratchpads".into(), name], None)]);
            }
            Act::ResetUsage => return Some(Effect::ClearUsage),
            Act::Export(full) => self.ask(Ask::files("", true, Rc::new(move |dir| Act::SaveExport(full, dir.into())))),
            Act::SaveExport(full, dir) => {
                use std::io::Write;
                use std::os::unix::fs::OpenOptionsExt;
                let dir = std::path::Path::new(&dir);
                let name = |n: usize| dir.join(if n == 0 { "rougarou-config.toml".into() } else { format!("rougarou-config-{n}.toml") });
                let done = settings::export(full).and_then(|text| {
                    for n in 0..10_000usize {
                        let candidate = name(n);
                        match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&candidate) {
                            Ok(mut f) => {
                                f.write_all(text.as_bytes())?;
                                f.sync_all()?;
                                return Ok(candidate);
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                            Err(e) => return Err(e.into()),
                        }
                    }
                    Err("Too many exported configuration files in that folder.".into())
                });
                self.asks.clear();
                self.notice = Some(match done {
                    Ok(file) => (true, format!("{} {}", tr("settings.window.export-config-saved"), file.display())),
                    Err(err) => (false, format!("{} {err}", tr("settings.errors.export-config"))),
                });
            }
            Act::Entry(list, index, key, value) => {
                let mut table = self.store.entries(&list).get(index)?.1.clone();
                table.insert(key, value);
                return self.save(self.store.entry(&list, Some(index), Some(table)));
            }
            Act::Edit(list, index) => {
                let control = match list.last().map(String::as_str) { Some("behavior") => Control::Idle, Some("filter") => Control::Filters, _ => Control::Session };
                let table = match index { Some(i) => self.store.entries(&list).get(i)?.1.clone(), None => popups::blank(&control) };
                self.store.draft = Some(Draft { list, index, table });
                self.ask(Ask::Sheet(Sheet::Entry(control)));
            }
            Act::EditGroup(list, index) => {
                self.store.draft = Some(Draft { table: self.store.entries(&list).get(index)?.1.clone(), list, index: Some(index) });
                self.ask(Ask::Sheet(Sheet::Group));
            }
            Act::Swap(list, a, b) => return self.save(self.store.swap(&list, a, b)),
            Act::Remove | Act::Add => {
                let adding = matches!(act, Act::Add);
                if adding && !self.store.draft.as_ref().is_some_and(popups::ready) { return None; }
                let draft = self.store.draft.take()?;
                self.asks.clear();
                // What was changed in one that was there is saved already.
                if adding && draft.index.is_some() { return None; }
                let table = adding.then_some(draft.table);
                return self.save(self.store.entry(&draft.list, draft.index, table));
            }
            Act::Arrange(next) => { self.picked.clear(); return self.save(self.arrange(&next)); }
            Act::PickWidgets(spots) => self.picked = spots,
            Act::AddWidget(lane) => self.ask(self.widget_picker(lane)),
            Act::NameWidget(lane, kind) => self.ask(self.widget_namer(lane, kind)),
            Act::PutWidget(lane, id, kind) => {
                let mut next = self.layout();
                next.lanes[lane].push(id.clone());
                let mut changes = self.arrange(&next);
                if let Some(kind) = kind { changes.push((vec!["widget".into(), id, "type".into()], Some(kind.into()))); }
                return self.save(changes);
            }
            Act::DropWidget(id) => { self.asks.clear(); return self.save(self.drop_widget(&id)); }
            Act::NewMonitor(page) => {
                let taken = catalog::monitors(&self.store, &page);
                let items = self.outputs.iter().filter(|o| !taken.contains(&o.name)).map(|o| popups::Item { glyph: "device-desktop".into(), ..popups::Item::new(&o.name, &o.name) }).collect();
                let title = tr("settings.entities.monitor-override.new-title").into();
                self.ask(Ask::Search { title, items, chosen: String::new(), free: true, pick: Rc::new(move |name| {
                    if name.trim().is_empty() || taken.iter().any(|t| t == name) { return Act::Fail(tr("settings.entities.monitor-override.exists").into()); }
                    let mut root = catalog::root(&page);
                    root.extend(["monitor".to_string(), name.trim().into()]);
                    Act::Set(vec![(root, Some(Toml::Table(Default::default())))])
                }) });
            }
            Act::DropMonitor(path) => { self.page = self.page.split('/').next().unwrap_or_default().into(); return self.save(vec![(path, None)]); }
            Act::Unplace => {
                self.moved.clear();
                let changes = self.places().into_iter().map(|(path, _)| (path, None)).collect();
                return self.save(changes);
            }
            Act::Place(apply) => {
                let changes = if apply.is_some() { self.places() } else { vec![] };
                self.moved.clear();
                return self.save(changes);
            }
        }
        None
    }

    /// Moves a slider's value to the pointer.
    fn slide_to(&mut self, x: f64) {
        let Some(slide) = &self.slide else { return };
        let n = slide.at(x);
        let read = |path: &Path| self.store.get(path).as_ref().and_then(store::number);
        let n = match &slide.high {
            Some(high) => n.min(read(high).unwrap_or(slide.max)),
            None => n,
        };
        let value = if slide.int { Toml::from(n.round() as i64) } else { n.into() };
        let value = match slide.item {
            Some(i) => { let mut list = self.store.list(&slide.path); if let Some(old) = list.get_mut(i) { *old = value; } Toml::Array(list) }
            None => value,
        };
        self.store.live = Some((slide.path.clone(), value));
    }

    /// Takes hold of a slider; of a range, the nearer end.
    fn grip(&mut self, mut slide: Slide, x: f64) {
        if let Some(high) = &slide.high {
            let read = |path: &Path, or: f64| self.store.get(path).as_ref().and_then(store::number).unwrap_or(or);
            let (low, top, at) = (read(&slide.path, slide.min), read(high, slide.max), slide.at(x));
            if (top - at).abs() < (at - low).abs() || at > top {
                slide = Slide { path: high.clone(), high: None, floor: low, ..slide };
            }
        }
        self.slide = Some(slide);
        self.slide_to(x);
    }

    fn tint_to(&mut self, (x, y): (f64, f64)) {
        let Some(([left, top, w, h], hue)) = self.tint else { return };
        let part = |n: f64| n.clamp(0., 1.);
        if let Some(Open { ask: Ask::Color { hsv, .. }, .. }) = self.asks.last_mut() {
            if hue { hsv[0] = part((x - left) / w).min(0.9999); } else { hsv[1] = part((x - left) / w); hsv[2] = 1. - part((y - top) / h); }
        }
    }

    /// The pointer went up: what was dragged is saved.
    fn release(&mut self) -> Option<Effect> {
        (self.slide, self.hold, self.tint) = (None, None, None);
        if let Some(drag) = self.drag.take() {
            if let Some(held) = drag.grab.pad { return self.drop_pad(held.part); }
            if let Some(from) = drag.grab.spot {
                if !drag.grab.moved(drag.at) { return None; }
                let (_, to) = self.drop(drag.at)?;
                let mut next = self.layout();
                next.shift(from, to);
                return self.save(self.arrange(&next));
            }
            if let Some((name, ..)) = drag.grab.display.clone() && !drag.grab.moved(drag.at) {
                self.chosen = Some(name);
                self.show_display();
            }
            return None;
        }
        let change = self.store.live.take()?;
        self.save(vec![(change.0, Some(change.1))])
    }

    /// Steps again while a stepper is held. Returns whether it did.
    fn poll(&mut self) -> bool {
        let Some((Act::Step { path, from, by, min, max }, due)) = &self.hold else { return false };
        if Instant::now() < *due { return false; }
        let (path, next) = (path.clone(), (from + by).clamp(*min, *max));
        let again = Act::Step { path: path.clone(), from: next, by: *by, min: *min, max: *max };
        self.store.live = Some((path, next.into()));
        self.hold = Some((again, Instant::now() + Duration::from_millis(70)));
        true
    }

    fn wheel(&mut self, (x, y): (f64, f64), pixels: f64) {
        let limits = *self.limits.borrow();
        let own = self.covered() || limits[2] > 0. && super::draw::inside(self.list.get().0, x, y);
        let (offset, limit) = if let Some(open) = self.asks.last_mut().filter(|_| own) { (&mut open.scroll, limits[2]) }
            else if x < page::DIVIDER { (self.side.get_mut(), limits[1]) } else { (&mut self.scroll, limits[0]) };
        *offset = (*offset + pixels).clamp(0., limit);
    }

    /// Gives a recorded key combination to what asked for it.
    fn recorded(&mut self, chord: String) -> Option<Effect> {
        let (record, _) = self.recording.take()?;
        let swap = |mut keys: Vec<String>, old: &str| {
            match keys.iter().position(|k| k == old) { Some(i) => keys[i] = chord.clone(), None => keys.push(chord.clone()) }
            let mut seen = HashSet::new();
            keys.retain(|k| seen.insert(k.clone()));
            keys
        };
        match record {
            Record::Setting(path, _) if path[0] == "#" => self.save(vec![(path, Some(chord.into()))]),
            Record::Setting(path, old) => { let keys = swap(self.store.strings(&path), &old); self.save(vec![(path, Some(keys.into()))]) }
            Record::Shortcut(index, old) => { let keys = swap(self.keys.as_ref()?.rows.get(index)?.keys.clone(), &old); self.run(Act::Keys(index, keys)) }
            Record::Pad(name, old) => {
                let keys = self.keys.as_ref()?.scratchpads.iter().filter(|(_, pad)| *pad == name).map(|(key, _)| key.clone()).collect();
                self.run(Act::PadKeys(name, swap(keys, &old)))
            }
            Record::Command(old, _) if old.is_empty() => { self.pending = Some(("command".into(), chord)); None }
            Record::Command(old, argv) => self.bind(|e| e.bind((!old.is_empty()).then_some(old.as_str()), Some((&chord, &argv)))),
        }
    }

    /// Edits the text that has the keyboard. Returns whether the key was for it.
    fn edit(&mut self, key: xkb::Keysym, text: &str) -> bool {
        use xkb::Keysym as K;
        let Some(field) = &mut self.focus else { return false };
        let back = |f: &Field| f.text[..f.cursor].char_indices().next_back().map_or(0, |(i, _)| i);
        let on = |f: &Field| f.text[f.cursor..].chars().next().map_or(f.cursor, |c| f.cursor + c.len_utf8());
        match key {
            K::Left => field.cursor = back(field),
            K::Right => field.cursor = on(field),
            K::Home => field.cursor = 0,
            K::End => field.cursor = field.text.len(),
            K::BackSpace => { let at = back(field); field.text.replace_range(at..field.cursor, ""); field.cursor = at; }
            K::Delete => { let to = on(field); field.text.replace_range(field.cursor..to, ""); }
            _ if !text.is_empty() && !text.chars().any(char::is_control) && field.text.len() + text.len() <= 4096 => {
                field.text.insert_str(field.cursor, text);
                field.cursor += text.len();
            }
            _ => return false,
        }
        if field.id == "search" { self.query = field.text.clone(); self.scroll = 0.; }
        true
    }

    /// Keys for the open popup. `None` means it had no use for this one.
    fn popup_key(&mut self, key: xkb::Keysym, text: &str) -> Option<Option<Effect>> {
        use xkb::Keysym as K;
        let limit = self.limits.borrow()[2];
        let open = self.asks.last_mut()?;
        if key == K::Escape { return Some(self.run(Act::Dismiss)); }
        if let Ask::Glyphs { chosen, .. } = &open.ask {
            let names = open.glyphs();
            let at = names.iter().position(|n| n == chosen);
            let by = match key { K::Left => -1, K::Right => 1, K::Up => -(popups::ACROSS as isize), K::Down => popups::ACROSS as isize, _ => 0 };
            if by != 0 && !names.is_empty() {
                let next = at.map_or(0, |at| at.saturating_add_signed(by).min(names.len() - 1));
                let top = (next / popups::ACROSS) as f64 * popups::PITCH;
                open.scroll = open.scroll.clamp((top - 5. * popups::PITCH).max(0.), top).min(limit);
                return Some(self.run(Act::Choose(names[next].into())));
            }
            if matches!(key, K::Return | K::KP_Enter) { let name = names.get(at?)?.to_string(); return Some(self.run(Act::Pick(name))); }
        }
        let items = open.items();
        if items.is_empty() && !open.searches() { return None; }
        if let Ask::Key { .. } = open.ask {
            let across = self.list.get().1.max(1);
            let by = match key { K::Left => -1, K::Right => 1, K::Up => -(across as isize), K::Down => across as isize, _ => 0 };
            if by != 0 {
                open.selected = open.selected.saturating_add_signed(by).min(items.len().saturating_sub(1));
                let at = (open.selected / across) as f64 * keys::PITCH;
                open.scroll = open.scroll.clamp((at - (keys::ROWS - 1.) * keys::PITCH).max(0.), at).min(limit);
                return Some(None);
            }
        }
        let row = open.pitch();
        match key {
            K::Up | K::Down => {
                open.selected = if key == K::Up { open.selected.saturating_sub(1) } else { (open.selected + 1).min(items.len().saturating_sub(1)) };
                let at = open.selected as f64 * row;
                open.scroll = open.scroll.clamp((at - 3. * row).max(0.), at).min(limit);
            }
            K::Return | K::KP_Enter => { let value = items.get(open.selected)?.value.clone(); return Some(self.run(Act::Pick(value))); }
            K::BackSpace => { open.query.pop(); (open.selected, open.scroll) = (0, 0.); }
            _ if open.searches() && !text.is_empty() && !text.chars().any(char::is_control) && open.query.len() < 256 => { open.query.push_str(text); (open.selected, open.scroll) = (0, 0.); }
            _ => return None,
        }
        Some(None)
    }
}

pub struct Preferences {
    pub window: Window,
    pub dirty: bool,
    configured: bool,
    pub focused: bool,
    pub scale: f64,
    pub extra: wayland::Extra,
    cursor: Option<CursorIcon>,
    size: (u32, u32),
    pointer: Option<(f64, f64)>,
    hits: Vec<ui::Hit>,
    page: Page,
}

const MIN_SIZE: (u32, u32) = (1020, 500);

/// Two thirds of the display, in the golden ratio.
fn initial_size(output: Option<(u32, u32)>) -> (u32, u32) {
    let ratio = (1.0 + 5.0_f64.sqrt()) / 2.0;
    let Some((w, h)) = output.map(|(w, h)| (f64::from(w), f64::from(h))).filter(|(w, h)| *w > 0. && *h > 0.) else { return (1280, 600) };
    let fit = |n: f64, least: u32, room: f64| n.clamp(f64::from(least).min(room), room);
    let (wide, high) = if w >= h {
        let high = fit(h * 0.66, MIN_SIZE.1, h);
        (fit(high * ratio, MIN_SIZE.0, w), high)
    } else {
        let wide = fit(w * 0.66, MIN_SIZE.0, w);
        (wide, fit(wide * ratio, MIN_SIZE.1, h))
    };
    (wide.round() as u32, high.round() as u32)
}

impl Preferences {
    /// Opens a bar widget's settings.
    pub fn widget(&mut self, id: &str) {
        self.page.ask(Ask::Sheet(Sheet::Widget(id.into())));
        self.dirty = true;
    }

    pub fn can_undo(&mut self) { self.page.looks.undo = true; }

    /// Shows how giving the apps their colours went.
    pub fn show_apps(&mut self, apps: &super::templates::Apps) {
        (self.page.looks.told, self.page.looks.working) = (apps.told.clone(), apps.busy());
        self.dirty = true;
    }

    /// Whether the page with the looks is open, on the tab a panel of this name stood for.
    pub fn shows(&self, name: &str) -> bool { self.page.page == looks::PAGE && !self.page.searching() && (self.page.look_tab() == 2) == (name == "wallpapers") }

    pub fn busy(&self) -> bool {
        self.page.hold.is_some() || self.page.pictures.busy() || self.page.looks.waiting() || self.page.focus.is_some()
    }

    pub fn stop_recording(&mut self) { self.page.recording = None; }

    pub fn changed(&mut self, cmd: &str) {
        if matches!(cmd, "config-reload" | "dock-reload") { self.page.reload(); }
        self.dirty = true;
    }

    pub fn wallpaper(&mut self, image: Option<Rc<super::wallpaper::Image>>) { (self.page.wallpaper, self.dirty) = (image, true); }

    pub fn poll(&mut self) { self.dirty |= self.page.poll(); }

    pub fn paint(&mut self, pool: &mut SlotPool, settings: &Settings) -> Result<()> {
        if !self.dirty || !self.configured { return Ok(()); }
        let (width, height) = self.size;
        let pixels = |n: u32| (f64::from(n) * self.scale).round() as i32;
        let (w, h) = (pixels(width), pixels(height));
        if w <= 0 || h <= 0 || i64::from(w)*i64::from(h) > 64*1024*1024 { return Err("invalid settings size".into()); }
        let (buffer, data) = pool.create_buffer(w, h, w*4, wl_shm::Format::Argb8888)?;
        let zoom = self.page.zoom();
        let mut draw = |page: &Page, pointer| {
            let mut hits = vec![];
            Canvas::paint(data, w, h, self.scale * zoom, |c| page.draw(&mut View { c, settings, pointer, hits: &mut hits }, f64::from(width) / zoom, f64::from(height) / zoom));
            hits
        };
        let long = self.page.long.get();
        self.hits = draw(&self.page, self.pointer);
        // Where a group is, and how far a page scrolls, is only known once it is drawn.
        let limits = *self.page.limits.borrow();
        let mut again = self.page.long.get() != long;
        if let Some(top) = self.page.jump.take().and_then(|id| Some(self.page.top(&id)?).map(|top| if id == keys::END { top.max(self.page.scroll) } else { top })) { self.page.scroll = top; again = true; }
        for (offset, limit) in [(&mut self.page.scroll, limits[0]), (self.page.side.get_mut(), limits[1])] {
            if *offset > limit { *offset = limit; again = true; }
        }
        if let Some(open) = self.page.asks.last_mut() && open.scroll > limits[2] { open.scroll = limits[2]; again = true; }
        if again { self.hits = draw(&self.page, self.pointer); }
        self.extra.present(self.window.wl_surface(), self.size, self.scale, &buffer)?;
        self.dirty = false;
        Ok(())
    }

    fn over(&self) -> Option<usize> { let (x, y) = self.pointer?; self.hits.iter().position(|h| h.contains(x as i32, y as i32)) }
}

impl WindowHandler for Shell {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, window: &Window) {
        if self.preferences.as_ref().is_some_and(|w| w.window == *window) { self.preferences = None; }
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, window: &Window, config: WindowConfigure, _: u32) {
        if let Some(w) = &mut self.preferences && w.window == *window {
            w.configured = true;
            let (width, height) = config.new_size;
            let bounds = config.suggested_bounds.unwrap_or((u32::MAX, u32::MAX));
            w.size = (
                width.map_or(w.size.0.min(bounds.0), |n| n.get()).max(1),
                height.map_or(w.size.1.min(bounds.1), |n| n.get()).max(1),
            );
            w.dirty = true;
        }
    }
}
delegate_xdg_shell!(Shell);
delegate_xdg_window!(Shell);

fn edge(x: i32, y: i32, w: i32, h: i32) -> Option<(ResizeEdge, CursorIcon)> {
    use ResizeEdge::*;
    Some(match (x < 6, x >= w-6, y < 6, y >= h-6) {
        (true, _, true, _) => (TopLeft, CursorIcon::NwResize),
        (true, _, _, true) => (BottomLeft, CursorIcon::SwResize),
        (_, true, true, _) => (TopRight, CursorIcon::NeResize),
        (_, true, _, true) => (BottomRight, CursorIcon::SeResize),
        (true, ..) => (Left, CursorIcon::WResize),
        (_, true, ..) => (Right, CursorIcon::EResize),
        (_, _, true, _) => (Top, CursorIcon::NResize),
        (_, _, _, true) => (Bottom, CursorIcon::SResize),
        _ => return Option::None,
    })
}

impl Shell {
    /// The displays, for the pages that list them.
    fn screens(&self) -> Vec<Output> {
        let mut all: Vec<_> = self.outputs.outputs().filter_map(|o| self.outputs.info(&o)).filter_map(|info| {
            let ((x, y), (w, h)) = (info.logical_position.unwrap_or(info.location), info.logical_size?);
            let (across, down) = info.physical_size;
            let inches = f64::from(across).hypot(f64::from(down)) / 25.4;
            Some(Output { inches, ..Output::new(info.name?, info.description.unwrap_or_default(), [x, y, w, h].map(i64::from), &self.snapshot) })
        }).collect();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        all
    }

    fn layouts(&self) -> Vec<String> {
        let mut all: Vec<String> = self.snapshot["keyboard"]["layouts"].as_array().into_iter().flatten().filter_map(|l| Some(l.as_str()?.into())).collect();
        all.sort();
        all.dedup();
        all
    }

    pub fn open_preferences(&mut self, context: &str) {
        self.close();
        let outputs = self.screens();
        if self.preferences.is_none() {
            let surface = self.compositor.create_surface(&self.qh);
            let extra = self.extras.attach(&surface, false, &self.qh);
            let window = self.xdg.create_window(surface, WindowDecorations::ClientOnly, &self.qh);
            window.set_title("Rougarou Settings");
            window.set_app_id(SETTINGS_ID);
            let bounds = self.focused().or_else(|| self.outputs.outputs().next()).and_then(|o| self.outputs.info(&o)?.logical_size)
                .and_then(|(w, h)| Some((u32::try_from(w).ok()?, u32::try_from(h).ok()?)));
            // On a small display the window must still fit.
            window.set_min_size(Some(bounds.map_or(MIN_SIZE, |(w, h)| (MIN_SIZE.0.min(w), MIN_SIZE.1.min(h)))));
            window.commit();
            let mut page = Page { outputs, wallpaper: self.background.small(), layouts: self.layouts(), page: "appearance".into(), apps: defaults::KINDS.iter().map(defaults::Kind::current).collect(), ..Page::default() };
            page.reload();
            self.preferences = Some(Preferences { window, extra, dirty: false, configured: false, focused: false, scale: 1., cursor: None, size: initial_size(bounds), pointer: None, hits: vec![], page });
        } else {
            self.control.action(json!({"cmd":"focus-settings"}));
        }
        let undo = self.look_undo.is_some();
        let Some(w) = &mut self.preferences else { return };
        w.dirty = true;
        w.page.looks.undo = undo;
        w.show_apps(&self.themed);
        // A group can follow the page.
        let (context, own) = context.split_once(' ').unwrap_or((context, ""));
        let Some((page, group)) = target(context, catalog::bar(&w.page.store)) else { return };
        if !w.page.nav.iter().any(|n| n.level > 0 && n.page == page) { return; }
        w.page.go(&page);
        w.page.asks.clear();
        let own = w.page.rows.iter().find(|r| r.page == page && r.group == own).map(page::key);
        // There the picture above the settings is of what they are about.
        if page == pads::PAGE { if let Some(group) = own { w.page.tabs.insert(page, group); } }
        else if let Some(group) = own.or(group.map(String::from)) { w.page.reveal(group, None); }
    }

    pub(super) fn poll_preferences(&mut self) {
        if self.preferences.is_none() { return; }
        let (outputs, layouts) = (self.screens(), self.layouts());
        let Some(w) = &mut self.preferences else { return };
        w.poll();
        if w.page.outputs != outputs || w.page.layouts != layouts {
            (w.page.outputs, w.page.layouts) = (outputs, layouts);
            w.page.rebuild();
            w.dirty = true;
        }
        self.poll_looks();
    }

    /// Does what a control of the window asks for.
    pub(super) fn preference_act(&mut self, act: Act) {
        let Some(w) = &mut self.preferences else { return };
        w.dirty = true;
        let act = match act {
            Act::Source { source, title, chosen, path } => {
                let items = catalog::source(&source, &self.settings, &w.page.outputs).into_iter().map(|(id, label, swatches)| popups::Item { swatches, ..popups::Item::new(&id, &label) }).collect();
                Act::Ask(Ask::search(&title, items, &chosen, Rc::new(move |value| controls::set(&path, value))))
            }
            Act::DefaultApp(i, None) => {
                let kind = &defaults::KINDS[i];
                let items = kind.choices().into_iter().map(|a| { let (id, name) = (a.id.clone(), a.name.clone()); popups::Item { icon: a.take_icon().map(Rc::new), ..popups::Item::new(&id, &name) } }).collect();
                let now = w.page.apps[i].as_ref().map(|a| a.id.clone()).unwrap_or_default();
                Act::Ask(Ask::search(kind.title, items, &now, Rc::new(move |id| Act::DefaultApp(i, Some(id.into())))))
            }
            Act::Inspect => Act::Ask(w.page.inspect(&self.settings)),
            act => act,
        };
        let effect = w.page.run(act);
        self.preference_effect(effect);
    }

    fn preference_effect(&mut self, effect: Option<Effect>) {
        let fail = match effect {
            None => return,
            Some(Effect::Look(act)) => return self.look_act(act),
            Some(Effect::Close) => { self.preferences = None; return; }
            Some(Effect::Reload) => {
                let reply = self.message("config-reload");
                reply.strip_prefix("error:").map(str::to_string)
            }
            Some(Effect::Run(line)) => { self.command(&line, None); None }
            Some(Effect::Control(command)) => { self.control.action(command); None }
            Some(Effect::Copy(text)) => (!controls::copy(self, &text)).then(|| tr("settings.palette-inspector.copy-failed").to_string()),
            Some(Effect::ClearUsage) => launcher::clear_usage().err().map(|err| err.to_string()),
            Some(Effect::Record(record)) => {
                let (Some(manager), Some(seat), Some(w)) = (&self.inhibit, self.seats.seats().next(), &mut self.preferences) else { return };
                w.page.recording = Some((record, Some(Recording::start(manager, w.window.wl_surface(), &seat, &self.qh))));
                None
            }
        };
        if let Some(w) = &mut self.preferences {
            if let Some(text) = fail { w.page.notice = Some((false, text)); }
            w.dirty = true;
        }
    }

    pub fn preference_key(&mut self, key: xkb::Keysym, text: String, code: xkb::Keycode) {
        use xkb::Keysym as K;
        let Some(w) = &mut self.preferences else { return };
        w.dirty = true;
        let enter = matches!(key, K::Return | K::KP_Enter);
        if let Some((_, record)) = &w.page.recording {
            if key == K::Escape { w.page.recording = None; }
            else if record.as_ref().is_some_and(|r| r.active) && let Some(chord) = self.keys.as_ref().and_then(|s| chord(s, code)) {
                let effect = w.page.recorded(chord);
                self.preference_effect(effect);
            }
            return;
        }
        if w.page.focus.is_some() {
            if w.page.edit(key, &text) { return; }
            if key == K::Escape { w.page.focus = None; return; }
            if enter || matches!(key, K::Tab | K::ISO_Left_Tab) {
                let naming = enter && w.page.focus.as_ref().is_some_and(|f| f.id == "look-name");
                let effect = w.page.commit();
                self.preference_effect(effect);
                if naming { self.look_act(looks::Act::Keep); }
                if enter { return; }
            }
        }
        let Some(w) = &mut self.preferences else { return };
        if let Some(effect) = w.page.popup_key(key, &text) { return self.preference_effect(effect); }
        let count = w.hits.len();
        let page = f64::from(w.size.1) - 260.;
        match key {
            K::Tab if count > 0 => w.page.ring = Some(w.page.ring.map_or(0, |i| (i + 1) % count)),
            K::ISO_Left_Tab if count > 0 => w.page.ring = Some(w.page.ring.map_or(count - 1, |i| (i + count - 1) % count)),
            _ if (enter || text == " ") && w.page.ring.is_some() => {
                if let Some(hit) = w.page.ring.and_then(|i| w.hits.get(i)) {
                    let (action, [x, y, wide, high]) = (hit.action.clone(), hit.rect());
                    let at = (x + wide / 2., y + high / 2.);
                    self.preference_press(action, at);
                    let effect = self.preferences.as_mut().and_then(|w| w.page.release());
                    self.preference_effect(effect);
                }
            }
            K::Escape if w.page.ring.is_some() => w.page.ring = None,
            K::Escape if !w.page.query.is_empty() => self.preference_act(Act::Clear),
            K::Escape => self.preferences = None,
            K::Page_Up => w.page.wheel((f64::MAX, 0.), -page),
            K::Page_Down => w.page.wheel((f64::MAX, 0.), page),
            K::Up => w.page.wheel((f64::MAX, 0.), -56.),
            K::Down => w.page.wheel((f64::MAX, 0.), 56.),
            _ if !text.is_empty() && !text.chars().any(char::is_control) && w.page.asks.is_empty() => {
                // Typing anywhere searches.
                let query = w.page.query.clone();
                w.page.focus = Some(Field { id: "search".into(), cursor: query.len(), start: query.clone(), text: query, commit: Rc::new(|_| Act::Nothing) });
                w.page.edit(key, &text);
            }
            _ => (),
        }
    }

    /// The pointer went down on a control.
    fn preference_press(&mut self, action: Action, at: (f64, f64)) {
        let Action::Settings(act) = action else { return };
        let Some(w) = &mut self.preferences else { return };
        w.dirty = true;
        let again = matches!(&act, Act::Focus(f) if w.page.focus.as_ref().is_some_and(|now| now.id == f.id));
        if again { return; }
        // Leaving a text saves it, unless the click was to throw it away.
        let effect = if matches!(act, Act::Commit) { None } else if matches!(act, Act::Clear | Act::Dismiss) { w.page.focus = None; None } else { w.page.commit() };
        self.preference_effect(effect);
        let Some(w) = &mut self.preferences else { return };
        match act {
            Act::Slide(slide) => w.page.grip(slide, at.0),
            Act::Tint(area, hue) => { w.page.tint = Some((area, hue)); w.page.tint_to(at); }
            Act::Grab(grab) => w.page.drag = Some(Drag { grab: Grab { from: at, ..grab }, at }),
            act => self.preference_act(act),
        }
    }

    pub fn preference_pointer(&mut self, conn: &Connection, pointer: &WlPointer, event: &PointerEvent) {
        let Some(w) = &mut self.preferences else { return };
        let (raw, zoom) = (event.position, w.page.zoom());
        let at = (raw.0 / zoom, raw.1 / zoom);
        let before = w.over();
        w.pointer = Some(at);
        let border = edge(raw.0 as i32, raw.1 as i32, w.size.0 as i32, w.size.1 as i32);
        let hit = w.over();
        match event.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                if let Some(p) = &self.pointer {
                    let icon = match hit.map(|i| &w.hits[i].action) {
                        _ if border.is_some() => border.map_or(CursorIcon::Default, |b| b.1),
                        Some(Action::Settings(Act::Focus(_))) => CursorIcon::Text,
                        None | Some(Action::Settings(Act::Nothing | Act::Dismiss)) => CursorIcon::Default,
                        _ => CursorIcon::Pointer,
                    };
                    if w.cursor != Some(icon) && p.set_cursor(conn, icon).is_ok() { w.cursor = Some(icon); }
                }
                w.dirty |= before != hit;
                if w.page.slide.is_some() { w.page.slide_to(at.0); w.dirty = true; }
                if w.page.tint.is_some() { w.page.tint_to(at); w.dirty = true; }
                if let Some(drag) = &mut w.page.drag {
                    drag.at = at;
                    let grab = drag.grab.clone();
                    if let Some(held) = grab.pad.as_ref().filter(|_| grab.moved(at)) { w.page.slide_pad((at.0 - grab.from.0, at.1 - grab.from.1), held); }
                    if grab.display.is_some() && grab.moved(at) { w.page.slide_display((at.0 - grab.from.0, at.1 - grab.from.1), &grab); }
                    w.dirty = true;
                }
            }
            PointerEventKind::Leave { .. } => { (w.cursor, w.pointer) = (None, None); w.dirty = true; }
            PointerEventKind::Press { button: 0x110, serial, .. } => {
                w.page.ring = None;
                w.dirty = true;
                let Some(data) = pointer.data::<PointerData>() else { return };
                if let Some((edge, _)) = border { w.window.resize(data.seat(), serial, edge); }
                else if let Some(action) = hit.map(|i| w.hits[i].action.clone()) { self.preference_press(action, at); }
                else {
                    if at.1 < 60. { w.window.move_(data.seat(), serial); }
                    let effect = w.page.commit();
                    self.preference_effect(effect);
                }
            }
            PointerEventKind::Release { button: 0x110, .. } => {
                w.dirty = true;
                let effect = w.page.release();
                self.preference_effect(effect);
            }
            PointerEventKind::Axis { vertical, .. } => {
                let pixels = wayland::scroll_pixels(vertical, 56.);
                if pixels != 0. { w.page.wheel(at, pixels); w.dirty = true; }
            }
            _ => (),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorder_ignores_modifiers_and_preserves_shifted_number_keys() {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let map = xkb::Keymap::new_from_names(&context, "", "", "us", "", None, xkb::KEYMAP_COMPILE_NO_FLAGS).unwrap();
        let mut state = xkb::State::new(&map);
        for key in ["LWIN", "LFSH"] {
            let code = map.key_by_name(key).unwrap();
            state.update_key(code, xkb::KeyDirection::Down);
            assert_eq!(chord(&state, code), None);
        }
        assert_eq!(chord(&state, map.key_by_name("AE01").unwrap()).as_deref(), Some("Super+Shift+1"));
        let map = xkb::Keymap::new_from_names(&context, "", "", "ru,us", "", None, xkb::KEYMAP_COMPILE_NO_FLAGS).unwrap();
        let state = xkb::State::new(&map);
        assert_eq!(chord(&state, map.key_by_name("AD01").unwrap()).as_deref(), Some("q"));
    }

    #[test]
    fn resize_edges_leave_controls_and_header_draggable_area_clear() {
        for (x, y, expected) in [
            (1, 1, ResizeEdge::TopLeft), (300, 1, ResizeEdge::Top),
            (639, 1, ResizeEdge::TopRight), (638, 210, ResizeEdge::Right),
            (639, 399, ResizeEdge::BottomRight), (220, 397, ResizeEdge::Bottom),
            (2, 397, ResizeEdge::BottomLeft), (3, 180, ResizeEdge::Left),
        ] {
            assert_eq!(edge(x, y, 640, 400).unwrap().0, expected);
        }
        assert!(edge(80, 20, 640, 400).is_none());
        assert!(edge(610, 23, 640, 400).is_none());
    }

    #[test]
    fn the_window_opens_at_two_thirds_of_the_display() {
        assert_eq!(initial_size(None), (1280, 600));
        assert_eq!(initial_size(Some((2560, 1440))), (1538, 950));
        assert_eq!(initial_size(Some((1080, 1920))), (1020, 1650));
        assert_eq!(initial_size(Some((800, 480))), (800, 480));
    }

    fn page() -> (Page, Settings) {
        let of = |text: &str| toml::from_str::<Toml>(text).unwrap();
        let user = of("theme.builtin='Tokyo-Night'\n[bar.default.monitor.DP-1]\nthickness=20\n[[bar.default.capsule_group]]\nid='g'\nmembers=['cpu','ram']\n[bar.default]\nend=['group:g','session']");
        let paw = crate::config::editor::Editor::sample(of("[scratchpads.notes]\ncommand=['kitty']\napp_id='notes'"));
        let settings = Settings::from_values(&user).unwrap();
        let outputs = ["DP-1", "DP-2"].iter().enumerate().map(|(i, name)| Output { now: None, inches: 0., maker: String::new(), model: String::new(), name: name.to_string(), area: [1920 * i as i64, 0, 1920, 1080], modes: vec![([1920, 1080], 60.)] }).collect();
        let mut page = Page { store: Store::new(of(""), user, Some(paw)), outputs, keys: Some(crate::config::shortcuts::Editor::preview()), page: "appearance".into(), ..Page::default() };
        page.rebuild();
        (page, settings)
    }

    fn draw(page: &Page, settings: &Settings, (w, h): (i32, i32)) -> Vec<ui::Hit> {
        let mut data = vec![0; (w * h * 4) as usize];
        let mut hits = vec![];
        Canvas::paint(&mut data, w, h, 1., |c| page.draw(&mut View { c, settings, pointer: Some((500., 300.)), hits: &mut hits }, f64::from(w), f64::from(h)));
        hits
    }

    #[test]
    fn settings_navigation_fits_small_windows_and_scaled_displays() {
        let (mut page, mut settings) = page();
        for (w, h, scale) in [(800, 480, 1.), (1020, 500, 1.25), (1366, 768, 1.5), (1920, 1080, 2.), (2560, 1080, 1.)] {
            settings.light = scale > 1.;
            for name in ["appearance", keys::PAGE] {
                page.go(name);
                page.confirm = Some("page".into());
                let (pw, ph) = ((w as f64 * scale) as i32, (h as f64 * scale) as i32);
                let mut data = vec![0; (pw * ph * 4) as usize];
                let mut hits = vec![];
                Canvas::paint(&mut data, pw, ph, scale, |c| page.draw(&mut View { c, settings: &settings, pointer: None, hits: &mut hits }, w.into(), h.into()));
                assert!(hits.iter().any(|hit| matches!(&hit.action, Action::Settings(Act::Page(p)) if p == name) && hit.h == 32));
                assert!(hits.iter().any(|hit| matches!(hit.action, Action::Settings(Act::ChangedOnly))));
                if name == keys::PAGE {
                    assert!(hits.iter().any(|hit| matches!(hit.action, Action::Settings(Act::MapKey(..)))));
                }
                hits.retain(|hit| matches!(hit.action, Action::Settings(Act::Page(_) | Act::Layer(_) | Act::MapKey(..) | Act::More(_) | Act::Close | Act::ChangedOnly | Act::Focus(_)))
                    || matches!(&hit.action, Action::Settings(Act::Confirm(id, _)) if id == "page")
                    || matches!(&hit.action, Action::Settings(Act::Set(changes)) if changes.iter().any(|(path, _)| path.last().is_some_and(|key| key == "settings_show_advanced"))));
                ui::assert_separate(&hits, w, h);
            }
        }
    }

    #[test]
    fn every_page_and_popup_draws_with_its_controls_in_the_window() {
        let (mut page, settings) = page();
        let mut saved = page.store.saved_with("shell.settings_show_advanced", true.into());
        saved = { page.store = saved; page.store.saved_with("shell.settings_expand_all_groups", true.into()) };
        page.store = saved;
        page.rebuild();
        let pages: Vec<_> = page.nav.iter().filter(|n| matches!(n.level, 1 | 2)).map(|n| n.page.clone()).collect();
        assert!(pages.contains(&"bar:default/DP-1".to_string()));
        let mut asked = 0;
        for name in &pages {
            page.go(name);
            page.scroll = 0.;
            loop {
                let hits = draw(&page, &settings, (1020, 500));
                for hit in &hits {
                    let [x, y, w, h] = hit.rect();
                    assert!(x >= 0. && y >= 0. && x + w <= 1020. && y + h <= 500., "{name}: {:?}", hit.rect());
                    // Whatever opens over the page must draw too.
                    if let Action::Settings(act @ (Act::Ask(_) | Act::Edit(..) | Act::EditGroup(..) | Act::AddWidget(_) | Act::NewMonitor(_) | Act::More(_))) = &hit.action {
                        page.run(act.clone());
                        let over = draw(&page, &settings, (1020, 500));
                        assert!(over.iter().any(|h| matches!(h.action, Action::Settings(Act::Dismiss))) && page.asks.len() == 1);
                        page.run(Act::Dismiss);
                        asked += 1;
                    }
                }
                let limit = page.limits.borrow()[0];
                if page.scroll >= limit { break; }
                page.scroll = (page.scroll + 340.).min(limit);
            }
        }
        assert!(asked > 60, "{asked}");
        page.query = "gap".into();
        assert!(page.shown().iter().any(|r| r.path.join(".") == "rougarou.appearance.gaps"));
        draw(&page, &settings, (1538, 950));
    }

    #[test]
    fn widget_lanes_keep_all_three_add_buttons_in_reach() {
        let (mut page, settings) = page();
        page.go("bar:default");
        for w in [460, 1020] {
            let mut hits = vec![];
            let mut data = vec![0; (w * 1200 * 4) as usize];
            Canvas::paint(&mut data, w, 1200, 1., |c| {
                let end = page.lanes(&mut View { c, settings: &settings, pointer: None, hits: &mut hits }, &vec![], 0., 0., w.into());
                assert!(end <= 1200.);
            });
            hits.retain(|h| matches!(h.action, Action::Settings(Act::AddWidget(_))));
            assert_eq!(hits.len(), 3);
            ui::assert_separate(&hits, w, 1200);
            assert!(hits.windows(2).all(|pair| if w == 460 { pair[0].y < pair[1].y } else { pair[0].x < pair[1].x }));
        }
    }

    #[test]
    fn search_keeps_the_selected_action_and_its_description_visible() {
        let (mut page, settings) = page();
        let items = (0..20).map(|i| popups::Item { note: "A description".into(), ..popups::Item::new(&i.to_string(), "Action") }).collect();
        page.ask(Ask::search("Actions", items, "0", Rc::new(|_| Act::Nothing)));
        draw(&page, &settings, (800, 480));
        for _ in 0..12 { page.popup_key(xkb::Keysym::Down, ""); }
        let hits = draw(&page, &settings, (800, 480));
        assert!(hits.iter().any(|h| matches!(&h.action, Action::Settings(Act::Pick(value)) if value == "12") && h.h >= 60));
    }

    #[test]
    fn pickers_and_new_entries_keep_what_was_typed() {
        let (mut page, settings) = page();
        let seen = Rc::new(RefCell::new(String::new()));
        let into = seen.clone();
        let pick: popups::Pick = Rc::new(move |t| { *into.borrow_mut() = t.into(); Act::Nothing });
        // Apply was drawn before the code was typed, and still takes the new colour.
        page.ask(Ask::color(0xff00_0000, pick.clone()));
        let hits = draw(&page, &settings, (1020, 500));
        let apply = hits.into_iter().find_map(|h| match h.action { Action::Settings(a @ Act::Pick(_)) => Some(a), _ => None }).unwrap();
        page.run(Act::Hex("#12ab34".into()));
        page.run(apply);
        assert_eq!(*seen.borrow(), "#12ab34");
        page.ask(Ask::glyphs("bell", pick));
        page.popup_key(xkb::Keysym::Right, "");
        page.popup_key(xkb::Keysym::Return, "");
        assert!(seen.borrow().starts_with("bell-") && page.asks.is_empty());
        // A filter that looks for nothing is not added, and an open menu leaves its editor in place.
        page.run(Act::Edit(store::path("notification.filter"), None));
        assert!(page.run(Act::Add).is_none() && page.store.draft.is_some());
        page.run(Act::Dismiss);
        page.run(Act::Edit(store::path("idle.behavior"), None));
        let menu = draw(&page, &settings, (1020, 700)).into_iter().find_map(|h| match h.action { Action::Settings(a @ Act::Ask(_)) => Some(a), _ => None }).unwrap();
        page.run(menu);
        page.run(Act::Pick("suspend".into()));
        assert_eq!((page.asks.len(), page.store.draft.as_ref().unwrap().table["action"].as_str()), (1, Some("suspend")));
        page.recording = Some((Record::Setting(vec!["#".into(), "shortcut".into()], String::new()), None));
        page.recorded("Ctrl+l".into());
        assert_eq!(page.store.draft.as_ref().unwrap().table["shortcut"].as_str(), Some("Ctrl+l"));
    }

    #[test]
    fn typing_sliding_and_recording_reach_the_right_setting() {
        let (mut page, _) = page();
        let path = store::path("dock.icon_size");
        page.focus = Some(Field { id: "x".into(), text: "héllo".into(), cursor: 6, start: String::new(), commit: Rc::new(|_| Act::Nothing) });
        for key in [xkb::Keysym::Left, xkb::Keysym::Left, xkb::Keysym::Left, xkb::Keysym::BackSpace] { assert!(page.edit(key, "")); }
        assert!(page.edit(xkb::Keysym::e, "e"));
        assert_eq!(page.focus.as_ref().unwrap().text, "hello");
        let slide = Slide { path: path.clone(), high: None, item: None, left: 100., wide: 184., min: 0., max: 90., step: 1., int: true, floor: f64::MIN };
        page.grip(slide.clone(), 192.);
        assert_eq!(page.store.get(&path), Some(45.into()));
        page.slide_to(9999.);
        assert_eq!(page.store.get(&path), Some(90.into()));
        let widths = store::path("rougarou.layout.scrolling.preset_column_widths");
        page.grip(Slide { path: widths.clone(), item: Some(1), left: 0., wide: 104., max: 1., step: 0.01, int: false, floor: 0.1, ..slide.clone() }, 27.);
        let list = page.store.list(&widths);
        assert_eq!((list.len(), store::number(&list[1])), (3, Some(0.25)));
        page.slide_to(-50.);
        assert_eq!(store::number(&page.store.list(&widths)[1]), Some(0.1));
        // A range moves its nearer end, which stops at the other.
        let (low, high) = (store::path("system.monitor.cpu_usage_activity_threshold"), store::path("system.monitor.cpu_usage_critical_threshold"));
        let top = store::number(&page.store.get(&high).unwrap()).unwrap();
        let range = Slide { path: low.clone(), high: Some(high.clone()), min: 0., max: 100., int: false, ..slide };
        page.store.live = None;
        page.grip(range.clone(), 100.);
        page.slide_to(9999.);
        assert_eq!(page.store.live, Some((low, top.into())));
        page.store.live = None;
        page.grip(range, 284.);
        assert_eq!(page.store.live, Some((high, 100.0.into())));
        page.store.live = None;
        page.run(Act::Step { path: path.clone(), from: 5, by: 1, min: 0, max: 7 });
        page.hold.as_mut().unwrap().1 = Instant::now();
        assert!(page.poll() && !page.poll());
        assert_eq!(page.store.get(&path), Some(7.into()));
        page.run(Act::Confirm("a".into(), Rc::new(Act::Fail("ran".into()))));
        assert!(page.notice.is_none() && page.confirm.is_some());
        page.run(Act::Confirm("a".into(), Rc::new(Act::Fail("ran".into()))));
        assert!(page.notice.is_some());
    }

    #[test]
    fn names_from_outside_open_their_page() {
        let (page, _) = page();
        for name in ["bar", "dock", "themes", "wallpapers", "shortcuts", "shell-shortcuts", "templates", "control-center", "osd", "location", "services", "hooks", "rougarou", "rougarou-displays", "scratchpads", "media", "keyboard", "power", "launcher"] {
            let (to, group) = target(name, "default").unwrap();
            assert!(page.nav.iter().any(|n| n.page == to), "{name}");
            if let Some(group) = group { assert!(looks::TABS.iter().any(|t| t.0 == group) || page.rows.iter().any(|r| page::key(r) == group), "{name} {group}"); }
        }
    }

    #[test]
    fn scratchpads_draw_whether_there_are_none_or_many() {
        let (mut page, settings) = page();
        let many: String = (0..12).map(|i| format!("[scratchpads.\"Pad {i}\"]\ncommand=['a{i}']\napp_id='a{i}'\nedge='{}'\n", ["top", "bottom", "left", "right"][i % 4])).collect();
        for (text, count) in [("", 0), ("[scratchpads.one]\ncommand=['a']\napp_id='a'\nsize=[100,100]\nposition=[0,0]", 1), (many.as_str(), 12)] {
            page.store = Store::new(toml::from_str("").unwrap(), toml::from_str("").unwrap(), Some(crate::config::editor::Editor::sample(toml::from_str(text).unwrap())));
            page.rebuild();
            page.go(pads::PAGE);
            let mut groups: Vec<_> = page.rows.iter().filter(|r| r.page == pads::PAGE).map(page::key).collect();
            groups.dedup();
            assert_eq!(groups.len(), count + 1);
            for (group, size) in groups.iter().flat_map(|g| [(700, 500), (1152, 900), (2200, 1200)].map(|size| (g, size))) {
                page.run(Act::Tab(group.clone()));
                page.scroll = 0.;
                let hits = draw(&page, &settings, size);
                for hit in &hits {
                    let [x, y, w, h] = hit.rect();
                    assert!(x >= 0. && y >= 0. && x + w <= size.0.into() && y + h <= size.1.into(), "{group} {size:?} {:?}", hit.rect());
                }
                let grabs = hits.iter().filter(|h| matches!(&h.action, Action::Settings(Act::Grab(g)) if g.pad.is_some())).count();
                assert_eq!(grabs, if count == 0 { 0 } else { 2 }, "{group} {size:?}");
            }
        }
    }

    #[test]
    fn the_keyboard_map_leads_to_the_shortcut() {
        let (mut page, settings) = page();
        page.go(keys::PAGE);
        let chords = |page: &Page| draw(page, &settings, (1020, 900)).into_iter().filter_map(|h| match h.action { Action::Settings(Act::MapKey(chord, _)) => Some(chord), _ => None }).collect::<Vec<_>>();
        let editor = page.keys.as_ref().unwrap();
        let close = editor.rows.iter().position(|e| e.id == "close-window").unwrap();
        let chord = editor.rows[close].keys[0].clone();
        assert!(chords(&page).contains(&chord));
        // A key in use shows its shortcut below the keyboard, which stays in reach, and leads to it in the list.
        page.run(Act::MapKey(chord.clone(), 0));
        assert!(!page.covered() && chords(&page).contains(&chord));
        let hits: Vec<_> = draw(&page, &settings, (1020, 900)).into_iter().filter_map(|h| match h.action { Action::Settings(act) => Some(act), _ => None }).collect();
        assert!(hits.iter().any(|a| matches!(a, Act::MapTo(c, None) if *c == chord)));
        assert!(hits.iter().any(|a| matches!(a, Act::MapMove(Record::Shortcut(i, old)) if *i == close && *old == chord)));
        assert!(matches!(page.asks[0].pick(&close.to_string()), Act::MapTo(c, Some(i)) if c == chord && i == close));
        let Some(Act::Reveal(group, row)) = hits.iter().find(|a| matches!(a, Act::Reveal(..))).cloned() else { panic!() };
        page.run(Act::Reveal(group.clone(), row));
        assert!(page.asks.is_empty() && group.ends_with("rougarou-keys-windows"));
        draw(&page, &settings, (1020, 900));
        assert!(page.top(&format!("shortcut.{close}")) > page.top(&group));
        // A free key can be set too, with the arrows and what was typed.
        page.run(Act::Layer("Ctrl+Alt".into()));
        page.run(Act::MapKey("Ctrl+Alt+F7".into(), keys::COMMAND));
        for c in ["f", "o", "o"] { page.popup_key(xkb::Keysym::f, c); }
        assert_eq!(page.asks[0].items()[0].value, "foo");
        page.run(Act::MapKey("Ctrl+Alt+F7".into(), 0));
        draw(&page, &settings, (1020, 900));
        page.popup_key(xkb::Keysym::Down, "");
        page.popup_key(xkb::Keysym::Right, "");
        assert_eq!((page.asks.len(), page.asks[0].selected), (1, page.list.get().1 + 1));
        // The same key again closes it, and keys that are needed for typing cannot be set.
        page.run(Act::Dismiss);
        page.run(Act::Layer(String::new()));
        let plain = chords(&page);
        assert!(page.asks.is_empty() && plain.contains(&"F7".to_string()) && !plain.contains(&"a".to_string()));
    }

    #[test]
    fn a_switch_row_keeps_its_reset_button_and_one_toggle_target() {
        let (mut page, settings) = page();
        let key = "shell.settings_show_advanced";
        page.store = page.store.saved_with(key, (!page.store.on(key)).into());
        let row = Row::new(store::path(key), "Advanced", Control::Toggle, "");
        let mut hits = vec![];
        Canvas::paint(&mut vec![0; 600 * 100 * 4], 600, 100, 1., |c| {
            page.board(&mut View { c, settings: &settings, pointer: None, hits: &mut hits }, &[&row], [0., 0., 600.]);
        });
        assert_eq!(hits.len(), 2);
        assert!(matches!(hits[0].action, Action::Settings(Act::Confirm(..))));
        assert!(matches!(hits[1].action, Action::Settings(Act::Set(_))));
        assert!(hits[1].contains(24, 30));
    }

    #[test]
    fn every_setting_has_a_card() {
        let (mut page, settings) = page();
        for (key, value) in [("shell.settings_show_advanced", Toml::from(true)), ("nightlight.enabled", true.into()), ("theme.source", "builtin".into())] { page.store = page.store.saved_with(key, value); }
        page.rebuild();
        let mut seen = 0;
        for size in [(700, 5000), (1152, 5000), (2200, 5000)] {
            for name in page.nav.iter().filter(|n| matches!(n.level, 1 | 2) && n.page != keys::PAGE && n.page != "apps").map(|n| n.page.clone()).collect::<Vec<_>>() {
                page.go(&name);
                for group in page.shown().iter().filter(|r| r.page == name).map(|r| page::key(r)).collect::<HashSet<_>>() {
                    page.run(Act::Tab(group.clone()));
                    let hits = draw(&page, &settings, size);
                    let tips = page.tips.borrow();
                    for row in page.shown().iter().filter(|r| r.page == name && page::key(r) == group) {
                        let what = format!("{size:?} {name} {group}: {}", row.path.join("."));
                        let found: Vec<_> = tips.iter().filter(|t| t.title == row.title).map(|t| t.at).collect();
                        assert!(!found.is_empty(), "{what} has no card");
                        // What another setting has to allow first can't be clicked.
                        if row.path.last().is_some_and(|k| ["sort_by_usage", "enable_ddcutil"].contains(&k.as_str())) { continue; }
                        assert!(found.iter().any(|[x, y, w, h]| hits.iter().any(|hit| {
                            let [a, b, c, d] = hit.rect();
                            a >= x - 1. && b >= y - 1. && a + c <= x + w + 1. && b + d <= y + h + 1.
                        })), "{what} can't be clicked");
                        seen += 1;
                    }
                }
            }
        }
        assert!(seen > 700, "{seen}");
    }

    /// The settings that change nothing the shell knows about.
    #[test]
    fn unread_settings_say_so() {
        let (page, _) = page();
        let user: Toml = toml::from_str("[bar.default.monitor.DP-1]").unwrap();
        let known = |v: &Toml| Settings::from_values(v).map(|s| format!("{s:?}")).ok();
        let before = known(&user);
        let mut wrong = vec![];
        for row in &page.rows {
            // Keys are on a page of their own, this window reads the next three itself, and no guess below names a palette.
            let key = row.path.join(".");
            if row.path.is_empty() || ["rougarou", "keybinds"].contains(&row.path[0].as_str())
                || ["accessibility.ui_scale", "shell.settings_expand_all_groups", "shell.settings_window_translucent", "theme.builtin"].contains(&key.as_str()) { continue; }
            // One of these is not the default.
            let mut tries: Vec<Toml> = vec![true.into(), false.into(), 3.into(), 12.into(), 0.5.into(), 12.5.into(), "x".into(), "12:34".into(), Toml::Array(vec!["x".into()]), Toml::Array(vec![]), Toml::Table(Default::default())];
            match &row.control {
                Control::Slider { min, max, .. } | Control::Range { min, max, .. } => tries.extend([*min, *max].into_iter().flat_map(|n| [Toml::from(n), Toml::from(n as i64)])),
                Control::Pick { options, .. } => tries.extend(options.iter().map(|(o, _)| o.clone())),
                _ => {}
            }
            let read = tries.into_iter().any(|value| {
                let mut next = user.clone();
                crate::config::editor::put(&mut next, &row.path, Some(value)).unwrap();
                known(&next) != before
            });
            if read == catalog::idle(&row.path) { wrong.push(format!("{} {key}", if read { "works:" } else { "unread:" })); }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_picture_beside_the_cards_stays_while_they_scroll() {
        let (mut page, settings) = page();
        page.go("appearance");
        page.run(Act::Tab("more".into()));
        // Where the colours next to the screen are.
        let spots = |page: &Page| draw(page, &settings, (1900, 700)).iter().filter(|h| matches!(h.action, Action::Settings(Act::Copy(_)))).map(|h| h.rect()).collect::<Vec<_>>();
        // The scroll bar takes its room from the second time on.
        spots(&page);
        let before = spots(&page);
        page.scroll = page.limits.borrow()[0];
        assert!(page.scroll > 50. && before.len() == 7);
        assert_eq!(spots(&page), before);
    }

    #[test]
    fn the_look_page_fits_any_desk_and_shows_what_is_pointed_at() {
        let (mut page, mut settings) = page();
        let look = |id: &str, more: &str| -> serde_json::Value { let mut look: serde_json::Value = serde_json::from_str(more).unwrap(); look["id"] = id.into(); look["title"] = id.into(); look };
        settings.themes = super::super::appearance::Themes::read(&json!({"lastAppliedId": "Nord", "themes": [look("Nord", r#"{"palette":"Nord"}"#),
            look("Two", r#"{"palette":"Dracula","mode":"light","outputs":{"DP-1":"/a.png","DP-2":"/b.png"},"wallpapers":["/a.png"]}"#)]}));
        page.looks.reload();
        page.go(looks::PAGE);
        let (screen, areas) = (page.outputs[0].clone(), [[0, 0, 1920, 1080], [1920, -400, 1080, 1920], [3000, 0, 2560, 1440]]);
        let paint = |page: &Page, settings: &Settings, (w, h): (i32, i32), pointer| {
            let (mut data, mut hits) = (vec![0; (w * h * 4) as usize], vec![]);
            Canvas::paint(&mut data, w, h, 1., |c| page.draw(&mut View { c, settings, pointer, hits: &mut hits }, f64::from(w), f64::from(h)));
            (hits, data)
        };
        for count in 1..=3 {
            page.outputs = areas[..count].iter().enumerate().map(|(i, area)| Output { name: format!("DP-{}", i + 1), area: *area, ..screen.clone() }).collect();
            for size @ (w, h) in [(800, 480), (1020, 640), (1900, 1000)] {
                settings.light = count == 2;
                for tab in ["looks", "colors", "edit", "walls", "wallpaper|general", "apps", "more", "naming"] {
                    match tab {
                        "edit" => { page.run(Act::Tab("colors".into())); page.looks.start(&settings); }
                        "naming" => { page.run(Act::Tab("looks".into())); page.looks.call(); }
                        _ => { page.run(Act::Tab(tab.into())); }
                    }
                    for bottom in [false, true] {
                        if bottom { page.scroll = page.limits.borrow()[0]; }
                        let what = format!("{count} {size:?} {tab} {bottom}");
                        let (hits, _) = paint(&page, &settings, size, None);
                        assert_eq!(hits.iter().filter(|h| matches!(h.action, Action::Settings(Act::Look(looks::Act::Monitor(_))))).count(), count, "{what}");
                        for hit in &hits { let [x, y, a, b] = hit.rect(); assert!(x >= 0. && y >= 0. && x + a <= w.into() && y + b <= h.into(), "{what} {:?}", hit.rect()); }
                    }
                    page.looks.end();
                }
            }
        }
        // Pointing at a look puts it on the monitors above, and changes nothing else.
        page.run(Act::Tab("looks".into()));
        let size = (1020, 640);
        let (hits, plain) = paint(&page, &settings, size, None);
        let card = hits.iter().find(|h| matches!(&h.action, Action::Settings(Act::Look(looks::Act::Apply(line))) if line == "theme-apply Two")).unwrap().rect();
        let desk = hits.iter().find(|h| matches!(h.action, Action::Settings(Act::Look(looks::Act::Monitor(_))))).unwrap().rect();
        let (_, tried) = paint(&page, &settings, size, Some((card[0] + 20., card[1] + 20.)));
        let at = ((desk[1] + desk[3] / 2.) as usize * size.0 as usize + (desk[0] + desk[2] / 2.) as usize) * 4;
        assert_ne!(plain[at..at + 4], tried[at..at + 4]);
        assert_eq!(settings.themes.applied, "Nord");
    }

    #[test]
    fn links_lead_to_their_tab() {
        let (mut page, settings) = page();
        page.go("rougarou-displays");
        page.chosen = Some("DP-2".into());
        page.show_display();
        let group = displays::group("DP-2");
        draw(&page, &settings, (1152, 900));
        assert!(page.top(&group).is_some() && page.top(&displays::group("DP-1")).is_none());
        // The page keeps it while another one is open.
        page.go("dock");
        page.go("rougarou-displays");
        draw(&page, &settings, (1152, 900));
        assert!(page.top(&group).is_some());
        // With every group open, they are all there.
        page.store = page.store.saved_with("shell.settings_expand_all_groups", true.into());
        page.rebuild();
        draw(&page, &settings, (1152, 900));
        assert!(page.top(&group).is_some() && page.top(&displays::group("DP-1")).is_some());
    }

    #[test]
    fn pictures_show_real_settings_and_change_them() {
        let (mut page, settings) = page();
        for name in page.nav.iter().filter(|n| n.level == 1).map(|n| n.page.clone()).collect::<Vec<_>>() {
            page.go(&name);
            // The first group shows, and any other one when it is chosen.
            for row in page.shown().into_iter().filter(|r| r.page == name && name != keys::PAGE).map(page::key).collect::<HashSet<_>>() {
                page.run(Act::Reveal(row.clone(), None));
                draw(&page, &settings, (1540, 900));
                assert!(page.top(&row).is_some(), "{name}: {row}");
            }
        }
        let sets = |page: &Page, key: &str, value: &str| draw(page, &settings, (1540, 900)).iter().any(|h| matches!(&h.action,
            Action::Settings(Act::Set(all)) if all.iter().any(|(path, v)| path.join(".") == key && v.as_ref().map(store::text).as_deref() == Some(value))));
        for (name, key, value) in [("bar:default", "bar.default.position", "left"), ("bar:default/DP-1", "bar.default.monitor.DP-1.position", "bottom"), ("dock", "dock.position", "right"),
            ("launcher", "shell.panel.launcher_position", "bottom_left"), ("panels", "shell.panel.control_center_placement", "floating"), ("notifications", "notification.position", "bottom_right"),
            ("notifications", "osd.position", "center_left"), ("rougarou", "rougarou.layout.default", "monocle"), ("screenshot", "shell.screenshot.ask_name", "true")] {
            page.go(name);
            assert!(sets(&page, key, value), "{name}: {key}");
        }
    }
}
