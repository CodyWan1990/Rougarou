//! What opens over the page: lists of choices, the colour picker and sheets with settings of their own.
use super::super::{
    draw::Rect,
    style::{self, *},
    ui::Action,
    view::{Variant, View},
};
use super::{
    Act, Page,
    catalog::{self, Control, Kind, Row, tr},
    controls::{SMALL, TALL, act},
    store,
};
use std::{
    path::{Path as File, PathBuf},
    rc::Rc,
};
use toml::Value;

pub type Pick = Rc<dyn Fn(&str) -> Act>;

#[derive(Clone, Default)]
pub struct Item {
    pub value: String,
    pub label: String,
    pub note: String,
    pub glyph: String,
    pub swatches: Vec<u32>,
    pub icon: Option<Rc<super::super::draw::Icon>>,
}

impl Item {
    pub fn new(value: &str, label: &str) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            ..Self::default()
        }
    }
}

#[derive(Clone)]
pub enum Ask {
    /// Choices below the control they belong to.
    Menu {
        at: Rect,
        items: Vec<Item>,
        chosen: String,
        pick: Pick,
    },
    /// Choices to search, in the middle of the window. `free` takes what was typed as one of them.
    Search {
        title: String,
        items: Vec<Item>,
        chosen: String,
        pick: Pick,
        free: bool,
    },
    /// Every glyph of the font, in a grid.
    Glyphs {
        chosen: String,
        category: String,
        pick: Pick,
    },
    /// Hue, saturation and value, 0–1.
    Color {
        hsv: [f64; 3],
        pick: Pick,
    },
    Sheet(Sheet),
    Form(Form),
    /// What a key on the keyboard map should do. The map draws it below its keys, so it covers nothing.
    Key {
        chord: String,
        tab: usize,
        items: Vec<Item>,
        chosen: String,
        pick: Pick,
    },
}

/// Something to fill in. What was typed goes to the shell with the name in `act`.
#[derive(Clone, Default)]
pub struct Form {
    pub title: String,
    pub note: String,
    pub blanks: Vec<Blank>,
    pub act: String,
    /// What was wrong with it the last time.
    pub error: String,
}

#[derive(Clone, Default)]
pub struct Blank {
    pub label: &'static str,
    pub value: String,
    pub secret: bool,
}

impl Form {
    pub fn new(act: &str, title: &str, note: &str, blanks: &[(&'static str, &str, bool)]) -> Self {
        Self {
            title: title.into(),
            note: note.into(),
            act: act.into(),
            blanks: blanks
                .iter()
                .map(|&(label, value, secret)| Blank {
                    label,
                    value: value.into(),
                    secret,
                })
                .collect(),
            error: String::new(),
        }
    }
}

#[derive(Clone)]
pub enum Sheet {
    Widget(String),
    Entry(Control),
    Group,
    Export,
}

/// An open popup, with its search text, highlighted choice and scroll position.
pub struct Open {
    pub ask: Ask,
    pub query: String,
    pub selected: usize,
    pub scroll: f64,
    /// Shows only what was changed where the page does not, and the other way around.
    pub changed: bool,
}

impl Ask {
    pub fn menu(at: Rect, items: Vec<Item>, chosen: &str, pick: Pick) -> Self {
        Self::Menu {
            at,
            items,
            chosen: chosen.into(),
            pick,
        }
    }

    pub fn search(title: &str, items: Vec<Item>, chosen: &str, pick: Pick) -> Self {
        Self::Search {
            title: title.into(),
            items,
            chosen: chosen.into(),
            pick,
            free: false,
        }
    }

    pub fn color(start: u32, pick: Pick) -> Self {
        Self::Color {
            hsv: hsv(start),
            pick,
        }
    }

    pub fn glyphs(now: &str, pick: Pick) -> Self {
        Self::Glyphs {
            chosen: now.into(),
            category: String::new(),
            pick,
        }
    }

    /// The folder `now` is in, or the one it names.
    pub fn files(now: &str, folder: bool, pick: Pick) -> Self {
        let start = super::super::settings::expand(now);
        let home = std::env::home_dir().unwrap_or("/".into());
        let dir = if now.is_empty() {
            home
        } else if start.is_dir() {
            start
        } else {
            start
                .parent()
                .filter(|p| p.is_dir())
                .map(File::to_path_buf)
                .unwrap_or(home)
        };
        Self::folder(dir, folder, pick)
    }

    fn folder(dir: PathBuf, folder: bool, pick: Pick) -> Self {
        let mut entries: Vec<_> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Some((!e.path().is_dir(), e.file_name().into_string().ok()?)))
            .filter(|(file, name)| !name.starts_with('.') && !(folder && *file))
            .collect();
        entries.sort_by_key(|(file, name)| (*file, name.to_lowercase()));
        let item = |name: &str, glyph: &str, label: &str| Item {
            glyph: glyph.into(),
            ..Item::new(name, label)
        };
        let mut items = vec![];
        if folder {
            items.push(item(".", "check", "Use this folder"));
        }
        if dir.parent().is_some() {
            items.push(item("..", "folder-up", ".."));
        }
        items.extend(
            entries
                .iter()
                .map(|(file, name)| item(name, if *file { "file" } else { "folder" }, name)),
        );
        let title = format!(
            "{}  ·  {}",
            tr(if folder {
                "settings.controls.path-browse.folder-title"
            } else {
                "settings.controls.path-browse.file-title"
            }),
            dir.display()
        );
        Self::search(
            &title,
            items,
            "",
            Rc::new(move |name| {
                let path = match name {
                    "." => dir.clone(),
                    ".." => dir.parent().unwrap_or(&dir).to_path_buf(),
                    name => dir.join(name),
                };
                if name != "." && path.is_dir() {
                    Act::Ask(Self::folder(path, folder, pick.clone()))
                } else {
                    pick(&path.to_string_lossy())
                }
            }),
        )
    }
}

impl Open {
    pub fn new(ask: Ask) -> Self {
        let selected = match &ask {
            Ask::Menu { items, chosen, .. } | Ask::Search { items, chosen, .. } => {
                items.iter().position(|i| i.value == *chosen).unwrap_or(0)
            }
            _ => 0,
        };
        let mut open = Self {
            ask,
            query: String::new(),
            selected,
            scroll: 0.,
            changed: false,
        };
        open.scroll = (selected as f64 - 3.).max(0.) * open.pitch();
        if let Ask::Glyphs { chosen, .. } = &open.ask {
            open.scroll = open
                .glyphs()
                .iter()
                .position(|n| n == chosen)
                .map_or(0., |i| ((i / ACROSS) as f64 - 2.).max(0.) * PITCH);
        }
        open
    }

    pub fn pitch(&self) -> f64 {
        match &self.ask {
            Ask::Menu { .. } => SMALL,
            Ask::Search { items, .. } if items.iter().any(|i| !i.note.is_empty()) => 64.,
            _ => TALL + SPACE_XS,
        }
    }

    /// The glyphs left after searching.
    pub fn glyphs(&self) -> Vec<&'static str> {
        let Ask::Glyphs { category, .. } = &self.ask else {
            return vec![];
        };
        let query = self.query.trim().to_lowercase();
        style::glyphs()
            .iter()
            .filter(|(name, kind)| {
                (category.is_empty() || kind == category) && name.contains(&query)
            })
            .map(|g| g.0)
            .collect()
    }

