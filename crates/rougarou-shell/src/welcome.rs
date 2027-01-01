//! The welcome screen: a walkthrough in four steps, to a style and the colors to go with it.
use super::*;
use appearance::Colors;
use draw::Rect;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
};
use style::{FONT_BODY, FONT_CAPTION, FONT_HEADER, FONT_TITLE, SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XS};
use view::{Variant, View};

pub const PANEL: &str = "welcome";
/// Saved as `false`, it keeps the screen away at login.
const SHOWN: &str = "shell.setup_wizard_enabled";
const WIDE: f64 = 1120.;
const HIGH: f64 = 740.;
const BUTTON: f64 = 36.;
/// The circle with the number of a step.
const STEP: f64 = 26.;
const STEPS: [&str; 4] = ["Style", "Windows", "Colors", "Ready"];
/// The steps with something to pick, and the last one.
const COLORS: usize = 2;
const LAST: usize = STEPS.len() - 1;
/// What no style touches.
pub const KEPT: &str = "Key binds, window rules, scratchpads, monitors, pinned apps, wallpapers, saved bars and what your widgets do.";
const CHIP: f64 = 34.;
/// The chip of Rougarou's own colors.
const FIRST: f64 = 48.;
const CAPTION: f64 = 52.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Step(usize),
    Style(usize),
    /// Opens the list of layouts, or closes it.
    Layouts,
    Layout(usize),
    Colors(usize),
    Never,
    /// What was asked so far when it was drawn. Clicks that came before the next question do not answer it.
    Use(u8),
    Close,
}

pub struct Desk {
    /// None is the desktop there is.
    pub style: Option<&'static styles::Style>,
    /// As they would be with it.
    pub settings: Box<Settings>,
    /// The same for the compositor.
    windows: toml::Table,
    /// The layout it comes with.
    comes: &'static Tiling,
    pub on: bool,
    /// The desktop as painted, until something about it changes.
    art: RefCell<Option<draw::Icon>>,
}

impl Desk {
    fn layout(&self) -> &'static Tiling {
        Tiling::of(&self.windows)
    }

    /// The layout that was picked in place of its own.
    fn picked(&self) -> Option<&'static str> {
        Some(self.layout().id).filter(|id| *id != self.comes.id)
    }

    fn start_in(&mut self, layout: &str) {
        if let Some(section) = self.windows.get_mut("layout").and_then(toml::Value::as_table_mut) {
            section.insert("default".into(), layout.into());
        }
        self.repaint();
    }

    /// Draws a small one, and keeps the picture.
    pub fn draw(&self, v: &View, rect @ [_, _, w, h]: Rect, round: draw::Radii, wall: &Path, pictures: &pictures::Pictures, live: &bar::Bar) {
        let (c, mut art) = (v.c, self.art.borrow_mut());
        // The scale of the screen may only be known after the first time.
        let sized = |art: &draw::Icon| art.size() == ((w * c.scale).ceil() as i32, (h * c.scale).ceil() as i32);
        if w >= 1. && h >= 1. && !art.as_ref().is_some_and(sized) {
            *art = picker::paint(v, [w, h], |v, rect| {
                picker::desk(v, rect, &self.settings, wall, Some(&self.windows), pictures, live)
            });
        }
        if let Some(art) = &*art {
            c.clip(rect, round, || c.glide(art, rect));
        }
    }

    pub fn repaint(&self) {
        self.art.take();
    }
}

/// A way to arrange windows, in words.
struct Tiling {
    id: &'static str,
    name: &'static str,
    short: &'static str,
    about: &'static str,
    tip: &'static str,
    /// What happens with one, two and three windows.
    grows: [&'static str; 3],
}

const TILINGS: [Tiling; 5] = [
    Tiling {
        id: "scrolling",
        name: "Scrolling",
        short: "Side by side on a strip that scrolls",
        about: "Windows stand side by side on a strip that is wider than your screen. A new one opens to the right of the one you are in, and nothing gets squeezed to make room. Go left or right and the strip moves along.",
        tip: "Good on wide screens, and when you keep many windows open.",
        grows: ["One window", "The next opens to its right", "One more, and the strip moves on"],
    },
    Tiling {
        id: "master_stack",
        name: "Master and stack",
        short: "One main window, the others stacked beside it",
        about: "Your main window, the master, gets the big side. All others share the other side in a stack. Windows never overlap, and you never have to place or resize one by hand: open something and it has its spot.",
        tip: "Good for one main task with helpers, such as an editor with terminals. This is the classic layout of dwm.",
        grows: ["One window", "The second starts the stack", "More windows share the stack"],
    },
    Tiling {
        id: "dwindle",
        name: "Dwindle",
        short: "Each new window splits the space that is left",
        about: "Every new window takes half of the space that is left, first beside and then below, so they spiral towards a corner. Nothing overlaps, and the first windows stay the biggest.",
        tip: "Good for two to four windows at a time. If you know Hyprland or bspwm, you will feel at home.",
        grows: ["One window", "The second takes half", "The third takes half of that"],
    },
    Tiling {
        id: "monocle",
        name: "Monocle",
        short: "One window at a time",
        about: "Each window takes the whole screen, and the others wait behind it. Switch between them with a key or the taskbar.",
        tip: "Good on small screens, and when you want no distractions.",
        grows: ["One window", "The next covers it", "You see one at a time"],
    },
    Tiling {
        id: "floating",
        name: "Floating",
        short: "Windows overlap and stay where you put them",
        about: "Windows lie on top of each other like paper on a desk. Drag them where you want, and resize them at their edges. Drag one to a side of the screen for half of it, to a corner for a quarter, or to the top for all of it.",
        tip: "Good if you use the mouse most of the time. It is how Windows, macOS and KDE work.",
        grows: ["One window", "The next can lie on top", "Put them where you like"],
    },
];

impl Tiling {
    fn of(windows: &toml::Table) -> &'static Self {
        let name = windows.get("layout").and_then(|l| l.get("default")?.as_str());
        TILINGS.iter().find(|t| Some(t.id) == name).unwrap_or(&TILINGS[0])
    }

    /// Where its first windows are on a screen, as shares of it. The newest comes last, on top.
    fn tiles(&self, count: usize) -> Vec<Rect> {
        let all = [0., 0., 1., 1.];
        match (self.id, count) {
            ("floating", _) => [[0.08, 0.1, 0.5, 0.56], [0.28, 0.24, 0.5, 0.56], [0.46, 0.36, 0.46, 0.54]][..count].to_vec(),
            (_, 1) => vec![all],
            ("monocle", _) => vec![all; count],
            ("scrolling", 2) => vec![[0., 0., 0.5, 1.], [0.5, 0., 0.5, 1.]],
            ("scrolling", _) => vec![[-0.5, 0., 0.5, 1.], [0., 0., 0.5, 1.], [0.5, 0., 0.5, 1.]],
            ("master_stack", 2) => vec![[0., 0., 0.6, 1.], [0.6, 0., 0.4, 1.]],
            ("master_stack", _) => vec![[0., 0., 0.6, 1.], [0.6, 0., 0.4, 0.5], [0.6, 0.5, 0.4, 0.5]],
            (_, 2) => vec![[0., 0., 0.5, 1.], [0.5, 0., 0.5, 1.]],
            _ => vec![[0., 0., 0.5, 1.], [0.5, 0., 0.5, 0.5], [0.5, 0.5, 0.5, 0.5]],
        }
    }

