//! The welcome screen: a style to start from, and colors to go with it.
use super::*;
use appearance::Colors;
use draw::Rect;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
};
use style::{FONT_BODY, FONT_CAPTION, FONT_TITLE, SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XS};
use view::{Variant, View};

pub const PANEL: &str = "welcome";
/// Saved as `false`, it keeps the screen away at login.
const SHOWN: &str = "shell.setup_wizard_enabled";
const WIDE: f64 = 1160.;
const BUTTON: f64 = 36.;
const CHIP: f64 = 34.;
/// The chip of Rougarou's own colors.
const FIRST: f64 = 48.;
const CAPTION: f64 = 52.;
const TITLE: f64 = 28.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Style(usize),
    Colors(usize),
    Never,
    /// What was asked so far when it was drawn. Clicks that came before the next question do not answer it.
    Use(u8),
    Close,
}

struct Desk {
    style: &'static styles::Style,
    /// As they would be with it.
    settings: Box<Settings>,
    on: bool,
    /// The desktop as painted, until something about it changes.
    art: RefCell<Option<draw::Icon>>,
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
    desks: Vec<Desk>,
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
    /// The same as last drawn, for keys pressed before the next question shows.
    seen: Cell<u8>,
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

fn desks(user: &toml::Value, now: &Settings) -> Vec<Desk> {
    let windows = crate::config::editor::Editor::open()
        .map(|editor| editor.document)
        .unwrap_or_else(|_| toml::Table::new().into());
    styles::all()
        .iter()
        .filter_map(|style| {
            let mut values = user.clone();
            for (path, value) in style.changes(user, &windows, &now.bar_id) {
                crate::config::editor::put(&mut values, &path, value).ok()?;
            }
            let mut settings = Settings::from_values(&values)
                .inspect_err(|err| tracing::warn!(%err, style.id, "this style can't be used"))
                .ok()?;
            settings.light = now.light;
            Some(Desk {
                style,
                settings: Box::new(settings),
                on: style.worn(user, &windows, &now.bar_id),
                art: Default::default(),
            })
        })
        .collect()
}

impl Page {
    pub fn repaint(&mut self) {
        for desk in &mut self.desks {
            desk.art.take();
        }
    }