    /// The choices left after searching.
    pub fn items(&self) -> Vec<Item> {
        match &self.ask {
            Ask::Menu { items, .. } => items.clone(),
            Ask::Search { items, free, .. } => {
                let mut left = matching(items, &self.query);
                if *free
                    && !self.query.trim().is_empty()
                    && !left.iter().any(|i| i.value == self.query.trim())
                {
                    left.push(Item::new(self.query.trim(), self.query.trim()));
                }
                left
            }
            Ask::Key { items, tab, .. } => {
                let mut left = matching(items, &self.query);
                // A command that was typed comes before the ones that look like it.
                let line = self.query.trim();
                if *tab == super::keys::COMMAND && !line.is_empty() {
                    left.retain(|i| i.value != line);
                    left.insert(
                        0,
                        Item {
                            glyph: "terminal-2".into(),
                            note: "Run this".into(),
                            ..Item::new(line, line)
                        },
                    );
                }
                left
            }
            _ => vec![],
        }
    }

    pub fn pick(&self, value: &str) -> Act {
        match &self.ask {
            Ask::Menu { pick, .. }
            | Ask::Search { pick, .. }
            | Ask::Glyphs { pick, .. }
            | Ask::Key { pick, .. } => pick(value),
            // What was typed last counts, although the button was drawn before.
            Ask::Color { pick, hsv } => pick(&hex(rgb(*hsv))),
            Ask::Sheet(_) | Ask::Form(_) => Act::Nothing,
        }
    }

    pub fn searches(&self) -> bool {
        matches!(
            self.ask,
            Ask::Search { .. } | Ask::Glyphs { .. } | Ask::Key { .. }
        )
    }
}

/// The items with every word of `query`.
fn matching(items: &[Item], query: &str) -> Vec<Item> {
    let query = query.trim().to_lowercase();
    let mut left: Vec<_> = items
        .iter()
        .filter(|i| {
            query.split_whitespace().all(|word| {
                [&i.label, &i.value, &i.note]
                    .iter()
                    .any(|t| t.to_lowercase().contains(word))
            })
        })
        .cloned()
        .collect();
    // Names that start with what was typed are the likeliest.
    if !query.is_empty() {
        left.sort_by_key(|i| !i.label.to_lowercase().starts_with(&query));
    }
    left
}

pub fn hsv(color: u32) -> [f64; 3] {
    let [r, g, b] = [16, 8, 0].map(|s| f64::from(color >> s & 255) / 255.);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let range = max - min;
    let hue = if range == 0. {
        0.
    } else if max == r {
        ((g - b) / range).rem_euclid(6.)
    } else if max == g {
        (b - r) / range + 2.
    } else {
        (r - g) / range + 4.
    };
    [hue / 6., if max == 0. { 0. } else { range / max }, max]
}

fn hex(color: u32) -> String {
    style::hex(color)
}

/// The glyph grid: tiles in a row, and from one row to the next.
pub const ACROSS: usize = 8;
pub const PITCH: f64 = (540. - 2. * SPACE_SM - 6. - SPACE_SM + SPACE_XS) / ACROSS as f64;

pub fn rgb([h, s, v]: [f64; 3]) -> u32 {
    let part = |n: f64| {
        let k = (n + h * 6.) % 6.;
        v - v * s * k.min(4. - k).clamp(0., 1.)
    };
    [5., 3., 1.]
        .iter()
        .fold(255, |all, n| all << 8 | (part(*n) * 255.).round() as u32)
}

/// Marks what must not be shown while it is typed.
pub const SECRET: &str = "form-secret-";

fn field_id(i: usize, secret: bool) -> String {
    format!("{}{i}", if secret { SECRET } else { "form-" })
}

