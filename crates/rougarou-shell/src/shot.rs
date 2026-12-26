//! The screenshot tool: every monitor frozen, with a window, a monitor or an area to choose, draw on and deliver.
//! Its behaviour comes from Revenant's ScreenshotSelector. Everything is in the logical pixels of one monitor.
use super::{
    capture::{Config, Deliver},
    draw::{Rect, Shape, Tool},
    preferences::catalog::tr,
    style::{FONT_BODY, FONT_CAPTION, SPACE_SM},
    ui::Action,
    view::{Variant, View},
    *,
};
use smithay_client_toolkit::seat::pointer::{CursorIcon, PointerEvent, PointerEventKind};

pub type Point = (f64, f64);
/// Left, top, right and bottom.
pub type Area = [i32; 4];

const INKS: [&str; 5] = ["error", "tertiary", "primary", "secondary", "on_surface"];
const TOOLS: [(Tool, &str, &str); 5] = [
    (Tool::Select, "arrows-move", "bar.screenshot.tool-select"),
    (Tool::Pen, "pencil", "bar.screenshot.tool-pen"),
    (Tool::Arrow, "arrow-up-right", "bar.screenshot.tool-arrow"),
    (Tool::Rectangle, "square", "bar.screenshot.tool-rectangle"),
    (Tool::Marker, "highlight", "bar.screenshot.tool-marker"),
];
const HANDLES: [(i32, i32); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
];
const BUTTON: f64 = 30.;
const GAP: f64 = 4.;
const PAD: f64 = 6.;
const NAME: f64 = 380.;
/// Two clicks this close together, in milliseconds, count as one double click.
const DOUBLE: u32 = 400;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Tool(Tool),
    Ink(usize),
    Undo,
    Finish(Deliver),
    /// Films the selection from here on.
    Record,
    Named,
    Back,
    Freeze,
    Cancel,
    Nothing,
}

pub struct Screen {
    pub name: String,
    pub size: (i32, i32),
    /// Without one the screen itself shows, to be drawn on.
    pub image: Option<wallpaper::Image>,
    /// Topmost first.
    pub windows: Vec<Area>,
    pub shapes: Vec<Shape>,
}

/// What the pressed button is doing.
#[derive(Clone, Copy)]
enum Press {
    New(Point, bool),
    Move(Point, Area),
    Resize((i32, i32), Area),
    Draw,
}

pub struct Shot {
    pub screens: Vec<Screen>,
    /// The screen that the areas below are on.
    pub at: usize,
    pub selection: Option<Area>,
    hover: Option<Area>,
    dragged: Option<Area>,
    pointer: Option<Point>,
    press: Option<Press>,
    /// The last press that could become a double click.
    click: Option<(u32, Point)>,
    pub tool: Tool,
    ink: usize,
    drawing: Option<Shape>,
    /// What happens once the name is typed. The name is the shell's `query`.
    pub naming: Option<Deliver>,
}

fn contains([l, t, r, b]: Area, (x, y): Point) -> bool {
    x >= l.into() && x < r.into() && y >= t.into() && y < b.into()
}

/// The area between two corners in any order, on whole pixels of the screen.
fn between(a: Point, b: Point, (w, h): (i32, i32)) -> Area {
    let on = |n: f64, room: i32| (n.round() as i32).clamp(0, room);
    [
        on(a.0.min(b.0), w),
        on(a.1.min(b.1), h),
        on(a.0.max(b.0), w),
        on(a.1.max(b.1), h),
    ]
}

/// An area moved, but not off the screen.
fn moved([l, t, r, b]: Area, (dx, dy): (i32, i32), (w, h): (i32, i32)) -> Area {
    let (dx, dy) = (dx.min(w - r).max(-l), dy.min(h - b).max(-t));
    [l + dx, t + dy, r + dx, b + dy]
}

/// The same area with one of its handles at a point. `None` when that leaves too little.
fn resized(
    [l, t, r, b]: Area,
    (hx, hy): (i32, i32),
    (x, y): Point,
    size: (i32, i32),
) -> Option<Area> {
    let side = |low: i32, high: i32, h: i32, at: f64| {
        (
            if h < 0 { at } else { low.into() },
            if h > 0 { at } else { high.into() },
        )
    };
    let ((left, right), (top, bottom)) = (side(l, r, hx, x), side(t, b, hy, y));
    Some(between((left, top), (right, bottom), size)).filter(large)
}

fn large(&[l, t, r, b]: &Area) -> bool {
    r - l >= 3 && b - t >= 3
}

fn handle([l, t, r, b]: Area, (hx, hy): (i32, i32)) -> Point {
    let on = |low: i32, high: i32, h: i32| {
        f64::from(low) + f64::from(high - low) * f64::from(h + 1) / 2.
    };
    (on(l, r, hx), on(t, b, hy))
}