    /// Everything shows the colors picked. Until they are there, those of now stay.
    fn recolor(&mut self, now: &Settings) {
        let palette = self.schemes.get(self.scheme).and_then(|s| s.palette.clone());
        let palette = palette.or_else(|| now.palette.clone());
        for desk in &mut self.desks {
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
        (!desk.on).then_some(desk.style)
    }

    /// Whether the desktop already is what was picked.
    fn same(&self) -> bool {
        self.other().is_none() && self.schemes.get(self.scheme).is_none_or(|s| s.colors == self.now)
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
        self.seen.set(self.asked);
        let c = v.c;
        let v = &mut View { c, settings: look, pointer: v.pointer, hits: &mut *v.hits };
        let role = |name| look.role(name);
        c.fill([0., 0., room.0, room.1], [0.; 4], style::alpha(role("shadow"), 0.55 * opened));

        let wide = (room.0 - 2. * SPACE_LG).min(WIDE);
        let pad = if wide < 900. || room.1 < 760. { SPACE_LG } else { 28. };
        let inner = wide - 2. * pad;
        let count = self.desks.len().max(1) as f64;
        let card = (inner - (count - 1.) * SPACE_MD) / count;
        let columns = ((inner + SPACE_SM) / (160. + SPACE_SM)).floor().max(2.) as usize;
        let rows = self.schemes.len().saturating_sub(1).div_ceil(columns) as f64;
        let line = CHIP + SPACE_SM;
        // The shortest screens need the room for what can be picked.
        let titled = room.1 >= 480.;
        let head = if titled { v.height(30.) + SPACE_XS + v.height(FONT_BODY) + SPACE_LG } else { 0. };
        // All but the grid of colors, which scrolls where there is no room for it.
        let rest = 2. * pad + head + 2. * TITLE + CAPTION + SPACE_LG + FIRST + SPACE_SM + SPACE_LG + BUTTON;
        let spare = room.1 - 2. * SPACE_SM - rest - CHIP;
        let picture = (card / 1.6).min(0.24 * room.1).min(spare).max(0.).floor();
        let fixed = rest + picture;
        let grid = (rows * line - SPACE_SM).min(room.1 - 2. * SPACE_SM - fixed).max(CHIP);
        let high = fixed + grid;
        let (left, top) = (((room.0 - wide) / 2.).round(), ((room.1 - high) / 2.).max(0.).round());

        c.transition(opened, || {
            c.scaled(room.0 / 2., room.1 / 2., 0.97 + 0.03 * opened, || {
                let (panel, round) = ([left, top, wide, high], [look.radius(18.); 4]);
                c.shadow(panel, round, 32., (0., 10.), style::alpha(role("shadow"), 0.5));
                c.fill(panel, round, role("surface"));
                let glow = style::mix(role("surface"), role("primary"), 0.14);
                c.gradient([left, top, wide, high.min(220.)], round, true, &[(0., glow), (1., role("surface"))]);
                c.border(panel, round, 1., role("outline"));

                let (x, mut y) = (left + pad, top + pad);
                if titled {
                    let title = c.line(v.font(30., 700), "Welcome to Rougarou", Some(inner - 48.));
                    let from = x + (inner - title.w - 44.) / 2.;
                    c.glyph(style::glyph("paw"), 32., from + 16., y + title.h / 2., role("primary"));
                    c.write(&title, from + 44., y, role("on_surface"));
                    y += title.h + SPACE_XS;
                    let text = "Make it yours. You can change all of this later in Settings.";
                    let text = c.line(v.font(FONT_BODY, 400), text, Some(inner));
                    c.write(&text, x + (inner - text.w) / 2., y, role("on_surface_variant"));
                }
                y = top + pad + head;

                self.title(v, [x, y, inner], "Pick a style", "← →");
                y += TITLE;
                for (i, desk) in self.desks.iter().enumerate() {
                    let at = [x + i as f64 * (card + SPACE_MD), y, card, picture + CAPTION];
                    self.card(v, i, desk, at, picture, pictures, live);
                }
                y += picture + CAPTION + SPACE_LG;

                self.title(v, [x, y, inner], "Pick your colors", "↑ ↓");
                y += TITLE;
                if let Some(first) = self.schemes.first() {
                    self.chip(v, 0, first, [x, y, inner, FIRST]);
                }
                y += FIRST + SPACE_SM;
                let row = self.scheme.saturating_sub(1) / columns;
                if self.reveal.take() && self.scheme > 0 {
                    let to = row as f64 * line;
                    self.scroll.set(self.scroll.get().clamp((to + CHIP - grid).max(0.), to));
                }
                let full = rows * line - SPACE_SM;
                self.scroll.set(self.scroll.get().clamp(0., (full - grid).max(0.)));
                let limit = v.scroll([x, y, inner, grid], self.scroll.get(), full > grid, |v, x, y, w| {
                    let each = (w - (columns - 1) as f64 * SPACE_SM) / columns as f64;
                    for (i, scheme) in self.schemes.iter().enumerate().skip(1) {
                        let (row, column) = ((i - 1) / columns, (i - 1) % columns);
                        let at = [x + column as f64 * (each + SPACE_SM), y + row as f64 * line, each, CHIP];
                        self.chip(v, i, scheme, at);
                    }
                    y + full
                });
                self.limit.set(limit);
                y += grid + SPACE_LG;
                self.foot(v, [x, y, inner]);
            })
        });
    }

    fn title(&self, v: &View, [x, y, w]: [f64; 3], text: &str, keys: &str) {
        let middle = y + v.height(FONT_TITLE) / 2.;
        v.text(text, (FONT_TITLE, 700), x, middle, w, v.settings.role("on_surface"));
        let keys = v.c.line(v.font(FONT_CAPTION, 500), keys, None);
        let ink = v.settings.role("on_surface_variant");
        v.c.write(&keys, x + w - keys.w, middle - keys.h / 2., ink);
    }

    #[allow(clippy::too_many_arguments)]
    fn card(
        &self,
        v: &mut View,
        i: usize,
        desk: &Desk,
        rect @ [x, y, w, h]: Rect,
        picture: f64,
        pictures: &pictures::Pictures,
        live: &bar::Bar,
    ) {
        let (c, role) = (v.c, |name| v.settings.role(name));
        let (chosen, hot) = (Some(i) == self.style, v.over(rect));
        let round = v.settings.radius(12.);
        let tint = if chosen { 0.16 } else if hot { 0.08 } else { 0. };
        c.fill(rect, [round; 4], style::mix(role("surface_variant"), role("primary"), tint));
        let view = [x, y, w, picture];
        let mut art = desk.art.borrow_mut();
        // The scale of the screen may only be known after the first time.
        let sized = |art: &draw::Icon| art.size() == ((w * c.scale).ceil() as i32, (picture * c.scale).ceil() as i32);
        if picture > 0. && !art.as_ref().is_some_and(sized) {
            *art = picker::paint(v, [w, picture], |v, rect| {
                let windows = Some(&desk.style.windows);
                picker::desk(v, rect, &desk.settings, &self.wall, windows, pictures, live)
            });
        }
        if let Some(art) = &*art {
            c.clip(view, [round, round, 0., 0.], || c.glide(art, view));
        }
        let ring = if chosen { (2., "primary") } else { (1., "outline") };
        c.border(rect, [round; 4], ring.0, role(ring.1));
        if chosen {
            c.fill([x + w - 30., y + 8., 22., 22.], [11.; 4], role("primary"));
            c.glyph(style::glyph("check"), 14., x + w - 19., y + 19., role("on_primary"));
        }
        let short = desk.style.about.split(". ").next().unwrap_or_default();
        let (from, room) = (x + SPACE_MD, w - 2. * SPACE_MD);
        let middle = y + picture + CAPTION / 2.;
        v.text(&desk.style.name, (FONT_BODY, 700), from, middle - 9., room, role("on_surface"));
        let short = if desk.on { "In use now" } else { short };
        v.text(short, (FONT_CAPTION, 400), from, middle + 10., room, role("on_surface_variant"));
        v.hits.push(bar::hit([x, y, w, h], ui::Action::Welcome(Act::Style(i))));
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
            None => "Use these colors".into(),
        };
        // The last yes is not where the one before it was: clicks in a hurry end up on the way out.
        let (main, skip) = ((Variant::Primary, Act::Use(self.asked)), (Variant::Ghost, Act::Close));
        let yes = (Variant::Destructive, Act::Use(self.asked));
        let buttons = match self.asked {
            0 => [(&*label, main, 0.), ("Skip", skip, 0.)],
            1 => [(replace, yes, 0.), ("Skip", skip, 0.)],
            _ => [("No, keep mine", (Variant::Outline, Act::Close), v.wide("", replace)), ("Yes, I'm sure", yes, 0.)],
        };
        let mut end = x + w + SPACE_SM;
        for (label, (variant, run), least) in buttons {
            let wide = v.wide("", label).max(least);
            end -= wide + SPACE_SM;
            v.wide_button([end, y, wide, BUTTON], "", label, variant, act(run));
        }

        let text = "Don't show this again when I log in";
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
        p.desks = desks(&user, &self.settings);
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
            // A second click takes it back.
            Act::Style(i) => p.pick(Some(i).filter(|i| p.style != Some(*i)), p.scheme, &self.settings),
            Act::Colors(i) => p.pick(p.style, i, &self.settings),
            Act::Never => p.never = !p.never,
            Act::Close => return self.close(),
            Act::Use(asked) if asked != p.asked => return,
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
        p.applied = true;
        self.close();
        let done = match style {
            Some(style) => self.use_style(&style.id, Some(&colors)),
            None => self.restyle(&colors.changes(), None, vec![]),
        };
        if let Err(err) = done {
            self.notify(style.map_or("Colors", |s| &s.name).into(), err.to_string());
        }
    }