impl Page {
    /// Draws the topmost popup over the page. Its hits come first, then one that closes it.
    pub fn popup(&self, v: &mut View, open: &Open, w: f64, h: f64) {
        let settings = v.settings;
        let frame = |v: &View, rect: Rect| {
            let round = [settings.radius(14.); 4];
            if settings.shell.popup_shadows {
                v.c.shadow(rect, round, 20., (0., 6.), 0x78000000);
            }
            v.c.fill(rect, round, settings.role("surface") | 0xff00_0000);
            super::super::frame::glow(v.c, settings, rect, round);
            if settings.shell.popup_borders {
                v.c.border(rect, round, 1., settings.role("outline"));
            }
        };
        let card;
        match &open.ask {
            Ask::Menu { at, chosen, .. } => {
                let items = open.items();
                let tall = items.len().min(6) as f64 * SMALL + 2. * SPACE_XS;
                let below = at[1] + at[3] + SPACE_XS;
                let top = if below + tall <= h {
                    below
                } else {
                    (at[1] - SPACE_XS - tall).max(SPACE_XS)
                };
                let widest = items
                    .iter()
                    .map(|i| v.c.line(v.font(FONT_BODY, 400), &i.label, None).w)
                    .fold(0., f64::max);
                let check = if items.iter().any(|i| i.value == *chosen) {
                    FONT_BODY + SPACE_SM
                } else {
                    0.
                };
                let extra = if items.iter().any(|i| !i.swatches.is_empty()) {
                    24.
                } else {
                    0.
                };
                let wide = (widest
                    + check
                    + extra
                    + 2. * SPACE_SM
                    + 2. * SPACE_XS
                    + if items.len() > 6 { 14. } else { 0. })
                .max(at[2])
                .min(w - 2. * SPACE_SM);
                card = [at[0].min(w - wide - SPACE_SM), top, wide, tall];
                frame(v, card);
                let area = [
                    card[0] + SPACE_XS,
                    top + SPACE_XS,
                    wide - 2. * SPACE_XS,
                    tall - 2. * SPACE_XS,
                ];
                let limit = v.scroll(area, open.scroll, items.len() > 6, |v, x, mut y, w| {
                    for (i, item) in items.iter().enumerate() {
                        self.choice(
                            v,
                            [x, y, w, SMALL],
                            item,
                            i == open.selected,
                            item.value == *chosen,
                            act(Act::Pick(item.value.clone())),
                        );
                        y += SMALL;
                    }
                    y
                });
                self.limits.borrow_mut()[2] = limit;
            }
            Ask::Search { title, chosen, .. } => {
                let (wide, tall) = (420f64.min(w - 32.), 380f64.min(h - 32.));
                card = [(w - wide) / 2., (h - tall) / 2., wide, tall];
                frame(v, card);
                let (left, room) = (card[0] + SPACE_SM, wide - 2. * SPACE_SM);
                let mut y = self.header(v, [left, card[1] + SPACE_SM, room], title, None);
                self.query_box(
                    v,
                    [left, y, room, TALL],
                    &open.query,
                    tr("ui.controls.search-picker.placeholder"),
                );
                y += TALL + SPACE_SM;
                let items = open.items();
                let area = [left, y, room, card[1] + tall - SPACE_SM - y];
                let pitch = open.pitch();
                let full = items.len() as f64 * pitch;
                if items.is_empty() {
                    v.text(
                        tr("ui.controls.search-picker.empty"),
                        (FONT_BODY, 400),
                        left + SPACE_SM,
                        y + TALL / 2.,
                        room,
                        settings.role("on_surface_variant"),
                    );
                }
                let limit = v.scroll(area, open.scroll, full > area[3], |v, x, mut y, w| {
                    for (i, item) in items.iter().enumerate() {
                        let tall = pitch - SPACE_XS;
                        // Long lists, such as the glyphs, are only laid out where they show.
                        if y + tall > area[1] && y < area[1] + area[3] {
                            self.choice(
                                v,
                                [x, y, w, tall],
                                item,
                                i == open.selected,
                                item.value == *chosen,
                                act(Act::Pick(item.value.clone())),
                            );
                        }
                        y += tall + SPACE_XS;
                    }
                    y
                });
                self.limits.borrow_mut()[2] = limit;
            }
            Ask::Glyphs {
                chosen, category, ..
            } => {
                let (wide, tall) = (540f64.min(w - 32.), 540f64.min(h - 32.));
                card = [(w - wide) / 2., (h - tall) / 2., wide, tall];
                frame(v, card);
                let (left, room, bottom) = (
                    card[0] + SPACE_SM,
                    wide - 2. * SPACE_SM,
                    card[1] + tall - SPACE_SM - TALL,
                );
                let y = self.heading(
                    v,
                    [left, card[1] + SPACE_SM, room],
                    tr("ui.dialogs.glyph-picker.title"),
                );
                self.query_box(
                    v,
                    [left, y, room - 180. - SPACE_SM, TALL],
                    &open.query,
                    tr("ui.dialogs.glyph-picker.search-placeholder"),
                );
                let all = tr("ui.dialogs.glyph-picker.all-categories");
                let kinds: std::collections::BTreeSet<_> =
                    style::glyphs().iter().map(|g| g.1).collect();
                let items = std::iter::once(Item::new("", all))
                    .chain(kinds.into_iter().map(|k| Item::new(k, k)))
                    .collect();
                let label = if category.is_empty() { all } else { category };
                self.dropdown(
                    v,
                    [left + room - 180., y, 180., TALL],
                    label,
                    items,
                    category,
                    Rc::new(|k| Act::Category(k.into())),
                );
                let names = open.glyphs();
                let area = [
                    left,
                    y + TALL + SPACE_MD,
                    room,
                    bottom - SPACE_MD - y - TALL - SPACE_MD,
                ];
                let each = |w: f64| (w + SPACE_XS) / ACROSS as f64;
                let full =
                    names.len().div_ceil(ACROSS) as f64 * each(room - 6. - SPACE_SM) - SPACE_XS;
                let limit = v.scroll(area, open.scroll, full > area[3], |v, x, y, w| {
                    let pitch = each(w);
                    // Only the rows that show are drawn, of the hundreds there are.
                    let first = ((area[1] - y) / pitch).floor().max(0.) as usize * ACROSS;
                    let count = ((area[3] / pitch).ceil() as usize + 1) * ACROSS;
                    for (i, name) in names.iter().enumerate().skip(first).take(count) {
                        let rect = [
                            x + (i % ACROSS) as f64 * pitch,
                            y + (i / ACROSS) as f64 * pitch,
                            pitch - SPACE_XS,
                            pitch - SPACE_XS,
                        ];
                        let ink = v.tile(rect, 6., settings.role("primary"), name == chosen, v.over(rect));
                        v.c.glyph(
                            style::glyph(name),
                            28.,
                            rect[0] + rect[2] / 2.,
                            rect[1] + rect[3] / 2.,
                            ink,
                        );
                        v.hits.push(super::super::bar::hit(
                            rect,
                            act(Act::Choose(name.to_string())),
                        ));
                    }
                    y + names.len().div_ceil(ACROSS) as f64 * pitch - SPACE_XS
                });
                self.limits.borrow_mut()[2] = limit;
                self.answers(
                    v,
                    left + room,
                    bottom,
                    names
                        .contains(&chosen.as_str())
                        .then(|| Act::Pick(chosen.clone())),
                );
            }
            Ask::Color { hsv, .. } => {
                let wide = 440f64.min(w - 32.);
                let (room, caption) = (wide - 2. * SPACE_SM, v.height(FONT_CAPTION));
                let fields = caption + 2. + SMALL;
                let around =
                    2. * SPACE_SM + SMALL + 2. * SPACE_MD + 2. * SPACE_SM + 12. + fields + TALL;
                // Square, unless the window is too low for that.
                let side = room.min(h - 32. - around).max(60.);
                let tall = side + around;
                card = [(w - wide) / 2., ((h - tall) / 2.).max(0.), wide, tall];
                frame(v, card);
                let left = card[0] + SPACE_SM;
                let y = self.heading(
                    v,
                    [left, card[1] + SPACE_SM, room],
                    tr("settings.dialogs.color-picker.title"),
                );
                let area = [left, y, room, side];
                v.c.gradient(
                    area,
                    [0.; 4],
                    false,
                    &[(0., 0xffff_ffff), (1., rgb([hsv[0], 1., 1.]))],
                );
                v.c.gradient(area, [0.; 4], true, &[(0., 0), (1., 0xff00_0000)]);
                v.c.border(area, [0.; 4], 1., settings.role("outline"));
                let bar = [left, y + side + SPACE_SM, room, 12.];
                let stops: Vec<_> = (0..=6)
                    .map(|i| (f64::from(i) / 6., rgb([f64::from(i % 6) / 6., 1., 1.])))
                    .collect();
                v.c.gradient(bar, [0.; 4], false, &stops);
                let dot = [
                    left + (hsv[1] * room - 12.).clamp(0., room - 24.),
                    y + ((1. - hsv[2]) * side - 12.).clamp(0., side - 24.),
                    24.,
                    24.,
                ];
                v.c.border(dot, [12.; 4], 2.5, 0xffff_ffff);
                let dot = [
                    left + (hsv[0] * room - 10.).clamp(0., room - 20.),
                    bar[1] - 4.,
                    20.,
                    20.,
                ];
                v.c.fill(dot, [10.; 4], rgb([hsv[0], 1., 1.]));
                v.c.border(dot, [10.; 4], 2., 0xffff_ffff);
                v.hits
                    .push(super::super::bar::hit(area, act(Act::Tint(area, false))));
                v.hits.push(super::super::bar::hit(
                    [left, bar[1] - 4., room, 20.],
                    act(Act::Tint(bar, true)),
                ));
                let color = rgb(*hsv);
                let (mut x, line) = (left, bar[1] + 12. + SPACE_SM);
                for (i, (name, wide)) in [("Hex", 108.), ("R", 56.), ("G", 56.), ("B", 56.)]
                    .into_iter()
                    .enumerate()
                {
                    v.text(
                        name,
                        (FONT_CAPTION, 400),
                        x,
                        line + caption / 2.,
                        wide,
                        settings.role("on_surface_variant"),
                    );
                    let shift = 24 - 8 * i as u32;
                    let now = if i == 0 {
                        hex(color)
                    } else {
                        (color >> shift & 255).to_string()
                    };
                    let commit: Pick = if i == 0 {
                        Rc::new(|t| Act::Hex(t.into()))
                    } else {
                        Rc::new(move |t| {
                            t.trim().parse::<u32>().map_or_else(
                                |_| Act::Fail(format!("\"{t}\" is not a number.")),
                                |n| Act::Hex(hex(color & !(255 << shift) | n.min(255) << shift)),
                            )
                        })
                    };
                    self.input(
                        v,
                        name,
                        [x, line + caption + 2., wide, SMALL],
                        &now,
                        "",
                        FONT_CAPTION,
                        commit,
                    );
                    x += wide + SPACE_SM;
                }
                self.answers(
                    v,
                    left + room,
                    line + fields + SPACE_MD,
                    Some(Act::Pick(String::new())),
                );
            }
            Ask::Key { .. } => return,
            Ask::Form(form) => card = self.fill_in(v, form, (w, h), &frame),
            Ask::Sheet(sheet) => card = self.sheet(v, sheet, open, w, h, &frame),
        }
        v.hits.push(super::super::bar::hit(card, act(Act::Nothing)));
        v.hits
            .push(super::super::bar::hit([0., 0., w, h], act(Act::Dismiss)));
    }

