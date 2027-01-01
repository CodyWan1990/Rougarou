//! Themes & Wallpaper: the monitors as they stand, trying on whatever is pointed at, and what to choose from below.
use super::super::{
    Result, Shell,
    appearance::{Colors, Preset, Themes},
    bar,
    draw::Rect,
    generate,
    settings::{self, Settings},
    style::{self, *},
    templates::{self, Outcome},
    themes::{self, Look},
    view::{Variant, View},
    wallpapers::{self, Browser, SORTS},
};
use super::{
    Act as Do, Change, Field, Page,
    cards::Tip,
    controls::{SMALL, TALL, act},
    page::key,
    popups::{Ask, Item},
};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    rc::Rc,
};

pub const PAGE: &str = "appearance";
/// Name, glyph and label of the tabs. Groups of settings are on one of them too, see `tab`.
pub const TABS: [(&str, &str, &str); 5] = [
    ("looks", "palette", "Looks"),
    ("colors", "brush", "Colors"),
    ("walls", "photo", "Wallpapers"),
    ("apps", "apps", "Apps"),
    ("more", "adjustments-horizontal", "More"),
];
const GAP: f64 = 10.;
/// The name under a picture, and the two lines under a look.
const NAME: f64 = 28.;
const NAMES: f64 = 48.;
/// How much of a card shows around what is on it, and how high the accents of colors are.
const INSET: f64 = 4.;
const BANDS: f64 = 36.;
const GONE: &str = "Its colors aren't there any more";
const TOOL: f64 = 24.;
/// The line between a color and one that may be almost the same: the background they are for, as long as it shows.
fn divider(ground: u32, color: u32) -> u32 {
    generate::readable(ground, color, 1.9)
}
/// Narrower than this, things move closer or below each other.
const TIGHT: f64 = 640.;
/// What stands beside the monitors is at least this high.
const FACTS: f64 = 152.;
const LONGEST: usize = 40;

/// The colours of a palette, by what they are for.
const ROLES: [(&str, &str); 16] = [
    ("mSurface", "Background"),
    ("mOnSurface", "Text"),
    ("mSurfaceVariant", "Cards"),
    ("mOnSurfaceVariant", "Quiet text"),
    ("mPrimary", "Main accent"),
    ("mOnPrimary", "On main accent"),
    ("mSecondary", "Second accent"),
    ("mOnSecondary", "On second accent"),
    ("mTertiary", "Third accent"),
    ("mOnTertiary", "On third accent"),
    ("mHover", "Pointed at"),
    ("mOnHover", "On pointed at"),
    ("mError", "Warnings"),
    ("mOnError", "On warnings"),
    ("mOutline", "Outlines"),
    ("mShadow", "Shadows"),
];