/// Where the toolbar goes: below the selection, or above, or inside.
fn beside([_, t, r, b]: Area, (w, h): Point, (sw, sh): (i32, i32)) -> Point {
    const AWAY: f64 = 10.;
    let (t, r, b, sw, sh) = (
        f64::from(t),
        f64::from(r),
        f64::from(b),
        f64::from(sw),
        f64::from(sh),
    );
    let y = if b + AWAY + h <= sh {
        b + AWAY
    } else if t - AWAY - h >= 0. {
        t - AWAY - h
    } else {
        b - h - AWAY
    };
    ((r - w).min(sw - w - 8.).max(8.).round(), y.max(0.).round())
}

impl Screen {
    fn whole(&self) -> Area {
        [0, 0, self.size.0, self.size.1]
    }

    fn under(&self, at: Point) -> Option<Area> {
        self.windows
            .iter()
            .copied()
            .chain([self.whole()])
            .find(|a| contains(*a, at))
    }

    /// An area of the screen in pixels of its picture.
    fn pixels(&self, [l, t, r, b]: Area) -> Option<Area> {
        let image = self.image.as_ref()?;
        let on = |n: i32, room: i32, pixels: i32| {
            (i64::from(n.clamp(0, room)) * i64::from(pixels) / i64::from(room.max(1))) as i32
        };
        Some([
            on(l, self.size.0, image.w),
            on(t, self.size.1, image.h),
            on(r, self.size.0, image.w),
            on(b, self.size.1, image.h),
        ])
    }

    /// The picture inside an area, with what was drawn on it.
    fn cut(&self, area: Area) -> Option<wallpaper::Image> {
        let (image, [l, t, r, b]) = (self.image.as_ref()?, self.pixels(area)?);
        if r <= l || b <= t {
            return None;
        }
        let rows = image
            .pixels
            .chunks_exact(image.w as usize)
            .take(b as usize)
            .skip(t as usize);
        let mut out = wallpaper::Image {
            w: r - l,
            h: b - t,
            pixels: rows
                .flat_map(|row| &row[l as usize..r as usize])
                .copied()
                .collect(),
        };
        let scale = (
            f64::from(image.w) / f64::from(self.size.0),
            f64::from(image.h) / f64::from(self.size.1),
        );
        draw::ink_crop(&mut out, (l, t), scale, &self.shapes);
        Some(out)
    }
}

/// One thing in the toolbar.
enum Item {
    Button(&'static str, Option<Act>, String, bool),
    Wide(&'static str, &'static str, Act, String, Variant),
    Ink(usize),
    Rule,
}

impl Item {
    fn width(&self, v: &View) -> f64 {
        match self {
            Item::Button(..) => BUTTON,
            Item::Wide(glyph, label, ..) => v.wide(glyph, label),
            Item::Ink(_) => 22.,
            Item::Rule => 1.,
        }
    }
}

impl Shot {
    pub fn new(screens: Vec<Screen>, at: usize) -> Self {
        Self {
            screens,
            at,
            selection: None,
            hover: None,
            dragged: None,
            pointer: None,
            press: None,
            click: None,
            tool: Tool::Select,
            ink: 0,
            drawing: None,
            naming: None,
        }
    }

    /// Selects all of the current screen.
    pub fn whole(mut self, tool: Tool) -> Self {
        (self.selection, self.tool) = (Some(self.screens[self.at].whole()), tool);
        self
    }

    fn screen(&self) -> &Screen {
        &self.screens[self.at]
    }

    /// Whether this draws on the screen itself, which cannot be delivered.
    pub fn live(&self) -> bool {
        self.screen().image.is_none()
    }

    /// The selected part, once there is one.
    pub fn cut(&self) -> Option<wallpaper::Image> {
        self.screen().cut(self.selection?)
    }

    /// Takes what is highlighted when nothing is selected yet.
    pub fn settle(&mut self) -> bool {
        if self.selection.is_none() {
            self.selection = self.hover;
        }
        self.selection.is_some()
    }

    fn back(&mut self) {
        (self.selection, self.dragged) = (None, None);
        self.hover = self.pointer.and_then(|p| self.screen().under(p));
    }

    pub fn undo(&mut self) {
        self.screens[self.at].shapes.pop();
    }

    /// The handle under the pointer.
    fn grip(&self, at: Point) -> Option<(i32, i32)> {
        const REACH: f64 = 9.;
        let area = self
            .selection
            .filter(|_| self.tool == Tool::Select && self.naming.is_none())?;
        HANDLES.into_iter().find(|h| {
            let p = handle(area, *h);
            (p.0 - at.0).abs() <= REACH && (p.1 - at.1).abs() <= REACH
        })
    }