    /// Where to type what to look for. It has the keyboard while its popup is open.
    pub fn query_box(&self, v: &View, rect: Rect, query: &str, hint: &str) {
        v.field(rect, query, hint, 1., true);
    }

    fn fill_in(
        &self,
        v: &mut View,
        form: &Form,
        (w, h): (f64, f64),
        frame: &dyn Fn(&View, Rect),
    ) -> Rect {
        let settings = v.settings;
        let (caption, soft) = (v.height(FONT_CAPTION), settings.role("on_surface_variant"));
        let wide = 420f64.min(w - 32.);
        let room = wide - 2. * SPACE_MD;
        let (said, ink) = if form.error.is_empty() {
            (&form.note, soft)
        } else {
            (&form.error, settings.role("error"))
        };
        let note = v.c.block(v.font(FONT_CAPTION, 400), said, room, 5);
        let over = if said.is_empty() {
            0.
        } else {
            note.h + SPACE_MD
        };
        let each = caption + SPACE_XS + TALL + SPACE_SM;
        let tall = 2. * SPACE_MD
            + SMALL
            + SPACE_MD
            + over
            + form.blanks.len() as f64 * each
            + SPACE_SM
            + TALL;
        let card = [(w - wide) / 2., ((h - tall) / 2.).max(0.), wide, tall];
        v.c.fill(
            [0., 0., w, h],
            [0.; 4],
            style::alpha(settings.role("shadow"), 0.38),
        );
        frame(v, card);
        let left = card[0] + SPACE_MD;
        let mut y = self.heading(v, [left, card[1] + SPACE_MD, room], &form.title);
        if over > 0. {
            v.c.write(&note, left, y, ink);
            y += over;
        }
        for (i, blank) in form.blanks.iter().enumerate() {
            v.text(
                blank.label,
                (FONT_CAPTION, 400),
                left,
                y + caption / 2.,
                room,
                soft,
            );
            self.input(
                v,
                &field_id(i, blank.secret),
                [left, y + caption + SPACE_XS, room, TALL],
                &blank.value,
                "",
                FONT_BODY,
                Rc::new(move |text| Act::Blank(i, text.into())),
            );
            y += each;
        }
        self.answers(v, left + room, y + SPACE_SM, Some(Act::Submit));
        card
    }

    /// Moves the keyboard to a field of the open form.
    pub fn fill(&mut self, i: usize) {
        let Some(Open {
            ask: Ask::Form(form),
            ..
        }) = self.asks.last()
        else {
            return;
        };
        let Some(blank) = form.blanks.get(i) else {
            return;
        };
        self.focus = Some(super::Field {
            id: field_id(i, blank.secret),
            text: blank.value.clone(),
            cursor: blank.value.len(),
            start: blank.value.clone(),
            commit: Rc::new(move |text| Act::Blank(i, text.into())),
        });
    }

    /// The title of a dialog. Returns where its contents start.
    fn heading(&self, v: &mut View, [x, y, w]: [f64; 3], title: &str) -> f64 {
        let close = v.settings.shell.show_close_buttons;
        if close {
            v.button(
                [x + w - SMALL, y, SMALL, SMALL],
                "close",
                "",
                Variant::Default,
                act(Act::Dismiss),
            );
        }
        v.text(
            title,
            (FONT_TITLE, 700),
            x,
            y + SMALL / 2.,
            w - SMALL - SPACE_SM,
            v.settings.role("primary"),
        );
        y + SMALL + SPACE_MD
    }

    /// Cancel and Apply, ending at `right`.
    fn answers(&self, v: &mut View, mut right: f64, y: f64, apply: Option<Act>) {
        for (key, variant, run) in [
            ("common.actions.apply", Variant::Primary, apply),
            (
                "common.actions.cancel",
                Variant::Secondary,
                Some(Act::Dismiss),
            ),
        ] {
            let label = tr(key);
            let wide = v.wide("", label).max(92.);
            v.wide_button(
                [right - wide, y, wide, TALL],
                "",
                label,
                variant,
                run.map(act),
            );
            right -= wide + SPACE_SM;
        }
    }

