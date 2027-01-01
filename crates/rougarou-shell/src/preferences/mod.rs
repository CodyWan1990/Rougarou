//! The settings window.
pub mod bars;
mod benches;
mod cards;
pub(super) mod catalog;
mod controls;
pub use controls::key_label;
mod displays;
mod figures;
mod keys;
mod lanes;
mod looks;
pub mod pads;
mod page;
mod popups;
mod profiles;
mod stage;
pub mod store;

use super::*;
use crate::config::shortcuts::Job;
use catalog::{Control, Output, Row, tr};
use lanes::{Layout, Spot};
pub use popups::{Ask, Form, Item};
use popups::{Open, Sheet};
use smithay_client_toolkit::{
    reexports::protocols::{
        wp::keyboard_shortcuts_inhibit::zv1::client::{
            zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1,
            zwp_keyboard_shortcuts_inhibitor_v1::{
                Event, ZwpKeyboardShortcutsInhibitorV1 as Inhibitor,
            },
        },
        xdg::shell::client::xdg_toplevel::ResizeEdge,
    },
    seat::pointer::{CursorIcon, PointerData, PointerEvent, PointerEventKind},
    shell::xdg::window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
};
pub use store::Change;
use store::{Draft, Path, Store};
use toml::Value as Toml;
use ui::Action;
use view::View;
use wayland_client::{Proxy, protocol::wl_pointer::WlPointer};

pub(super) type Manager = ZwpKeyboardShortcutsInhibitManagerV1;
wayland_client::delegate_noop!(Shell: ignore Manager);

pub use catalog::{on_path, widget_defaults};
pub use keys::{caps_width, draw_caps};

pub struct Recording {
    proxy: Inhibitor,
    pub active: bool,
}

impl Recording {
    pub fn start(
        manager: &Manager,
        surface: &wayland_client::protocol::wl_surface::WlSurface,
        seat: &wayland_client::protocol::wl_seat::WlSeat,
        qh: &QueueHandle<Shell>,
    ) -> Self {
        Self {
            proxy: manager.inhibit_shortcuts(surface, seat, qh, ()),
            active: false,
        }
    }
}

impl std::ops::Drop for Recording {
    fn drop(&mut self) {
        self.proxy.destroy();
    }
}

impl wayland_client::Dispatch<Inhibitor, ()> for Shell {
    fn event(
        state: &mut Self,
        proxy: &Inhibitor,
        event: Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let Some((_, record)) = &mut state.shelf.recording
            && record.proxy == *proxy
        {
            if matches!(event, Event::Active) {
                record.active = true;
            } else {
                state.shelf.recording = None;
            }
            return;
        }
        if let Some(w) = &mut state.preferences
            && let Some((_, Some(record))) = &mut w.page.recording
            && record.proxy == *proxy
        {
            if matches!(event, Event::Active) {
                record.active = true;
            } else {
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
        sym = (0..map.num_layouts())
            .filter_map(base)
            .find(|s| {
                s.key_char()
                    .is_some_and(|ch| ch.is_ascii() && !ch.is_ascii_control())
            })
            .unwrap_or(sym);
    }
    let name = xkb::keysym_get_name(sym);
    if matches!(
        name.as_str(),
        "" | "NoSymbol"
            | "Shift_L"
            | "Shift_R"
            | "Control_L"
            | "Control_R"
            | "Alt_L"
            | "Alt_R"
            | "Super_L"
            | "Super_R"
            | "Meta_L"
            | "Meta_R"
            | "ISO_Level3_Shift"
    ) {
        return None;
    }
    let mut text = String::new();
    for (modifier, label) in [
        (xkb::MOD_NAME_LOGO, "Super+"),
        (xkb::MOD_NAME_CTRL, "Ctrl+"),
        (xkb::MOD_NAME_ALT, "Alt+"),
        (xkb::MOD_NAME_SHIFT, "Shift+"),
    ] {
        if state.mod_name_is_active(modifier, xkb::STATE_MODS_EFFECTIVE) {
            text.push_str(label);
        }
    }
    text.push_str(&name);
    Some(text)
}

/// What a recorded key combination is for. The text is the one it replaces, if any.
#[derive(Clone, PartialEq)]
pub enum Record {
    Setting(Path, String),
    Shortcut(usize, String),
    Pad(String, String),
    Command(String, Vec<String>),
}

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
    pub left: f64,
    pub wide: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub int: bool,
    /// Where the lower end of a range keeps the upper one from going further.
    pub floor: f64,
}

impl Slide {
    fn at(&self, x: f64) -> f64 {
        if self.wide <= 4. || self.step <= 0. {
            return self.min.max(self.floor);
        }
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
pub struct Grab {
    pub pad: Option<pads::Held>,
    pub spot: Option<Spot>,
    pub display: Option<DisplayGrab>,
    pub from: (f64, f64),
}

pub struct Drag {
    pub grab: Grab,
    pub at: (f64, f64),
}

#[derive(Clone)]
pub enum Act {
    Nothing,
    Page(String),
    Group(String),
    Tab(String),
    /// A part of the open sheet.
    Part(usize),
    Layer(String),
    Reveal(String, Option<usize>),
    ChangedOnly,
    Clear,
    Close,
    Quiet,
    More([f64; 4]),
    /// Runs the act when it is asked for a second time.
    Confirm(String, Rc<Act>),
    Set(Vec<Change>),
    Table(Path, String),
    Fail(String),
    Custom(Path),
    Pending(String, String),
    Focus(Field),
    Commit,
    Slide(Slide),
    Step {
        path: Path,
        from: i64,
        by: i64,
        min: i64,
        max: i64,
    },
    Ask(Ask),
    Open(Rc<dyn Fn() -> Ask>),
    Source {
        source: String,
        title: String,
        chosen: String,
        path: Path,
    },
    Apps(Option<String>, String),
    DefaultApp(usize, Option<String>),
    Pick(String),
    Dismiss,
    Tint([f64; 4], bool),
    Hex(String),
    Category(String),
    Choose(String),
    Preview(String),
    Inspect,
    Copy(String),
    Record(Record),
    StopRecording,
    Keys(usize, Vec<String>),
    MapKey(String, usize),
    MapMove(Record),
    MapTo(String, Option<usize>),
    PadKeys(String, Vec<String>),
    /// Something about the computer.
    Machine(String),
    /// A printer to add, by address, name and model, or with the driver that was chosen.
    Printer(String, String, String),
    Driver(String, String, String),
    /// What was typed into a field of the open form, and that it is done.
    Blank(usize, String),
    Submit,
    Command(Option<String>, String, String),
    Unbind(String),
    Release,
    OpenFolder,
    ResetPad(String),
    DropPad(String),
    NewPad(String),
    ResetUsage,
    Export(bool),
    SaveExport(bool, String),
    /// The entries of a list: change one key, open one or a new one, move, remove, add the new one.
    Entry(Path, usize, String, Toml),
    Edit(Path, Option<usize>),
    EditGroup(Path, usize),
    Swap(Path, usize, usize),
    Remove,
    Add,
    Look(looks::Act),
    Grab(Grab),
    Arrange(Layout),
    PickWidgets(Vec<Spot>),
    AddWidget(usize),
    NameWidget(usize, Option<String>),
    PutWidget(usize, String, Option<String>),
    DropWidget(String),
    NewMonitor(String),
    DropMonitor(Path),
    /// Saved bars: keep the one there is now under the name typed or given, use one, rename one.
    KeepBar(Option<String>),
    UseBar(String),
    NameBar(String, String),
    /// Saves the settings as a new profile, or over this one.
    KeepProfile(Option<String>),
    DropProfile(String),
    OpenProfiles,
    Unplace,
    Place(Option<()>),
}

/// The question about a new display mode, and how long it waits for an answer.
const MODES: &str = "display-modes";
const TRIAL: Duration = Duration::from_secs(15);

/// What the shell must do for the window.
enum Effect {
    Look(looks::Act),
    Reload,
    Run(String),
    Copy(String),
    Record(Record),
    Control(Value),
    ClearUsage,
    Machine(String),
    Form(String, Vec<String>),
    Printer([String; 3], String),
    Close,
}

/// Everything the window shows.
#[derive(Default)]
pub struct Page {
    store: Store,
    /// The display modes from before a change that nobody has said yes to, for the shell to pick up.
    modes: Vec<Change>,
    keys: Option<crate::config::shortcuts::Editor>,
    rows: Vec<Row>,
    nav: Vec<catalog::Nav>,
    outputs: Vec<Output>,
    /// What opens each kind of file, in the order of `defaults::KINDS`.
    apps: Vec<Option<App>>,
    /// A small copy of the wallpaper, for the pictures.
    pub wallpaper: Option<Rc<super::wallpaper::Image>>,
    machine: super::machine::Machine,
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
    profiles: profiles::Profiles,
    /// The styles the Danger Zone resets to, for its pictures.
    styles: Vec<super::welcome::Desk>,
    pub looks: looks::State,
    pub pictures: super::pictures::Pictures,
    notice: Option<(bool, String)>,
    confirm: Option<String>,
    focus: Option<Field>,
    asks: Vec<Open>,
    scroll: f64,
    side: Cell<f64>,
    reveal_page: Cell<bool>,
    switched: Option<Instant>,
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
    /// The monitor picked for the previews, until Settings closes.
    preview: Option<String>,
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
        "bar-presets" => (format!("bar:{bar}"), Some("bar|presets")),
        "settings" => (looks::PAGE.into(), None),
        "themes" => (looks::PAGE.into(), Some("looks")),
        "styles" => ("danger".into(), None),
        "wallpapers" | "wallpaper" => (looks::PAGE.into(), Some("walls")),
        "shortcuts" | "keybinds" => ("rougarou-shortcuts".into(), None),
        "shell-shortcuts" => (
            "rougarou-shortcuts".into(),
            Some("shell-shortcuts|shell-keys-panels"),
        ),
        "templates" => (looks::PAGE.into(), Some("apps")),
        "control-center" => ("panels".into(), Some("control-center|layout")),
        "osd" => ("notifications".into(), Some("osd|osd")),
        "location" => ("calendar".into(), Some("location|location")),
        "machine" => ("system".into(), None),
        "hooks" => ("monitoring".into(), Some("hooks|lifecycle")),
        "media" => ("services".into(), Some("services|media")),
        "keyboard" => ("rougarou".into(), None),
        other => (other.into(), None),
    })
}

impl Page {
    /// Reads everything again. What is open and typed stays, but not a yes to what may be something else by now.
    fn reload(&mut self) {
        self.confirm = None;
        let (draft, live) = (self.store.draft.take(), self.store.live.take());
        self.store = Store::load();
        (self.store.draft, self.store.live) = (draft, live);
        self.keys = match crate::config::shortcuts::Editor::open() {
            Ok(keys) => Some(keys),
            Err(err) => {
                tracing::warn!(%err, "could not open shortcuts editor");
                if self.store.notice.is_empty() {
                    self.notice = Some((false, err.to_string()));
                }
                None
            }
        };
        self.looks.reload();
        self.rebuild();
        self.read_profiles();
        if !self.store.notice.is_empty() {
            self.notice = Some((false, self.store.notice.clone()));
        }
    }