    pub fn welcome_key(&mut self, key: xkb::Keysym) {
        use xkb::Keysym as K;
        let p = &mut self.welcome;
        let style = match key {
            K::Left => p.style.and_then(|i| i.checked_sub(1)),
            K::Right => Some(p.style.map_or(0, |i| (i + 1).min(p.desks.len().saturating_sub(1)))),
            _ => p.style,
        };
        if matches!(key, K::Left | K::Right) {
            p.pick(style, p.scheme, &self.settings);
            return self.redraw();
        }
        let (scheme, asked) = (p.scheme, p.seen.get());
        self.welcome_act(match key {
            K::Escape => Act::Close,
            K::Return | K::KP_Enter => Act::Use(asked),
            K::space => Act::Never,
            K::Up => Act::Colors(scheme.saturating_sub(1)),
            K::Down => Act::Colors(scheme + 1),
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
        desks: desks(&user, &now),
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
    for asked in 0..3 {
        for (w, h) in [(640, 360), (540, 960), (853, 480), (960, 540), (800, 600), (1080, 1920), (1280, 720), (1920, 1080)] {
            (page.asked, page.style, page.scheme) = (asked, Some(0), last);
            page.reveal.set(true);
            let (mut data, mut hits) = (vec![0; w as usize * h as usize * 4], vec![]);
            Canvas::paint(&mut data, w, h, 1, |c| {
                let v = &mut View { c, settings: &now, pointer: None, hits: &mut hits };
                page.draw(v, (w.into(), h.into()), 1., &Default::default(), &live)
            });
            ui::assert_separate(&hits, w, h);
            for act in [Act::Style(0), Act::Style(3), Act::Colors(0), Act::Colors(last), Act::Never, Act::Use(asked), Act::Close] {
                let there = |h: &&ui::Hit| matches!(h.action, ui::Action::Welcome(a) if a == act);
                assert!(hits.iter().any(|h| there(&h)), "{act:?} at {w}x{h}");
            }
        }
    }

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