    pub fn cursor(&self, screen: usize, at: Point) -> CursorIcon {
        let own = self.selection.filter(|_| self.at == screen);
        let held = match self.press {
            Some(Press::Resize(h, _)) => Some(h),
            _ => own.and_then(|_| self.grip(at)),
        };
        match held {
            Some((0, _)) => CursorIcon::NsResize,
            Some((_, 0)) => CursorIcon::EwResize,
            Some((x, y)) if x == y => CursorIcon::NwseResize,
            Some(_) => CursorIcon::NeswResize,
            None if self.tool == Tool::Select
                && (matches!(self.press, Some(Press::Move(..)))
                    || self.press.is_none() && own.is_some_and(|a| contains(a, at))) =>
            {
                CursorIcon::Move
            }
            None => CursorIcon::Crosshair,
        }
    }

    pub fn press(
        &mut self,
        screen: usize,
        at: Point,
        left: bool,
        time: u32,
        inks: [u32; 5],
    ) -> Option<Act> {
        if self.naming.is_some() || self.press.is_some() {
            return None;
        }
        self.pointer = Some(at);
        if !left {
            if self.live() {
                return None;
            }
            if self.selection.is_none() {
                return Some(Act::Cancel);
            }
            self.at = screen;
            self.back();
            return None;
        }
        let own = self.selection.filter(|_| self.at == screen);
        let inside = own.filter(|a| contains(*a, at));
        self.press = if let Some((hold, area)) = own.and_then(|a| Some((self.grip(at)?, a))) {
            Some(Press::Resize(hold, area))
        } else if self.tool != Tool::Select && self.selection.is_some() {
            // Outside the selection a drawing tool does nothing, rather than lose the selection.
            inside.map(|_| {
                self.drawing = Some(Shape {
                    tool: self.tool,
                    color: inks[self.ink],
                    points: vec![at],
                });
                Press::Draw
            })
        } else if let Some(area) = inside {
            let twice = self.click.take().is_some_and(|(then, p)| {
                time.wrapping_sub(then) <= DOUBLE && (p.0 - at.0).hypot(p.1 - at.1) < 4.
            });
            if twice {
                return Some(Act::Finish(Deliver::Copy));
            }
            self.click = Some((time, at));
            Some(Press::Move(at, area))
        } else {
            self.at = screen;
            Some(Press::New(at, false))
        };
        None
    }

    pub fn drag(&mut self, screen: usize, at: Point) {
        self.pointer = Some(at);
        let size = self.screens[screen].size;
        match self.press {
            None if self.selection.is_none() => {
                (self.at, self.hover) = (screen, self.screens[screen].under(at))
            }
            None => {}
            Some(Press::New(from, dragging)) => {
                if !dragging && (at.0 - from.0).hypot(at.1 - from.1) < 4. {
                    return;
                }
                self.press = Some(Press::New(from, true));
                (self.selection, self.hover, self.dragged) =
                    (None, None, Some(between(from, at, size)));
            }
            Some(Press::Move(from, area)) => {
                self.selection = Some(moved(
                    area,
                    (
                        (at.0 - from.0).round() as i32,
                        (at.1 - from.1).round() as i32,
                    ),
                    size,
                ))
            }
            Some(Press::Resize(hold, area)) => {
                if let Some(area) = resized(area, hold, at, size) {
                    self.selection = Some(area);
                }
            }
            Some(Press::Draw) => {
                if let Some(shape) = &mut self.drawing {
                    if shape.tool.free() {
                        if shape.points.last() != Some(&at) {
                            shape.points.push(at);
                        }
                    } else {
                        shape.points.truncate(1);
                        shape.points.push(at);
                    }
                }
            }
        }
    }

    pub fn release(&mut self, screen: usize, at: Point) {
        self.drag(screen, at);
        match self.press.take() {
            Some(Press::New(_, true)) => {
                self.selection = self.dragged.take().filter(large);
                if self.selection.is_none() {
                    self.back();
                }
            }
            Some(Press::New(_, false)) => self.selection = self.screens[screen].under(at),
            Some(Press::Draw) => {
                if let Some(shape) = self.drawing.take() {
                    let (a, b) = (shape.points[0], shape.points[shape.points.len() - 1]);
                    // A click with these leaves nothing to see.
                    if shape.tool.free() || (a.0 - b.0).hypot(a.1 - b.1) >= 4. {
                        self.screens[self.at].shapes.push(shape);
                    }
                }
            }
            _ => {}
        }
    }

    pub fn leave(&mut self) {
        if self.press.is_none() {
            self.pointer = None;
            if self.selection.is_none() {
                self.hover = None;
            }
        }
    }