    /// What its first keys are for.
    fn keys(&self) -> Vec<(&'static str, &'static str)> {
        let own: &[_] = match self.id {
            "floating" => &[("swap-left", "Snap a window to the left half")],
            "monocle" => &[("focus-left", "Go to the window before")],
            "scrolling" => &[
                ("focus-left", "Go to the window on the left"),
                ("swap-left", "Move a window to the left"),
                ("cycle-column-width", "Make a window wider or narrower"),
            ],
            "master_stack" => &[
                ("focus-left", "Go to the window on the left"),
                ("swap-left", "Trade places with the window on the left"),
                ("increase-master-count", "Add another main window"),
            ],
            _ => &[
                ("focus-left", "Go to the window on the left"),
                ("swap-left", "Trade places with the window on the left"),
            ],
        };
        let mut all = vec![("terminal", "Open a terminal"), ("launcher", "Find and open an app")];
        all.extend(own);
        if self.id != "floating" {
            all.push(("toggle-floating", "Let a window float, or put it back"));
        }
        all.extend([
            ("toggle-maximize", "Maximize a window, or put it back"),
            ("close-window", "Close a window"),
            ("cycle-layout", "Try the next layout"),
        ]);
        all
    }
}

/// The first key of everything that has one.
fn keys() -> HashMap<String, String> {
    let Ok(editor) = crate::config::shortcuts::Editor::open() else {
        return HashMap::new();
    };
    let terminal = editor.commands.iter().find(|(_, command)| {
        let name = command.first().and_then(|c| Path::new(c).file_name()?.to_str());
        ["alacritty", "foot", "ghostty", "kitty", "konsole", "wezterm"].map(Some).contains(&name)
    });
    let rows = editor.rows.iter().filter_map(|row| Some((row.id.clone(), row.keys.first()?)));
    rows.chain(terminal.map(|(key, _)| ("terminal".into(), key)))
        .map(|(id, key)| (id, preferences::key_label(key)))
        .collect()
}

struct Scheme {
    name: String,
    colors: Colors,
    /// The picture they may come from.
    lead: PathBuf,
    /// Missing while it is still being taken from the picture.
    palette: Option<Value>,
}

#[derive(Default)]
pub struct Page {
    step: usize,
    /// The styles.
    desks: Vec<Desk>,
    /// The desktop there is.
    mine: Option<Desk>,
    keys: HashMap<String, String>,
    /// Whether the list of layouts is open.
    listed: bool,
    schemes: Vec<Scheme>,
    wall: PathBuf,
    output: String,
    /// What the screen itself is drawn with, in the colors picked.
    look: Option<Box<Settings>>,
    /// The colors there are now.
    now: Colors,
    /// None keeps the desktop there is, which may be like none of them.
    style: Option<usize>,
    scheme: usize,
    never: bool,
    /// The tick as it was found.
    before: bool,
    applied: bool,
    /// How often it was asked about what would be lost.
    asked: u8,
    /// The same and the step as last drawn, for keys pressed before the next question shows.
    seen: Cell<(usize, u8)>,
    /// How many colors are beside each other.
    columns: Cell<usize>,
    /// Nothing was ever set, so there is nothing to lose.
    fresh: bool,
    scroll: Cell<f64>,
    limit: Cell<f64>,
    /// The colors picked have to come into view.
    reveal: Cell<bool>,
}

/// What was said about showing it at login, if anything.
fn wanted() -> Option<bool> {
    let user = settings::read_values(None).ok()?;
    crate::config::editor::get(&user, SHOWN)?.as_bool()
}

/// Whether to show it at login: as long as nothing was ever set, or until it is ticked off.
pub fn due() -> bool {
    wanted().unwrap_or_else(settings::untouched)
}

/// Rougarou's own first, then those in use if they are not among the bundled ones, then these.
fn schemes(settings: &Settings) -> Vec<Scheme> {
    let now = &settings.theme.colors();
    let bundled = settings::palettes(false);
    let bundled = bundled.iter().map(|name| (name.clone(), Colors::new("builtin", name)));
    let mut all = vec![("Rougarou".to_string(), Colors::first())];
    all.extend(bundled);
    if !all.iter().any(|(_, colors)| colors == now) {
        all.insert(1, (now.title(), now.clone()));
    }
    all.into_iter()
        .map(|(name, colors)| {
            let lead = settings.lead(&colors.lead);
            Scheme { palette: colors.palette(Some(&lead)), name, colors, lead }
        })
        .collect()
}

/// What was set for the compositor.
fn compositor() -> toml::Value {
    let editor = crate::config::editor::Editor::open();
    editor.map_or_else(|_| toml::Table::new().into(), |editor| editor.document)
}

fn desks(user: &toml::Value, windows: &toml::Value, now: &Settings) -> Vec<Desk> {
    styles::all()
        .iter()
        .filter_map(|style| {
            let mut values = user.clone();
            for (path, value) in style.changes(user, windows, &now.bar_id) {
                crate::config::editor::put(&mut values, &path, value).ok()?;
            }
            let mut settings = Settings::from_values(&values)
                .inspect_err(|err| tracing::warn!(%err, style.id, "this style can't be used"))
                .ok()?;
            settings.light = now.light;
            Some(Desk {
                style: Some(style),
                settings: Box::new(settings),
                windows: style.windows.clone(),
                comes: Tiling::of(&style.windows),
                on: style.worn(user, windows, &now.bar_id),
                art: Default::default(),
            })
        })
        .collect()
}

/// The styles in the colors they come with, for Settings.
pub fn offered(now: &Settings) -> Vec<Desk> {
    let Ok(user) = settings::read_values(None) else {
        return vec![];
    };
    let mut desks = desks(&user, &compositor(), now);
    for desk in &mut desks {
        let colors = desk.settings.theme.colors();
        desk.settings.palette = colors.palette(Some(&now.lead(&colors.lead))).or_else(|| now.palette.clone());
    }
    desks
}

impl Page {
    pub fn repaint(&mut self) {
        for desk in self.desks.iter().chain(&self.mine) {
            desk.repaint();
        }
    }

    /// The desktop that was picked.
    fn desk(&self) -> Option<&Desk> {
        self.style.and_then(|i| self.desks.get(i)).or(self.mine.as_ref())
    }

    fn lay_out(&mut self, layout: usize) {
        (self.asked, self.listed) = (0, false);
        self.scroll.set(0.);
        let desk = self.style.and_then(|i| self.desks.get_mut(i)).or(self.mine.as_mut());
        if let Some((desk, layout)) = desk.zip(TILINGS.get(layout)) {
            desk.start_in(layout.id);
        }
    }