    fn rebuild(&mut self) {
        self.rows = catalog::rows(&self.store, &self.outputs, self.keys.as_ref());
        for row in &mut self.rows {
            if let Control::Button { act, .. } = &row.control
                && let Some(act) = act.strip_prefix("machine:")
                && let Some(note) = self.machine.note(act)
            {
                row.note = note;
            }
        }
        self.nav = catalog::navigation(&self.store);
        for item in self.nav.iter_mut().filter(|n| n.level == 2) {
            if let Some((_, name)) = item.page.split_once('/') {
                item.label = self
                    .outputs
                    .iter()
                    .find(|o| o.name == name)
                    .map_or(name, |o| o.title())
                    .into();
            }
        }
        if !self.nav.iter().any(|n| n.level > 0 && n.page == self.page) {
            self.page = "appearance".into();
        }
    }

    /// Profiles and styles are only looked at for their own page, as each is compared with all there is.
    fn read_profiles(&mut self) {
        self.styles = if self.page == "danger" {
            Settings::load(None).map_or_else(|_| vec![], |now| super::welcome::offered(&now))
        } else {
            vec![]
        };
        self.profiles = if self.page == "profiles" || self.searching() { profiles::read() } else { vec![] };
    }

    fn go(&mut self, page: &str) {
        self.page = page.into();
        self.query.clear();
        self.read_profiles();
        self.reveal_page.set(true);
        (self.scroll, self.confirm, self.custom, self.ring, self.lit) =
            (0., None, None, None, None);
        self.focus = None;
        self.picked.clear();
    }

    /// Whether a popup is over the page.
    fn covered(&self) -> bool {
        self.asks
            .last()
            .is_some_and(|open| !matches!(open.ask, Ask::Key { .. }))
    }

    fn ask(&mut self, ask: Ask) {
        self.asks.push(Open::new(ask));
        self.ring = None;
        self.fill(0);
    }

    /// What takes back the display modes among `changes`.
    fn modes(&self, changes: &[Change]) -> Vec<Change> {
        changes
            .iter()
            .filter(|(path, _)| {
                matches!(path.iter().map(String::as_str).collect::<Vec<_>>()[..], ["rougarou", "monitors", _, "mode"])
            })
            .map(|(path, _)| (path.clone(), self.store.get(path)))
            .filter(|(path, old)| changes.iter().any(|(p, new)| {
                // Nothing written is the same as automatic.
                let plain = |v: &Option<Toml>| v.as_ref().map_or("auto".into(), store::text);
                p == path && plain(new) != plain(old)
            }))
            .collect()
    }