    /// What a key asks for, besides the ones that move the selection.
    pub fn key(&mut self, key: xkb::Keysym, ctrl: bool, shift: bool) -> Option<Act> {
        use xkb::Keysym as K;
        // A selection that changes under a held button would jump back.
        if self.press.is_some() && key != K::Escape {
            return None;
        }
        let live = self.live();
        let step = if shift { 10 } else { 1 };
        let nudge = match key {
            K::Left => (-step, 0),
            K::Right => (step, 0),
            K::Up => (0, -step),
            K::Down => (0, step),
            _ => (0, 0),
        };
        if nudge != (0, 0) {
            if let Some(area) = self.selection.filter(|_| !live) {
                self.selection = Some(moved(area, nudge, self.screen().size));
            }
            return Some(Act::Nothing);
        }
        let letter = key.key_char().map(|c| c.to_ascii_lowercase());
        Some(match (key, letter) {
            (K::Escape, _) => Act::Cancel,
            (_, Some('z')) if ctrl || live => Act::Undo,
            (_, Some('f')) if live => Act::Freeze,
            (K::Return | K::KP_Enter, _) if !live => {
                Act::Finish(if shift { Deliver::Both } else { Deliver::Copy })
            }
            (_, Some('c')) if ctrl && !live => Act::Finish(Deliver::Copy),
            (_, Some('s')) if ctrl && !live => {
                Act::Finish(if shift { Deliver::Both } else { Deliver::Save })
            }
            (_, Some('o')) if ctrl && !live => Act::Finish(Deliver::Open),
            (_, Some(n @ '1'..='5')) if !ctrl => Act::Ink(n as usize - '1' as usize),
            (_, Some(c)) if !ctrl && self.selection.is_some() => Act::Tool(match c {
                'v' if !live => Tool::Select,
                'p' => Tool::Pen,
                'a' => Tool::Arrow,
                'r' => Tool::Rectangle,
                'm' => Tool::Marker,
                _ => return None,
            }),
            _ => return None,
        })
    }

    pub fn draw(&self, v: &mut View, screen: usize, typed: &str, cfg: &Config) {
        let (here, s) = (self.at == screen, &self.screens[screen]);
        let (w, h) = (f64::from(v.c.w), f64::from(v.c.h));
        let accent = v.settings.role("primary");
        let square = [0.; 4];
        let shown = self
            .selection
            .or(self.dragged)
            .or(self.hover)
            .filter(|_| here);
        if let Some(image) = &s.image {
            v.c.background(image, 1.);
            let [l, t, r, b] = shown.unwrap_or([0; 4]).map(f64::from);
            let dark = style::alpha(
                0xff000000,
                if self.selection.is_some() { 0.55 } else { 0.4 },
            );
            for area in [
                [0., 0., w, t],
                [0., t, l, b - t],
                [r, t, w - r, b - t],
                [0., b, w, h - b],
            ] {
                if area[2] > 0. && area[3] > 0. {
                    v.c.fill(area, square, dark);
                }
            }
        }
        if let Some([l, t, r, b]) = self.selection.filter(|_| here) {
            let [x, y, right, bottom] = [l, t, r, b].map(f64::from);
            v.c.clip([x, y, right - x, bottom - y], square, || {
                v.c.ink(&s.shapes);
                v.c.ink(self.drawing.as_slice());
            });
        }
        if s.image.is_some() {
            if let Some(p) = self.pointer.filter(|_| here && self.selection.is_none()) {
                let line = style::alpha(accent, 0.5);
                v.c.fill([0., p.1.round(), w, 1.], square, line);
                v.c.fill([p.0.round(), 0., 1., h], square, line);
            }
            if let Some(area) = shown {
                let [l, t, r, b] = area.map(f64::from);
                v.c.border([l - 2., t - 2., r - l + 4., b - t + 4.], square, 2., accent);
                if self.selection.is_some() && self.tool == Tool::Select && self.naming.is_none() {
                    for hold in HANDLES {
                        let (x, y) = handle(area, hold);
                        v.c.fill([x - 5., y - 5., 10., 10.], square, accent);
                        v.c.border(
                            [x - 5., y - 5., 10., 10.],
                            square,
                            1.,
                            v.settings.role("surface"),
                        );
                    }
                }
                let [pl, pt, pr, pb] = s.pixels(area).unwrap_or(area);
                self.note(v, &format!("{} × {}", pr - pl, pb - pt), |w, h| {
                    (
                        l.min(f64::from(s.size.0) - w),
                        if t >= h + 6. { t - h - 6. } else { t + 6. },
                    )
                });
            }
            if self.selection.is_none() {
                self.note(v, tr("bar.screenshot.hint-pick"), |wide, _| {
                    ((w - wide) / 2., 16.)
                });
            }
        }
        if let Some(area) = self.selection.filter(|_| here && self.press.is_none()) {
            self.toolbar(v, area, s.size, typed, cfg);
        }
    }

    /// A short text on a card of its own, placed by its size.
    fn note(&self, v: &View, text: &str, place: impl FnOnce(f64, f64) -> Point) {
        let line = v.c.line(v.font(FONT_CAPTION, 600), text, None);
        let (w, h) = (line.w + 2. * SPACE_SM, line.h + PAD);
        let (x, y) = place(w, h);
        v.c.fill(
            [x, y, w, h],
            [v.settings.radius(6.); 4],
            v.settings.role("surface"),
        );
        v.c.write(
            &line,
            x + SPACE_SM,
            y + PAD / 2.,
            v.settings.role("on_surface"),
        );
    }