    /// The fields of a list's entry, each with its name above. Returns where they end.
    fn form(&self, v: &mut View, control: &Control, mut x: f64, mut y: f64, mut w: f64) -> f64 {
        let Some(draft) = &self.store.draft else {
            return y;
        };
        let settings = v.settings;
        let (caption, muted) = (v.height(FONT_CAPTION), settings.role("on_surface_variant"));
        let at = |key: &str| vec!["#".to_string(), key.to_string()];
        let held = |key: &str| draft.table.get(key).map(store::text).unwrap_or_default();
        let set = |key: &str, value: Option<Value>| Act::Set(vec![(at(key), value)]);
        let name = |v: &mut View, key: &str, x: f64, y: f64| {
            v.text(
                tr(key),
                (FONT_CAPTION, 400),
                x,
                y + caption / 2.,
                400.,
                muted,
            )
        };
        let gap = if *control == Control::Session {
            SPACE_SM
        } else {
            SPACE_MD
        };
        let mut start = y;
        if *control == Control::Session {
            let (own, action) = (held("glyph"), held("action"));
            let shown = if own.is_empty() {
                super::super::session::about(&action).map_or("terminal", |a| a.1)
            } else {
                &own
            };
            let side = name(v, "settings.session-actions.glyph-label", x, y).max(TALL);
            let top = y + caption + SPACE_SM;
            let (now, pick): (_, Pick) = (
                own.clone(),
                Rc::new(move |g| {
                    Act::Set(vec![(vec!["#".into(), "glyph".into()], Some(g.into()))])
                }),
            );
            v.tool(
                [x, top, TALL, TALL],
                shown,
                FONT_BODY,
                "",
                Variant::Default,
                Some(act(Act::Open(Rc::new(move || {
                    Ask::glyphs(&now, pick.clone())
                })))),
            );
            let mut wide = side;
            if !own.is_empty() {
                let label = tr("settings.session-actions.clear-glyph");
                let button = v.button_width("", label);
                v.button(
                    [x + TALL + SPACE_XS, top, button, TALL],
                    "",
                    label,
                    Variant::Ghost,
                    act(set("glyph", Some("".into()))),
                );
                wide = wide.max(TALL + SPACE_XS + button);
            }
            start = top + TALL;
            x += wide + SPACE_MD;
            w -= wide + SPACE_MD;
        }
        // A setting on one line, with its switch at the end.
        let switch = |v: &mut View, label: &str, y: f64, on: bool, run: Option<Act>| {
            v.text(
                label,
                (FONT_BODY, 400),
                x,
                y + SMALL / 2.,
                w,
                settings.role("on_surface"),
            );
            v.toggle(x + w, y + SMALL / 2., false, on, run.map(act))
        };
        for row in entry(control, draft.index.is_none())
            .iter()
            .filter(|r| r.visible(&self.store))
        {
            let key = row.path[1].as_str();
            match (&row.control, key) {
                (Control::Toggle, _) => {
                    if key == "show_toast" {
                        name(v, "settings.notifications.filter.flags-label", x, y);
                        y += caption + SPACE_SM;
                    }
                    let on = draft
                        .table
                        .get(key)
                        .and_then(Value::as_bool)
                        .unwrap_or(key != "bypass_dnd");
                    switch(v, &row.title, y, on, Some(set(key, Some((!on).into()))));
                    // The flags stand closer together than the fields.
                    y += SMALL + SPACE_SM;
                    continue;
                }
                (Control::Multi(options), _) => {
                    // An empty list lets all of them through, and one always stays.
                    let listed = self.store.strings(&row.path);
                    let on = |id: &String| listed.is_empty() || listed.contains(id);
                    let left = options.iter().filter(|(id, _)| on(id)).count();
                    v.text(
                        &row.title,
                        (FONT_CAPTION, 400),
                        x,
                        y + caption / 2.,
                        w,
                        muted,
                    );
                    y += caption;
                    for (id, label) in options {
                        y += SPACE_SM;
                        let next: Vec<_> = options
                            .iter()
                            .map(|(o, _)| o)
                            .filter(|o| on(o) != (*o == id))
                            .cloned()
                            .collect();
                        let next = if next.len() == options.len() {
                            vec![]
                        } else {
                            next
                        };
                        let run = if on(id) && left == 1 {
                            Act::Nothing
                        } else {
                            set(key, Some(next.into()))
                        };
                        switch(v, label, y, on(id), Some(run));
                        y += SMALL;
                    }
                }
                (_, "override_duration") => {
                    let now = draft.table.get(key).and_then(Value::as_integer);
                    let value = now.unwrap_or(6000);
                    let toggle = switch(
                        v,
                        &row.title,
                        y + 3.,
                        now.is_some(),
                        Some(set(key, now.is_none().then(|| value.into()))),
                    );
                    let wide = self.stepper(v, " ms", (0, 3_600_000));
                    let range = if now.is_some() {
                        (0, 3_600_000, 1000)
                    } else {
                        (value, value, 0)
                    };
                    self.step(
                        v,
                        [x + w - toggle - SPACE_SM - wide, y, wide, TALL],
                        &row.path,
                        value,
                        &format!("{value} ms"),
                        range,
                    );
                    y += TALL;
                }
                (_, "shortcut") => {
                    let left =
                        x + name(
                            v,
                            "settings.session-actions.shortcut-label",
                            x,
                            y + (SMALL - caption) / 2.,
                        ) + SPACE_XS;
                    let now = held(key);
                    let record = super::Record::Setting(row.path.clone(), now.clone());
                    let recording = self.recording.as_ref().is_some_and(|(r, _)| *r == record);
                    self.recorder(
                        v,
                        [left, y, 220., SMALL],
                        (!now.is_empty()).then_some(&now),
                        tr("settings.controls.keybind.unset-placeholder"),
                        recording,
                        record,
                    );
                    if !now.is_empty() {
                        self.icon(
                            v,
                            [left + 220. + SPACE_XS, y, SMALL, SMALL],
                            "close",
                            Some(set(key, Some("".into()))),
                        );
                    }
                    y += SMALL;
                }
                _ => {
                    v.text(
                        &row.title,
                        (FONT_CAPTION, 400),
                        x,
                        y + caption / 2.,
                        w,
                        muted,
                    );
                    y += caption
                        + if *control == Control::Session && key == "action" {
                            SPACE_SM
                        } else {
                            SPACE_XS
                        };
                    if key == "countdown_seconds" {
                        let value = self
                            .store
                            .get(&row.path)
                            .as_ref()
                            .and_then(store::number)
                            .unwrap_or(0.)
                            .round()
                            .clamp(0., 60.) as i64;
                        self.step(
                            v,
                            [x, y, w, TALL],
                            &row.path,
                            value,
                            &format!("{value}s"),
                            (0, 60, 1),
                        );
                    } else {
                        self.control(v, row, [x, y, w, TALL]);
                    }
                    y += TALL;
                }
            }
            y += gap;
        }
        y = (y - gap).max(start);
        if *control == Control::Session {
            return y;
        }
        y += SPACE_MD;
        let typed = self
            .focus
            .as_ref()
            .is_some_and(|f| f.id.starts_with("#.match") && !f.text.trim().is_empty());
        v.wide_button(
            [x, y, w, TALL],
            "check",
            tr("common.actions.apply"),
            Variant::Default,
            (typed || ready(draft)).then(|| act(Act::Add)),
        );
        y + TALL
    }

    /// A popup's title and close button. Returns where its contents start.
    fn header(&self, v: &mut View, [x, y, w]: [f64; 3], title: &str, trash: Option<Act>) -> f64 {
        v.button(
            [x + w - SMALL, y, SMALL, SMALL],
            "close",
            "",
            Variant::Default,
            act(Act::Dismiss),
        );
        let mut room = w - SMALL - SPACE_SM;
        if let Some(trash) = trash {
            room -= SMALL + SPACE_SM;
            let sure = self.confirm.as_deref() == Some("trash");
            v.button(
                [x + room + SPACE_SM, y, SMALL, SMALL],
                if sure { "check" } else { "trash" },
                "",
                Variant::Destructive,
                act(Act::Confirm("trash".into(), Rc::new(trash))),
            );
        }
        v.text(
            title,
            (FONT_TITLE, 700),
            x,
            y + SMALL / 2.,
            room,
            v.settings.role("on_surface"),
        );
        y + SMALL + SPACE_SM
    }

    fn choice(
        &self,
        v: &mut View,
        rect @ [x, y, w, h]: Rect,
        item: &Item,
        selected: bool,
        chosen: bool,
        action: Action,
    ) {
        let settings = v.settings;
        let hot = v.over(rect);
        let (ink, tint) = v.pick(rect, selected, hot);
        let mut left = x + SPACE_SM;
        if !item.glyph.is_empty() {
            let icon = if chosen && !selected { settings.role("primary") } else { tint };
            v.c.glyph(style::glyph(&item.glyph), 16., left + 8., y + h / 2., icon);
            left += 16. + SPACE_SM;
        }
        if let Some(icon) = &item.icon {
            v.c.picture(icon, left, y + (h - 24.) / 2., 24., 1.);
            left += 24. + SPACE_SM;
        }
        if let [color] = item.swatches[..] {
            v.c.fill([left, y + h / 2. - 7., 14., 14.], [7.; 4], color);
            v.c.border(
                [left, y + h / 2. - 7., 14., 14.],
                [7.; 4],
                1.5,
                settings.role("outline"),
            );
            left += 14. + SPACE_SM;
        }
        let mut right = x + w - SPACE_SM;
        if chosen {
            v.c.glyph(
                style::glyph("check"),
                FONT_BODY,
                right - FONT_BODY / 2.,
                y + h / 2.,
                if selected { tint } else { settings.role("primary") },
            );
            right -= FONT_BODY + SPACE_SM;
        }
        if item.swatches.len() > 1 {
            for color in item.swatches.iter().rev() {
                right -= 18.;
                v.c.fill([right, y + h / 2. - 8., 18., 16.], [0.; 4], *color);
            }
            right -= SPACE_SM;
        }
        if item.note.is_empty() {
            v.text(
                &item.label,
                (FONT_BODY, 400),
                left,
                y + h / 2.,
                right - left,
                ink,
            );
        } else {
            let note =
                v.c.block(v.font(FONT_CAPTION, 400), &item.note, right - left, 2);
            let middle = y + (h - note.h) / 2.;
            v.text(
                &item.label,
                (FONT_BODY, 700),
                left,
                middle,
                right - left,
                ink,
            );
            v.c.write(
                &note,
                left,
                middle + v.height(FONT_BODY) / 2.,
                if hot || selected {
                    ink
                } else {
                    settings.role("on_surface_variant")
                },
            );
        }
        v.hits.push(super::super::bar::hit(rect, action));
    }