    fn go(&mut self, step: usize) {
        (self.step, self.asked, self.listed) = (step.min(LAST), 0, false);
        self.scroll.set(0.);
        self.reveal.set(true);
    }

    /// Everything shows the colors picked. Until they are there, those of now stay.
    fn recolor(&mut self, now: &Settings) {
        let palette = self.schemes.get(self.scheme).and_then(|s| s.palette.clone());
        let palette = palette.or_else(|| now.palette.clone());
        for desk in self.desks.iter_mut().chain(&mut self.mine) {
            (desk.settings.palette, desk.settings.light) = (palette.clone(), now.light);
        }
        let mut look = Box::new(now.clone());
        look.palette = palette;
        self.look = Some(look);
        self.repaint();
    }

    fn pick(&mut self, style: Option<usize>, scheme: usize, now: &Settings) {
        self.asked = 0;
        self.style = style.filter(|i| *i < self.desks.len());
        let scheme = scheme.min(self.schemes.len().saturating_sub(1));
        if scheme != self.scheme {
            self.scheme = scheme;
            self.reveal.set(true);
            self.recolor(now);
        }
    }

    /// The style to change to, unless it is the one there is.
    fn other(&self) -> Option<&'static styles::Style> {
        let desk = self.desks.get(self.style?)?;
        desk.style.filter(|_| !desk.on)
    }

    /// Whether the desktop already is what was picked.
    fn same(&self) -> bool {
        self.other().is_none() && self.colored() && self.desk().is_none_or(|d| d.picked().is_none())
    }

    /// Whether the colors picked are those there are.
    fn colored(&self) -> bool {
        self.schemes.get(self.scheme).is_none_or(|s| s.colors == self.now)
    }

    /// Goes on to the next question. True once there is none left: another style takes two, if anything was set before.
    fn sure(&mut self) -> bool {
        let asks = if self.fresh || self.other().is_none() { 0 } else { 2 };
        let sure = self.asked >= asks;
        self.asked += u8::from(!sure);
        sure
    }

    pub fn draw(&self, v: &mut View, room: (f64, f64), opened: f64, pictures: &pictures::Pictures, live: &bar::Bar) {
        let Some(look) = self.look.as_deref() else {
            return;
        };
        self.seen.set((self.step, self.asked));
        let c = v.c;
        let v = &mut View { c, settings: look, pointer: v.pointer, hits: &mut *v.hits };
        let role = |name| look.role(name);
        c.fill([0., 0., room.0, room.1], [0.; 4], style::alpha(role("shadow"), 0.55 * opened));

        let wide = (room.0 - 2. * SPACE_LG).min(WIDE);
        let high = (room.1 - 2. * SPACE_SM).min(HIGH);
        let pad = if wide < 900. || high < 600. { SPACE_LG } else { 28. };
        let (left, top) = (((room.0 - wide) / 2.).round(), ((room.1 - high) / 2.).round());
        c.transition(opened, || {
            c.scaled(room.0 / 2., room.1 / 2., 0.97 + 0.03 * opened, || {
                let (panel, round) = ([left, top, wide, high], [look.radius(18.); 4]);
                c.shadow(panel, round, 32., (0., 10.), style::alpha(role("shadow"), 0.5));
                c.fill(panel, round, role("surface"));
                let glow = style::mix(role("surface"), role("primary"), 0.14);
                c.gradient([left, top, wide, high.min(220.)], round, true, &[(0., glow), (1., role("surface"))]);
                c.border(panel, round, 1., role("outline"));

                let (x, w) = (left + pad, wide - 2. * pad);
                let y = self.head(v, [x, top + pad, w], high >= 440.);
                let foot = top + high - pad - BUTTON;
                self.foot(v, [x, foot, w]);
                let body = [x, y, w, foot - SPACE_MD - y];
                self.body(v, body, pictures, live);
            })
        });
    }

    /// What the step is about, and where it is among the others. Returns where it ends.
    fn head(&self, v: &mut View, [x, y, w]: [f64; 3], roomy: bool) -> f64 {
        let role = |name| v.settings.role(name);
        let (title, text) = match self.step {
            0 => ("Welcome to Rougarou", "Four short steps to a desktop that fits you. Start with a style that sounds like you: click one, or use ← and →."),
            1 => ("Your windows", "This is what happens when you open some, and the keys to get around. Use the list, or ← and →, for another layout."),
            COLORS => ("Pick your colors", "Everything here shows them right away. Click some, or use the arrow keys."),
            _ => ("Ready when you are", "Nothing has changed yet. Have a last look, then press the button."),
        };
        // The steps, with their names if there is room.
        let named = w >= 900.;
        let bold = |text: &str| v.c.line(v.font(FONT_CAPTION, 700), text, None);
        let names = STEPS.map(|name| if named { bold(name).w + SPACE_SM } else { 0. });
        let join = if named { 28. } else { SPACE_SM };
        let mut at = x + w - names.iter().sum::<f64>() - STEPS.len() as f64 * STEP - LAST as f64 * join;
        let (room, middle) = (at - SPACE_MD - x, y + 18.);
        for (i, name) in STEPS.into_iter().enumerate() {
            let (now, done) = (i == self.step, i < self.step);
            let rect = [at, middle - STEP / 2., STEP + names[i], STEP];
            let disc = [at, middle - STEP / 2., STEP, STEP];
            let fill = match () {
                _ if now => role("primary"),
                _ if done => style::alpha(role("primary"), 0.22),
                _ => role("surface_variant"),
            };
            v.c.fill(disc, [STEP / 2.; 4], fill);
            if v.over(rect) || !now && !done {
                v.c.border(disc, [STEP / 2.; 4], 1., role(if v.over(rect) { "primary" } else { "outline" }));
            }
            if done {
                v.c.glyph(style::glyph("check"), 14., at + STEP / 2., middle, role("primary"));
            } else {
                let ink = role(if now { "on_primary" } else { "on_surface_variant" });
                let number = v.c.line(v.font(FONT_CAPTION, 700), &(i + 1).to_string(), None);
                v.c.write(&number, at + (STEP - number.w) / 2., middle - number.h / 2., ink);
            }
            if named {
                let ink = role(if now { "on_surface" } else { "on_surface_variant" });
                v.text(name, (FONT_CAPTION, 700), at + STEP + SPACE_SM, middle, names[i], ink);
            }
            v.hits.push(bar::hit(rect, ui::Action::Welcome(Act::Step(i))));
            at += rect[2];
            if i < LAST && named {
                let line = if done { "primary" } else { "outline" };
                v.c.fill([at + SPACE_SM, middle - 0.5, join - 2. * SPACE_SM, 1.], [0.; 4], role(line));
            }
            at += join;
        }
        v.c.glyph(style::glyph("paw"), 30., x + 16., middle, role("primary"));
        v.text(title, (26., 700), x + 44., middle, room - 44., role("on_surface"));
        let y = y + 36.;
        if !roomy {
            return y + SPACE_SM;
        }
        let text = v.c.block(v.font(FONT_BODY, 400), text, w, 2);
        v.c.write(&text, x, y + SPACE_XS, role("on_surface_variant"));
        y + SPACE_XS + text.h + SPACE_LG
    }

    /// The step itself, which scrolls where there is no room for it. The last two keep the desktop in view beside it.
    fn body(&self, v: &mut View, [x, y, w, h]: Rect, pictures: &pictures::Pictures, live: &bar::Bar) {
        let label = v.height(FONT_TITLE) + SPACE_SM;
        let (view, area) = match () {
            _ if self.step == 0 => (None, [x, y, w, h]),
            _ if self.step < COLORS => (None, [x, y + BUTTON + SPACE_MD, w, h - BUTTON - SPACE_MD]),
            _ if w >= 760. => {
                let wide = (0.5 * w).floor();
                let high = (wide / 1.6).min(h - label).max(0.).floor();
                let from = x + wide + 24.;
                (Some([x, y, wide, high]), [from, y, x + w - from, h])
            }
            _ if h >= 520. => {
                let high = (w / 1.6).min(0.42 * h).floor();
                let from = y + high + label + SPACE_MD;
                (Some([x, y, w, high]), [x, from, w, y + h - from])
            }
            _ => (None, [x, y, w, h]),
        };
        if let Some((rect @ [x, y, w, h], desk)) = view.zip(self.desk()) {
            let round = [v.settings.radius(12.); 4];
            desk.draw(v, rect, round, &self.wall, pictures, live);
            v.c.border(rect, round, 1., v.settings.role("outline"));
            let name = desk.style.map_or("Your desktop", |s| &s.name);
            let colors = self.schemes.get(self.scheme).map_or("", |s| &s.name);
            let text = v.c.line(v.font(FONT_BODY, 500), &format!("{name} with {colors} colors"), Some(w));
            v.c.write(&text, x + (w - text.w) / 2., y + h + SPACE_SM, v.settings.role("on_surface_variant"));
        }
        let step = |v: &mut View, x, y, w| match self.step {
            0 => self.styles(v, [x, y, w], pictures, live),
            1 => self.windows(v, [x, y, w]),
            COLORS => self.colors(v, [x, y, w], area[3]),
            _ => self.ready(v, [x, y, w]),
        };
        let reveal = self.reveal.get();
        let mut full = v.measure(|v| step(v, area[0], area[1], area[2])) - area[1];
        let overflows = full > area[3];
        if overflows {
            // The scrollbar takes some of the width, which can take a column of colors.
            self.reveal.set(reveal);
            full = v.measure(|v| step(v, area[0], area[1], area[2] - 6. - SPACE_SM)) - area[1];
        }
        self.scroll.set(self.scroll.get().clamp(0., (full - area[3]).max(0.)));
        self.limit.set(v.scroll(area, self.scroll.get(), overflows, step));
        if self.step == 1 {
            self.layouts(v, [x, y, w, h]);
        }
    }

    /// The layout to start in, with the list of all of them over the step while it is open.
    fn layouts(&self, v: &mut View, [x, y, w, h]: Rect) {
        let Some(desk) = self.desk() else {
            return;
        };
        let (now, middle) = (desk.layout(), y + BUTTON / 2.);
        let title = v.text("Default layout", (FONT_BODY, 700), x, middle, w, v.settings.role("on_surface"));
        let wide = (w - title - SPACE_MD).min(340.);
        let rect = [x + title + SPACE_MD, y, wide, BUTTON];
        let note = desk.style.map_or("yours now".into(), |s| format!("{} default", s.name));
        let label = |t: &Tiling| if t.id == desk.comes.id { format!("{} ({note})", t.name) } else { t.name.into() };
        v.select(rect, &label(now), (FONT_BODY, SPACE_MD), ui::Action::Welcome(Act::Layouts));
        if !self.listed {
            return;
        }
        let (c, settings) = (v.c, v.settings);
        let row = ((h - BUTTON - SPACE_XS) / TILINGS.len() as f64 - 2.).clamp(20., 34.).floor();
        let list = [rect[0], y + BUTTON + SPACE_XS, wide, row * TILINGS.len() as f64 + 2. * SPACE_XS];
        let round = [settings.radius(8.); 4];
        c.shadow(list, round, 18., (0., 6.), style::alpha(settings.role("shadow"), 0.5));
        c.fill(list, round, settings.role("surface"));
        c.border(list, round, 1., settings.role("outline"));
        // What is below it can't be clicked.
        v.hits.retain(|hit| {
            let [x, y, w, h] = hit.rect();
            x + w <= list[0] || list[0] + list[2] <= x || y + h <= list[1] || list[1] + list[3] <= y
        });
        for (i, tiling) in TILINGS.iter().enumerate() {
            let at = [list[0] + SPACE_XS, list[1] + SPACE_XS + i as f64 * row, wide - 2. * SPACE_XS, row];
            let (ink, _) = v.pick(at, tiling.id == now.id, v.over(at));
            v.text(&label(tiling), (FONT_BODY, 500), at[0] + SPACE_MD, at[1] + row / 2., at[2] - 2. * SPACE_MD, ink);
            v.hits.push(bar::hit(at, ui::Action::Welcome(Act::Layout(i))));
        }
    }

    fn note(v: &View, text: &str, size: f64, [x, y, w]: [f64; 3], role: &str) -> f64 {
        let block = v.c.block(v.font(size, 400), text, w, 20);
        v.c.write(&block, x, y, v.settings.role(role));
        y + block.h
    }

    /// A glyph, and what there is to say about it. Returns where it ends.
    fn fact(v: &View, glyph: &str, title: &str, text: &str, [x, y, w]: [f64; 3]) -> f64 {
        const SIDE: f64 = 34.;
        v.badge([x, y, SIDE], glyph, v.settings.role("primary"), false);
        let (x, w, high) = (x + SIDE + SPACE_MD, w - SIDE - SPACE_MD, v.height(FONT_BODY));
        v.text(title, (FONT_BODY, 700), x, y + high / 2., w, v.settings.role("on_surface"));
        Self::note(v, text, FONT_CAPTION, [x, y + high, w], "on_surface_variant").max(y + SIDE)
    }

    fn styles(&self, v: &mut View, [x, y, w]: [f64; 3], pictures: &pictures::Pictures, live: &bar::Bar) -> f64 {
        let count = self.desks.len().max(1) as f64;
        let card = (w - (count - 1.) * SPACE_MD) / count;
        let picture = (card / 1.6).floor();
        for (i, desk) in self.desks.iter().enumerate() {
            let at = [x + i as f64 * (card + SPACE_MD), y, card, picture + CAPTION];
            self.card(v, i, desk, at, picture, pictures, live);
        }
        let y = y + picture + CAPTION + SPACE_LG;
        let (c, settings) = (v.c, v.settings);
        v.behind(
            |v| self.about(v, [x + SPACE_LG, y + SPACE_LG, w - 2. * SPACE_LG]) + SPACE_LG,
            |end| view::card(c, settings, [x, y, w, end - y], 12., 0.6),
        )
    }

    /// The thinking behind the style that is picked, and what it comes with.
    fn about(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        let Some(desk) = self.desk() else {
            return y;
        };
        let (name, idea) = desk.style.map_or(
            ("Your own desktop", "No style is picked, so your bar, dock, windows and effects stay as they are. Click a style to read what it is about, or go on to only change your colors."),
            |s| (&*s.name, &*s.idea),
        );
        let two = w >= 720.;
        let half = if two { ((w - 32.) / 2.).floor() } else { w };
        let high = v.height(FONT_HEADER);
        v.text(name, (FONT_HEADER, 700), x, y + high / 2., half, v.settings.role("on_surface"));
        let mut left = Self::note(v, idea, FONT_BODY, [x, y + high + SPACE_SM, half], "on_surface");
        if let Some(style) = desk.style {
            let text = v.c.block(v.font(FONT_BODY, 700), &format!("For you if {}", style.fits), half, 4);
            v.c.write(&text, x, left + SPACE_MD, v.settings.role("primary"));
            left += SPACE_MD + text.h;
        }
        let (x, mut at) = if two { (x + half + 32., y) } else { (x, left + SPACE_LG) };
        let tiling = desk.layout();
        at = Self::fact(v, "layout-dashboard", &format!("Windows: {}", tiling.name), tiling.short, [x, at, half]);
        let parts = [("layout-navbar", "Bar"), ("layout-bottombar", "Dock"), ("player-play", "Motion")];
        for ((glyph, title), text) in parts.into_iter().zip(desk.style.iter().flat_map(|s| &s.facts)) {
            at = Self::fact(v, glyph, title, text, [x, at + SPACE_MD, half]);
        }
        at.max(left)
    }

    /// How the layout of the desktop arranges windows, and the keys for it.
    fn windows(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        let Some(tiling) = self.desk().map(Desk::layout) else {
            return y;
        };
        let each = ((w - 2. * SPACE_LG) / 3.).floor();
        let (tall, high) = ((0.56 * each).floor(), v.c.block(v.font(FONT_CAPTION, 500), "H\nH", each, 2).h);
        for (i, text) in tiling.grows.into_iter().enumerate() {
            let x = x + i as f64 * (each + SPACE_LG);
            Self::screen(v, [x, y, each, tall], &tiling.tiles(i + 1));
            let text = v.c.block(v.font(FONT_CAPTION, 500), text, each, 2);
            v.c.centred(&text, x, y + tall + SPACE_SM, each, v.settings.role("on_surface_variant"));
        }
        // One line is enough for the captions where they are wide.
        let y = y + tall + SPACE_SM + if each > 220. { v.height(FONT_CAPTION) } else { high } + SPACE_LG;
        let two = w >= 720.;
        let half = if two { ((w - 32.) / 2.).floor() } else { w };
        let size = v.height(FONT_HEADER);
        v.text(tiling.name, (FONT_HEADER, 700), x, y + size / 2., half, v.settings.role("on_surface"));
        let mut left = Self::note(v, tiling.about, FONT_BODY, [x, y + size + SPACE_SM, half], "on_surface");
        left = Self::note(v, tiling.tip, FONT_BODY, [x, left + SPACE_MD, half], "primary");
        let more = "Every workspace starts in this layout, and each can have another: switch with the Rougarou Layout widget on the bar. To change the default later, go to Settings → Windows & Workspaces.";
        left = Self::note(v, more, FONT_CAPTION, [x, left + SPACE_MD, half], "on_surface_variant");
        let (x, at) = if two { (x + half + 32., y) } else { (x, left + SPACE_LG) };
        self.keys(v, &tiling.keys(), [x, at, half]).max(left)
    }

    /// A screen with windows on it, numbered as they came. The newest is the one in use.
    fn screen(v: &View, rect @ [x, y, w, h]: Rect, tiles: &[Rect]) {
        const GAP: f64 = 5.;
        let (c, role) = (v.c, |name| v.settings.role(name));
        let round = [v.settings.radius(10.); 4];
        c.fill(rect, round, role("surface_variant"));
        c.clip(rect, round, || {
            for (i, tile) in tiles.iter().enumerate() {
                let (on, corner) = (i + 1 == tiles.len(), [v.settings.radius(6.); 4]);
                let (w, h) = (w - GAP, h - GAP);
                let at = [x + GAP + tile[0] * w, y + GAP + tile[1] * h, tile[2] * w - GAP, tile[3] * h - GAP];
                c.fill(at, corner, style::mix(role("surface"), role("primary"), if on { 0.3 } else { 0.08 }));
                c.border(at, corner, if on { 2. } else { 1. }, role(if on { "primary" } else { "outline" }));
                let number = c.line(v.font(FONT_HEADER, 700), &(i + 1).to_string(), None);
                let ink = role(if on { "on_surface" } else { "on_surface_variant" });
                // Where windows lie on top of each other, that corner stays in view.
                c.write(&number, at[0] + 10., at[1] + 6., ink);
            }
        });
        c.border(rect, round, 1., role("outline"));
    }

    /// Keys and what they do. Those that are not set are left out.
    fn keys(&self, v: &mut View, all: &[(&str, &str)], [x, mut y, w]: [f64; 3]) -> f64 {
        let role = |name| v.settings.role(name);
        let all: Vec<_> = all
            .iter()
            .filter_map(|(id, text)| Some((v.c.line(v.font(FONT_CAPTION, 700), self.keys.get(*id)?, Some(0.5 * w)), text)))
            .collect();
        if all.is_empty() {
            return y;
        }
        let wide = all.iter().map(|(key, _)| key.w).fold(0., f64::max) + 2. * SPACE_SM;
        for (key, text) in all {
            let cap = [x, y, key.w + 2. * SPACE_SM, key.h + 2. * SPACE_XS];
            let round = [v.settings.radius(6.); 4];
            v.c.fill(cap, round, role("surface_variant"));
            v.c.border(cap, round, 1., role("outline"));
            v.c.write(&key, x + SPACE_SM, y + SPACE_XS, role("on_surface"));
            let from = x + wide + SPACE_MD;
            v.text(text, (FONT_BODY, 400), from, y + cap[3] / 2., x + w - from, role("on_surface"));
            y += cap[3] + SPACE_SM;
        }
        y - SPACE_SM
    }

    fn colors(&self, v: &mut View, [x, y, w]: [f64; 3], high: f64) -> f64 {
        let columns = ((w + SPACE_SM) / (150. + SPACE_SM)).floor().max(2.) as usize;
        self.columns.set(columns);
        let (line, top) = (CHIP + SPACE_SM, FIRST + SPACE_SM);
        let each = (w - (columns - 1) as f64 * SPACE_SM) / columns as f64;
        for (i, scheme) in self.schemes.iter().enumerate() {
            let at = match i.checked_sub(1) {
                None => [0., 0., w, FIRST],
                Some(i) => [(i % columns) as f64 * (each + SPACE_SM), top + (i / columns) as f64 * line, each, CHIP],
            };
            // Before it is drawn, when only its size is asked for.
            if i == self.scheme && self.reveal.take() {
                let least = (at[1] + at[3] - high).max(0.);
                self.scroll.set(self.scroll.get().clamp(least, at[1].max(least)));
            }
            self.chip(v, i, scheme, [x + at[0], y + at[1], at[2], at[3]]);
        }
        y + top + self.schemes.len().saturating_sub(1).div_ceil(columns) as f64 * line - SPACE_SM
    }

    /// All that was picked, and where to find it later.
    fn ready(&self, v: &mut View, [x, mut y, w]: [f64; 3]) -> f64 {
        let Some(desk) = self.desk() else {
            return y;
        };
        let (tiling, colors) = (desk.layout(), self.schemes.get(self.scheme).map_or("", |s| &s.name));
        let style = desk.style.map_or("Your own desktop", |s| &s.name);
        let about = desk.style.map_or("Your bar, dock and effects stay as they are.", |s| &s.about);
        for (glyph, title, text, to) in [
            ("wand", style, about, Some(0)),
            ("layout-dashboard", tiling.name, tiling.short, Some(1)),
            ("palette", colors, "For the bar, menus, windows and the apps that follow them.", Some(COLORS)),
        ] {
            let wide = if to.is_some() { v.wide("", "Change") + SPACE_MD } else { 0. };
            let end = Self::fact(v, glyph, title, text, [x, y, w - wide]);
            if let Some(to) = to {
                let rect = [x + w - wide + SPACE_MD, y, wide - SPACE_MD, 32.];
                v.wide_button(rect, "", "Change", Variant::Default, ui::Action::Welcome(Act::Step(to)));
            }
            y = end + SPACE_LG;
        }
        let (c, settings) = (v.c, v.settings);
        v.behind(
            |v| {
                let (x, w, mut y) = (x + SPACE_LG, w - 2. * SPACE_LG, y + SPACE_MD);
                if !self.fresh && self.other().is_some() {
                    v.text("This stays as it is", (FONT_BODY, 700), x, y + v.height(FONT_BODY) / 2., w, v.settings.role("on_surface"));
                    y = Self::note(v, KEPT, FONT_CAPTION, [x, y + v.height(FONT_BODY) + SPACE_XS, w], "on_surface_variant") + SPACE_MD;
                }
                v.text("Good to know", (FONT_BODY, 700), x, y + v.height(FONT_BODY) / 2., w, v.settings.role("on_surface"));
                let text = "Change your mind any time: Settings → Danger Zone has these styles, and opens this walkthrough again.";
                y = Self::note(v, text, FONT_CAPTION, [x, y + v.height(FONT_BODY) + SPACE_XS, w], "on_surface_variant") + SPACE_MD;
                self.keys(v, &[("launcher", "Find and open an app"), ("settings-toggle", "Open Settings")], [x, y, w]) + SPACE_MD
            },
            |end| view::card(c, settings, [x, y, w, end - y], 12., 0.6),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn card(
        &self,
        v: &mut View,
        i: usize,
        desk: &Desk,
        rect @ [x, y, w, _]: Rect,
        picture: f64,
        pictures: &pictures::Pictures,
        live: &bar::Bar,
    ) {
        let (c, role) = (v.c, |name| v.settings.role(name));
        let (chosen, hot) = (Some(i) == self.style, v.over(rect));
        let round = v.settings.radius(12.);
        let tint = if chosen { 0.16 } else if hot { 0.08 } else { 0. };
        c.fill(rect, [round; 4], style::mix(role("surface_variant"), role("primary"), tint));
        desk.draw(v, [x, y, w, picture], [round, round, 0., 0.], &self.wall, pictures, live);
        let ring = if chosen { (2., "primary") } else { (1., "outline") };
        c.border(rect, [round; 4], ring.0, role(ring.1));
        if chosen {
            c.fill([x + w - 30., y + 8., 22., 22.], [11.; 4], role("primary"));
            c.glyph(style::glyph("check"), 14., x + w - 19., y + 19., role("on_primary"));
        }
        let Some(style) = desk.style else {
            return;
        };
        let (from, room) = (x + SPACE_MD, w - 2. * SPACE_MD);
        let middle = y + picture + CAPTION / 2.;
        v.text(&style.name, (FONT_BODY, 700), from, middle - 9., room, role("on_surface"));
        let short = if desk.on { "In use now" } else { style.about.split(". ").next().unwrap_or_default() };
        v.text(short, (FONT_CAPTION, 400), from, middle + 10., room, role("on_surface_variant"));
        v.hits.push(bar::hit(rect, ui::Action::Welcome(Act::Style(i))));
    }

    /// Colors to pick, drawn in themselves.
    fn chip(&self, v: &mut View, i: usize, scheme: &Scheme, rect @ [x, y, w, h]: Rect) {
        let (c, settings) = (v.c, v.settings);
        let look = scheme.palette.as_ref().map(|p| themes::look(p, settings.light));
        let [surface, _, ink, dots @ .., _] = look.unwrap_or_else(|| {
            ["surface", "surface_variant", "on_surface", "primary", "secondary", "tertiary", "error"]
                .map(|name| settings.role(name))
        });
        let (chosen, hot, round) = (i == self.scheme, v.over(rect), [settings.radius(10.); 4]);
        c.fill(rect, round, style::mix(surface, ink, if hot { 0.1 } else { 0. }));
        let ring = if chosen { (2., "primary") } else { (1., "outline") };
        c.border(rect, round, ring.0, settings.role(ring.1));
        // The small ones overlap, to leave room for long names.
        let (size, step, middle) = if i == 0 { (18., 24., y + h / 2.) } else { (10., 6., y + h / 2.) };
        for (n, color) in dots.into_iter().enumerate() {
            let at = [x + SPACE_MD + n as f64 * step, middle - size / 2., size, size];
            c.fill(at, [size / 2.; 4], color);
        }
        let from = x + SPACE_MD + 2. * step + size + SPACE_SM;
        let room = x + w - from - SPACE_XS;
        if i == 0 {
            let name = v.text(&scheme.name, (FONT_TITLE, 700), from, middle, room, ink);
            let note = "Vivid colors from your wallpaper";
            let from = from + name + SPACE_MD;
            v.text(note, (FONT_CAPTION, 400), from, middle, x + w - from - 40., style::alpha(ink, 0.8));
            if chosen {
                c.glyph(style::glyph("check"), 18., x + w - 24., middle, ink);
            }
        } else {
            let weight = if chosen { 700 } else { 500 };
            v.text(&scheme.name, (FONT_CAPTION, weight), from, middle, room, ink);
        }
        v.hits.push(bar::hit(rect, ui::Action::Welcome(Act::Colors(i))));
    }

    fn foot(&self, v: &mut View, [x, y, w]: [f64; 3]) {
        let (settings, middle) = (v.settings, y + BUTTON / 2.);
        let act = ui::Action::Welcome;
        let replace = if w > 700. { "Yes, replace my bar, dock, windows and colors" } else { "Yes, replace it all" };
        let label = match self.other() {
            Some(style) => format!("Use {}", style.name),
            None if self.same() => "Keep my desktop".into(),
            None if self.desk().is_none_or(|d| d.picked().is_none()) => "Use these colors".into(),
            None if self.colored() => "Use this layout".into(),
            None => "Use these changes".into(),
        };
        // The last yes is not where the one before it was: clicks in a hurry end up on the way out.
        let (main, skip) = ((Variant::Primary, Act::Use(self.asked)), (Variant::Ghost, Act::Close));
        let yes = (Variant::Destructive, Act::Use(self.asked));
        let buttons = match self.asked {
            0 => [(&*label, main, 0.), ("Skip", skip, 0.)],
            1 => [(replace, yes, 0.), ("Skip", skip, 0.)],
            _ => [("No, keep mine", (Variant::Outline, Act::Close), v.wide("", replace)), ("Yes, I'm sure", yes, 0.)],
        };
        let mut buttons = buttons.to_vec();
        if self.step < LAST {
            buttons[0] = ("Next", (Variant::Primary, Act::Step(self.step + 1)), 96.);
        }
        if self.step > 0 && self.asked == 0 {
            buttons.insert(1, ("Back", (Variant::Outline, Act::Step(self.step - 1)), 0.));
        }
        let mut end = x + w + SPACE_SM;
        for (label, (variant, run), least) in buttons {
            let wide = v.wide("", label).max(least);
            end -= wide + SPACE_SM;
            v.wide_button([end, y, wide, BUTTON], "", label, variant, act(run));
        }

        let text = if w < 560. { "Don't show this again" } else { "Don't show this again when I log in" };
        let line = v.c.line(v.font(FONT_BODY, 400), text, Some(end - x - 28. - SPACE_MD));
        v.tick(x, middle, self.never);
        v.c.write(&line, x + 28., middle - line.h / 2., settings.role("on_surface"));
        v.hits.push(bar::hit([x, y, 28. + line.w, BUTTON], act(Act::Never)));
    }
}

impl Shell {
    pub fn welcome_open(&mut self, output: &WlOutput) {
        let never = wanted().map_or_else(|| !settings::untouched(), |shown| !shown);
        self.welcome = Page {
            output: output_name(&self.outputs, output),
            never,
            before: never,
            ..Default::default()
        };
        self.welcome_load();
        let p = &mut self.welcome;
        // Full Moon comes last, and is what a new desktop looks like.
        let last = p.desks.len().checked_sub(1).filter(|_| p.fresh);
        p.style = p.desks.iter().position(|d| d.on).or(last);
    }

    /// Reads everything again. What was picked stays.
    pub fn welcome_load(&mut self) {
        let (wall, now) = (self.front_picture(&self.welcome.output), self.settings.theme.colors());
        let user = settings::read_values(None)
            .inspect_err(|err| tracing::warn!(%err, "the styles can't be shown"))
            .unwrap_or_else(|_| toml::Table::new().into());
        let p = &mut self.welcome;
        let picked = p.schemes.get(p.scheme).map_or(&now, |s| &s.colors).clone();
        let started: Vec<_> = p.desks.iter().chain(&p.mine).map(|d| (d.style.map(|s| &s.id), d.picked())).collect();
        let windows = compositor();
        p.desks = desks(&user, &windows, &self.settings);
        let windows = crate::config::editor::effective(&windows).ok();
        p.mine = windows.and_then(|all| all.as_table().cloned()).map(|windows| Desk {
            style: None,
            settings: Box::new(self.settings.clone()),
            comes: Tiling::of(&windows),
            windows,
            on: true,
            art: Default::default(),
        });
        for desk in p.desks.iter_mut().chain(&mut p.mine) {
            let id = desk.style.map(|s| &s.id);
            if let Some((_, Some(layout))) = started.iter().find(|(style, _)| *style == id) {
                desk.start_in(layout);
            }
        }
        p.keys = keys();
        p.schemes = schemes(&self.settings);
        p.scheme = p.schemes.iter().position(|s| s.colors == picked).unwrap_or(0);
        (p.wall, p.now, p.fresh) = (wall, now, settings::untouched());
        // What was said yes to may be something else by now.
        p.asked = 0;
        p.reveal.set(true);
        p.recolor(&self.settings);
    }

    /// Colors from a picture can take a moment.
    pub fn poll_welcome(&mut self) {
        // The pictures can move on by themselves.
        let p = &self.welcome;
        if p.look.is_some()
            && (self.front_picture(&p.output) != p.wall
                || p.schemes.iter().any(|s| s.colors.is_from_picture() && self.settings.lead(&s.colors.lead) != s.lead))
        {
            self.welcome_load();
            self.panel_dirty();
        }
        let p = &mut self.welcome;
        let mut new = false;
        for scheme in p.schemes.iter_mut().filter(|s| s.palette.is_none() && s.colors.is_from_picture()) {
            scheme.palette = scheme.colors.palette(Some(&scheme.lead));
            new |= scheme.palette.is_some();
        }
        // Day and night change it too.
        new |= p.look.as_ref().is_some_and(|look| look.light != self.settings.light);
        if new {
            p.recolor(&self.settings);
            self.panel_dirty();
        }
    }

    pub fn welcome_scroll(&mut self, by: f64) {
        let p = &self.welcome;
        p.scroll.set((p.scroll.get() + by).clamp(0., p.limit.get()));
        self.redraw();
    }

    /// Keeps what was ticked. With a style picked it has to be said, as that alone would keep the screen away.
    pub fn welcome_leave(&mut self) {
        let p = std::mem::take(&mut self.welcome);
        if (p.applied || p.never != p.before)
            && let Err(err) = settings::save(&[(SHOWN, (!p.never).into())])
        {
            self.notify("Welcome screen".into(), err.to_string());
        }
    }

    pub fn welcome_act(&mut self, act: Act) {
        let p = &mut self.welcome;
        match act {
            Act::Step(step) => p.go(step),
            Act::Layouts => p.listed = !p.listed,
            Act::Layout(i) => p.lay_out(i),
            // A second click takes it back.
            Act::Style(i) => p.pick(Some(i).filter(|i| p.style != Some(*i)), p.scheme, &self.settings),
            Act::Colors(i) => p.pick(p.style, i, &self.settings),
            Act::Never => p.never = !p.never,
            Act::Close => return self.close(),
            Act::Use(asked) if asked != p.asked || p.step != LAST => return,
            Act::Use(_) => {
                // The compositor's file may have been written since.
                p.fresh &= settings::untouched();
                if p.same() {
                    return self.close();
                }
                if p.sure() {
                    return self.welcome_use();
                }
            }
        }
        self.redraw();
    }

    fn welcome_use(&mut self) {
        let p = &mut self.welcome;
        let (style, colors) = (p.other(), p.schemes[p.scheme].colors.clone());
        let (layout, colored) = (p.desk().and_then(Desk::picked), p.colored());
        p.applied = true;
        self.close();
        let done = match style {
            Some(style) => self.use_style(&style.id, Some(&colors), layout),
            None => self.adjust(&colors, colored, layout),
        };
        if let Err(err) = done {
            self.notify(style.map_or("Welcome screen", |s| &s.name).into(), err.to_string());
        }
    }

    /// Keeps the desktop there is, in other colors or with another layout to start in.
    fn adjust(&mut self, colors: &Colors, colored: bool, layout: Option<&str>) -> Result<()> {
        let mut changes = if colored { vec![] } else { colors.changes() };
        if let Some(layout) = layout {
            styles::start_in(&mut changes, &crate::config::editor::Editor::open()?.document, layout);
        }
        self.restyle(&changes, None, vec![])
    }

    pub fn welcome_key(&mut self, key: xkb::Keysym) {
        use xkb::Keysym as K;
        let p = &self.welcome;
        let (step, scheme, across) = (p.step, p.scheme, p.columns.get().max(1));
        let (drawn, asked) = p.seen.get();
        self.welcome_act(match key {
            K::Escape if p.listed => Act::Layouts,
            K::Escape => Act::Close,
            // Pressed again before the next step shows, it does not count for that one.
            K::Return | K::KP_Enter if drawn != step => return,
            K::Return | K::KP_Enter if step < LAST => Act::Step(step + 1),
            K::Return | K::KP_Enter => Act::Use(asked),
            K::BackSpace => Act::Step(step.saturating_sub(1)),
            K::space => Act::Never,
            K::Left | K::Right if step == 0 => {
                let last = p.desks.len().saturating_sub(1);
                let to = match (p.style, key) {
                    (Some(i), K::Left) => i.saturating_sub(1),
                    (Some(i), _) => (i + 1).min(last),
                    _ => 0,
                };
                // Picked again it would be taken back.
                if p.style == Some(to) {
                    return;
                }
                Act::Style(to)
            }
            K::Left | K::Right if step == 1 => {
                let now = p.desk().and_then(|d| TILINGS.iter().position(|t| t.id == d.layout().id)).unwrap_or(0);
                Act::Layout(if key == K::Left { now.saturating_sub(1) } else { (now + 1).min(TILINGS.len() - 1) })
            }
            K::Left if step == COLORS => Act::Colors(scheme.saturating_sub(1)),
            K::Right if step == COLORS => Act::Colors(scheme + 1),
            // The first has a row to itself.
            K::Up if step == COLORS => Act::Colors(scheme.saturating_sub(across)),
            K::Down if step == COLORS => Act::Colors(if scheme == 0 { 1 } else { scheme + across }),
            K::Up => return self.welcome_scroll(-56.),
            K::Down => return self.welcome_scroll(56.),
            _ => return,
        });
    }
}

#[test]
fn it_fits_any_screen_and_asks_twice_before_it_replaces_anything() {
    let mut now = Settings::read("");
    let user: toml::Value = toml::Table::new().into();
    let mine = Colors::new("custom", "Mine");
    (now.theme.source, now.theme.custom_palette) = ("custom".into(), "Mine".into());
    let mut page = Page {
        desks: desks(&user, &toml::Table::new().into(), &now),
        keys: [("launcher".into(), "Super + D".into())].into(),
        schemes: schemes(&now),
        now: mine,
        ..Default::default()
    };
    page.recolor(&now);
    let names: Vec<_> = page.schemes.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names[..2], ["Rougarou", "Mine"]);
    let (status, tray) = (Status::default(), tray::Tray::idle());
    let live = bar::Bar {
        output: "DP-1",
        settings: &now,
        state: &Value::Null,
        apps: &[],
        status: &status,
        tray: &tray,
        weather: None,
        pictures: None,
        pointer: None,
    };
    let last = page.schemes.len() - 1;
    for (step, asked, listed) in [(0, 0, false), (1, 0, false), (1, 0, true), (COLORS, 0, false), (LAST, 0, false), (LAST, 1, false), (LAST, 2, false)] {
        for (w, h) in [(640, 360), (540, 960), (853, 480), (960, 540), (800, 600), (1080, 1920), (1280, 720), (1920, 1080)] {
            (page.style, page.scheme) = (Some(0), last);
            page.go(step);
            (page.asked, page.listed) = (asked, listed);
            let (mut data, mut hits) = (vec![0; w as usize * h as usize * 4], vec![]);
            Canvas::paint(&mut data, w, h, 1, |c| {
                let v = &mut View { c, settings: &now, pointer: None, hits: &mut hits };
                page.draw(v, (w.into(), h.into()), 1., &Default::default(), &live)
            });
            ui::assert_separate(&hits, w, h);
            let mut wanted = vec![Act::Never, Act::Close];
            wanted.push(if step < LAST { Act::Step(step + 1) } else { Act::Use(asked) });
            match step {
                0 => wanted.extend([Act::Style(0), Act::Style(3)]),
                1 => wanted.push(Act::Layouts),
                COLORS => wanted.push(Act::Colors(last)),
                _ => (),
            }
            if listed {
                wanted.extend((0..TILINGS.len()).map(Act::Layout));
            }
            for act in wanted {
                let there = |h: &&ui::Hit| matches!(h.action, ui::Action::Welcome(a) if a == act);
                assert!(hits.iter().any(|h| there(&h)), "{act:?} at {w}x{h}");
            }
        }
    }
    // Every style has its tiling, and its pictures gain one window at a time.
    for desk in &page.desks {
        assert_eq!(Some(desk.layout().id), desk.windows["layout"]["default"].as_str());
    }
    assert!(TILINGS.iter().all(|t| (1..=3).all(|n| t.tiles(n).len() == n)));

    // Another layout is a change, also for the desktop there is, until its own is picked again.
    page.pick(Some(0), 0, &now);
    page.now = page.schemes[0].colors.clone();
    page.desks[0].on = true;
    let own = TILINGS.iter().position(|t| t.id == page.desks[0].comes.id).unwrap();
    assert!(page.same());
    page.lay_out(own + 1);
    assert!(!page.same() && page.sure() && page.desks[0].picked().is_some() && page.desks[1].picked().is_none());
    page.lay_out(own);
    assert!(page.same());
    page.now = Colors::new("custom", "Mine");

    page.desks[0].on = false;
    page.pick(None, 0, &now);
    assert!(!page.same() && page.other().is_none() && page.sure(), "only the colors");
    page.pick(Some(0), 0, &now);
    assert_eq!([(); 3].map(|()| page.sure()), [false, false, true]);
    page.pick(Some(0), 1, &now);
    assert!(!page.sure(), "another choice asks again");
    page.fresh = true;
    assert!(page.sure(), "nothing to lose");
    page.desks[0].on = true;
    assert!(page.same());
    page.pick(Some(0), 0, &now);
    assert!(!page.same() && page.other().is_none(), "other colors");
}