    fn items(&self, dir: &str) -> Vec<Item> {
        let live = self.live();
        let button = |glyph, act, tip: &str, on| Item::Button(glyph, Some(act), tr(tip).into(), on);
        let into = |tip: &str| tr(tip).replace("{dir}", dir);
        if let Some(how) = self.naming {
            let label = tr(match how {
                Deliver::Both => "bar.screenshot.name-both",
                Deliver::Open => "bar.screenshot.name-open",
                _ => "bar.screenshot.action-save",
            });
            return vec![
                Item::Wide(
                    "device-floppy",
                    label,
                    Act::Named,
                    into("bar.screenshot.name-hint"),
                    Variant::Primary,
                ),
                button("arrow-left", Act::Back, "bar.screenshot.name-back", false),
            ];
        }
        let mut items: Vec<_> = TOOLS
            .into_iter()
            .filter(|t| !live || t.0 != Tool::Select)
            .map(|(tool, glyph, tip)| button(glyph, Act::Tool(tool), tip, self.tool == tool))
            .collect();
        items.push(Item::Rule);
        items.extend((0..INKS.len()).map(Item::Ink));
        items.push(Item::Rule);
        items.push(Item::Button(
            "arrow-back-up",
            (!self.screen().shapes.is_empty()).then_some(Act::Undo),
            tr("bar.screenshot.undo").into(),
            false,
        ));
        items.push(Item::Rule);
        if live {
            items.push(Item::Wide(
                "snowflake",
                tr("bar.screenshot.freeze"),
                Act::Freeze,
                tr("bar.screenshot.freeze-tip").into(),
                Variant::Primary,
            ));
        } else {
            for (glyph, label, how, tip, look) in [
                (
                    "copy",
                    "bar.screenshot.action-copy",
                    Deliver::Copy,
                    "bar.screenshot.copy-tip",
                    Variant::Primary,
                ),
                (
                    "device-floppy",
                    "bar.screenshot.action-save",
                    Deliver::Save,
                    "bar.screenshot.save-tip",
                    Variant::Default,
                ),
                (
                    "files",
                    "bar.screenshot.action-both",
                    Deliver::Both,
                    "bar.screenshot.both-tip",
                    Variant::Default,
                ),
            ] {
                items.push(Item::Wide(
                    glyph,
                    tr(label),
                    Act::Finish(how),
                    into(tip),
                    look,
                ));
            }
            items.push(button(
                "external-link",
                Act::Finish(Deliver::Open),
                "bar.screenshot.open-tip",
                false,
            ));
            items.push(button("video", Act::Record, "bar.screenshot.record-tip", false));
            items.push(Item::Rule);
        }
        items.push(button(
            "x",
            Act::Cancel,
            if live {
                "bar.screenshot.close-tip"
            } else {
                "bar.screenshot.cancel-tip"
            },
            false,
        ));
        items
    }