    fn sheet(
        &self,
        v: &mut View,
        sheet: &Sheet,
        open: &Open,
        w: f64,
        h: f64,
        frame: &dyn Fn(&View, Rect),
    ) -> Rect {
        let draft = self.store.draft.as_ref();
        let ((title, glyph), trash) = match sheet {
            Sheet::Widget(id) => (catalog::widget(&self.store, id), None),
            Sheet::Group => (
                (
                    tr("settings.entities.widget.group.title").into(),
                    "stack-2".into(),
                ),
                None,
            ),
            Sheet::Export => (
                (tr("settings.export-config.title").into(), "download".into()),
                None,
            ),
            Sheet::Entry(control) => (
                (
                    draft.map(|d| self.about(control, d)).unwrap_or_default(),
                    "adjustments".into(),
                ),
                draft.filter(|d| d.index.is_some()).map(|_| Act::Remove),
            ),
        };
        let rows = match sheet {
            Sheet::Widget(id) => catalog::widget_rows(&self.store, id),
            Sheet::Group => groups(),
            Sheet::Entry(_) | Sheet::Export => vec![],
        };
        let widget = matches!(sheet, Sheet::Widget(_));
        let kind = match sheet {
            Sheet::Widget(id) => self.store.kind(id),
            _ => String::new(),
        };
        let only = self.changed_only != open.changed;
        // A widget is set up in parts, except when only what was changed is shown.
        let shows = |r: &Row| {
            r.visible(&self.store)
                && (!r.advanced || self.advanced() || only)
                && !(widget && only && !self.changed(r))
        };
        // Parts with nothing to set are left out.
        let parts: Vec<usize> = (0..3)
            .filter(|p| {
                rows.iter()
                    .any(|r| !r.idle && shows(r) && super::benches::section(&kind, r) == *p)
            })
            .collect();
        let part = (widget && !only).then(|| {
            let first = parts.first().copied().unwrap_or(super::benches::BASICS);
            Some(open.selected).filter(|p| parts.contains(p)).unwrap_or(first)
        });
        let last = part.is_none() || part >= parts.last().copied();
        let body = |v: &mut View, x: f64, mut y: f64, w: f64| {
            if let Sheet::Entry(control) = sheet {
                return self.form(v, control, x, y, w);
            }
            if let Sheet::Export = sheet {
                for (key, full) in [("merged-user", false), ("full-effective", true)] {
                    let label = tr("settings.export-config.export");
                    let button = v.wide("", label);
                    let note = v.c.block(
                        v.font(FONT_CAPTION, 400),
                        tr(&format!("settings.export-config.{key}-description")),
                        w - button - SPACE_MD,
                        5,
                    );
                    let line = v.height(FONT_BODY);
                    v.text(
                        tr(&format!("settings.export-config.{key}-title")),
                        (FONT_BODY, 700),
                        x,
                        y + line / 2.,
                        w - button,
                        v.settings.role("on_surface"),
                    );
                    v.c.write(
                        &note,
                        x,
                        y + line + SPACE_XS,
                        v.settings.role("on_surface_variant"),
                    );
                    v.wide_button(
                        [x + w - button, y, button, TALL],
                        "",
                        label,
                        Variant::Default,
                        act(Act::Export(full)),
                    );
                    y += line + SPACE_XS + note.h + SPACE_MD;
                }
                return y;
            }
            let visible: Vec<_> = rows
                .iter()
                .filter(|r| {
                    shows(r)
                        // What does nothing yet would only be in the way.
                        && part.is_none_or(|p| !r.idle && super::benches::section(&kind, r) == p)
                })
                .collect();
            let mut visible = visible;
            if let Sheet::Widget(id) = sheet {
                let own = self.store.own_look(id);
                if !own.is_empty() {
                    let follow = act(Act::Set(own));
                    y = self.filtered(v, "Has its own look", "Follow the bar", follow, [x, y, w]) + SPACE_SM;
                }
            }
            if let Sheet::Widget(id) = sheet
                && let Some(part) = part
            {
                // Every kind has a place of its own to set it up in, and what that leaves out follows as rows.
                y = self.bench(v, id, &rows, part, &mut visible, [x, y, w]) + SPACE_MD;
            }
            for group in visible.chunk_by(|a, b| a.group == b.group) {
                let name = &group[0].group;
                // What all widgets have in common waits below what is the widget's own.
                let folds = name == "actions"
                    || part == Some(super::benches::MORE)
                        && ["presentation", "behavior"].contains(&name.as_str());
                let id = format!("widget-{name}");
                let open = !folds || self.unfolded(&id);
                // In a part of a widget's panel only what folds needs a name.
                if !name.is_empty() && (folds || part.is_none()) {
                    let middle = y + SMALL / 2.;
                    v.text(
                        tr(&format!("settings.entities.widget.settings.groups.{name}")),
                        (FONT_BODY, 700),
                        x + SPACE_XS,
                        middle,
                        w - SMALL,
                        v.settings.role("primary"),
                    );
                    if folds {
                        v.c.glyph(
                            style::glyph(if open { "chevron-up" } else { "chevron-down" }),
                            FONT_BODY,
                            x + w - FONT_BODY,
                            middle,
                            v.settings.role("on_surface_variant"),
                        );
                        v.hits.push(super::super::bar::hit(
                            [x, y, w, SMALL],
                            act(Act::Group(id)),
                        ));
                    }
                    y += SMALL + SPACE_XS;
                }
                if open {
                    // Under More that goes without saying.
                    let calm: Vec<_> = group
                        .iter()
                        .map(|row| {
                            let mut row = (*row).clone();
                            row.advanced &= part.is_none();
                            row
                        })
                        .collect();
                    let group = &calm.iter().collect::<Vec<_>>();
                    y = if widget && name == "actions" && w >= 640. {
                        self.mouse(v, group, [x, y, w])
                    } else {
                        self.board(v, group, [x, y, w])
                    } + SPACE_SM;
                }
            }
            if let Sheet::Widget(id) = sheet {
                y = if only {
                    self.filtered(v, super::page::ONLY_CHANGED, "Show all", act(Act::ChangedOnly), [x, y, w])
                } else {
                    self.kept_back(v, rows.iter(), [x, y, w])
                };
                if last {
                    y = self.widget_tools(v, id, x, y + SPACE_SM, w);
                    y = self.widget_reset(v, id, x, y, w);
                }
            }
            y
        };
        // As tall as its contents, up to the window's height.
        let wide = if matches!(sheet, Sheet::Export) {
            560.
        } else {
            (w * 0.75).clamp(640., 820.)
        }
        .min(w - 48.);
        let (pad, room) = (12. + SPACE_SM, wide - 2. * (12. + SPACE_SM));
        // Measured away from its place, where the pointer would touch the wrong things.
        let pointer = v.pointer.take();
        let natural = v.measure(|v| body(v, 0., 0., room));
        v.pointer = pointer;
        let tabbed = part.filter(|_| parts.len() > 1);
        let tabs = if tabbed.is_some() { TALL + SPACE_MD } else { 0. };
        let around = 2. * pad + SMALL + SPACE_SM + tabs;
        // The parts of a widget differ in height, and their tabs should stay under the pointer.
        let top = part.map(|_| (h * 0.06).max(24.));
        let tall = (natural + around).min(h - 2. * top.unwrap_or(24.));
        let top = top.unwrap_or((h - tall) / 2.);
        let card = [(w - wide) / 2., top, wide, tall];
        v.c.fill(
            [0., 0., w, h],
            [0.; 4],
            style::alpha(v.settings.role("shadow"), 0.38),
        );
        frame(v, card);
        let left = card[0] + pad;
        v.badge(
            [left, card[1] + pad, SMALL],
            &glyph,
            v.settings.role("primary"),
            true,
        );
        let y = self.header(
            v,
            [
                left + SMALL + SPACE_MD,
                card[1] + pad,
                room - SMALL - SPACE_MD,
            ],
            &title,
            trash,
        );
        if let Some(part) = tabbed {
            let items = [
                ("adjustments", "Basics"),
                ("palette", "Look"),
                ("dots", "More"),
            ];
            let items: Vec<_> = items
                .into_iter()
                .enumerate()
                .filter(|(i, _)| parts.contains(i))
                .map(|(i, (glyph, label))| (glyph, label, act(Act::Part(i))))
                .collect();
            let chosen = parts.iter().position(|p| *p == part);
            v.tabs([left, y, room, TALL], &items, chosen, true, false);
        }
        let area = [left, y + tabs, room, tall - around];
        let limit = v.scroll(area, open.scroll, natural > area[3] + 0.5, body);
        self.limits.borrow_mut()[2] = limit;
        card
    }