#[derive(Clone)]
pub enum Act {
    /// A command about the look, such as `theme-apply NAME`.
    Apply(String),
    Mode(&'static str),
    /// One of the styles of the welcome screen.
    Style(&'static str),
    Welcome,
    /// One of the user's profiles.
    Profile(String),
    Undo,
    /// Naming the look there is now, or a saved one.
    Name(Option<String>),
    Called(String),
    Bar,
    Keep,
    Cancel,
    Update(String),
    Shift(String, isize),
    Remove(String),
    /// Pictures: choose one, keep it as a favourite, or walk through the folders.
    Wall(usize),
    Star(Option<usize>),
    Up,
    Flatten,
    Sort(usize),
    Refresh,
    Monitor(String),
    Lead(String),
    /// Palettes: only one's own, and the editor.
    Mine,
    New,
    Edit(String, String),
    Title(String),
    Dark(bool),
    Paint(&'static str, String),
    Save,
    Discard,
    Delete(String),
}

struct Naming {
    id: Option<String>,
    name: String,
    bar: bool,
}

struct Editor {
    name: String,
    was: Option<String>,
    palette: Value,
    light: bool,
}

type PaletteCache = HashMap<(String, String), Option<Rc<Value>>>;

#[derive(Default)]
pub struct State {
    /// The monitor pictures are chosen for, or all of them.
    pub monitor: Option<String>,
    pub walls: Browser,
    pub find: String,
    mine: bool,
    naming: Option<Naming>,
    editor: Option<Editor>,
    pub undo: bool,
    palettes: RefCell<PaletteCache>,
    names: [Vec<String>; 2],
    /// Whether a card waits for colours from its picture.
    waiting: Cell<bool>,
    /// How the apps took the colours, whether it is still going on, and whose settings are links.
    pub told: BTreeMap<String, Outcome>,
    pub working: bool,
    pub links: BTreeMap<String, PathBuf>,
    trying: RefCell<Option<Shown>>,
}

/// A look to draw.
struct Shown {
    name: String,
    look: Preset,
    palette: Option<Rc<Value>>,
    light: bool,
}

impl Shown {
    fn seven(&self) -> Option<Look> {
        self.palette.as_ref().map(|p| themes::look(p, self.light))
    }
}

fn run(it: Act) -> super::super::ui::Action {
    act(Do::Look(it))
}

fn path(key: &str) -> Vec<String> {
    key.split('.').map(String::from).collect()
}

/// Fits areas on a desk into a rectangle, with some air between them. Returns them in order.
fn arrange(areas: &[[i64; 4]], [x, y, w, h]: Rect) -> Vec<Rect> {
    let edge = |i: usize, far: bool| {
        let all = areas.iter().map(|a| a[i] + if far { a[i + 2] } else { 0 });
        if far { all.max() } else { all.min() }.unwrap_or(0) as f64
    };
    let (left, top) = (edge(0, false), edge(1, false));
    let (wide, high) = (
        (edge(0, true) - left).max(1.),
        (edge(1, true) - top).max(1.),
    );
    let k = (w / wide).min(h / high);
    let (from, down) = (x + (w - wide * k) / 2., y + (h - high * k) / 2.);
    let air = if areas.len() > 1 { 3. } else { 0. };
    areas
        .iter()
        .map(|a| {
            [
                from + (a[0] as f64 - left) * k + air,
                down + (a[1] as f64 - top) * k + air,
                a[2] as f64 * k - 2. * air,
                a[3] as f64 * k - 2. * air,
            ]
        })
        .collect()
}

/// A palette's file name: something that can be one.
fn tidy(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| if c == '/' || c.is_control() { '-' } else { c })
        .take(LONGEST)
        .collect();
    let name = name.trim().trim_start_matches('.').trim();
    if name.is_empty() {
        "My theme".into()
    } else {
        name.into()
    }
}

/// The name, with a number if another palette has it.
fn free(name: &str, taken: &[Vec<String>; 2], own: Option<&str>) -> String {
    (1..)
        .map(|n| {
            if n == 1 {
                name.to_owned()
            } else {
                format!("{name} {n}")
            }
        })
        .find(|name| {
            Some(name.as_str()) == own
                || !taken
                    .iter()
                    .flatten()
                    .any(|t| t.to_lowercase() == name.to_lowercase())
        })
        .expect("numbers do not run out")
}

impl State {
    pub fn reload(&mut self) {
        self.palettes.get_mut().clear();
        self.links = templates::links();
        self.names = [settings::palettes(true), settings::palettes(false)];
    }

    #[cfg(test)]
    pub fn start(&mut self, settings: &Settings) {
        let palette = settings.theme.colors().palette(None).expect("a palette");
        self.editor = Some(Editor {
            name: "Mine".into(),
            was: None,
            palette,
            light: settings.light,
        });
    }

    #[cfg(test)]
    pub fn call(&mut self) {
        self.naming = Some(Naming {
            id: None,
            name: "Mine".into(),
            bar: false,
        });
    }

    #[cfg(test)]
    pub fn end(&mut self) {
        (self.editor, self.naming) = (None, None);
    }

    /// Whether what was drawn can be completed now.
    pub fn ready(&self) -> bool {
        self.waiting.get() && !generate::busy()
    }
    pub fn waiting(&self) -> bool {
        self.waiting.get()
    }

    fn palette(&self, colors: &Colors, picture: Option<&Path>) -> Option<Rc<Value>> {
        if colors.is_from_picture() {
            let found = colors.palette(picture);
            if found.is_none() && generate::busy() {
                self.waiting.set(true);
            }
            return found.map(Rc::new);
        }
        self.palettes
            .borrow_mut()
            .entry((colors.source.clone(), colors.name.clone()))
            .or_insert_with(|| colors.palette(None).map(Rc::new))
            .clone()
    }

    /// The palettes to choose from: made from the picture, one's own, and the bundled ones.
    fn choices(&self) -> Vec<Colors> {
        let made = generate::STYLES
            .iter()
            .filter(|_| !self.mine)
            .map(|s| Colors::new("wallpaper", s.0));
        let own = self.names[0].iter().map(|n| Colors::new("custom", n));
        let rest = self.names[1]
            .iter()
            .filter(|_| !self.mine)
            .map(|n| Colors::new("builtin", n));
        let find = self.find.trim().to_lowercase();
        made.chain(own)
            .chain(rest)
            .filter(|c| c.title().to_lowercase().contains(&find))
            .collect()
    }
}

impl Page {
    /// Which tab shows. A group of settings that was asked for opens the one it is on.
    pub fn look_tab(&self) -> usize {
        let name = self.tabs.get(PAGE).map_or("", String::as_str);
        match name.split('|').next().unwrap_or_default() {
            "wallpaper" => 2,
            "templates" => 3,
            "appearance" => 4,
            name => TABS.iter().position(|t| t.0 == name).unwrap_or(0),
        }
    }

    /// Whether the settings of the wallpapers show instead of the pictures.
    fn options(&self) -> bool {
        self.tabs
            .get(PAGE)
            .is_some_and(|t| t.starts_with("wallpaper|"))
    }

    pub(super) fn say(&self, at: Rect, title: &str, text: &str) {
        self.tips.borrow_mut().push(Tip {
            at,
            title: title.into(),
            text: text.into(),
        });
    }

    /// The look on screen, or the palette being edited in it.
    fn present(&self, settings: &Settings) -> Shown {
        let look = settings.look(None);
        if let Some(editor) = self.looks.editor.as_ref().filter(|_| self.look_tab() == 1) {
            return Shown {
                name: editor.name.clone(),
                look,
                palette: Some(Rc::new(editor.palette.clone())),
                light: editor.light,
            };
        }
        let name = settings
            .themes
            .current()
            .filter(|p| p.worn(settings))
            .map_or("Your look now", |p| p.name())
            .into();
        Shown {
            name,
            look,
            palette: settings.palette.clone().map(Rc::new),
            light: settings.light,
        }
    }

    fn preview(&self, settings: &Settings, preset: &Preset) -> Shown {
        // One without pictures leaves the ones there are.
        let mut look = preset.clone();
        if look.wallpapers.is_empty() {
            let now = settings.look(None);
            (look.wallpapers, look.outputs, look.index) = (now.wallpapers, now.outputs, 0);
        }
        Shown {
            name: preset.name().into(),
            palette: self.looks.palette(&look.colors, look.leading()),
            look,
            light: preset.light(settings),
        }
    }

    pub fn studio(&self, v: &mut View, [x, y, w, h]: Rect) {
        let state = &self.looks;
        state.trying.replace(None);
        state.waiting.set(false);
        self.tops.borrow_mut().clear();
        let (y, h) = (y + SPACE_SM, h - SPACE_SM);
        // In a narrow window with room below, the monitors get the whole width.
        let below = w < TIGHT && h > 640.;
        let high = if below {
            ((w - 24.) * 0.5).min(h * 0.24) + FACTS + 36.
        } else {
            (h * 0.38).clamp(FACTS + 24., 320.)
        }
        .floor();
        let mut top = y + high + SPACE_SM;
        let tab = self.look_tab();
        let mut items: Vec<_> = TABS
            .iter()
            .map(|(id, glyph, label)| (*glyph, *label, act(Do::Tab((*id).into()))))
            .collect();
        if v.tabs_width(&items) > w {
            for item in &mut items {
                item.0 = "";
            }
        }
        let wide = v.tabs_width(&items);
        let snug = wide > w;
        v.tabs([x, top, w, SMALL], &items, Some(tab), snug, false);
        // What there is to find and set goes at the ends of a line, and between them what is pointed at is explained.
        let line = if w - wide - SPACE_LG >= TIGHT {
            [x + wide + SPACE_LG, top, w - wide - SPACE_LG, SMALL]
        } else {
            top += SMALL + SPACE_SM;
            [x, top, w, SMALL]
        };
        let (from, to, hint) = match tab {
            0 => (
                line[0],
                x + w,
                if v.settings.themes.presets.len() > 1 {
                    "Point at a look to try it on, and click to use it. The dots on a card have more."
                } else {
                    "Set up colors and pictures as you like, then press Save this look."
                },
            ),
            1 => self.color_tools(v, line),
            2 => self.wall_tools(v, line),
            3 => (
                line[0],
                x + w,
                "Rougarou writes its colors into the settings of the apps you turn on, and takes them out again when you turn one off.",
            ),
            _ => (line[0], x + w, "Point at a setting to see what it does."),
        };
        // Without room, only what is pointed at is explained, at the bottom.
        let place = if to - from < 170. {
            [x, y + h + 1., w, SMALL + 4.]
        } else {
            [from, top - 2., to - from, SMALL + 4.]
        };
        self.told.replace(((place, [x, y, w, h]), hint.into()));
        top += SMALL + SPACE_SM;
        let area = [x, top, w, y + h - top];
        let limit = v.scroll(area, self.scroll, self.long.get(), |v, x, y, w| {
            let end = match tab {
                0 => self.look_cards(v, [x, y, w], area),
                1 if state.editor.is_some() => self.editor(v, [x, y, w]),
                1 => self.color_cards(v, [x, y, w], area),
                2 if !self.options() => self.wall_cards(v, [x, y, w], area),
                2 => self.stack(v, "wallpaper", [x, y, w]),
                3 => self.stack(v, "templates", [x, y, w]),
                _ => self.stack(v, "appearance", [x, y, w]),
            };
            end + SPACE_SM
        });
        self.long.set(limit > 0.);
        self.limits.borrow_mut()[0] = limit;
        // Last, for only now is it known what is being tried on.
        let trying = state.trying.take();
        let on = trying.is_some();
        let shown = trying.unwrap_or_else(|| self.present(v.settings));
        self.desk(v, [x, y, w, high], &shown, on, below);
    }

    /// The groups of a section of settings, one below the other.
    fn stack(&self, v: &mut View, section: &str, [x, mut y, w]: [f64; 3]) -> f64 {
        let start = y;
        let all = self.shown();
        for group in all
            .chunk_by(|a, b| a.section == b.section && a.group == b.group)
            .filter(|g| g[0].section == section)
        {
            self.tops.borrow_mut().push((key(group[0]), y - start));
            let line = v.height(FONT_TITLE);
            v.text(
                &self.named(&group[0].group),
                (FONT_TITLE, 700),
                x,
                y + line / 2.,
                w,
                v.settings.role("on_surface"),
            );
            y = self.figure_of(v, group, [x, y + line + SPACE_SM, w]) + SPACE_LG;
        }
        y
    }

    /// The monitors with the look on them, and beside them what it is.
    fn desk(&self, v: &mut View, [x, y, w, h]: Rect, shown: &Shown, trying: bool, below: bool) {
        const PAD: f64 = 12.;
        let settings = v.settings;
        let (accent, round) = (settings.role("primary"), settings.radius(12.));
        v.card([x, y, w, h], 0.68);
        let (mat, corners, room, facts) = if below {
            (
                [x, y, w, h - FACTS - 2. * PAD],
                [round, round, 0., 0.],
                [x + PAD, y + PAD, w - 2. * PAD, h - FACTS - 3. * PAD],
                [x + PAD, y + h - FACTS - PAD, w - 2. * PAD, FACTS],
            )
        } else {
            let side = (w * 0.34).clamp(232., 400.);
            (
                [x, y, w - side - 2. * PAD, h],
                [round, 0., 0., round],
                [x + PAD, y + PAD, w - side - 3. * PAD, h - 2. * PAD],
                [x + w - side - PAD, y + PAD, side, h - 2. * PAD],
            )
        };
        let seven = shown.seven();
        if let Some([_, _, _, main, ..]) = seven {
            // The monitors stand on a hint of their accent; a light background would glare in a dark window.
            v.c.fill(mat, corners, style::mix(settings.role("surface_variant"), main, 0.14));
        }
        let none = [("".to_string(), [0, 0, 1920, 1080])];
        let known: Vec<_> = self
            .outputs
            .iter()
            .map(|o| (o.name.clone(), o.area))
            .collect();
        let desks = if known.is_empty() {
            &none[..]
        } else {
            &known[..]
        };
        let several = desks.len() > 1;
        let places = arrange(&desks.iter().map(|d| d.1).collect::<Vec<_>>(), room);
        for ((name, _), rect) in desks.iter().zip(places) {
            let wall = shown.look.picture_on(name).map(Path::to_path_buf);
            let shade = style::alpha(settings.role("shadow"), 0.4);
            v.c.shadow(rect, [settings.radius(8.); 4], 14., (0., 4.), shade);
            themes::scene(v, rect, seven, wall.as_deref().as_slice(), &self.pictures);
            let (chosen, hot) = (
                self.looks.monitor.as_deref() == Some(name) && !name.is_empty(),
                v.over(rect),
            );
            v.c.border(
                rect,
                [settings.radius(8.); 4],
                if chosen || hot { 2.5 } else { 1. },
                if chosen || hot {
                    accent
                } else {
                    style::alpha(settings.role("outline"), 0.8)
                },
            );
            if several {
                let line = v.c.line(
                    v.font(FONT_CAPTION, 700),
                    name,
                    Some((rect[2] - 20.).max(1.)),
                );
                let chip = [
                    rect[0] + 6.,
                    rect[1] + rect[3] - line.h - 12.,
                    line.w + 14.,
                    line.h + 6.,
                ];
                v.c.fill(
                    chip,
                    [chip[3] / 2.; 4],
                    if chosen {
                        accent
                    } else {
                        style::alpha(settings.role("surface"), 0.85)
                    },
                );
                v.c.write(
                    &line,
                    chip[0] + 7.,
                    chip[1] + 3.,
                    settings.role(if chosen { "on_primary" } else { "on_surface" }),
                );
            }
            let title = self
                .outputs
                .iter()
                .find(|o| o.name == *name)
                .map_or("Your monitor", |o| o.title());
            self.say(
                rect,
                title,
                if !several {
                    "Click to choose another wallpaper."
                } else if chosen {
                    "Its wallpaper is being chosen. Click again to choose for all monitors."
                } else {
                    "Click to choose a wallpaper for this monitor alone."
                },
            );
            v.hits.push(bar::hit(
                rect,
                run(Act::Monitor(if several {
                    name.clone()
                } else {
                    String::new()
                })),
            ));
        }
        self.beside(v, facts, shown, trying);
    }

    fn beside(&self, v: &mut View, [x, y, w, h]: Rect, shown: &Shown, trying: bool) {
        let settings = v.settings;
        let (ink, quiet) = (
            settings.role("on_surface"),
            settings.role("on_surface_variant"),
        );
        let bottom = y + h;
        let foot = [x, bottom - SMALL, w, SMALL];
        if let Some(naming) = self.looks.naming.as_ref().filter(|_| !trying) {
            let title = if naming.id.is_some() {
                "Rename this look"
            } else {
                "Save this look"
            };
            v.text(title, (FONT_TITLE, 700), x, y + 10., w, ink);
            let typed = self
                .focus
                .as_ref()
                .filter(|f| f.id == "look-name")
                .map_or(&naming.name, |f| &f.text)
                .trim()
                .to_lowercase();
            let offer = settings.themes.free(&settings.theme.colors().title());
            self.input(
                v,
                "look-name",
                [x, y + 26., w, TALL],
                &naming.name,
                if naming.id.is_none() { &offer } else { "Name" },
                FONT_BODY,
                Rc::new(|t| Do::Look(Act::Called(t.into()))),
            );
            let there =
                settings.themes.presets.iter().find(|p| {
                    p.name().to_lowercase() == typed && naming.id.as_ref() != Some(&p.id)
                });
            let middle = y + 26. + TALL + SPACE_SM + 13.;
            if naming.id.is_none() {
                v.toggle(x + w, middle, true, naming.bar, Some(run(Act::Bar)));
                v.text(
                    "Include the bar",
                    (FONT_CAPTION, 400),
                    x,
                    middle,
                    w - 50.,
                    ink,
                );
                self.say([x, middle - 14., w, 28.], "Include the bar", "The look then also brings back the bar as it is now: its place, size and widgets.");
            } else if there.is_some() {
                v.text(
                    "Another look has this name.",
                    (FONT_CAPTION, 400),
                    x,
                    middle,
                    w,
                    settings.role("error"),
                );
            }
            let half = (w - SPACE_SM) / 2.;
            let label = if naming.id.is_some() {
                "Rename"
            } else if there.is_some() {
                "Replace"
            } else {
                "Save"
            };
            let ready = naming.id.is_none() || !typed.is_empty() && there.is_none();
            v.tool(
                [x, foot[1], half, SMALL],
                "check",
                FONT_BODY,
                label,
                if ready {
                    Variant::Primary
                } else {
                    Variant::Default
                },
                ready.then(|| run(Act::Keep)),
            );
            v.button(
                [x + half + SPACE_SM, foot[1], half, SMALL],
                "",
                "Cancel",
                Variant::Default,
                run(Act::Cancel),
            );
            return;
        }
        let current = settings.themes.current();
        let worn = current.is_some_and(|p| p.worn(settings));
        let editing = self.looks.editor.is_some() && self.look_tab() == 1;
        v.text(&shown.name, (FONT_HEADER, 700), x, y + 11., w, ink);
        let state = if trying && shown.palette.is_none() {
            if self.looks.waiting.get() {
                "Taking the colors from the picture…"
            } else {
                GONE
            }
        } else if trying {
            "Trying it on. Click to use it."
        } else if editing {
            "Not saved until you press Save theme"
        } else if worn {
            "In use"
        } else {
            "Not saved as a look"
        };
        v.text(
            state,
            (FONT_CAPTION, 400),
            x,
            y + 32.,
            w,
            if trying {
                settings.role("primary")
            } else {
                quiet
            },
        );
        // The colours. A click copies one.
        const DOTS: [(&str, &str); 7] = [
            ("mPrimary", "Main accent"),
            ("mSecondary", "Second accent"),
            ("mTertiary", "Third accent"),
            ("mError", "Warnings"),
            ("mSurfaceVariant", "Cards"),
            ("mOutline", "Outlines"),
            ("mOnSurface", "Text"),
        ];
        // They take what the rest leaves free.
        let high = (h - 46. - SPACE_SM - SMALL - SPACE_MD - SMALL).clamp(20., 112.);
        let (band, round) = ([x, y + 46., w, high], [settings.radius(8.); 4]);
        let each = w / 7.;
        let mut over = None;
        let ground = shown.seven().map_or(settings.role("surface"), |seven| seven[0]);
        for (i, (role, label)) in DOTS.into_iter().enumerate() {
            let color = shown
                .palette
                .as_ref()
                .map_or(settings.role("outline"), |p| {
                    settings::color(p, shown.light, role, 0xff80_8080)
                });
            let rect = [x + i as f64 * each, band[1], each, high];
            let corners = match i {
                0 => [round[0], 0., 0., round[0]],
                6 => [0., round[0], round[0], 0.],
                _ => [0.; 4],
            };
            v.c.fill(rect, corners, color);
            if i > 0 {
                v.c.fill([rect[0].round(), band[1], 1., high], [0.; 4], divider(ground, color));
            }
            if v.over(rect) {
                over = Some((rect, corners, generate::readable(ink, color, 4.5)));
            }
            self.say(
                rect,
                &format!("{label}  {}", generate::hex(color)),
                "Click to copy its code.",
            );
            v.hits
                .push(bar::hit(rect, act(Do::Copy(generate::hex(color)))));
        }
        v.c.border(band, round, 1., style::alpha(settings.role("outline"), 0.8));
        if let Some((rect, corners, ink)) = over {
            v.c.border(rect, corners, 2., ink);
        }
        let modes = [
            ("moon", "Dark", "dark"),
            ("sun", "Light", "light"),
            ("contrast-filled", "Auto", "auto"),
        ];
        let now = settings.look(None).mode.unwrap_or_default();
        let items: Vec<_> = modes
            .iter()
            .map(|(glyph, label, id)| (*glyph, *label, run(Act::Mode(id))))
            .collect();
        let row = [x, y + 46. + high + SPACE_SM, w, SMALL];
        v.tabs(
            row,
            &items,
            modes.iter().position(|m| m.2 == now),
            true,
            v.tabs_width(&items) > w,
        );
        self.say(row, "Dark or light", "Auto changes with the time of day.");
        if editing {
            let half = (w - SPACE_SM) / 2.;
            v.button(
                [x, foot[1], half, SMALL],
                "check",
                "Save theme",
                Variant::Primary,
                run(Act::Save),
            );
            v.button(
                [x + half + SPACE_SM, foot[1], half, SMALL],
                "",
                "Cancel",
                Variant::Default,
                run(Act::Discard),
            );
            return;
        }
        // A look that was changed is most likely the one to update.
        let changed = current.filter(|p| !worn && p.id != Themes::DEFAULT);
        let mut end = x + w;
        let undo = [end - SMALL, foot[1], SMALL, SMALL];
        v.tool(
            undo,
            "arrow-back-up",
            FONT_BODY,
            "",
            Variant::Default,
            self.looks.undo.then(|| run(Act::Undo)),
        );
        self.say(
            undo,
            "Undo",
            if self.looks.undo {
                "Takes back the last change of the look."
            } else {
                "Nothing to take back yet."
            },
        );
        end -= SMALL + SPACE_SM;
        if let Some(look) = changed {
            let new = [end - SMALL, foot[1], SMALL, SMALL];
            v.button(
                new,
                "device-floppy",
                "",
                Variant::Default,
                run(Act::Name(None)),
            );
            self.say(
                new,
                "Save as a new look",
                "Keeps the one it came from as it is.",
            );
            end -= SMALL + SPACE_SM;
            v.button(
                [x, foot[1], end - x, SMALL],
                "refresh",
                &format!("Update {}", look.name()),
                Variant::Primary,
                run(Act::Update(look.id.clone())),
            );
            self.say(
                [x, foot[1], end - x, SMALL],
                "Update this look",
                "Saves the colors, the pictures on each monitor and light or dark as they are now.",
            );
        } else {
            v.button(
                [x, foot[1], end - x, SMALL],
                "device-floppy",
                "Save this look",
                if worn {
                    Variant::Default
                } else {
                    Variant::Primary
                },
                run(Act::Name(None)),
            );
            self.say(
                [x, foot[1], end - x, SMALL],
                "Save this look",
                "Keeps the colors, the picture on each monitor and light or dark under a name.",
            );
        }
    }

    /// Cards side by side. Only those in view are drawn. Returns where they end.
    #[allow(clippy::too_many_arguments)]
    fn grid(
        &self,
        v: &mut View,
        [x, y, w]: [f64; 3],
        area: Rect,
        (least, ratio, name): (f64, f64, f64),
        count: usize,
        mut card: impl FnMut(&mut View, usize, Rect),
    ) -> f64 {
        let across = (((w + GAP) / (least + GAP)) as usize).max(1);
        let each = (w + GAP) / across as f64 - GAP;
        let tall = (each * ratio).round() + name;
        for i in 0..count {
            let rect = [
                x + (i % across) as f64 * (each + GAP),
                y + (i / across) as f64 * (tall + GAP),
                each,
                tall,
            ];
            if rect[1] + tall >= area[1] && rect[1] <= area[1] + area[3] {
                card(v, i, rect);
            }
        }
        y + (count.div_ceil(across) as f64 * (tall + GAP) - GAP).max(0.)
    }

    /// What can be done with a card, from its right end, the last one asking twice. Returns where that starts and whether it asks.
    fn card_tools(&self, v: &mut View, (mut end, middle): (f64, f64), hot: bool, tools: Vec<(&str, Do)>) -> (f64, bool) {
        let armed = |tool: &Do| matches!(tool, Do::Confirm(id, _) if self.confirm.as_ref() == Some(id));
        let sure = tools.iter().any(|(_, tool)| armed(tool));
        if !hot && !sure {
            return (end, false);
        }
        for (glyph, tool) in tools.into_iter().rev() {
            let at = [end - TOOL, middle - TOOL / 2., TOOL, TOOL];
            let (glyph, variant) = match armed(&tool) {
                true => ("check", Variant::Destructive),
                false => (glyph, Variant::Outline),
            };
            let tool = match tool {
                Do::Ask(Ask::Menu { items, chosen, pick, .. }) => Do::Ask(Ask::Menu { at, items, chosen, pick }),
                other => other,
            };
            v.tool(at, glyph, FONT_BODY, "", variant, Some(act(tool)));
            end -= TOOL + 4.;
        }
        (end, sure)
    }

    /// A card with a small desktop, and below it what the look is made of.
    #[allow(clippy::too_many_arguments)]
    fn look_card(
        &self,
        v: &mut View,
        rect @ [x, y, w, h]: Rect,
        shown: Shown,
        on: bool,
        walls: &[&Path],
        about: &str,
        tools: Vec<(&str, Do)>,
        choose: Act,
    ) {
        let (settings, hot) = (v.settings, v.over(rect));
        let seven = shown.seven();
        let face = v.slab(rect, on, hot);
        themes::scene(v, [x + INSET, y + INSET, w - 2. * INSET, h - NAMES - INSET], seven, walls, &self.pictures);
        let top = y + h - NAMES;
        let (mut end, sure) = self.card_tools(v, (x + w - SPACE_SM, top + NAMES / 2.), hot, tools);
        if on && !hot && !sure {
            v.c.glyph(style::glyph("check"), FONT_TITLE, end - 10., top + NAMES / 2., face);
            end -= 24.;
        }
        let gone = seven.is_none() && !self.looks.waiting.get();
        let (left, error) = (x + SPACE_MD, settings.role("error"));
        let room = end - left - SPACE_XS;
        let (name, ink) = if sure { ("Delete?", error) } else { (shown.name.as_str(), face) };
        v.text(name, (FONT_BODY, 700), left, top + 16., room, ink);
        let quiet = if on || hot { face } else { settings.role("on_surface_variant") };
        let (about, ink) = if gone { (GONE, error) } else { (about, quiet) };
        v.text(about, (FONT_CAPTION, 400), left, top + 34., room, ink);
        v.hits.push(bar::hit(rect, run(choose)));
        if hot && !on {
            self.looks.trying.replace(Some(shown));
        }
    }

    /// A card that is painted with the colors it is for: its name on their background, and the accents below.
    fn color_card(&self, v: &mut View, rect: Rect, shown: Shown, on: bool, tools: Vec<(&str, Do)>, choose: Act) {
        let (settings, hot) = (v.settings, v.over(rect));
        v.slab(rect, on, hot);
        let [x, y, w, h] = [rect[0] + INSET, rect[1] + INSET, rect[2] - 2. * INSET, rect[3] - 2. * INSET];
        let round = [settings.radius(6.); 4];
        let seven = shown.seven();
        let role = |name| settings.role(name);
        let [ground, card, text, accents @ ..] = seven.unwrap_or_else(|| {
            let none = role("surface_variant");
            [role("surface"), none, role("on_surface"), none, none, none, none]
        });
        let ink = generate::readable(text, ground, 4.5);
        v.c.fill([x, y, w, h], round, ground);
        v.c.clip([x, y, w, h], round, || {
            let (bands, mut left) = (y + h - BANDS, x);
            v.c.fill([x, bands - 8., w, 8.], [0.; 4], card);
            v.c.fill([x, bands - 8., w, 1.], [0.; 4], divider(ground, card));
            for (color, part) in accents.into_iter().zip([0.4, 0.2, 0.2, 0.2]) {
                v.c.fill([left, bands, w * part + 1., BANDS], [0.; 4], color);
                if left > x {
                    v.c.fill([left.round(), bands, 1., BANDS], [0.; 4], divider(ground, color));
                }
                left += w * part;
            }
        });
        v.c.border([x, y, w, h], round, 1., style::alpha(ink, 0.16));
        let middle = y + (h - BANDS - 8.) / 2.;
        let (mut end, sure) = self.card_tools(v, (x + w - SPACE_SM, middle), hot, tools);
        if on && !hot && !sure {
            v.c.glyph(style::glyph("check"), FONT_TITLE, end - 8., middle, ink);
            end -= 20.;
        }
        let mut left = x + SPACE_MD;
        let colors = &shown.look.colors;
        let glyph = match seven {
            None if self.looks.waiting.get() => "hourglass-empty",
            None => "alert-circle",
            Some(_) if colors.is_from_picture() => "photo",
            Some(_) => "",
        };
        if !glyph.is_empty() {
            v.c.glyph(style::glyph(glyph), FONT_BODY, left + FONT_BODY / 2., middle, ink);
            left += FONT_BODY + SPACE_SM;
        }
        let made = generate::STYLES.iter().find(|s| colors.is_from_picture() && s.0 == colors.name);
        let name = if sure { "Delete?" } else { made.map_or(shown.name.as_str(), |s| s.1) };
        v.text(name, (FONT_BODY, 700), left, middle, end - left - SPACE_XS, ink);
        v.hits.push(bar::hit(rect, run(choose)));
        if hot && !on {
            self.looks.trying.replace(Some(shown));
        }
    }

    fn look_cards(&self, v: &mut View, at: [f64; 3], area: Rect) -> f64 {
        let settings = v.settings;
        let all = &settings.themes.presets;
        self.grid(v, at, area, (245., 0.56, NAMES), all.len(), |v, i, rect| {
            let preset = &all[i];
            let shown = self.preview(settings, preset);
            // Monitors with different pictures share the card, in the order they stand.
            let mut outputs: Vec<_> = self.outputs.iter().collect();
            outputs.sort_by_key(|o| (o.area[0], o.area[1]));
            let mut walls: Vec<PathBuf> = outputs
                .iter()
                .filter_map(|o| shown.look.picture_on(&o.name))
                .map(Path::to_path_buf)
                .collect();
            if walls.windows(2).all(|p| p[0] == p[1]) {
                walls.truncate(1);
            }
            if walls.is_empty() {
                walls.extend(shown.look.picture().map(Path::to_path_buf));
            }
            let walls: Vec<&Path> = walls.iter().map(PathBuf::as_path).collect();
            let id = &preset.id;
            let mut tools = vec![];
            if id != Themes::DEFAULT {
                let item = |value: &str, glyph: &str, label: &str| Item {
                    glyph: glyph.into(),
                    ..Item::new(value, label)
                };
                let items = vec![
                    item("rename", "pencil", "Rename"),
                    item("update", "refresh", "Update from screen"),
                    item("earlier", "arrow-left", "Move earlier"),
                    item("later", "arrow-right", "Move later"),
                ];
                let target = id.clone();
                tools.push((
                    "dots",
                    Do::Ask(Ask::menu(
                        [0.; 4],
                        items,
                        "",
                        Rc::new(move |choice| {
                            Do::Look(match choice {
                                "rename" => Act::Name(Some(target.clone())),
                                "update" => Act::Update(target.clone()),
                                "earlier" => Act::Shift(target.clone(), -1),
                                _ => Act::Shift(target.clone(), 1),
                            })
                        }),
                    )),
                ));
                tools.push((
                    "trash",
                    Do::Confirm(
                        format!("look {id}"),
                        Rc::new(Do::Look(Act::Remove(id.clone()))),
                    ),
                ));
            }
            let mut holds = vec![shown.look.colors.title()];
            if let Some(mode) = &preset.mode {
                holds.push(format!("{mode} mode"));
            }
            if !preset.outputs.is_empty() {
                holds.push("a picture for each monitor".into());
            }
            if preset.bar.is_some() {
                holds.push("the bar".into());
            }
            let about = holds.join("  ·  ");
            self.say(rect, preset.name(), &about);
            self.look_card(
                v,
                rect,
                shown,
                *id == settings.themes.applied && preset.worn(settings),
                &walls,
                &about,
                tools,
                Act::Apply(format!("theme-apply {id}")),
            );
        })
    }

    /// Returns the room left for the hint, and the hint.
    fn color_tools(&self, v: &mut View, [x, y, w, h]: Rect) -> (f64, f64, &'static str) {
        let state = &self.looks;
        if let Some(editor) = &state.editor {
            let name_w = if w < TIGHT { 140. } else { 220. };
            self.input(
                v,
                "palette-name",
                [x, y, name_w, h],
                &editor.name,
                "Name",
                FONT_BODY,
                Rc::new(|t| Do::Look(Act::Title(t.into()))),
            );
            let items = [
                ("moon", "Dark colors", run(Act::Dark(true))),
                ("sun", "Light colors", run(Act::Dark(false))),
            ];
            let wide = v.tabs_width(&items);
            v.tabs(
                [x + w - wide, y, wide, h],
                &items,
                Some(usize::from(editor.light)),
                false,
                false,
            );
            return (
                x + name_w + SPACE_MD,
                x + w - wide - SPACE_MD,
                "A theme has dark and light colors. Click one to change it.",
            );
        }
        let find = state.find.clone();
        let tight = w < TIGHT;
        let find_w = if tight { 110. } else { 170. };
        self.input(
            v,
            "find-colors",
            [x, y, find_w, h],
            &find,
            "Search colors…",
            FONT_BODY,
            Rc::new(|_| Do::Nothing),
        );
        let mut end = x + w;
        let label = if tight { "" } else { "New theme" };
        let wide = if tight {
            SMALL
        } else {
            v.button_width("add", label)
        };
        end -= wide;
        v.button(
            [end, y, wide, h],
            "add",
            label,
            Variant::Default,
            run(Act::New),
        );
        self.say(
            [end, y, wide, h],
            "New theme",
            "Starts from the colors on screen and lets you change each one.",
        );
        end -= SPACE_SM;
        let items = [("", "All", run(Act::Mine)), ("", "Mine", run(Act::Mine))];
        let wide = v.tabs_width(&items);
        end -= wide;
        v.tabs(
            [end, y, wide, h],
            &items,
            Some(usize::from(state.mine)),
            false,
            false,
        );
        end -= SPACE_SM;
        if self.outputs.len() > 1 {
            let lead = &v.settings.theme.wallpaper_monitor;
            let items = std::iter::once(Item::new("", "Main picture"))
                .chain(
                    self.outputs
                        .iter()
                        .map(|o| Item::new(&o.name, &format!("Picture on {}", o.name))),
                )
                .collect();
            let label = if lead.is_empty() {
                "Main picture".into()
            } else {
                format!("Picture on {lead}")
            };
            let wide = if tight { 110. } else { 160. };
            let rect = [end - wide, y, wide, h];
            self.dropdown(
                v,
                rect,
                &label,
                items,
                lead,
                Rc::new(|name| Do::Look(Act::Lead(name.into()))),
            );
            self.say(
                rect,
                "Where wallpaper colors come from",
                "With several monitors, one picture gives the colors for all of them.",
            );
            end -= wide + SPACE_SM;
        }
        (
            x + find_w + SPACE_MD,
            end,
            "Point at colors to try them on, and click to use them.",
        )
    }

    fn color_cards(&self, v: &mut View, at: [f64; 3], area: Rect) -> f64 {
        let settings = v.settings;
        let (now, leading) = (settings.theme.colors(), settings.leading());
        let all = self.looks.choices();
        if all.is_empty() {
            let own = self.looks.mine && self.looks.find.is_empty();
            v.blank(
                [at[0], at[1], at[2], area[3].min(180.)],
                "palette",
                if own {
                    "No themes of your own yet"
                } else {
                    "No colors by that name"
                },
                if own {
                    "Press New theme, or the pencil on any card to start from a copy."
                } else {
                    "Try another word."
                },
            );
            return at[1] + area[3].min(180.);
        }
        self.grid(v, at, area, (170., 0., 100.), all.len(), |v, i, rect| {
            let colors = &all[i];
            let own = colors.source == "custom";
            let look = Preset {
                colors: colors.clone(),
                ..settings.look(None)
            };
            let shown = Shown {
                name: colors.title(),
                palette: self.looks.palette(colors, Some(&leading)),
                look,
                light: settings.light,
            };
            let mut tools = vec![(
                "pencil",
                Do::Look(Act::Edit(colors.source.clone(), colors.name.clone())),
            )];
            if own {
                tools.push((
                    "trash",
                    Do::Confirm(
                        format!("palette {}", colors.name),
                        Rc::new(Do::Look(Act::Delete(colors.name.clone()))),
                    ),
                ));
            }
            self.say(
                rect,
                &colors.title(),
                if colors.is_from_picture() {
                    "Made from your wallpaper, and changes along with it."
                } else if own {
                    "Your own. The pencil changes it."
                } else {
                    "The pencil makes a copy for you to change."
                },
            );
            self.color_card(
                v,
                rect,
                shown,
                now.source == colors.source && now.name == colors.name,
                tools,
                Act::Apply(format!(
                    "color-scheme-set {} {}",
                    colors.source, colors.name
                )),
            );
        })
    }

    /// Every colour of the theme being made, with a warning where text is hard to read.
    fn editor(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        const HIGH: f64 = 62.;
        let Some(editor) = &self.looks.editor else {
            return y;
        };
        let settings = v.settings;
        let across = (((w + GAP) / (210. + GAP)) as usize).clamp(1, 4);
        // Four or two keep each colour next to the text on it.
        let across = if across == 3 { 2 } else { across };
        let each = (w + GAP) / across as f64 - GAP;
        let get = |role: &str| settings::color(&editor.palette, editor.light, role, 0xff80_8080);
        for (i, (role, label)) in ROLES.into_iter().enumerate() {
            let rect @ [left, top, ..] = [
                x + (i % across) as f64 * (each + GAP),
                y + (i / across) as f64 * (HIGH + GAP),
                each,
                HIGH,
            ];
            let color = get(role);
            let back = generate::PAIRS
                .iter()
                .find(|p| p.0 == role)
                .map(|p| get(p.1));
            let poor = back.filter(|b| generate::contrast(color, *b) < 4.5);
            v.slab(rect, false, v.over(rect));
            let chip = [left + 10., top + 10., HIGH - 20., HIGH - 20.];
            v.c.fill(chip, [settings.radius(8.); 4], back.unwrap_or(color));
            v.c.border(chip, [settings.radius(8.); 4], 1., settings.role("outline"));
            if back.is_some() {
                v.c.glyph(
                    style::glyph("letter-a"),
                    24.,
                    chip[0] + chip[2] / 2.,
                    chip[1] + chip[3] / 2.,
                    color,
                );
            }
            let from = chip[0] + chip[2] + 10.;
            let mut end = left + each - 10.;
            if let Some(back) = poor {
                let wide = v.button_width("", "Fix");
                v.button(
                    [end - wide, top + (HIGH - SMALL) / 2., wide, SMALL],
                    "",
                    "Fix",
                    Variant::Default,
                    run(Act::Paint(
                        role,
                        generate::hex(generate::readable(color, back, 4.5)),
                    )),
                );
                end -= wide + SPACE_SM;
            }
            v.text(
                label,
                (FONT_CAPTION, 700),
                from,
                top + 21.,
                end - from,
                settings.role("on_surface"),
            );
            let (note, ink) = if poor.is_some() {
                ("Hard to read".to_string(), "error")
            } else {
                (generate::hex(color), "on_surface_variant")
            };
            v.text(
                &note,
                (FONT_CAPTION, 400),
                from,
                top + 41.,
                end - from,
                settings.role(ink),
            );
            self.say(rect, &format!("{label}  {}", generate::hex(color)), if poor.is_some() { "This text barely stands out from what it is on. Fix picks the nearest shade that does." } else { "Click to change it." });
            v.hits.push(bar::hit(
                rect,
                act(Do::Ask(Ask::color(
                    color,
                    Rc::new(move |hex| Do::Look(Act::Paint(role, hex.into()))),
                ))),
            ));
        }
        y + ROLES.len().div_ceil(across) as f64 * (HIGH + GAP) - GAP
    }

    /// Returns the room left for the hint, and the hint.
    fn wall_tools(&self, v: &mut View, [x, y, w, h]: Rect) -> (f64, f64, &'static str) {
        let walls = &self.looks.walls;
        let options = self.options();
        let mut end = x + w;
        let gear = [end - SMALL, y, SMALL, h];
        v.button(
            gear,
            if options { "photo" } else { "settings" },
            "",
            if options {
                Variant::Primary
            } else {
                Variant::Default
            },
            act(Do::Tab(
                if options {
                    "walls"
                } else {
                    "wallpaper|general"
                }
                .into(),
            )),
        );
        self.say(
            gear,
            if options {
                "Back to the pictures"
            } else {
                "Wallpaper settings"
            },
            if options {
                ""
            } else {
                "How pictures fit, their folders, transitions and the slideshow."
            },
        );
        end -= SMALL + SPACE_SM;
        if options {
            return (
                x,
                end,
                "How wallpapers fit the screen, where they come from and how they change.",
            );
        }
        let mut button = |v: &mut View, glyph: &str, title: &str, text: &str, go: Do| {
            let rect = [end - SMALL, y, SMALL, h];
            let go = match go {
                Do::Ask(Ask::Menu {
                    items,
                    chosen,
                    pick,
                    ..
                }) => Do::Ask(Ask::Menu {
                    at: rect,
                    items,
                    chosen,
                    pick,
                }),
                other => other,
            };
            v.button(rect, glyph, "", Variant::Default, act(go));
            self.say(rect, title, text);
            end -= SMALL + SPACE_SM;
        };
        button(
            v,
            "refresh",
            "Look again",
            "Reads the folder again.",
            Do::Look(Act::Refresh),
        );
        let orders = SORTS
            .iter()
            .enumerate()
            .map(|(i, (_, glyph, label))| Item {
                glyph: (*glyph).into(),
                ..Item::new(&i.to_string(), label)
            })
            .collect();
        button(
            v,
            SORTS[walls.sort].1,
            "Order",
            SORTS[walls.sort].2,
            Do::Ask(Ask::menu(
                [0.; 4],
                orders,
                &walls.sort.to_string(),
                Rc::new(|i| Do::Look(Act::Sort(i.parse().unwrap_or(0)))),
            )),
        );
        let starred = wallpapers::favorite(
            v.settings,
            &wallpapers::on_screen(v.settings, self.looks.monitor.as_ref()),
        )
        .is_some();
        button(
            v,
            if starred { "star-filled" } else { "star" },
            if starred {
                "Not a favorite any more"
            } else {
                "Keep this wallpaper as a favorite"
            },
            "Favorites come first, and bring back the colors they were kept with.",
            Do::Look(Act::Star(None)),
        );
        let label = v.c.line(v.font(FONT_CAPTION, 400), "Subfolders", None);
        let used = v.toggle(
            end,
            y + h / 2.,
            true,
            walls.flatten,
            Some(run(Act::Flatten)),
        );
        v.c.write(
            &label,
            end - used - SPACE_XS - label.w,
            y + (h - label.h) / 2.,
            v.settings.role("on_surface"),
        );
        self.say(
            [
                end - used - SPACE_XS - label.w,
                y,
                used + SPACE_XS + label.w,
                h,
            ],
            "Subfolders",
            "Shows the pictures of all folders below in one list.",
        );
        end -= used + SPACE_XS + label.w + SPACE_MD;
        let mut from = x;
        if walls.folders.len() > 1 {
            v.button(
                [from, y, SMALL, h],
                "arrow-big-up",
                "",
                Variant::Secondary,
                run(Act::Up),
            );
            self.say([from, y, SMALL, h], "Up", "Back to the folder above.");
            from += SMALL + SPACE_SM;
        }
        let find_w = 160f64.min(end - from);
        self.input(
            v,
            "find-walls",
            [from, y, find_w, h],
            &walls.query,
            "Search pictures…",
            FONT_BODY,
            Rc::new(|_| Do::Nothing),
        );
        (
            from + find_w + SPACE_MD,
            end,
            match (&self.looks.monitor, self.outputs.len()) {
                (Some(_), _) => "Choosing for the marked monitor. Click it again for all of them.",
                (None, 0 | 1) => "Point at a picture to try it on, and click to use it.",
                _ => "Choosing for all monitors. Click one above to choose for it alone.",
            },
        )
    }

    fn wall_cards(&self, v: &mut View, at: [f64; 3], area: Rect) -> f64 {
        let settings = v.settings;
        let walls = &self.looks.walls;
        if walls.shown.is_empty() {
            let folder = walls
                .folders
                .last()
                .map_or(String::new(), |f| f.display().to_string());
            v.blank(
                [at[0], at[1], at[2], area[3].min(180.)],
                "photo",
                "No pictures here",
                &if walls.query.is_empty() {
                    format!("{folder} has none. The gear lets you choose another folder.")
                } else {
                    "Try another word.".into()
                },
            );
            return at[1] + area[3].min(180.);
        }
        let names = settings.shell.panel.wallpaper_show_names;
        let monitor = self.looks.monitor.as_ref();
        let current = wallpapers::on_screen(settings, monitor);
        self.grid(
            v,
            at,
            area,
            (170., 0.56, if names { NAME } else { INSET }),
            walls.shown.len(),
            |v, i, rect| {
                let entry = &walls.shown[i];
                let [x, y, w, h] = rect;
                let frame = [x + INSET, y + INSET, w - 2. * INSET, h - INSET - if names { NAME } else { INSET }];
                let (hot, on) = (v.over(rect), !entry.folder && entry.path == current);
                let round = [settings.radius(6.); 4];
                let face = v.slab(rect, on, hot);
                v.c.fill(frame, round, settings.role("surface_variant"));
                let sign = |glyph: &str, ink: u32| {
                    v.c.glyph(style::glyph(glyph), 34., x + w / 2., frame[1] + frame[3] / 2., ink);
                };
                if entry.folder {
                    sign("folder", settings.role("primary"));
                } else {
                    match self.pictures.draw(v.c, &entry.path, frame, round) {
                        None => sign(
                            "hourglass-empty",
                            style::alpha(settings.role("on_surface"), 0.5),
                        ),
                        Some(false) => {
                            sign("photo-off", style::alpha(settings.role("on_surface"), 0.5))
                        }
                        Some(true) => (),
                    }
                    let kept = wallpapers::favorite(settings, &entry.path).is_some();
                    let star = [x + w - 34., y + 10., TOOL, TOOL];
                    if hot || kept {
                        v.c.fill(
                            star,
                            [settings.radius(6.); 4],
                            style::alpha(settings.role("surface"), 0.85),
                        );
                        v.c.glyph(
                            style::glyph(if kept { "star-filled" } else { "star" }),
                            FONT_BODY,
                            star[0] + 12.,
                            star[1] + 12.,
                            settings.role(if kept || v.over(star) {
                                "primary"
                            } else {
                                "on_surface"
                            }),
                        );
                        v.hits.push(bar::hit(star, run(Act::Star(Some(i)))));
                    }
                }
                if names {
                    let middle = y + h - NAME / 2.;
                    let mut room = w - 2. * SPACE_SM;
                    if on {
                        v.c.glyph(style::glyph("check"), FONT_BODY, x + w - SPACE_SM - 7., middle, face);
                        room -= 20.;
                    }
                    // The kind of file is only in the way here.
                    let name = Path::new(&entry.name).file_stem().filter(|_| !entry.folder);
                    let name = name.map_or(entry.name.as_str().into(), |n| n.to_string_lossy());
                    v.text(&name, (FONT_CAPTION, if on { 700 } else { 400 }), x + SPACE_SM, middle, room, face);
                }
                self.say(
                    rect,
                    &entry.name,
                    if entry.folder {
                        "Click to open the folder."
                    } else if on {
                        "In use."
                    } else {
                        ""
                    },
                );
                v.hits.push(bar::hit(rect, run(Act::Wall(i))));
                if hot && !entry.folder && !on {
                    let mut look = settings.look(None);
                    match monitor {
                        Some(name) => {
                            look.outputs.insert(name.clone(), entry.path.clone());
                        }
                        None => {
                            look.outputs.clear();
                            (look.wallpapers, look.index) = (vec![entry.path.clone()], 0);
                        }
                    }
                    let palette = if look.colors.is_from_picture() {
                        self.looks.palette(&look.colors, look.leading())
                    } else {
                        settings.palette.clone().map(Rc::new)
                    };
                    self.looks.trying.replace(Some(Shown {
                        name: entry.name.clone(),
                        look,
                        palette,
                        light: settings.light,
                    }));
                }
            },
        )
    }
}

impl Shell {
    /// Keeps the list of pictures in step with the monitor, the mode and the folder settings, and searches it as you type.
    pub(super) fn poll_looks(&mut self) {
        let Some(w) = &mut self.preferences else {
            return;
        };
        let page = &mut w.page;
        if page.page == "danger" && page.pictures.poll() {
            page.styles.iter().for_each(super::super::welcome::Desk::repaint);
            w.dirty = true;
        }
        if page.page != PAGE {
            return;
        }
        w.dirty |= page.pictures.poll() || page.looks.ready();
        if page
            .looks
            .monitor
            .as_ref()
            .is_some_and(|name| !page.outputs.iter().any(|o| o.name == *name))
        {
            page.looks.monitor = None;
            w.dirty = true;
        }
        if let Some(field) = &page.focus {
            if field.id == "find-colors" && page.looks.find != field.text {
                (page.looks.find, page.scroll, w.dirty) = (field.text.clone(), 0., true);
            }
            if field.id == "find-walls" && page.looks.walls.query != field.text {
                page.looks.walls.query.clone_from(&field.text);
                page.looks.walls.filter(&self.settings);
                (page.scroll, w.dirty) = (0., true);
            }
        }
        if page.look_tab() != 2 || page.options() {
            return;
        }
        let folder = self
            .settings
            .wallpaper_dir_of(page.looks.monitor.as_deref());
        if page.looks.walls.folders.first() != folder.as_ref() {
            page.looks.walls = Browser::open(&self.settings, page.looks.monitor.as_deref());
            (page.scroll, w.dirty) = (0., true);
        }
    }

    pub(super) fn look_act(&mut self, act: Act) {
        let done = self.do_look(act);
        let undo = self.look_undo.is_some();
        let Some(w) = &mut self.preferences else {
            return;
        };
        w.page.looks.undo = undo;
        w.page.notice = done.err().map(|err| (false, err.to_string()));
        w.dirty = true;
    }

    fn do_look(&mut self, act: Act) -> Result<()> {
        let Some(w) = &mut self.preferences else {
            return Ok(());
        };
        let page = &mut w.page;
        let state = &mut page.looks;
        let field = |id: &str, text: &str, commit: fn(String) -> Act| Field {
            id: id.into(),
            text: text.into(),
            cursor: text.len(),
            start: "\0".into(),
            commit: Rc::new(move |t| Do::Look(commit(t.into()))),
        };
        match act {
            Act::Apply(line) => return self.apply_look(&line),
            Act::Mode(mode) => {
                return self.restyle(&[(path("theme.mode"), Some(mode.into()))], None, vec![]);
            }
            Act::Style(id) => return self.use_style(id, None, None),
            Act::Welcome => {
                self.open(super::super::welcome::PANEL, "", None);
                return Ok(());
            }
            Act::Profile(name) => {
                let shown = page.profiles.iter().find(|(n, _)| *n == name);
                let seen = shown.and_then(|(_, plan)| Some(plan.as_ref().ok()?.lines.clone()));
                let seen = seen.ok_or("Look at what this profile does first.")?;
                let done = self.use_profile(&name, Some(&seen));
                if done.is_err() && let Some(w) = &mut self.preferences {
                    w.page.reload();
                }
                return done;
            }
            Act::Undo => return self.undo_look(),
            Act::Lead(name) => {
                return self.restyle(
                    &[(
                        path("theme.wallpaper_monitor"),
                        Some(name).filter(|n| !n.is_empty()).map(Into::into),
                    )],
                    None,
                    vec![],
                );
            }
            Act::Name(id) => {
                let themes = &self.settings.themes;
                let name = match &id {
                    Some(id) => themes
                        .presets
                        .iter()
                        .find(|p| p.id == *id)
                        .map(|p| p.name().to_owned())
                        .unwrap_or_default(),
                    None => String::new(),
                };
                page.focus = Some(field("look-name", &name, Act::Called));
                state.naming = Some(Naming {
                    id,
                    name,
                    bar: false,
                });
            }
            Act::Called(name) => {
                if let Some(naming) = &mut state.naming {
                    naming.name = name.trim().chars().take(LONGEST).collect();
                }
            }
            Act::Bar => {
                if let Some(naming) = &mut state.naming {
                    naming.bar = !naming.bar;
                }
            }
            Act::Cancel => state.naming = None,
            Act::Keep => {
                let Some(Naming { id, mut name, bar }) = state.naming.take() else {
                    return Ok(());
                };
                // Without a name, the one that was offered.
                if name.is_empty() && id.is_none() {
                    name = self
                        .settings
                        .themes
                        .free(&self.settings.theme.colors().title());
                }
                let taken = self.settings.themes.presets.iter().any(|p| {
                    id.as_ref().is_some_and(|id| p.id != *id)
                        && p.name().to_lowercase() == name.to_lowercase()
                });
                if name.is_empty() || taken {
                    state.naming = Some(Naming { id, name, bar });
                    return Ok(());
                }
                if let Some(id) = id {
                    return self.restyle(&[], Some(&|doc| Themes::rename(doc, &id, &name)), vec![]);
                }
                return self.keep_look(&name, bar);
            }
            Act::Update(id) => {
                let Some(look) = self.settings.themes.presets.iter().find(|p| p.id == id) else {
                    return Ok(());
                };
                let (name, bar) = (look.name().to_owned(), look.bar.is_some());
                return self.keep_look(&name, bar);
            }
            Act::Shift(id, by) => {
                return self.restyle(&[], Some(&|doc| Themes::shift(doc, &id, by)), vec![]);
            }
            Act::Remove(id) => {
                return self.restyle(&[], Some(&|doc| Themes::remove(doc, &id)), vec![]);
            }

            Act::Monitor(name) => {
                state.monitor = if state.monitor.as_ref() == Some(&name) || name.is_empty() {
                    None
                } else {
                    Some(name)
                };
                if page.look_tab() != 2 || page.options() {
                    page.tabs.insert(PAGE.into(), "walls".into());
                    page.scroll = 0.;
                }
            }
            Act::Wall(i) => {
                let Some(entry) = state.walls.shown.get(i).cloned() else {
                    return Ok(());
                };
                if entry.folder {
                    state.walls.folders.push(entry.path);
                    state.walls.query.clear();
                    state.walls.reload(&self.settings);
                    page.scroll = 0.;
                } else {
                    let monitor = state.monitor.clone();
                    return self.restyle(
                        &wallpapers::choice(&self.settings, &entry.path, monitor.as_deref()),
                        None,
                        vec![],
                    );
                }
            }
            Act::Star(i) => {
                let path = match i {
                    Some(i) => state.walls.shown.get(i).map(|e| e.path.clone()),
                    None => Some(wallpapers::on_screen(
                        &self.settings,
                        state.monitor.as_ref(),
                    )),
                };
                let Some(path) = path else { return Ok(()) };
                let list: Vec<toml::Value> = wallpapers::toggled(&self.settings, &path)
                    .into_iter()
                    .map(Into::into)
                    .collect();
                // Not a change of the look, so it is not what Undo takes back.
                settings::save(&[("wallpaper.favorite", list.into())])?;
                self.message("config-reload");
                if let Some(w) = &mut self.preferences {
                    w.page.looks.walls.filter(&self.settings);
                }
            }
            Act::Up => {
                if state.walls.folders.len() > 1 {
                    state.walls.folders.pop();
                    state.walls.reload(&self.settings);
                    page.scroll = 0.;
                }
            }
            Act::Flatten => {
                state.walls.flatten = !state.walls.flatten;
                state.walls.reload(&self.settings);
                page.scroll = 0.;
                return state.walls.remember();
            }
            Act::Sort(i) => {
                state.walls.sort = i.min(SORTS.len() - 1);
                state.walls.reload(&self.settings);
                page.scroll = 0.;
                return state.walls.remember();
            }
            Act::Refresh => {
                page.pictures.clear();
                state.walls.reload(&self.settings);
            }

            Act::Mine => {
                state.mine = !state.mine;
                page.scroll = 0.;
            }
            Act::New => {
                let colors = self.settings.theme.colors();
                let palette = self
                    .settings
                    .palette
                    .clone()
                    .or_else(|| colors.palette(None))
                    .ok_or("There are no colors to start from.")?;
                let name = free("My theme", &state.names, None);
                state.editor = Some(Editor {
                    name,
                    was: None,
                    palette,
                    light: self.settings.light,
                });
                page.scroll = 0.;
            }
            Act::Edit(source, name) => {
                let colors = Colors::new(&source, &name);
                let palette = state
                    .palette(&colors, Some(&self.settings.leading()))
                    .ok_or("These colors can't be read.")?;
                let own = source == "custom";
                let name = if own {
                    name
                } else {
                    free(
                        &if colors.is_from_picture() {
                            "From wallpaper".into()
                        } else {
                            format!("{name} copy")
                        },
                        &state.names,
                        None,
                    )
                };
                state.editor = Some(Editor {
                    was: own.then(|| name.clone()),
                    name,
                    palette: (*palette).clone(),
                    light: self.settings.light,
                });
                page.scroll = 0.;
            }
            Act::Title(name) => {
                if let Some(editor) = &mut state.editor {
                    editor.name = tidy(&name);
                }
            }
            Act::Dark(dark) => {
                if let Some(editor) = &mut state.editor {
                    editor.light = !dark;
                }
            }
            Act::Paint(role, hex) => {
                if let Some(editor) = &mut state.editor {
                    let mode = &mut editor.palette[if editor.light { "light" } else { "dark" }];
                    mode[role] = hex.into();
                    // Colours made for terminals would no longer match. Without them they follow the others.
                    if let Some(all) = mode.as_object_mut() {
                        all.remove("terminal");
                    }
                }
            }
            Act::Discard => state.editor = None,
            Act::Save => {
                let Some(editor) = &state.editor else {
                    return Ok(());
                };
                let name = free(&tidy(&editor.name), &state.names, editor.was.as_deref());
                let dir = settings::own_palettes()?;
                let mut files = vec![(
                    dir.join(format!("{name}.json")),
                    Some(serde_json::to_vec_pretty(&editor.palette)?),
                )];
                let was = editor.was.clone().filter(|was| *was != name);
                if let Some(was) = &was {
                    files.push((dir.join(format!("{was}.json")), None));
                }
                let changes = Colors::new("custom", &name).changes();
                // Looks that use it follow a new name.
                let follow = |doc: &mut Value| {
                    for look in doc["themes"].as_array_mut().into_iter().flatten() {
                        if look["source"] == "custom" && look["palette"].as_str() == was.as_deref()
                        {
                            look["palette"] = name.clone().into();
                        }
                    }
                };
                self.restyle(
                    &changes,
                    if was.is_some() { Some(&follow) } else { None },
                    files,
                )?;
                if let Some(w) = &mut self.preferences {
                    w.page.looks.editor = None;
                }
            }
            Act::Delete(name) => {
                let used = Colors::new("custom", &name);
                if let Some(look) = self
                    .settings
                    .themes
                    .presets
                    .iter()
                    .find(|p| p.colors == used)
                {
                    return Err(format!(
                        "{} uses these colors. Delete that look or give it others first.",
                        look.name()
                    )
                    .into());
                }
                let mut changes: Vec<Change> = vec![];
                if self.settings.theme.colors() == used {
                    changes = Colors::new(
                        "builtin",
                        if self.settings.theme.builtin.is_empty() {
                            settings::DEFAULT_PALETTE
                        } else {
                            &self.settings.theme.builtin
                        },
                    )
                    .changes();
                }
                return self.restyle(
                    &changes,
                    None,
                    vec![(settings::own_palettes()?.join(format!("{name}.json")), None)],
                );
            }
        }
        Ok(())
    }

    fn keep_look(&mut self, name: &str, bar: bool) -> Result<()> {
        let bar = if bar {
            Some(settings::bar_copy(&self.settings.bar_id)?)
        } else {
            None
        };
        let look = self.settings.look(bar);
        self.restyle(&[], Some(&|doc| Themes::keep(doc, name, &look)), vec![])
    }
}

#[test]
fn monitors_keep_their_places() {
    let (left, right) = ([0, 0, 1920, 1080], [1920, 0, 1080, 1920]);
    let [a, b] = arrange(&[left, right], [10., 10., 300., 100.])[..] else {
        panic!()
    };
    assert!(a[0] + a[2] < b[0] && a[2] > b[2] && a[3] < b[3]);
    for [x, y, w, h] in [a, b] {
        assert!(x >= 10. && y >= 10. && x + w <= 310. && y + h <= 110.);
    }
}

#[test]
fn a_palette_gets_a_name_that_can_be_a_file() {
    assert_eq!(
        (tidy("../a/b"), tidy(" . "), tidy("Swamp")),
        ("-a-b".into(), "My theme".into(), "Swamp".into())
    );
    let taken = [vec!["Swamp".into()], vec!["Nord".into()]];
    assert_eq!(
        (
            free("nord", &taken, None),
            free("Swamp", &taken, Some("Swamp"))
        ),
        ("nord 2".into(), "Swamp".into())
    );
}