    fn toolbar(&self, v: &mut View, area: Area, size: (i32, i32), typed: &str, cfg: &Config) {
        let settings = v.settings;
        let dir = cfg
            .folder()
            .map(|d| {
                std::env::home_dir()
                    .and_then(|home| Some(format!("~/{}", d.strip_prefix(home).ok()?.display())))
                    .unwrap_or_else(|| d.display().to_string())
            })
            .unwrap_or_default();
        let items = self.items(&dir);
        let (name, png) = (tr("bar.screenshot.name"), ".png");
        let lead = if self.naming.is_some() {
            v.wide("", name) + NAME + v.wide("", png)
        } else {
            0.
        };
        let wide = lead + items.iter().map(|i| i.width(v) + GAP).sum::<f64>() - GAP + 2. * PAD;
        let tip = v.height(FONT_CAPTION);
        let tall = 3. * PAD + BUTTON + tip;
        let (x, y) = beside(area, (wide, tall), size);
        let body: Rect = [x, y, wide, tall];
        v.c.fill(body, [settings.radius(10.); 4], settings.role("surface"));
        v.c.border(
            body,
            [settings.radius(10.); 4],
            1.,
            settings.role("outline"),
        );
        let (mut left, top) = (x + PAD, y + PAD);
        let middle = top + BUTTON / 2.;
        if self.naming.is_some() {
            let ink = settings.role("on_surface");
            v.text(name, (FONT_BODY, 700), left + SPACE_SM, middle, lead, ink);
            left += v.wide("", name);
            v.field(
                [left, top, NAME, BUTTON],
                typed,
                &cfg.name(style::now(), ""),
                1.,
                true,
            );
            left += NAME;
            v.text(
                png,
                (FONT_BODY, 400),
                left + SPACE_SM,
                middle,
                lead,
                settings.role("on_surface_variant"),
            );
            left += v.wide("", png);
        }
        let mut help = tr(if self.naming.is_some() {
            "bar.screenshot.name-hint"
        } else if self.live() {
            "bar.screenshot.hint-live"
        } else {
            "bar.screenshot.hint-edit"
        })
        .replace("{dir}", &dir);
        for item in items {
            let rect = [left, top, item.width(v), BUTTON];
            let over = v.over(rect);
            match item {
                Item::Button(glyph, act, tip, on) => {
                    v.tool(
                        rect,
                        glyph,
                        18.,
                        "",
                        if on { Variant::Primary } else { Variant::Ghost },
                        act.map(Action::Shot),
                    );
                    if over {
                        help = tip;
                    }
                }
                Item::Wide(glyph, label, act, tip, look) => {
                    v.wide_button(rect, glyph, label, look, Action::Shot(act));
                    if over {
                        help = tip;
                    }
                }
                Item::Ink(i) => {
                    let swatch = [left, middle - 11., 22., 22.];
                    if i == self.ink {
                        v.c.border(
                            swatch,
                            [settings.radius(6.); 4],
                            2.,
                            settings.role("on_surface"),
                        );
                    }
                    v.c.fill(
                        [left + 4., middle - 7., 14., 14.],
                        [settings.radius(4.); 4],
                        settings.role(INKS[i]),
                    );
                    v.hits.push(bar::hit(rect, Action::Shot(Act::Ink(i))));
                    if over {
                        help = tr("bar.screenshot.color").replace("{n}", &(i + 1).to_string());
                    }
                }
                Item::Rule => v.c.fill(
                    [left, middle - 10., 1., 20.],
                    [0.; 4],
                    settings.role("outline"),
                ),
            }
            left += rect[2] + GAP;
        }
        v.text(
            &help,
            (FONT_CAPTION, 400),
            x + PAD + 2.,
            y + tall - PAD - tip / 2.,
            wide - 2. * PAD - 2.,
            settings.role("on_surface_variant"),
        );
        // Between its buttons the toolbar still covers what is below.
        v.hits.push(bar::hit(body, Action::Shot(Act::Nothing)));
    }
}

impl Shell {
    pub fn shot_dirty(&mut self) {
        for s in self.surfaces.iter_mut().filter(|s| s.kind == Kind::Panel) {
            s.dirty = true;
        }
    }