    /// Saves changes, if they are any, and tells the shell when its own settings are among them.
    fn save(&mut self, changes: Vec<Change>) -> Option<Effect> {
        let changes = self.store.settle(changes);
        if changes.is_empty() {
            return None;
        }
        let modes = self.modes(&changes);
        match self.store.apply(changes) {
            Ok(shell) => {
                self.modes.extend(modes);
                self.notice = None;
                if shell {
                    return Some(Effect::Reload);
                }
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
    fn bind(
        &mut self,
        change: impl FnOnce(&mut crate::config::shortcuts::Editor) -> Result<()>,
    ) -> Option<Effect> {
        let done = match &mut self.keys {
            Some(keys) => change(keys),
            None => Err("The shortcuts could not be read.".into()),
        };
        self.notice = done.err().map(|err| (false, err.to_string()));
        let notice = self.notice.take();
        self.reload();
        self.notice = notice.or(self.notice.take());
        None
    }

    /// Takes what was typed, if it is something else than before.
    fn commit(&mut self) -> Option<Effect> {
        let field = self.focus.take()?;
        if field.id == "search" || field.text == field.start {
            return None;
        }
        let next = (field.commit)(&field.text);
        self.run(next)
    }

    fn run(&mut self, act: Act) -> Option<Effect> {
        if !matches!(act, Act::Confirm(..)) {
            self.confirm = None;
        }
        // The keys of the map stay in reach while one of them is being set, and anything else ends that.
        if !self.asks.is_empty()
            && !self.covered()
            && !matches!(act, Act::Pick(_) | Act::Nothing | Act::Quiet)
        {
            self.asks.pop();
        }
        if matches!(act, Act::Page(_) | Act::Tab(_)) {
            self.switched = Some(Instant::now());
        }
        match act {
            Act::Nothing => (),
            Act::Page(page) => self.go(&page),
            Act::Group(id) => self.flip(&id),
            Act::Tab(id) => {
                if self.page == looks::PAGE {
                    self.scroll = 0.;
                }
                self.jump = Some(if self.everything() || self.page == looks::PAGE {
                    id.clone()
                } else {
                    page::TABS.into()
                });
                self.tabs.insert(self.page.clone(), id);
            }
            Act::Part(part) => {
                if let Some(open) = self.asks.last_mut() {
                    (open.selected, open.scroll) = (part, 0.);
                }
            }
            Act::Layer(mods) => self.layer = Some(mods),
            Act::Reveal(group, row) => self.reveal(group, row),
            Act::ChangedOnly => {
                if let Some(open) = self.asks.last_mut() {
                    (open.changed, open.scroll) = (!open.changed, 0.);
                } else {
                    self.changed_only = !self.changed_only;
                    self.scroll = 0.;
                }
            }
            Act::Clear => {
                self.query.clear();
                self.read_profiles();
                self.focus = None;
                self.scroll = 0.;
            }
            Act::Quiet => self.notice = None,
            Act::Close => return Some(Effect::Close),
            Act::More(at) => {
                let label = tr("settings.window.export-config");
                self.ask(Ask::menu(
                    at,
                    vec![popups::Item::new("export", label)],
                    "",
                    Rc::new(|_| Act::Ask(Ask::Sheet(Sheet::Export))),
                ));
            }
            Act::Confirm(id, run) => {
                if self.confirm.as_ref() != Some(&id) {
                    self.confirm = Some(id);
                    return None;
                }
                self.confirm = None;
                return self.run((*run).clone());
            }
            Act::Set(changes) => {
                if changes
                    .iter()
                    .any(|(path, _)| self.custom.as_ref() != Some(path))
                {
                    self.custom = None;
                }
                return self.save(changes);
            }
            Act::Table(path, name) => {
                let at: Path = path.into_iter().chain([name]).collect();
                if !self.store.made_here(&at) {
                    return self.run(Act::Fail(
                        "This entry comes from a file of yours. Remove it there.".into(),
                    ));
                }
                return self.save(vec![(at, None)]);
            }
            Act::Fail(text) => self.notice = Some((false, text)),
            Act::Custom(path) => self.custom = Some(path),
            Act::Pending(id, name) => self.pending = (!name.is_empty()).then_some((id, name)),
            Act::Focus(field) => self.focus = Some(field),
            Act::Commit => return self.commit(),
            Act::Slide(_) | Act::Tint(..) | Act::Grab(_) => (),
            Act::Look(act) => return Some(Effect::Look(act)),
            Act::Step {
                path,
                from,
                by,
                min,
                max,
            } => {
                let next = (from + by).clamp(min, max);
                self.store.live = Some((path.clone(), next.into()));
                self.hold = Some((
                    Act::Step {
                        path,
                        from: next,
                        by,
                        min,
                        max,
                    },
                    Instant::now() + Duration::from_millis(350),
                ));
            }
            Act::Ask(ask) => self.ask(ask),
            Act::Open(ask) => self.ask(ask()),
            Act::DefaultApp(i, Some(id)) => {
                self.notice = defaults::KINDS[i]
                    .choose(&id)
                    .err()
                    .map(|error| (false, error.to_string()));
                self.apps = defaults::KINDS
                    .iter()
                    .map(defaults::Kind::current)
                    .collect();
            }
            Act::Apps(old, chord) => {
                let items = App::all()
                    .iter()
                    .map(|a| popups::Item::new(&a.id, &a.name))
                    .collect();
                self.ask(Ask::search(
                    tr("settings.controls.app-picker.title"),
                    items,
                    "",
                    Rc::new(move |id| Act::Command(old.clone(), chord.clone(), keys::launch(id))),
                ));
            }
            // These need the shell.
            Act::Source { .. } | Act::DefaultApp(_, None) | Act::Inspect => (),
            Act::Pick(value) => {
                let open = self.asks.pop()?;
                return self.run(open.pick(&value));
            }
            Act::Dismiss => {
                self.asks.pop();
                if self.asks.is_empty() {
                    self.store.draft = None;
                }
            }
            Act::Hex(text) => {
                let candidate = text.trim();
                let prefixed = if candidate.starts_with('#') {
                    candidate.to_owned()
                } else {
                    format!("#{candidate}")
                };
                match (style::parse_hex(&prefixed), self.asks.last_mut()) {
                    (
                        Some(color),
                        Some(Open {
                            ask: Ask::Color { hsv, .. },
                            ..
                        }),
                    ) => *hsv = popups::hsv(color),
                    _ => self.notice = Some((false, format!("\"{text}\" is not a colour."))),
                }
            }
            Act::Category(name) => {
                if let Some(open) = self.asks.last_mut()
                    && let Ask::Glyphs { category, .. } = &mut open.ask
                {
                    (*category, open.scroll) = (name, 0.);
                }
            }
            Act::Preview(name) => self.preview = Some(name),
            Act::Choose(name) => {
                if let Some(Open {
                    ask: Ask::Glyphs { chosen, .. },
                    ..
                }) = self.asks.last_mut()
                {
                    *chosen = name;
                }
            }
            Act::Copy(text) => return Some(Effect::Copy(text)),
            Act::Record(record) => {
                self.moving = false;
                return Some(Effect::Record(record));
            }
            Act::MapMove(record) => {
                self.moving = true;
                return Some(Effect::Record(record));
            }
            Act::StopRecording => self.recording = None,
            Act::Keys(index, keys) => return self.bind(|e| e.save(index, keys)),
            Act::PadKeys(name, keys) => return self.bind(|e| e.toggle_scratchpad(&name, &keys)),
            Act::Command(old, key, line) => {
                return self.bind(|e| {
                    let argv = apps::parse_command(&line)?;
                    // The same key gets something else to do, also if that was no command before.
                    if old.as_ref() == Some(&key) {
                        return e.assign(&key, |k| keys::same(k, &key), Some(Job::Run(argv)));
                    }
                    e.bind(old.as_deref(), Some((&key, &argv)))
                });
            }
            Act::MapKey(chord, tab) => return self.map_key(chord, tab),
            Act::MapTo(chord, row) => {
                return self
                    .bind(|e| e.assign(&chord, |k| keys::same(k, &chord), row.map(Job::Row)));
            }
            Act::Unbind(key) => return self.bind(|e| e.bind(Some(&key), None)),
            Act::Machine(act) => return Some(Effect::Machine(act)),
            Act::Printer(uri, name, model) => {
                return Some(Effect::Printer([uri, name, model], String::new()));
            }
            Act::Driver(uri, name, driver) => {
                return Some(Effect::Printer([uri, name, String::new()], driver));
            }
            Act::Blank(i, text) => {
                if let Some(Open { ask: Ask::Form(form), .. }) = self.asks.last_mut()
                    && let Some(blank) = form.blanks.get_mut(i)
                {
                    blank.value = text;
                }
            }
            Act::Submit => {
                if let Some(Open { ask: Ask::Form(form), .. }) = self.asks.last() {
                    let values = form.blanks.iter().map(|b| b.value.clone()).collect();
                    return Some(Effect::Form(form.act.clone(), values));
                }
            }
            Act::OpenProfiles => {
                let folder = super::profiles::folder().ok()?.to_string_lossy().into_owned();
                return Some(Effect::Run(format!("exec {}", store::join(&["xdg-open".into(), folder]))));
            }
            Act::OpenFolder => {
                let folder = self.keys.as_ref()?.folder();
                return Some(Effect::Run(format!(
                    "exec {}",
                    store::join(&["xdg-open".into(), folder])
                )));
            }
            Act::Release => return self.bind(crate::config::shortcuts::Editor::release),
            Act::NewPad(id) => return self.new_pad(&id),
            Act::ResetPad(name) => {
                return Some(Effect::Control(
                    json!({"cmd":"reset-scratchpad","name":name}),
                ));
            }
            Act::DropPad(name) => {
                if let Some(effect) = self.bind(|e| e.toggle_scratchpad(&name, &[])) {
                    return Some(effect);
                }
                if self.notice.is_some() {
                    return None;
                }
                return self.save(vec![(
                    vec!["rougarou".into(), "scratchpads".into(), name],
                    None,
                )]);
            }
            Act::ResetUsage => return Some(Effect::ClearUsage),
            Act::Export(full) => self.ask(Ask::files(
                "",
                true,
                Rc::new(move |dir| Act::SaveExport(full, dir.into())),
            )),
            Act::SaveExport(full, dir) => {
                use std::io::Write;
                use std::os::unix::fs::OpenOptionsExt;
                let dir = std::path::Path::new(&dir);
                let name = |n: usize| {
                    dir.join(if n == 0 {
                        "rougarou-config.toml".into()
                    } else {
                        format!("rougarou-config-{n}.toml")
                    })
                };
                let done = settings::export(full).and_then(|text| {
                    for n in 0..10_000usize {
                        let candidate = name(n);
                        match std::fs::OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .mode(0o600)
                            .open(&candidate)
                        {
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
                    Ok(file) => (
                        true,
                        format!(
                            "{} {}",
                            tr("settings.window.export-config-saved"),
                            file.display()
                        ),
                    ),
                    Err(err) => (
                        false,
                        format!("{} {err}", tr("settings.errors.export-config")),
                    ),
                });
            }
            Act::Entry(list, index, key, value) => {
                let mut table = self.store.entries(&list).get(index)?.1.clone();
                table.insert(key, value);
                return self.save(self.store.entry(&list, Some(index), Some(table)));
            }
            Act::Edit(list, index) => {
                let control = match list.last().map(String::as_str) {
                    Some("behavior") => Control::Idle,
                    Some("filter") => Control::Filters,
                    Some("search_actions") => Control::Searches,
                    _ => Control::Session,
                };
                let table = match index {
                    Some(i) => self.store.entries(&list).get(i)?.1.clone(),
                    None => popups::blank(&control),
                };
                self.store.draft = Some(Draft { list, index, table });
                self.ask(Ask::Sheet(Sheet::Entry(control)));
            }
            Act::EditGroup(list, index) => {
                self.store.draft = Some(Draft {
                    table: self.store.entries(&list).get(index)?.1.clone(),
                    list,
                    index: Some(index),
                });
                self.ask(Ask::Sheet(Sheet::Group));
            }
            Act::Swap(list, a, b) => return self.save(self.store.swap(&list, a, b)),
            Act::Remove | Act::Add => {
                let adding = matches!(act, Act::Add);
                if adding && !self.store.draft.as_ref().is_some_and(popups::ready) {
                    return None;
                }
                let draft = self.store.draft.take()?;
                self.asks.clear();
                // What was changed in one that was there is saved already.
                if adding && draft.index.is_some() {
                    return None;
                }
                let table = adding.then_some(draft.table);
                return self.save(self.store.entry(&draft.list, draft.index, table));
            }
            Act::Arrange(next) => {
                self.picked.clear();
                return self.save(self.arrange(&next));
            }
            Act::PickWidgets(spots) => self.picked = spots,
            Act::AddWidget(lane) => self.ask(self.widget_picker(lane)),
            Act::NameWidget(lane, kind) => self.ask(self.widget_namer(lane, kind)),
            Act::PutWidget(lane, id, kind) => {
                let mut next = self.layout();
                next.lanes[lane].push(id.clone());
                let mut changes = self.arrange(&next);
                if let Some(kind) = kind {
                    changes.push((vec!["widget".into(), id, "type".into()], Some(kind.into())));
                }
                return self.save(changes);
            }
            Act::DropWidget(id) => {
                self.asks.clear();
                return self.save(self.drop_widget(&id));
            }
            Act::NewMonitor(page) => {
                let taken = catalog::monitors(&self.store, &page);
                let items = self
                    .outputs
                    .iter()
                    .filter(|o| !taken.contains(&o.name))
                    .map(|o| popups::Item {
                        glyph: "device-desktop".into(),
                        ..popups::Item::new(&o.name, &o.name)
                    })
                    .collect();
                let title = tr("settings.entities.monitor-override.new-title").into();
                self.ask(Ask::Search {
                    title,
                    items,
                    chosen: String::new(),
                    free: true,
                    pick: Rc::new(move |name| {
                        if name.trim().is_empty() || taken.iter().any(|t| t == name) {
                            return Act::Fail(
                                tr("settings.entities.monitor-override.exists").into(),
                            );
                        }
                        let mut root = catalog::root(&page);
                        root.extend(["monitor".to_string(), name.trim().into()]);
                        Act::Set(vec![(root, Some(Toml::Table(Default::default())))])
                    }),
                });
            }
            Act::DropMonitor(path) => {
                self.page = self.page.split('/').next().unwrap_or_default().into();
                return self.save(vec![(path, None)]);
            }
            Act::KeepBar(name) => return self.keep_bar(name),
            Act::UseBar(name) => return self.use_bar(&name),
            Act::NameBar(old, name) => return self.name_bar(&old, &name),
            Act::KeepProfile(name) => return self.keep_profile(name),
            Act::DropProfile(name) => self.drop_profile(&name),
            Act::Unplace => {
                self.moved.clear();
                let changes = self
                    .places()
                    .into_iter()
                    .map(|(path, _)| (path, None))
                    .collect();
                return self.save(changes);
            }
            Act::Place(apply) => {
                let changes = if apply.is_some() {
                    self.places()
                } else {
                    vec![]
                };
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
        let value = if slide.int {
            Toml::from(n.round() as i64)
        } else {
            n.into()
        };
        let value = match slide.item {
            Some(i) => {
                let mut list = self.store.list(&slide.path);
                if let Some(old) = list.get_mut(i) {
                    *old = value;
                }
                Toml::Array(list)
            }
            None => value,
        };
        self.store.live = Some((slide.path.clone(), value));
    }

    /// Takes hold of a slider; of a range, the nearer end.
    fn grip(&mut self, mut slide: Slide, x: f64) {
        if let Some(high) = &slide.high {
            let read = |path: &Path, or: f64| {
                self.store
                    .get(path)
                    .as_ref()
                    .and_then(store::number)
                    .unwrap_or(or)
            };
            let (low, top, at) = (
                read(&slide.path, slide.min),
                read(high, slide.max),
                slide.at(x),
            );
            if (top - at).abs() < (at - low).abs() || at > top {
                slide = Slide {
                    path: high.clone(),
                    high: None,
                    floor: low,
                    ..slide
                };
            }
        }
        self.slide = Some(slide);
        self.slide_to(x);
    }

    fn tint_to(&mut self, (x, y): (f64, f64)) {
        let Some(([left, top, w, h], hue)) = self.tint else {
            return;
        };
        let part = |n: f64| n.clamp(0., 1.);
        if let Some(Open {
            ask: Ask::Color { hsv, .. },
            ..
        }) = self.asks.last_mut()
        {
            if hue {
                hsv[0] = part((x - left) / w).min(0.9999);
            } else {
                hsv[1] = part((x - left) / w);
                hsv[2] = 1. - part((y - top) / h);
            }
        }
    }

    /// The pointer went up: what was dragged is saved.
    fn release(&mut self) -> Option<Effect> {
        (self.slide, self.hold, self.tint) = (None, None, None);
        if let Some(drag) = self.drag.take() {
            if let Some(held) = drag.grab.pad {
                return self.drop_pad(held.part);
            }
            if let Some(from) = drag.grab.spot {
                if !drag.grab.moved(drag.at) {
                    return None;
                }
                let (_, to) = self.drop(drag.at)?;
                let mut next = self.layout();
                next.shift(from, to);
                return self.save(self.arrange(&next));
            }
            if let Some((name, ..)) = drag.grab.display.clone()
                && !drag.grab.moved(drag.at)
            {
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
        let Some((
            Act::Step {
                path,
                from,
                by,
                min,
                max,
            },
            due,
        )) = &self.hold
        else {
            return false;
        };
        if Instant::now() < *due {
            return false;
        }
        let (path, next) = (path.clone(), (from + by).clamp(*min, *max));
        let again = Act::Step {
            path: path.clone(),
            from: next,
            by: *by,
            min: *min,
            max: *max,
        };
        self.store.live = Some((path, next.into()));
        self.hold = Some((again, Instant::now() + Duration::from_millis(70)));
        true
    }

    fn wheel(&mut self, (x, y): (f64, f64), pixels: f64) {
        let limits = *self.limits.borrow();
        let own = self.covered() || limits[2] > 0. && super::draw::inside(self.list.get().0, x, y);
        let (offset, limit) = if let Some(open) = self.asks.last_mut().filter(|_| own) {
            (&mut open.scroll, limits[2])
        } else if x < page::DIVIDER {
            (self.side.get_mut(), limits[1])
        } else {
            (&mut self.scroll, limits[0])
        };
        *offset = (*offset + pixels).clamp(0., limit);
    }

    /// Gives a recorded key combination to what asked for it.
    fn recorded(&mut self, chord: String) -> Option<Effect> {
        let (record, _) = self.recording.take()?;
        let swap = |mut keys: Vec<String>, old: &str| {
            match keys.iter().position(|k| k == old) {
                Some(i) => keys[i] = chord.clone(),
                None => keys.push(chord.clone()),
            }
            let mut seen = HashSet::new();
            keys.retain(|k| seen.insert(k.clone()));
            keys
        };
        match record {
            Record::Setting(path, _) if path[0] == "#" => {
                self.save(vec![(path, Some(chord.into()))])
            }
            Record::Setting(path, old) => {
                let keys = swap(self.store.strings(&path), &old);
                self.save(vec![(path, Some(keys.into()))])
            }
            Record::Shortcut(index, old) => {
                let keys = swap(self.keys.as_ref()?.rows.get(index)?.keys.clone(), &old);
                self.run(Act::Keys(index, keys))
            }
            Record::Pad(name, old) => {
                let keys = self
                    .keys
                    .as_ref()?
                    .scratchpads
                    .iter()
                    .filter(|(_, pad)| *pad == name)
                    .map(|(key, _)| key.clone())
                    .collect();
                self.run(Act::PadKeys(name, swap(keys, &old)))
            }
            Record::Command(old, _) if old.is_empty() => {
                self.pending = Some(("command".into(), chord));
                None
            }
            Record::Command(old, argv) => self.bind(|e| {
                e.bind(
                    (!old.is_empty()).then_some(old.as_str()),
                    Some((&chord, &argv)),
                )
            }),
        }
    }

    /// Edits the text that has the keyboard. Returns whether the key was for it.
    fn edit(&mut self, key: xkb::Keysym, text: &str) -> bool {
        use xkb::Keysym as K;
        let Some(field) = &mut self.focus else {
            return false;
        };
        let back = |f: &Field| {
            f.text[..f.cursor]
                .char_indices()
                .next_back()
                .map_or(0, |(i, _)| i)
        };
        let on = |f: &Field| {
            f.text[f.cursor..]
                .chars()
                .next()
                .map_or(f.cursor, |c| f.cursor + c.len_utf8())
        };
        match key {
            K::Left => field.cursor = back(field),
            K::Right => field.cursor = on(field),
            K::Home => field.cursor = 0,
            K::End => field.cursor = field.text.len(),
            K::BackSpace => {
                let at = back(field);
                field.text.replace_range(at..field.cursor, "");
                field.cursor = at;
            }
            K::Delete => {
                let to = on(field);
                field.text.replace_range(field.cursor..to, "");
            }
            _ if !text.is_empty()
                && !text.chars().any(char::is_control)
                && field.text.len() + text.len() <= 4096 =>
            {
                field.text.insert_str(field.cursor, text);
                field.cursor += text.len();
            }
            _ => return false,
        }
        if field.id == "search" {
            self.query = field.text.clone();
            if self.profiles.is_empty() || !self.searching() {
                self.read_profiles();
            }
            self.scroll = 0.;
        }
        true
    }

    /// Keys for the open popup. `None` means it had no use for this one.
    fn popup_key(&mut self, key: xkb::Keysym, text: &str) -> Option<Option<Effect>> {
        use xkb::Keysym as K;
        let limit = self.limits.borrow()[2];
        let open = self.asks.last_mut()?;
        if key == K::Escape {
            return Some(self.run(Act::Dismiss));
        }
        if let Ask::Glyphs { chosen, .. } = &open.ask {
            let names = open.glyphs();
            let at = names.iter().position(|n| n == chosen);
            let by = match key {
                K::Left => -1,
                K::Right => 1,
                K::Up => -(popups::ACROSS as isize),
                K::Down => popups::ACROSS as isize,
                _ => 0,
            };
            if by != 0 && !names.is_empty() {
                let next = at.map_or(0, |at| at.saturating_add_signed(by).min(names.len() - 1));
                let top = (next / popups::ACROSS) as f64 * popups::PITCH;
                open.scroll = open
                    .scroll
                    .clamp((top - 5. * popups::PITCH).max(0.), top)
                    .min(limit);
                return Some(self.run(Act::Choose(names[next].into())));
            }
            if matches!(key, K::Return | K::KP_Enter) {
                let name = names.get(at?)?.to_string();
                return Some(self.run(Act::Pick(name)));
            }
        }
        let items = open.items();
        if items.is_empty() && !open.searches() {
            return None;
        }
        if let Ask::Key { .. } = open.ask {
            let across = self.list.get().1.max(1);
            let by = match key {
                K::Left => -1,
                K::Right => 1,
                K::Up => -(across as isize),
                K::Down => across as isize,
                _ => 0,
            };
            if by != 0 {
                open.selected = open
                    .selected
                    .saturating_add_signed(by)
                    .min(items.len().saturating_sub(1));
                let at = (open.selected / across) as f64 * keys::PITCH;
                open.scroll = open
                    .scroll
                    .clamp((at - (keys::ROWS - 1.) * keys::PITCH).max(0.), at)
                    .min(limit);
                return Some(None);
            }
        }
        let row = open.pitch();
        match key {
            K::Up | K::Down => {
                open.selected = if key == K::Up {
                    open.selected.saturating_sub(1)
                } else {
                    (open.selected + 1).min(items.len().saturating_sub(1))
                };
                let at = open.selected as f64 * row;
                open.scroll = open.scroll.clamp((at - 3. * row).max(0.), at).min(limit);
            }
            K::Return | K::KP_Enter => {
                let value = items.get(open.selected)?.value.clone();
                return Some(self.run(Act::Pick(value)));
            }
            K::BackSpace => {
                open.query.pop();
                (open.selected, open.scroll) = (0, 0.);
            }
            _ if open.searches()
                && !text.is_empty()
                && !text.chars().any(char::is_control)
                && open.query.len() < 256 =>
            {
                open.query.push_str(text);
                (open.selected, open.scroll) = (0, 0.);
            }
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
    last_topo_rev: u64,
    page: Page,
}

const MIN_SIZE: (u32, u32) = (1020, 500);

/// Two thirds of the display, in the golden ratio.
fn initial_size(output: Option<(u32, u32)>) -> (u32, u32) {
    let ratio = (1.0 + 5.0_f64.sqrt()) / 2.0;
    let Some((w, h)) = output
        .map(|(w, h)| (f64::from(w), f64::from(h)))
        .filter(|(w, h)| *w > 0. && *h > 0.)
    else {
        return (1280, 600);
    };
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

    pub fn can_undo(&mut self) {
        self.page.looks.undo = true;
    }

    /// Shows how giving the apps their colours went.
    pub fn show_apps(&mut self, apps: &super::templates::Apps) {
        (self.page.looks.told, self.page.looks.working) = (apps.told.clone(), apps.busy());
        self.dirty = true;
    }

    /// Whether the page with the looks is open, on the tab a panel of this name stood for.
    pub fn shows(&self, name: &str) -> bool {
        self.page.page == looks::PAGE
            && !self.page.searching()
            && (self.page.look_tab() == 2) == (name == "wallpapers")
    }

    pub fn busy(&self) -> bool {
        self.page.hold.is_some()
            || self.page.pictures.busy()
            || self.page.looks.waiting()
    }

    /// Whether a text field has focus and needs periodic caret blinks.
    pub fn blinking(&self) -> bool {
        self.page.focus.is_some()
    }

    pub fn stop_recording(&mut self) {
        self.page.recording = None;
    }

    pub fn changed(&mut self, cmd: &str) {
        if matches!(cmd, "config-reload" | "dock-reload") {
            self.page.reload();
        }
        self.dirty = true;
    }

    pub fn wallpaper(&mut self, image: Option<Rc<super::wallpaper::Image>>) {
        (self.page.wallpaper, self.dirty) = (image, true);
    }

    pub fn poll(&mut self) {
        self.dirty |= self.page.poll();
    }

    pub fn is_on(&self, page: &str) -> bool {
        self.page.page == page
    }

    /// Asks something on the page about the computer, unless it was left meanwhile.
    pub fn ask_machine(&mut self, ask: Ask) {
        if self.is_on("system") {
            (self.page.notice, self.dirty) = (None, true);
            self.page.ask(ask);
        }
    }

    /// Says something above the page, or no longer does.
    pub fn say(&mut self, text: &str) {
        self.page.notice = (!text.is_empty()).then(|| (true, text.into()));
        self.dirty = true;
    }

    pub fn show_machine(&mut self, now: &super::machine::Machine) {
        self.page.machine = now.clone();
        self.page.rebuild();
        self.dirty = true;
    }

    pub fn paint(
        &mut self,
        pool: &mut SlotPool,
        settings: &Settings,
        qh: &QueueHandle<Shell>,
    ) -> Result<()> {
        if !self.dirty || !self.configured {
            return Ok(());
        }
        let (width, height) = self.size;
        let pixels = |n: u32| (f64::from(n) * self.scale).round() as i32;
        let (w, h) = (pixels(width), pixels(height));
        if w <= 0 || h <= 0 || i64::from(w) * i64::from(h) > 64 * 1024 * 1024 {
            return Err("invalid settings size".into());
        }
        let (buffer, data) = pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)?;
        let zoom = self.page.zoom();
        let surface = self.window.wl_surface();
        if self.page.progress(settings) < 1. {
            surface.frame(
                qh,
                smithay_client_toolkit::compositor::FrameCallbackData(surface.clone()),
            );
        } else {
            self.page.switched = None;
        }
        let mut draw = |page: &Page, pointer| {
            let mut hits = vec![];
            Canvas::paint(data, w, h, self.scale * zoom, |c| {
                page.draw(
                    &mut View {
                        c,
                        settings,
                        pointer,
                        hits: &mut hits,
                    },
                    f64::from(width) / zoom,
                    f64::from(height) / zoom,
                )
            });
            hits
        };
        let long = self.page.long.get();
        self.hits = draw(&self.page, self.pointer);
        // Where a group is, and how far a page scrolls, is only known once it is drawn.
        let limits = *self.page.limits.borrow();
        let mut again = self.page.long.get() != long;
        if let Some(top) = self.page.jump.take().and_then(|id| {
            Some(self.page.top(&id)?).map(|top| {
                if id == keys::END {
                    top.max(self.page.scroll)
                } else {
                    top
                }
            })
        }) {
            self.page.scroll = top;
            again = true;
        }
        for (offset, limit) in [
            (&mut self.page.scroll, limits[0]),
            (self.page.side.get_mut(), limits[1]),
        ] {
            if *offset > limit {
                *offset = limit;
                again = true;
            }
        }
        if let Some(open) = self.page.asks.last_mut()
            && open.scroll > limits[2]
        {
            open.scroll = limits[2];
            again = true;
        }
        if again {
            self.hits = draw(&self.page, self.pointer);
        }
        self.extra
            .present(surface, self.size, self.scale, &buffer)?;
        self.dirty = false;
        Ok(())
    }

    fn over(&self) -> Option<usize> {
        let (x, y) = self.pointer?;
        self.hits
            .iter()
            .position(|h| h.contains(x as i32, y as i32))
    }
}

impl WindowHandler for Shell {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, window: &Window) {
        if self
            .preferences
            .as_ref()
            .is_some_and(|w| w.window == *window)
        {
            self.close_preferences();
        }
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        window: &Window,
        config: WindowConfigure,
        _: u32,
    ) {
        if let Some(w) = &mut self.preferences
            && w.window == *window
        {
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

fn edge(x: i32, y: i32, w: i32, h: i32) -> Option<(ResizeEdge, CursorIcon)> {
    use ResizeEdge::*;
    Some(match (x < 6, x >= w - 6, y < 6, y >= h - 6) {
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
        let mut all: Vec<_> = self
            .outputs
            .outputs()
            .filter_map(|o| self.outputs.info(&o))
            .filter_map(|info| {
                let ((x, y), (w, h)) = (
                    info.logical_position.unwrap_or(info.location),
                    info.logical_size?,
                );
                let (across, down) = info.physical_size;
                let inches = f64::from(across).hypot(f64::from(down)) / 25.4;
                Some(Output {
                    inches,
                    ..Output::new(
                        info.name?,
                        info.description.unwrap_or_default(),
                        [x, y, w, h].map(i64::from),
                        &self.snapshot,
                    )
                })
            })
            .collect();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        all
    }

    fn layouts(&self) -> Vec<String> {
        let mut all: Vec<String> = self.snapshot["keyboard"]["layouts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|l| Some(l.as_str()?.into()))
            .collect();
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
            let window = self
                .xdg
                .create_window(surface, WindowDecorations::ClientOnly, &self.qh);
            window.set_title("Rougarou Settings");
            window.set_app_id(SETTINGS_ID);
            let bounds = self
                .focused()
                .or_else(|| self.outputs.outputs().next())
                .and_then(|o| self.outputs.info(&o)?.logical_size)
                .and_then(|(w, h)| Some((u32::try_from(w).ok()?, u32::try_from(h).ok()?)));
            // On a small display the window must still fit.
            window.set_min_size(Some(
                bounds.map_or(MIN_SIZE, |(w, h)| (MIN_SIZE.0.min(w), MIN_SIZE.1.min(h))),
            ));
            window.commit();
            let mut page = Page {
                outputs,
                wallpaper: self.background.small(),
                layouts: self.layouts(),
                page: "appearance".into(),
                apps: defaults::KINDS
                    .iter()
                    .map(defaults::Kind::current)
                    .collect(),
                ..Page::default()
            };
            page.reload();
            self.preferences = Some(Preferences {
                window,
                extra,
                dirty: false,
                configured: false,
                focused: false,
                scale: 1.,
                cursor: None,
                size: initial_size(bounds),
                pointer: None,
                hits: vec![],
                last_topo_rev: self.topo_rev,
                page,
            });
        } else {
            self.control.action(json!({"cmd":"focus-settings"}));
        }
        let undo = self.look_undo.is_some();
        let Some(w) = &mut self.preferences else {
            return;
        };
        w.dirty = true;
        w.page.looks.undo = undo;
        w.show_apps(&self.themed);
        // A group can follow the page.
        let (context, own) = context.split_once(' ').unwrap_or((context, ""));
        let Some((page, group)) = target(context, catalog::bar(&w.page.store)) else {
            return;
        };
        if !w.page.nav.iter().any(|n| n.level > 0 && n.page == page) {
            return;
        }
        w.page.go(&page);
        w.page.asks.clear();
        let own = w
            .page
            .rows
            .iter()
            .find(|r| r.page == page && r.group == own)
            .map(page::key);
        // There the picture above the settings is of what they are about.
        if page == pads::PAGE {
            if let Some(group) = own {
                w.page.tabs.insert(page, group);
            }
        } else if let Some(group) = own.or(group.map(String::from)) {
            // What was asked for can be an advanced setting: a search shows those as well.
            if w.page.rows.iter().any(|r| page::key(r) == group) && !w.page.shown().iter().any(|r| page::key(r) == group) {
                w.page.query = group.split('|').next().unwrap_or_default().into();
                w.page.read_profiles();
            } else {
                w.page.reveal(group, None);
            }
        }
    }

    /// Takes a new display mode back unless somebody could see the question about it.
    pub(super) fn poll_modes(&mut self) {
        let new = self
            .preferences
            .as_mut()
            .map(|w| std::mem::take(&mut w.page.modes))
            .unwrap_or_default();
        if !new.is_empty() {
            let (at, old) = self.modes.get_or_insert_with(|| (Instant::now(), vec![]));
            *at = Instant::now();
            for change in new {
                // The first one is what worked.
                if old.iter().all(|(path, _)| *path != change.0) {
                    old.push(change);
                }
            }
            self.ask(super::popups::Toast {
                tag: MODES.into(),
                icon: "video-display".into(),
                title: "Keep this resolution?".into(),
                body: format!("It goes back by itself in {} seconds.", TRIAL.as_secs()),
                buttons: super::popups::choices(&[("display-keep", "Keep"), ("display-revert", "Go back")]),
                timeout: Some(TRIAL),
                ..Default::default()
            });
        }
        if self.modes.as_ref().is_some_and(|(at, _)| at.elapsed() >= TRIAL) {
            self.settle_modes(false);
        }
    }

    pub(super) fn settle_modes(&mut self, keep: bool) {
        let Some((_, old)) = self.modes.take() else {
            return;
        };
        self.unask(MODES);
        if keep {
            return;
        }
        if let Err(error) = Store::load().apply(old) {
            self.notify("The resolution could not be put back".into(), error.to_string());
        }
        if let Some(w) = &mut self.preferences {
            w.changed("config-reload");
        }
    }

    pub(super) fn poll_preferences(&mut self) {
        let Some(topo_changed) = self
            .preferences
            .as_ref()
            .map(|w| w.last_topo_rev != self.topo_rev)
        else {
            return;
        };
        let next_topo = topo_changed.then(|| (self.screens(), self.layouts()));
        let topo_rev = self.topo_rev;
        let Some(w) = &mut self.preferences else {
            return;
        };
        w.poll();
        if let Some((outputs, layouts)) = next_topo {
            w.last_topo_rev = topo_rev;
            if w.page.outputs != outputs || w.page.layouts != layouts {
                (w.page.outputs, w.page.layouts) = (outputs, layouts);
                w.page.rebuild();
                w.dirty = true;
            }
        }
        self.poll_looks();
    }

    /// Does what a control of the window asks for.
    pub(super) fn preference_act(&mut self, act: Act) {
        let Some(w) = &mut self.preferences else {
            return;
        };
        w.dirty = true;
        let act = match act {
            Act::Source {
                source,
                title,
                chosen,
                path,
            } => {
                let items = catalog::source(&source, &self.settings, &w.page.outputs)
                    .into_iter()
                    .map(|(id, label, swatches)| popups::Item {
                        swatches,
                        ..popups::Item::new(&id, &label)
                    })
                    .collect();
                Act::Ask(Ask::search(
                    &title,
                    items,
                    &chosen,
                    Rc::new(move |value| controls::set(&path, value)),
                ))
            }
            Act::DefaultApp(i, None) => {
                let kind = &defaults::KINDS[i];
                let items = kind
                    .choices()
                    .into_iter()
                    .map(|a| {
                        let (id, name) = (a.id.clone(), a.name.clone());
                        popups::Item {
                            icon: a.take_icon().map(Rc::new),
                            ..popups::Item::new(&id, &name)
                        }
                    })
                    .collect();
                let now = w.page.apps[i]
                    .as_ref()
                    .map(|a| a.id.clone())
                    .unwrap_or_default();
                Act::Ask(Ask::search(
                    kind.title,
                    items,
                    &now,
                    Rc::new(move |id| Act::DefaultApp(i, Some(id.into()))),
                ))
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
            Some(Effect::Close) => {
                self.close_preferences();
                return;
            }
            Some(Effect::Reload) => {
                let reply = self.message("config-reload");
                reply.strip_prefix("error:").map(str::to_string)
            }
            Some(Effect::Run(line)) => {
                self.command(&line, None);
                None
            }
            Some(Effect::Machine(act)) => {
                self.machine_act(&act);
                None
            }
            Some(Effect::Printer([uri, name, model], driver)) => {
                self.add_printer(uri, name, model, &driver);
                None
            }
            Some(Effect::Form(act, values)) => {
                let result = self.machine_form(&act, &values);
                if let Some(w) = &mut self.preferences {
                    match result {
                        Ok(()) => {
                            w.page.asks.pop();
                        }
                        Err(text) => {
                            if let Some(Open { ask: Ask::Form(form), .. }) = w.page.asks.last_mut() {
                                form.error = text;
                            }
                            w.page.fill(0);
                        }
                    }
                }
                None
            }
            Some(Effect::Control(command)) => {
                self.control.action(command);
                None
            }
            Some(Effect::Copy(text)) => (!controls::copy(self, &text))
                .then(|| tr("settings.palette-inspector.copy-failed").to_string()),
            Some(Effect::ClearUsage) => launcher::clear_usage().err().map(|err| err.to_string()),
            Some(Effect::Record(record)) => {
                let (Some(manager), Some(seat), Some(w)) = (
                    &self.inhibit,
                    self.seats.seats().next(),
                    &mut self.preferences,
                ) else {
                    return;
                };
                // A surface may hold only one inhibitor, so the old one goes first.
                w.page.recording = None;
                w.page.recording = Some((
                    record,
                    Some(Recording::start(
                        manager,
                        w.window.wl_surface(),
                        &seat,
                        &self.qh,
                    )),
                ));
                None
            }
        };
        if let Some(w) = &mut self.preferences {
            if let Some(text) = fail {
                w.page.notice = Some((false, text));
            }
            w.dirty = true;
        }
    }

    pub fn preference_key(&mut self, key: xkb::Keysym, text: String, code: xkb::Keycode) {
        use xkb::Keysym as K;
        let Some(w) = &mut self.preferences else {
            return;
        };
        w.dirty = true;
        let enter = matches!(key, K::Return | K::KP_Enter);
        if let Some((_, record)) = &w.page.recording {
            if key == K::Escape {
                w.page.recording = None;
            } else if record.as_ref().is_some_and(|r| r.active)
                && let Some(chord) = self.keys.as_ref().and_then(|s| chord(s, code))
            {
                let effect = w.page.recorded(chord);
                self.preference_effect(effect);
            }
            return;
        }
        // Which field of a form is being filled in.
        let form = w.page.asks.last().and_then(|open| match &open.ask {
            Ask::Form(form) => Some(form.blanks.len()),
            _ => None,
        });
        let blank = form.and_then(|count| {
            let id = &w.page.focus.as_ref()?.id;
            let at = id.rsplit('-').next()?.parse::<usize>().ok()?;
            Some((at, count))
        });
        if w.page.focus.is_some() {
            let control = self.keys.as_ref().is_some_and(|k| {
                k.mod_name_is_active(xkb::MOD_NAME_CTRL, xkb::STATE_MODS_EFFECTIVE)
            });
            let text = match self.history.text().filter(|_| control && matches!(key, K::v | K::V)) {
                Some(pasted) => pasted.trim_matches(['\r', '\n']).to_owned(),
                None => text.clone(),
            };
            if w.page.edit(key, &text) {
                return;
            }
            if key == K::Escape {
                w.page.focus = None;
                if form.is_some() {
                    self.preference_act(Act::Dismiss);
                }
                return;
            }
            if enter || matches!(key, K::Tab | K::ISO_Left_Tab) {
                let naming = enter && w.page.focus.as_ref().is_some_and(|f| f.id == "look-name");
                let saving = w.page.focus.as_ref().filter(|_| enter).and_then(|f| match f.id.as_str() {
                    bars::NAME => Some(Act::KeepBar(None)),
                    profiles::NAME => Some(Act::KeepProfile(None)),
                    _ => None,
                });
                let effect = w.page.commit();
                self.preference_effect(effect);
                if let (Some((at, count)), Some(w)) = (blank, &mut self.preferences) {
                    if enter && at + 1 == count {
                        self.preference_act(Act::Submit);
                    } else if key == K::ISO_Left_Tab {
                        w.page.fill((at + count - 1) % count);
                    } else {
                        w.page.fill((at + 1) % count);
                    }
                    return;
                }
                if let Some(act) = saving {
                    self.preference_act(act);
                }
                if naming {
                    self.look_act(looks::Act::Keep);
                }
                if enter {
                    return;
                }
            }
        }
        let Some(w) = &mut self.preferences else {
            return;
        };
        if let Some(effect) = w.page.popup_key(key, &text) {
            return self.preference_effect(effect);
        }
        let count = w.hits.len();
        let page = f64::from(w.size.1) - 260.;
        match key {
            K::Tab if count > 0 => w.page.ring = Some(w.page.ring.map_or(0, |i| (i + 1) % count)),
            K::ISO_Left_Tab if count > 0 => {
                w.page.ring = Some(w.page.ring.map_or(count - 1, |i| (i + count - 1) % count))
            }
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
            K::Escape => self.close_preferences(),
            K::Page_Up => w.page.wheel((f64::MAX, 0.), -page),
            K::Page_Down => w.page.wheel((f64::MAX, 0.), page),
            K::Up => w.page.wheel((f64::MAX, 0.), -56.),
            K::Down => w.page.wheel((f64::MAX, 0.), 56.),
            _ if !text.is_empty()
                && !text.chars().any(char::is_control)
                && w.page.asks.is_empty() =>
            {
                // Typing anywhere searches.
                let query = w.page.query.clone();
                w.page.focus = Some(Field {
                    id: "search".into(),
                    cursor: query.len(),
                    start: query.clone(),
                    text: query,
                    commit: Rc::new(|_| Act::Nothing),
                });
                w.page.edit(key, &text);
            }
            _ => (),
        }
    }

    /// The pointer went down on a control.
    fn preference_press(&mut self, action: Action, at: (f64, f64)) {
        let Action::Settings(act) = action else {
            return;
        };
        let Some(w) = &mut self.preferences else {
            return;
        };
        w.dirty = true;
        let again = matches!(&act, Act::Focus(f) if w.page.focus.as_ref().is_some_and(|now| now.id == f.id));
        if again {
            return;
        }
        // Leaving a text saves it, unless the click was to throw it away.
        let effect = if matches!(act, Act::Commit) {
            None
        } else if matches!(act, Act::Clear | Act::Dismiss) {
            w.page.focus = None;
            None
        } else {
            w.page.commit()
        };
        self.preference_effect(effect);
        let Some(w) = &mut self.preferences else {
            return;
        };
        match act {
            Act::Slide(slide) => w.page.grip(slide, at.0),
            Act::Tint(area, hue) => {
                w.page.tint = Some((area, hue));
                w.page.tint_to(at);
            }
            Act::Grab(grab) => {
                w.page.drag = Some(Drag {
                    grab: Grab { from: at, ..grab },
                    at,
                })
            }
            act => self.preference_act(act),
        }
    }

    pub fn preference_pointer(
        &mut self,
        conn: &Connection,
        pointer: &WlPointer,
        event: &PointerEvent,
    ) {
        let Some(w) = &mut self.preferences else {
            return;
        };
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
                        None | Some(Action::Settings(Act::Nothing | Act::Dismiss)) => {
                            CursorIcon::Default
                        }
                        _ => CursorIcon::Pointer,
                    };
                    if w.cursor != Some(icon) && p.set_cursor(conn, icon).is_ok() {
                        w.cursor = Some(icon);
                    }
                }
                w.dirty |= before != hit;
                if w.page.slide.is_some() {
                    w.page.slide_to(at.0);
                    w.dirty = true;
                }
                if w.page.tint.is_some() {
                    w.page.tint_to(at);
                    w.dirty = true;
                }
                if let Some(drag) = &mut w.page.drag {
                    drag.at = at;
                    let grab = drag.grab.clone();
                    if let Some(held) = grab.pad.as_ref().filter(|_| grab.moved(at)) {
                        w.page
                            .slide_pad((at.0 - grab.from.0, at.1 - grab.from.1), held);
                    }
                    if grab.display.is_some() && grab.moved(at) {
                        w.page
                            .slide_display((at.0 - grab.from.0, at.1 - grab.from.1), &grab);
                    }
                    w.dirty = true;
                }
            }
            PointerEventKind::Leave { .. } => {
                (w.cursor, w.pointer) = (None, None);
                w.dirty = true;
            }
            PointerEventKind::Press {
                button: 0x110,
                serial,
                ..
            } => {
                w.page.ring = None;
                w.dirty = true;
                let Some(data) = pointer.data::<PointerData<()>>() else {
                    return;
                };
                if let Some((edge, _)) = border {
                    w.window.resize(data.seat(), serial, edge);
                } else if let Some(action) = hit.map(|i| w.hits[i].action.clone()) {
                    self.preference_press(action, at);
                } else {
                    if at.1 < 60. {
                        w.window.move_(data.seat(), serial);
                    }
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
                if pixels != 0. {
                    w.page.wheel(at, pixels);
                    w.dirty = true;
                }
            }
            _ => (),
        }
    }
}

#[cfg(test)]
mod tests;