    /// What an entry's sheet is called.
    fn about(&self, control: &Control, draft: &store::Draft) -> String {
        let held = |key: &str| draft.table.get(key).map(store::text).unwrap_or_default();
        let name = match draft.index {
            Some(i) => self
                .store
                .entries(&draft.list)
                .get(i)
                .map(|e| e.0.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or(held("name")),
            None => held("name"),
        };
        match control {
            Control::Idle if held("action") != "command" => tr(&format!(
                "settings.idle.behavior.kind.{}",
                held("action").replace('_', "-")
            ))
            .into(),
            Control::Idle => name,
            Control::Filters if draft.index.is_none() => {
                tr("settings.notifications.filter.add-title").into()
            }
            Control::Filters => [
                held("match"),
                name,
                tr("settings.notifications.filter.unnamed").into(),
            ]
            .into_iter()
            .find(|t| !t.is_empty())
            .unwrap_or_default(),
            _ => super::controls::summary(control, &(name, draft.table.clone())),
        }
    }
}

/// Whether an entry says enough to be added: a filter must look for something, a search action do something.
pub fn ready(draft: &store::Draft) -> bool {
    let empty = |key| draft.table.get(key).is_some_and(|t| store::text(t).trim().is_empty());
    if draft.table.contains_key("pattern") && (empty("pattern") || empty("command")) {
        return false;
    }
    !draft.table.contains_key("match_content")
        || ["match", "match_content"].iter().any(|key| {
            draft
                .table
                .get(*key)
                .is_some_and(|t| !store::text(t).trim().is_empty())
        })
}

fn plain(key: &str, title: &str, control: Control, when: &str) -> Row {
    Row::new(vec!["#".into(), key.into()], tr(title), control, when)
}

/// The settings of an entry in a list.
fn entry(control: &Control, new: bool) -> Vec<Row> {
    let command = |hint: &str| Control::Text {
        hint: tr(hint).into(),
        kind: Kind::Command,
    };
    let line = |hint: &str| Control::Text {
        hint: tr(hint).into(),
        kind: Kind::Plain,
    };
    let number = |max: f64| Control::Number {
        min: 0.,
        max,
        hint: "0".into(),
    };
    let pick = |prefix: &str, ids: &[(&str, &str)]| Control::Pick {
        options: ids
            .iter()
            .map(|(id, key)| {
                (Value::from(*id), {
                    let key = format!("{prefix}.{key}");
                    let text = tr(&key);
                    if text == key {
                        id.replace('_', " ")
                    } else {
                        text.into()
                    }
                })
            })
            .collect(),
        joined: false,
    };
    match control {
        Control::Searches => {
            let name = |end: &str| format!("settings.widgets.search-action.{end}");
            vec![
                plain("name", &name("name"), line(""), ""),
                plain("pattern", &name("pattern"), line(&name("pattern-placeholder")), ""),
                plain("command", &name("command"), line(&name("command-placeholder")), ""),
                plain("regex", &name("regex"), Control::Toggle, ""),
                plain("terminal", &name("terminal"), Control::Toggle, ""),
            ]
        }
        Control::Session => {
            let mut custom = pick(
                "session.actions",
                &[
                    ("lock", "lock"),
                    ("logout", "logout"),
                    ("suspend", "suspend"),
                    ("lock_and_suspend", "lock-and-suspend"),
                    ("reboot", "reboot"),
                    ("shutdown", "shutdown"),
                    ("command", "command"),
                ],
            );
            if let Control::Pick { options, .. } = &mut custom
                && let Some(last) = options.last_mut()
            {
                last.1 = tr("common.states.custom").into();
            }
            vec![
                plain(
                    "action",
                    "settings.session-actions.kind-section-label",
                    custom,
                    "",
                ),
                plain(
                    "label",
                    "settings.session-actions.label-field",
                    line("settings.session-actions.label-placeholder"),
                    "",
                ),
                plain(
                    "command",
                    "settings.session-actions.command-label",
                    command("settings.session-actions.command-placeholder"),
                    "!#.action=command",
                ),
                plain(
                    "command",
                    "settings.session-actions.command-label",
                    command("settings.session-actions.command-required-placeholder"),
                    "#.action=command",
                ),
                plain(
                    "variant",
                    "settings.session-actions.variant-label",
                    pick(
                        "settings.session-actions.variant",
                        &[
                            "default",
                            "primary",
                            "secondary",
                            "destructive",
                            "outline",
                            "ghost",
                        ]
                        .map(|v| (v, v)),
                    ),
                    "",
                ),
                plain(
                    "shortcut",
                    "settings.session-actions.shortcut-label",
                    line("settings.controls.keybind.unset-placeholder"),
                    "",
                ),
                plain(
                    "countdown_seconds",
                    "settings.session-actions.countdown-seconds-label",
                    number(60.),
                    "",
                ),
            ]
        }
        Control::Idle => {
            let mut rows = vec![
                plain(
                    "action",
                    "settings.idle.behavior.kind-section-label",
                    pick(
                        "settings.idle.behavior.kind",
                        &[
                            ("lock", "lock"),
                            ("screen_off", "screen-off"),
                            ("suspend", "suspend"),
                            ("lock_and_suspend", "lock-and-suspend"),
                            ("command", "custom"),
                        ],
                    ),
                    "",
                ),
                plain(
                    "timeout",
                    "settings.idle.behavior.timeout-label",
                    number(86400.),
                    "",
                ),
                plain(
                    "locked_timeout",
                    "settings.idle.behavior.locked-timeout-label",
                    number(86400.),
                    "#.action=screen_off",
                ),
                plain(
                    "command",
                    "settings.idle.behavior.command-label",
                    command("settings.idle.behavior.command-placeholder"),
                    "#.action=command",
                ),
                plain(
                    "resume_command",
                    "settings.idle.behavior.resume-command-label",
                    command("settings.idle.behavior.resume-command-placeholder"),
                    "",
                ),
            ];
            if new {
                rows.insert(
                    1,
                    plain(
                        "name",
                        "settings.idle.behavior.name-label",
                        line("settings.idle.behavior.name-placeholder"),
                        "#.action=command",
                    ),
                );
            }
            rows
        }
        _ => {
            let urgencies = ["low", "normal", "critical"].map(|u| {
                (
                    u.into(),
                    tr(&format!("settings.options.notification-urgency.{u}")).into(),
                )
            });
            let mut rows = vec![
                plain(
                    "match",
                    "settings.notifications.filter.match-label",
                    line("settings.notifications.filter.match-placeholder"),
                    "",
                ),
                plain(
                    "match_content",
                    "settings.notifications.filter.match-content-label",
                    line("settings.notifications.filter.match-content-placeholder"),
                    "",
                ),
                plain(
                    "allowed_urgencies",
                    "settings.notifications.filter.allowed-urgencies-label",
                    Control::Multi(urgencies.into()),
                    "",
                ),
            ];
            for (key, label) in [
                ("show_toast", "show-toast"),
                ("save_history", "save-history"),
                ("play_sound", "play-sound"),
                ("bypass_dnd", "bypass-dnd"),
                ("allow_permanent", "allow-permanent"),
            ] {
                rows.push(plain(
                    key,
                    &format!("settings.notifications.filter.{label}"),
                    Control::Toggle,
                    "",
                ));
            }
            rows.push(plain(
                "override_duration",
                "settings.notifications.filter.override-duration",
                Control::Number {
                    min: 0.,
                    max: 600_000.,
                    hint: "ms".into(),
                },
                "",
            ));
            rows
        }
    }
}

/// The look of a capsule that holds several widgets.
fn groups() -> Vec<Row> {
    let none = Some(tr("settings.options.theme-role.default").to_string());
    let slider = |min: f64, max: f64, step: f64| Control::Slider {
        min,
        max,
        step,
        int: false,
        suffix: String::new(),
    };
    let maybe = |max: i64| Control::Maybe {
        min: 0,
        max,
        fallback: vec!["#".into(), "padding".into()],
        unset: tr("common.states.auto").into(),
    };
    let ends = ["start", "end"].map(|e| {
        (
            Value::from(e),
            tr(&format!("settings.options.accordion-direction.{e}")).to_string(),
        )
    });
    [
        ("fill", "fill", Control::Color(None), ""),
        ("foreground", "foreground", Control::Color(none.clone()), ""),
        ("border", "border", Control::Color(none), ""),
        (
            "border_width",
            "border-width",
            slider(0., 8., 0.5),
            "#.border",
        ),
        ("radius", "radius", maybe(80), ""),
        ("opacity", "opacity", slider(0., 1., 0.05), ""),
        ("padding", "padding", slider(0., 40., 1.), ""),
        ("widget_spacing", "widget-spacing", maybe(80), ""),
        ("accordion", "accordion", Control::Toggle, ""),
        (
            "accordion_direction",
            "accordion-direction",
            Control::Pick {
                options: ends.into(),
                joined: true,
            },
            "#.accordion",
        ),
    ]
    .into_iter()
    .map(|(key, label, control, when)| {
        let mut row = plain(
            key,
            &format!("settings.entities.widget.group.{label}"),
            control,
            when,
        );
        row.note = tr(&format!(
            "settings.entities.widget.group.{label}-description"
        ))
        .into();
        row
    })
    .collect()
}

/// The settings a new entry starts with.
pub fn blank(control: &Control) -> toml::Table {
    let text = match control {
        Control::Searches => {
            "enabled=true\nname=''\npattern=''\ncommand=''\nregex=false\nterminal=false"
        }
        Control::Session => {
            "action='command'\nenabled=true\ncommand=\"notify-send 'Rougarou' 'Custom session entry'\"\nlabel=''\nglyph=''\nshortcut=''\ncountdown_seconds=0.0\nvariant='default'"
        }
        Control::Idle => {
            "action='command'\nenabled=false\ntimeout=600.0\nlocked_timeout=0.0\ncommand=''\nresume_command=''\nname='idle-behavior'"
        }
        _ => {
            "name='filter'\nenabled=true\nmatch=''\nmatch_content=''\nshow_toast=true\nsave_history=true\nplay_sound=true\nbypass_dnd=false\nallow_permanent=true\nallowed_urgencies=[]"
        }
    };
    toml::from_str(text).expect("a new entry")
}

/// The look a new capsule starts with.
pub fn capsule(id: &str, members: &[String]) -> toml::Table {
    let mut table: toml::Table = toml::from_str("enabled=true\nfill='surface_variant'\nborder_width=1.0\nopacity=1.0\npadding=6.0\naccordion=false\naccordion_direction='end'").expect("a new capsule");
    table.insert("id".into(), id.into());
    table.insert("members".into(), members.to_vec().into());
    table
}

#[test]
fn colours_survive_the_picker_and_lists_can_be_searched() {
    for color in [
        0xff00_0000,
        0xffff_ffff,
        0xffff_8800,
        0xff12_ab34,
        0xffbd_93f9,
        0xff33_33cc,
    ] {
        assert_eq!(rgb(hsv(color)), color, "{color:x}");
    }
    let mut open = Open::new(Ask::Search {
        title: String::new(),
        items: vec![Item::new("a", "Fira Sans"), Item::new("b", "Sans Serif")],
        chosen: "b".into(),
        pick: Rc::new(|_| Act::Nothing),
        free: true,
    });
    assert_eq!(open.selected, 1);
    open.query = "sans".into();
    assert_eq!(
        open.items()
            .iter()
            .map(|i| i.label.as_str())
            .collect::<Vec<_>>(),
        ["Sans Serif", "Fira Sans", "sans"]
    );
    for control in [Control::Session, Control::Idle, Control::Filters, Control::Searches] {
        let table = blank(&control);
        for row in entry(&control, true) {
            assert!(!row.title.starts_with("settings."), "{}", row.title);
            assert!(
                table.contains_key(&row.path[1]) || row.path[1] == "override_duration",
                "{}",
                row.path[1]
            );
        }
    }
    assert!(
        groups()
            .iter()
            .all(|r| !r.title.starts_with("settings.") && !r.note.starts_with("settings."))
    );
}