    /// Pointer events while the screenshot tool is open.
    pub fn shot_pointer(&mut self, conn: &Connection, event: &PointerEvent) -> bool {
        let Some(shot) = &mut self.capture.shot else {
            return false;
        };
        let Some(s) = self
            .surfaces
            .iter_mut()
            .find(|s| s.kind == Kind::Panel && s.layer.wl_surface() == &event.surface)
        else {
            return false;
        };
        let name = output_name(&self.outputs, &s.output);
        let Some(screen) = shot.screens.iter().position(|s| s.name == name) else {
            return false;
        };
        let (at, before) = (event.position, (shot.at, shot.selection.is_some()));
        let prev_hit = s.pointer.and_then(|(px, py)| {
            s.hits
                .iter()
                .position(|h| h.contains(px as i32, py as i32))
        });
        let hit_idx = s
            .hits
            .iter()
            .position(|h| h.contains(at.0 as i32, at.1 as i32))
            .filter(|_| shot.press.is_none());
        let hit = hit_idx.map(|i| s.hits[i].action.clone());
        let prev_hover = shot.hover;
        let is_motion = matches!(event.kind, PointerEventKind::Motion { .. });
        let needs_redraw = !is_motion
            || shot.selection.is_none()
            || shot.press.is_some()
            || prev_hit != hit_idx;
        s.pointer = Some(at);
        s.dirty |= needs_redraw;
        let mut act = None;
        match event.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                shot.drag(screen, at);
                if shot.hover != prev_hover {
                    s.dirty = true;
                }
            }
            PointerEventKind::Leave { .. } => {
                s.pointer = None;
                shot.leave();
            }
            PointerEventKind::Press { button: 0x110, .. } if let Some(Action::Shot(on)) = &hit => {
                act = Some(*on)
            }
            PointerEventKind::Press {
                button: button @ (0x110 | 0x111),
                time,
                ..
            } if hit.is_none() => {
                act = shot.press(
                    screen,
                    at,
                    button == 0x110,
                    time,
                    INKS.map(|ink| self.settings.role(ink)),
                );
            }
            PointerEventKind::Release { button: 0x110, .. } => shot.release(screen, at),
            _ => {}
        }
        if !matches!(event.kind, PointerEventKind::Leave { .. })
            && let Some(p) = &self.pointer
        {
            let _ = p.set_cursor(
                conn,
                if hit.is_some() {
                    CursorIcon::Default
                } else {
                    shot.cursor(screen, at)
                },
            );
        }
        // The other screens change only with these.
        if before != (shot.at, shot.selection.is_some()) {
            self.shot_dirty();
        }
        if let Some(act) = act {
            self.shot_act(act);
        }
        true
    }

    pub fn shot_key(&mut self, key: xkb::Keysym, text: &str) {
        let (ctrl, shift) = (
            self.held(&[xkb::MOD_NAME_CTRL]),
            self.held(&[xkb::MOD_NAME_SHIFT]),
        );
        let Some(shot) = &mut self.capture.shot else {
            return;
        };
        if shot.naming.is_some() {
            match key {
                xkb::Keysym::Escape => return self.shot_act(Act::Back),
                xkb::Keysym::Return | xkb::Keysym::KP_Enter => return self.shot_act(Act::Named),
                xkb::Keysym::BackSpace => {
                    self.query.pop();
                }
                // File names end at 255 bytes, with room for a number and the extension.
                _ if !text.chars().any(char::is_control)
                    && self.query.len() + text.len() <= 240 =>
                {
                    self.query.push_str(text)
                }
                _ => return,
            }
            return self.shot_dirty();
        }
        if let Some(act) = shot.key(key, ctrl, shift) {
            self.shot_act(act);
        }
    }

    pub fn shot_act(&mut self, act: Act) {
        let Some(shot) = &mut self.capture.shot else {
            return;
        };
        match act {
            Act::Tool(tool) => shot.tool = tool,
            Act::Ink(ink) => shot.ink = ink,
            Act::Undo => shot.undo(),
            Act::Back => shot.naming = None,
            Act::Nothing => {}
            Act::Cancel => {
                self.keep_region();
                return self.close();
            }
            Act::Freeze => {
                let kept = (
                    shot.screen().name.clone(),
                    std::mem::take(&mut shot.screens[shot.at].shapes),
                );
                if let Err(err) = self.screenshot(capture::Mode::Annotate, Some(kept)) {
                    self.notify("Freeze failed".into(), err.to_string());
                }
                return;
            }
            Act::Finish(how) => {
                if !shot.settle() {
                    return;
                }
                if how == Deliver::Copy || !self.settings.shell.screenshot.ask_name {
                    return self.shot_finish(how);
                }
                shot.naming = Some(how);
                self.query.clear();
            }
            Act::Record => {
                if !shot.settle() {
                    return;
                }
                let screen = shot.screen();
                let area = shot.selection.and_then(|a| screen.pixels(a));
                let output = screen.name.clone();
                self.keep_region();
                self.close();
                return self.start_recording(Some(output), area);
            }
            Act::Named => {
                if let Some(how) = shot.naming {
                    return self.shot_finish(how);
                }
            }
        }
        self.shot_dirty();
    }

    fn shot_finish(&mut self, how: Deliver) {
        let Some(image) = self.capture.shot.as_ref().and_then(Shot::cut) else {
            return;
        };
        let typed = capture::file_name(&self.query);
        let name = if typed.is_empty() {
            self.settings.shell.screenshot.name(style::now(), "")
        } else {
            typed
        };
        self.keep_region();
        self.close();
        self.deliver(image, name, how);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INK: [u32; 5] = [0xffff0000; 5];

    fn shot() -> Shot {
        let screen = |name: &str| Screen {
            name: name.into(),
            size: (200, 100),
            windows: vec![[10, 10, 60, 60], [40, 20, 120, 90]],
            shapes: vec![],
            image: Some(wallpaper::Image {
                w: 250,
                h: 125,
                pixels: vec![0xff000000; 250 * 125],
            }),
        };
        Shot::new(vec![screen("A"), screen("B")], 0)
    }

    fn stroke(s: &mut Shot, screen: usize, from: Point, to: Point) {
        assert_eq!(s.press(screen, from, true, 0, INK), None);
        s.drag(screen, to);
        s.release(screen, to);
    }

    #[test]
    fn a_click_takes_the_window_on_top_or_the_monitor_and_a_drag_an_area() {
        let mut s = shot();
        s.drag(0, (50., 50.));
        assert_eq!(s.hover, Some([10, 10, 60, 60]), "the topmost of two");
        stroke(&mut s, 0, (100., 50.), (101., 50.));
        assert_eq!(s.selection, Some([40, 20, 120, 90]));
        let mut s = shot();
        stroke(&mut s, 1, (190., 95.), (190., 95.));
        assert_eq!((s.at, s.selection), (1, Some([0, 0, 200, 100])));
        // Backwards, and past the edge.
        let mut s = shot();
        stroke(&mut s, 0, (30., 40.), (-20., 5.));
        assert_eq!(s.selection, Some([0, 5, 30, 40]));
        // Too thin to be meant.
        let mut s = shot();
        stroke(&mut s, 0, (30., 40.), (60., 41.));
        assert_eq!(s.selection, None);
    }

    #[test]
    fn a_selection_moves_resizes_and_stays_on_its_screen() {
        let mut s = shot();
        s.selection = Some([30, 30, 90, 80]);
        stroke(&mut s, 0, (60., 50.), (900., 900.));
        assert_eq!(s.selection, Some([140, 50, 200, 100]));
        stroke(&mut s, 0, (140., 50.), (100., 40.));
        assert_eq!(s.selection, Some([100, 40, 200, 100]), "by its corner");
        stroke(&mut s, 0, (100., 70.), (199.5, 10.));
        assert_eq!(
            s.selection,
            Some([100, 40, 200, 100]),
            "never thinner than three pixels"
        );
        assert_eq!(s.key(xkb::Keysym::Left, false, true), Some(Act::Nothing));
        assert_eq!(s.selection, Some([90, 40, 190, 100]));
        // On the other screen a new one begins.
        stroke(&mut s, 1, (10., 10.), (50., 50.));
        assert_eq!((s.at, s.selection), (1, Some([10, 10, 50, 50])));
        assert_eq!(s.press(1, (30., 30.), false, 0, INK), None);
        assert_eq!(s.selection, None);
        assert_eq!(s.press(1, (30., 30.), false, 0, INK), Some(Act::Cancel));
    }

    #[test]
    fn a_double_click_copies_only_in_a_selection() {
        let mut s = shot();
        stroke(&mut s, 0, (20., 20.), (20., 20.));
        for time in [100, 900] {
            assert_eq!(s.press(0, (30., 30.), true, time, INK), None);
            s.release(0, (30., 30.));
        }
        assert_eq!(
            s.press(0, (30., 30.), true, 1200, INK),
            Some(Act::Finish(Deliver::Copy))
        );
    }

    #[test]
    fn drawings_are_scaled_cropped_and_undone() {
        let mut s = shot();
        s.selection = Some([40, 20, 120, 60]);
        for tool in [Tool::Pen, Tool::Marker, Tool::Arrow, Tool::Rectangle] {
            s.tool = tool;
            stroke(&mut s, 0, (60., 40.), (100., 40.));
            let cut = s.cut().unwrap();
            assert_eq!((cut.w, cut.h), (100, 50));
            let red = |x: i32, y: i32| cut.pixels[(y * cut.w + x) as usize] >> 16 & 0xff;
            // (80, 40) on the screen, at 1.25 pixels each.
            assert!(red(50, 25) > 60, "{tool:?}: {}", red(50, 25));
            assert_eq!((red(2, 2), red(97, 47)), (0, 0), "{tool:?}");
            s.undo();
            assert!(s.cut().unwrap().pixels.iter().all(|p| *p == 0xff000000));
        }
        // Outside the selection, or without a length, nothing is drawn.
        stroke(&mut s, 0, (5., 5.), (100., 40.));
        stroke(&mut s, 0, (60., 40.), (61., 40.));
        assert!(s.screens[0].shapes.is_empty() && s.selection == Some([40, 20, 120, 60]));
    }

    #[test]
    fn keys_follow_revenant() {
        use xkb::Keysym as K;
        let mut s = shot();
        assert_eq!(s.key(K::p, false, false), None, "nothing to draw on yet");
        s.selection = Some([0, 0, 20, 20]);
        for (key, ctrl, shift, act) in [
            (K::Return, false, false, Act::Finish(Deliver::Copy)),
            (K::KP_Enter, false, true, Act::Finish(Deliver::Both)),
            (K::c, true, false, Act::Finish(Deliver::Copy)),
            (K::s, true, false, Act::Finish(Deliver::Save)),
            (K::S, true, true, Act::Finish(Deliver::Both)),
            (K::o, true, false, Act::Finish(Deliver::Open)),
            (K::z, true, false, Act::Undo),
            (K::_3, false, false, Act::Ink(2)),
            (K::v, false, false, Act::Tool(Tool::Select)),
            (K::m, false, false, Act::Tool(Tool::Marker)),
            (K::Escape, false, false, Act::Cancel),
        ] {
            assert_eq!(s.key(key, ctrl, shift), Some(act), "{key:?}");
        }
        assert_eq!(s.key(K::c, false, false), None);
        s.screens[0].image = None;
        assert_eq!(
            (s.key(K::Return, false, false), s.key(K::f, false, false)),
            (None, Some(Act::Freeze))
        );
    }

    #[test]
    fn the_toolbar_finds_room() {
        let bar = (100., 40.);
        assert_eq!(beside([50, 50, 300, 200], bar, (800, 600)), (200., 210.));
        assert_eq!(beside([50, 300, 300, 580], bar, (800, 600)), (200., 250.));
        assert_eq!(beside([0, 0, 800, 600], bar, (800, 600)), (692., 550.));
        assert_eq!(beside([0, 0, 20, 20], bar, (800, 600)), (8., 30.));
    }
}
