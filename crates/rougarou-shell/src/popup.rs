//! Context menus and tooltips, as popups anchored to a bar or dock.
use super::*;
use draw::{Font, Line, Rect};
use layouts::Layouts;
use look::Edge;
use smithay_client_toolkit::{
    reexports::protocols::xdg::shell::client::xdg_positioner::{
        Anchor as At, ConstraintAdjustment, Gravity,
    },
    seat::pointer::{PointerEvent, PointerEventKind},
    shell::xdg::{
        XdgPositioner,
        popup::{Popup as XdgPopup, PopupConfigure, PopupHandler},
    },
};
use style::{FONT_CAPTION, SPACE_MD, SPACE_SM};
use ui::Action;
use wayland_client::protocol::wl_surface::WlSurface;

const PAD: f64 = 6.;
const ROW: f64 = 32.;
const RULE: f64 = 10.;
const MARK: f64 = 16.;
// shortcut: a menu taller than the screen is cut off at the bottom, scroll it when an app has one that long
/// How long the pointer rests on something before its tooltip shows.
const DELAY: Duration = Duration::from_millis(500);

#[derive(Clone)]
pub struct Row {
    /// Empty for a separator.
    pub label: String,
    /// `None` for rows that cannot be chosen.
    pub action: Option<Action>,
    pub glyph: &'static str,
    pub submenu: bool,
}

impl Row {
    pub fn text(label: &str, action: Option<Action>) -> Self {
        Self {
            label: label.into(),
            action,
            glyph: "",
            submenu: false,
        }
    }
    pub fn rule() -> Self {
        Self::text("", None)
    }
    fn separator(&self) -> bool {
        self.label.is_empty() && self.action.is_none()
    }
    fn height(&self) -> f64 {
        if self.separator() { RULE } else { ROW }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Tip {
    Text(String),
    Table(Vec<(&'static str, String)>),
}

pub enum Content {
    Tip(Tip),
    /// Rows, the highlighted one, and the tray item and parent entry they came from.
    Menu(Vec<Row>, Option<usize>, Option<(String, i32)>),
    Layouts(Layouts),
}

/// The hit the pointer rests on, until its tooltip shows.
pub struct Hover {
    surface: WlSurface,
    target: usize,
    since: Instant,
    shown: bool,
}
impl Hover {
    pub fn waiting(&self) -> bool {
        !self.shown
    }
}

pub struct Popup {
    // Dropped in order: protocol extras before the surface they belong to.
    extra: wayland::Extra,
    popup: XdgPopup,
    place: XdgPositioner,
    content: Content,
    size: (u32, u32),
    body: Rect,
    scale: f64,
    dirty: bool,
    ready: bool,
}

/// Measures text without a surface to draw on.
fn measure<R>(f: impl FnOnce(&Canvas) -> R) -> R {
    let mut out = None;
    Canvas::paint(&mut [0; 4], 1, 1, 1., |c| out = Some(f(c)));
    out.unwrap()
}

fn font(settings: &Settings) -> Font<'_> {
    Font {
        family: &settings.font_family,
        size: FONT_CAPTION,
        weight: 400,
    }
}

/// Rows of a tooltip table: key, value and height of each, then the two column widths.
fn table(
    c: &Canvas,
    settings: &Settings,
    rows: &[(&str, String)],
) -> (Vec<(Line, Line, f64)>, f64, f64) {
    let mono = Font {
        family: "monospace",
        ..font(settings)
    };
    let width = |i: usize, max: Option<f64>| {
        rows.iter().map(|(k, v)| if i == 0 { c.line(font(settings), k, max) } else { c.line(mono, v, max) }.w).fold(0., f64::max)
    };
    let (key, value) = (width(0, None), width(1, None));
    let room = 280. - SPACE_MD;
    // Whichever column is too long gives way, down to 80 px for the other.
    let (key, value) = if key + value <= room {
        (key, value)
    } else {
        let k = key.min((room - value).max(80.));
        (k, value.min(room - k))
    };
    let lines = rows
        .iter()
        .map(|(k, v)| {
            let (k, v) = (
                c.line(font(settings), k, Some(key)),
                c.line(mono, v, Some(value)),
            );
            let h = k.h.max(v.h);
            (k, v, h)
        })
        .collect();
    (lines, key, value)
}

impl Content {
    fn size(&self, settings: &Settings, least: f64) -> (f64, f64) {
        let pad = |w: f64, h: f64| {
            (
                (w + 2. * SPACE_MD + 2.).ceil(),
                (h + 2. * SPACE_SM + 2.).ceil(),
            )
        };
        measure(|c| match self {
            Self::Tip(Tip::Text(text)) => {
                let block = c.block(font(settings), text, 280., 3);
                pad(block.w, block.h)
            }
            Self::Tip(Tip::Table(rows)) => {
                let (lines, k, v) = table(c, settings, rows);
                pad(k + SPACE_MD + v, lines.iter().map(|l| l.2).sum())
            }
            Self::Layouts(cards) => cards.size(),
            Self::Menu(rows, ..) => {
                let marks = rows.iter().any(|r| !r.glyph.is_empty());
                let width = rows
                    .iter()
                    .map(|r| {
                        c.line(
                            Font {
                                size: style::FONT_BODY,
                                ..font(settings)
                            },
                            &r.label,
                            None,
                        )
                        .w + if marks { MARK + SPACE_MD } else { 0. }
                            + if r.submenu { 44. } else { 24. }
                    })
                    .fold(0., f64::max);
                (
                    (width + 2. * PAD).clamp(least, 420.),
                    rows.iter().map(Row::height).sum::<f64>() + 2. * PAD,
                )
            }
        })
    }

    /// What menus are drawn on.
    fn sheet(c: &Canvas, settings: &Settings, body: Rect) {
        let radius = settings.radius(12.);
        if settings.shell.popup_shadows {
            let shadow = &settings.shadow;
            c.shadow(
                body,
                [radius; 4],
                shadow.size,
                shadow.offset(),
                style::alpha(0xff000000, shadow.alpha.clamp(0., 1.)),
            );
        }
        c.fill(body, [radius; 4], settings.role("surface"));
        c.fill(
            body,
            [radius; 4],
            style::alpha(settings.role("surface_variant"), 0.28),
        );
        super::frame::glow(c, settings, body, [radius; 4]);
        if settings.shell.popup_borders {
            c.border(body, [radius; 4], 1., settings.role("outline"));
        }
    }

    pub fn draw(&self, c: &Canvas, settings: &Settings, body: Rect) {
        let [x, y, w, h] = body;
        match self {
            Self::Tip(tip) => {
                let round = [settings.radius(6.); 4];
                c.fill(body, round, settings.role("surface"));
                let accent = settings.role("primary");
                c.gradient(
                    body,
                    round,
                    false,
                    &[
                        (0., style::alpha(accent, 0.15)),
                        (1., style::alpha(accent, 0.03)),
                    ],
                );
                c.border(
                    body,
                    round,
                    1.,
                    style::alpha(settings.role("primary"), 0.45),
                );
                c.clip(body, round, || {
                    c.fill([x, y, 3., h], [0.; 4], settings.role("primary"))
                });
                let (x, y) = (x + SPACE_MD + 1., y + SPACE_SM + 1.);
                match tip {
                    Tip::Text(text) => c.write(
                        &c.block(font(settings), text, 280., 3),
                        x,
                        y,
                        settings.role("on_surface"),
                    ),
                    Tip::Table(rows) => {
                        let mut y = y;
                        for (key, value, height) in table(c, settings, rows).0 {
                            c.write(&key, x, y, settings.role("primary"));
                            c.write(
                                &value,
                                body[0] + w - SPACE_MD - 1. - value.w,
                                y,
                                settings.role("on_surface"),
                            );
                            y += height;
                        }
                    }
                }
            }
            Self::Layouts(cards) => {
                Self::sheet(c, settings, body);
                cards.draw(c, settings, body);
            }
            Self::Menu(rows, over, _) => {
                Self::sheet(c, settings, body);
                let marks = rows.iter().any(|r| !r.glyph.is_empty());
                if marks {
                    c.fill(
                        [x + PAD, y + PAD, MARK + 2. * SPACE_MD, h - 2. * PAD],
                        [settings.radius(8.); 4],
                        style::alpha(settings.role("primary"), 0.07),
                    );
                }
                let mut top = y + PAD;
                for (i, row) in rows.iter().enumerate() {
                    let height = row.height();
                    let line = [x + PAD, top, w - 2. * PAD, height];
                    top += height;
                    if top > y + h {
                        break;
                    }
                    if row.separator() {
                        c.fill(
                            [line[0], line[1] + (RULE - 1.) / 2., line[2], 1.],
                            [0.; 4],
                            settings.role("outline"),
                        );
                        continue;
                    }
                    let hot = *over == Some(i) && row.action.is_some();
                    let v = super::view::View { c, settings, pointer: None, hits: &mut vec![] };
                    let ink = if hot {
                        v.pick(line, true, false).0
                    } else if row.action.is_some() {
                        settings.role("on_surface")
                    } else {
                        style::alpha(settings.role("on_surface"), 0.55)
                    };
                    let middle = line[1] + height / 2.;
                    let mut left = line[0] + SPACE_MD;
                    if !row.glyph.is_empty() {
                        c.glyph(
                            style::glyph(row.glyph),
                            MARK,
                            left + MARK / 2.,
                            middle,
                            if !hot && row.action.is_some() {
                                settings.role("primary")
                            } else {
                                ink
                            },
                        );
                    }
                    if marks {
                        left += MARK + SPACE_MD;
                    }
                    let right = if row.submenu { 28. } else { 8. };
                    if row.submenu {
                        c.glyph(
                            style::glyph("chevron-right"),
                            MARK,
                            line[0] + line[2] - 8. - MARK / 2.,
                            middle,
                            ink,
                        );
                    }
                    let text = c.line(
                        Font {
                            size: style::FONT_BODY,
                            ..font(settings)
                        },
                        &row.label,
                        Some(line[0] + line[2] - right - left),
                    );
                    c.write(&text, left, middle - text.h / 2., ink);
                }
            }
        }
    }
}

/// The row under a point, relative to the menu's body.
fn row_at(rows: &[Row], y: f64) -> Option<usize> {
    let mut top = PAD;
    rows.iter().position(|r| {
        let from = top;
        top += r.height();
        y >= from && y < top
    })
}

/// The next row that can be chosen, for the arrow keys.
fn step(rows: &[Row], from: Option<usize>, back: bool) -> Option<usize> {
    let n = rows.len();
    let start = from.unwrap_or(if back { 0 } else { n.wrapping_sub(1) });
    (1..=n)
        .map(|i| {
            if back {
                (start + n - i) % n
            } else {
                (start.wrapping_add(i)) % n
            }
        })
        .find(|&i| rows[i].action.is_some())
}

impl Popup {
    pub fn is(&self, surface: &WlSurface) -> bool {
        self.popup.wl_surface() == surface
    }
    pub fn has_viewport(&self) -> bool {
        self.extra.viewport.is_some()
    }
    pub fn rescale(&mut self, scale: f64) {
        self.scale = scale;
        self.dirty = true;
    }
}

impl Shell {
    /// Opens a popup next to `target`, on the side `toward` faces. `parent` is a bar or dock, or a menu.
    pub fn popup(
        &mut self,
        parent: &WlSurface,
        target: Rect,
        toward: Edge,
        gap: f64,
        least: f64,
        content: Content,
    ) {
        let layer = self
            .surfaces
            .iter()
            .find(|s| s.layer.wl_surface() == parent)
            .map(|s| s.layer.clone());
        let above = self
            .popups
            .iter()
            .find(|p| p.is(parent))
            .map(|p| p.popup.clone());
        let (w, h) = content.size(&self.settings, least);
        let menu = !matches!(content, Content::Tip(_));
        let bleed = if menu && self.settings.shell.popup_shadows {
            self.settings.shadow.bleed().map(|n| n + 2.)
        } else {
            [0.; 4]
        };
        let size = (
            (w + bleed[0] + bleed[2]).ceil().max(1.),
            (h + bleed[1] + bleed[3]).ceil().max(1.),
        );
        let Ok(place) = XdgPositioner::new(&self.xdg) else {
            return;
        };
        // Compositors turn the anchor round when a submenu opens leftwards, but not the offset,
        // so its gap goes into the anchor on both sides.
        let target = if above.is_some() {
            [
                target[0] - gap + bleed[2],
                target[1],
                target[2] + 2. * gap - bleed[0] - bleed[2],
                target[3],
            ]
        } else {
            target
        };
        let [x, y, tw, th] = target.map(|n| n.round() as i32);
        place.set_size(size.0 as i32, size.1 as i32);
        place.set_anchor_rect(x, y, tw.max(1), th.max(1));
        // Submenus line their first row up with the row that opened them.
        let (at, gravity) = match toward {
            _ if above.is_some() => (At::TopRight, Gravity::BottomRight),
            Edge::Bottom => (At::Bottom, Gravity::Bottom),
            Edge::Top => (At::Top, Gravity::Top),
            Edge::Left => (At::Left, Gravity::Left),
            Edge::Right => (At::Right, Gravity::Right),
        };
        place.set_anchor(at);
        place.set_gravity(gravity);
        // Offsets are for the visible body, not the shadow around it.
        let (across, down) = ((bleed[2] - bleed[0]) / 2., (bleed[3] - bleed[1]) / 2.);
        let (dx, dy) = match toward {
            _ if above.is_some() => (0., -bleed[1] - PAD),
            Edge::Bottom => (across, gap - bleed[1]),
            Edge::Top => (across, bleed[3] - gap),
            Edge::Left => (bleed[2] - gap, down),
            Edge::Right => (gap - bleed[0], down),
        };
        place.set_offset(dx.round() as i32, dy.round() as i32);
        // A submenu goes to the other side rather than over its parent.
        let sideways = if above.is_some() {
            ConstraintAdjustment::FlipX
        } else {
            ConstraintAdjustment::SlideX
        };
        place.set_constraint_adjustment(sideways | ConstraintAdjustment::SlideY);
        let surface = self.compositor.create_surface(&self.qh);
        let extra = self.extras.attach(&surface, false, &self.qh);
        let Ok(popup) = XdgPopup::from_surface(
            above.as_ref().map(XdgPopup::xdg_surface),
            &place,
            &self.qh,
            surface,
            &self.xdg,
        ) else {
            return;
        };
        if above.is_none() {
            let Some(layer) = layer else { return };
            layer.get_popup(popup.xdg_popup());
        }
        let body = [bleed[0], bleed[1], w, h];
        if let Ok(region) = Region::new(&self.compositor) {
            // Tooltips let the pointer through.
            if menu {
                region.add(body[0] as i32, body[1] as i32, w as i32, h as i32);
            }
            popup
                .wl_surface()
                .set_input_region(Some(region.wl_region()));
        }
        // The menu of a window has a whole surface of its own to notice clicks, and no click to show for a grab.
        let alone = self
            .surfaces
            .iter()
            .any(|s| s.kind == Kind::Menu && s.layer.wl_surface() == parent);
        if menu && !alone && let (Some(seat), Some(serial)) = (self.seats.seats().next(), self.serial) {
            popup.xdg_popup().grab(&seat, serial);
        }
        popup.wl_surface().commit();
        self.popups.push(Popup {
            extra,
            popup,
            place,
            content,
            size: (size.0 as u32, size.1 as u32),
            body,
            scale: 1.,
            dirty: true,
            ready: false,
        });
    }

    /// Closes popups down to the first `keep`, newest first as the protocol wants.
    pub fn close_popups(&mut self, keep: usize) {
        while self.popups.len() > keep {
            if let Some(Popup {
                content: Content::Menu(_, _, Some((id, parent))),
                ..
            }) = self.popups.pop()
            {
                self.tray.closed(&id, parent);
            }
        }
        if keep == 0 {
            self.hover = None;
            self.window_menu = None;
            self.surfaces.retain(|s| s.kind != Kind::Menu);
        }
    }

    pub fn menu_open(&self) -> bool {
        self.popups
            .iter()
            .any(|p| !matches!(p.content, Content::Tip(_)))
    }

    /// Where popups of a bar or dock go: away from the screen edge.
    pub fn inward(&self, surface: &WlSurface) -> Edge {
        let Some(s) = self
            .surfaces
            .iter()
            .find(|s| s.layer.wl_surface() == surface)
        else {
            return Edge::Bottom;
        };
        let name = output_name(&self.outputs, &s.output);
        match if s.kind == Kind::Dock {
            self.settings.docks.get(&name).position
        } else {
            self.settings.bars.get(&name).position
        } {
            Edge::Top => Edge::Bottom,
            Edge::Bottom => Edge::Top,
            Edge::Left => Edge::Right,
            Edge::Right => Edge::Left,
        }
    }

    /// Opens a menu around the pointer, `cell` px square like the icon it was opened from.
    #[allow(clippy::too_many_arguments)]
    pub fn open_menu(
        &mut self,
        parent: &WlSurface,
        (x, y): (f64, f64),
        cell: f64,
        gap: f64,
        least: f64,
        rows: Vec<Row>,
        source: Option<(String, i32)>,
    ) {
        self.close_popups(0);
        let toward = self.inward(parent);
        self.popup(
            parent,
            [x - cell / 2., y - cell / 2., cell, cell],
            toward,
            gap,
            least,
            Content::Menu(rows, None, source),
        );
    }

    /// The compositor asks for the menu of a window. It opens once the surface under it is there.
    pub fn ask_window_menu(&mut self, asked: Value) {
        self.close_popups(0);
        if self.lock.is_some() {
            return;
        }
        let output = self
            .outputs
            .outputs()
            .find(|o| asked["output"] == output_name(&self.outputs, o));
        if let Some(output) = output {
            self.window_menu = Some(asked);
            self.add(output, Kind::Menu);
        }
    }

    pub fn open_window_menu(&mut self) {
        let surface = self.surfaces.iter().find(|s| s.kind == Kind::Menu);
        let Some((asked, surface)) = self
            .window_menu
            .take()
            .zip(surface.map(|s| s.layer.wl_surface().clone()))
        else {
            return;
        };
        let rows = taskbar::window_menu(&asked, &self.snapshot, &self.apps);
        if rows.is_empty() {
            return self.close_popups(0);
        }
        let content = Content::Menu(rows, None, None);
        // Popups hang from the middle of what they belong to, so this puts the corner at the pointer.
        let width = content.size(&self.settings, 220.).0;
        let [x, y] = ["x", "y"].map(|key| asked[key].as_f64().unwrap_or_default());
        self.popup(&surface, [x, y, width, 1.], Edge::Bottom, 0., 220., content);
    }

    /// Shows rows a tray item sent: in the menu waiting for them, or a new one.
    pub fn fill_menu(&mut self, id: &str, parent: i32, rows: Vec<Row>) {
        let shows = |p: &Popup| matches!(&p.content, Content::Menu(_, _, Some((i, n))) if i == id && *n == parent);
        if let Some(p) = self.popups.iter_mut().find(|p| shows(p)) {
            p.content = Content::Menu(rows, None, Some((id.to_owned(), parent)));
            let (w, h) = p.content.size(&self.settings, 246.);
            let size = (
                p.size.0 + (w - p.body[2]) as u32,
                p.size.1.saturating_add_signed((h - p.body[3]) as i32),
            );
            if size != p.size {
                (p.size, p.body[2], p.body[3]) = (size, w, h);
                p.place.set_size(size.0 as i32, size.1 as i32);
                p.popup.reposition(&p.place, 0);
            }
            p.dirty = true;
            return;
        }
        let source = Some((id.to_owned(), parent));
        if parent != 0 {
            let opener = self
                .popups
                .iter()
                .enumerate()
                .find_map(|(i, p)| match &p.content {
                    Content::Menu(rows, _, Some((item, _))) if item == id => rows
                        .iter()
                        .position(
                            |r| matches!(&r.action, Some(Action::TrayMenu(_, n)) if *n == parent),
                        )
                        .map(|row| (i, row)),
                    _ => None,
                });
            let Some((level, row)) = opener else { return };
            self.close_popups(level + 1);
            let p = &self.popups[level];
            let Content::Menu(above, ..) = &p.content else {
                return;
            };
            let top = p.body[1] + PAD + above[..row].iter().map(Row::height).sum::<f64>();
            let (surface, target) = (
                p.popup.wl_surface().clone(),
                [p.body[0], top, p.body[2], ROW],
            );
            self.popup(
                &surface,
                target,
                Edge::Right,
                4.,
                246.,
                Content::Menu(rows, None, source),
            );
        } else if let Some((surface, at)) = self.tray_at.take() {
            let name = self
                .surfaces
                .iter()
                .find(|s| s.layer.wl_surface() == &surface)
                .and_then(|s| self.outputs.info(&s.output))
                .and_then(|i| i.name)
                .unwrap_or_default();
            let cell = (self.settings.bars.get(&name).thickness - 10.).clamp(16., 40.);
            self.open_menu(&surface, at, cell, SPACE_MD, 246., rows, source);
        }
    }

    /// The parent entries whose rows are showing for a tray item.
    pub fn open_menus(&self, id: &str) -> Vec<i32> {
        self.popups
            .iter()
            .filter_map(|p| match &p.content {
                Content::Menu(_, _, Some((i, n))) if i == id => Some(*n),
                _ => None,
            })
            .collect()
    }

    fn choose(&mut self, action: Action) {
        // A submenu opens beside its parent once its rows arrive; anything else ends the menu.
        if !matches!(action, Action::TrayMenu(..)) {
            self.close_popups(0);
        }
        self.activate(action, None);
    }

    /// Handles pointer events on popups, and closes menus on a press anywhere else.
    pub fn popup_pointer(&mut self, event: &PointerEvent) -> bool {
        let Some(i) = self.popups.iter().position(|p| p.is(&event.surface)) else {
            let beside = |s: &Surface| {
                s.kind == Kind::Menu && s.layer.wl_surface() == &event.surface
            };
            let away = matches!(event.kind, PointerEventKind::Press { .. })
                && (self.menu_open() || self.surfaces.iter().any(beside));
            if away {
                self.close_popups(0);
            }
            return away;
        };
        let p = &mut self.popups[i];
        let (x, y) = (event.position.0 - p.body[0], event.position.1 - p.body[1]);
        if let Content::Layouts(cards) = &mut p.content {
            match event.kind {
                PointerEventKind::Axis { vertical, .. } => {
                    let steps = wayland::scroll_steps(&mut cards.scroll, vertical);
                    if steps != 0 {
                        let output = cards.output().to_owned();
                        self.cycle_layout(&output, steps);
                    }
                    return true;
                }
                PointerEventKind::Leave { .. } => cards.over = None,
                _ => cards.over = cards.at(x, y),
            }
            p.dirty = true;
            if matches!(event.kind, PointerEventKind::Press { button: 0x110, .. }) {
                self.choose_layout();
            }
            return true;
        }
        let Content::Menu(rows, over, _) = &mut p.content else {
            return true;
        };
        let now = if matches!(event.kind, PointerEventKind::Leave { .. })
            || x < PAD
            || x >= p.body[2] - PAD
        {
            None
        } else {
            row_at(rows, y)
        };
        if *over != now {
            *over = now;
            p.dirty = true;
        }
        if let PointerEventKind::Press {
            button: 0x110,
            serial,
            ..
        } = event.kind
        {
            let action = now.and_then(|n| rows[n].action.clone());
            self.serial = Some(serial);
            if let Some(action) = action {
                self.choose(action);
            }
        }
        true
    }

    /// Uses the highlighted card of the layout popup.
    fn choose_layout(&mut self) {
        if let Some(Content::Layouts(cards)) = self.popups.last().map(|p| &p.content)
            && let Some(command) = cards.choice()
        {
            self.close_popups(0);
            self.control.action(command);
        }
    }

    /// Arrow keys, Enter and Escape in the innermost menu.
    pub fn popup_key(&mut self, key: xkb::Keysym) {
        let Some(last) = self.popups.len().checked_sub(1) else {
            return;
        };
        if let Content::Layouts(cards) = &mut self.popups[last].content {
            match key {
                xkb::Keysym::Left | xkb::Keysym::Up | xkb::Keysym::ISO_Left_Tab => cards.step(-1),
                xkb::Keysym::Right | xkb::Keysym::Down | xkb::Keysym::Tab => cards.step(1),
                xkb::Keysym::Return | xkb::Keysym::KP_Enter => return self.choose_layout(),
                xkb::Keysym::Escape => return self.close_popups(last),
                _ => return,
            }
            self.popups[last].dirty = true;
            return;
        }
        let Content::Menu(rows, over, _) = &mut self.popups[last].content else {
            return;
        };
        match key {
            xkb::Keysym::Up | xkb::Keysym::Down => {
                *over = step(rows, *over, key == xkb::Keysym::Up)
            }
            xkb::Keysym::Return | xkb::Keysym::KP_Enter | xkb::Keysym::Right => {
                let row = over
                    .map(|i| rows[i].clone())
                    .filter(|r| r.submenu || key != xkb::Keysym::Right);
                if let Some(action) = row.and_then(|r| r.action) {
                    self.choose(action);
                }
                return;
            }
            xkb::Keysym::Escape | xkb::Keysym::Left => {
                if key == xkb::Keysym::Escape || last > 0 {
                    self.close_popups(last);
                }
                return;
            }
            _ => return,
        }
        self.popups[last].dirty = true;
    }

    /// Notes what the pointer is over, for its tooltip.
    pub fn hover(&mut self, surface: &WlSurface, target: Option<usize>) {
        if self.menu_open() {
            return;
        }
        match (&self.hover, target) {
            (Some(h), Some(t)) if h.surface == *surface && h.target == t => (),
            (None, None) => (),
            _ => {
                self.close_popups(0);
                self.hover = target.map(|target| Hover {
                    surface: surface.clone(),
                    target,
                    since: Instant::now(),
                    shown: false,
                });
            }
        }
    }

    pub fn poll_hover(&mut self) {
        let Some(h) = &mut self.hover else { return };
        if h.shown || h.since.elapsed() < DELAY {
            return;
        }
        h.shown = true;
        let (surface, target) = (h.surface.clone(), h.target);
        let Some(s) = self
            .surfaces
            .iter()
            .find(|s| s.layer.wl_surface() == &surface)
        else {
            return;
        };
        let name = output_name(&self.outputs, &s.output);
        let Some(hit) = s.hits.get(target) else {
            return;
        };
        let target_rect = hit.rect();
        let item = match hit.action {
            Action::Dock(i) => Some(i),
            _ => (s.kind == Kind::Dock).then_some(target),
        };
        let tip = if let Some(item) = item {
            let windows = ui::windows(&self.snapshot);
            Some(Tip::Text(dock::tooltip(
                dock::items(&self.settings, &self.apps, windows, &name).get(item),
                &self.apps,
            )))
        } else {
            match &hit.action {
                action if s.kind == Kind::Panel && self.panel.as_deref() == Some("den") => {
                    self.status.den.hint(action, &self.apps).map(Tip::Text)
                }
                action if s.kind == Kind::Panel => super::center::tip(action)
                    .or_else(|| match self.panel.as_deref() {
                        Some("launcher") => super::launcher::hint(action, &self.settings),
                        _ => None,
                    })
                    .map(|t| Tip::Text(t.into())),
                Action::Task(task) => {
                    taskbar::tooltip(&self.settings, &self.snapshot, &name, task).map(Tip::Text)
                }
                Action::Tray(id) => self.tray.find(id).map(|i| Tip::Text(i.tooltip())),
                Action::Widget(id) => {
                    bar::tooltip(&self.settings, &self.status, &self.snapshot, &name, id)
                }
                _ => None,
            }
        };
        let Some(tip) = tip.filter(|t| match t {
            Tip::Text(s) => !s.is_empty(),
            Tip::Table(rows) => !rows.is_empty(),
        }) else {
            return;
        };
        let toward = self.inward(&surface);
        // Dock tooltips sit against the icon rather than its cell.
        let inset = if s.kind == Kind::Dock {
            dock::CELL_PAD
        } else {
            0.
        };
        let [x, y, w, h] = target_rect;
        let target = [x + inset, y + inset, w - 2. * inset, h - 2. * inset];
        self.popup(&surface, target, toward, SPACE_SM, 0., Content::Tip(tip));
    }

    pub fn paint_popups(&mut self) -> Result<()> {
        for p in &mut self.popups {
            if let Content::Layouts(cards) = &mut p.content {
                p.dirty |= cards.follow(&self.snapshot);
            }
        }
        for p in self.popups.iter_mut().filter(|p| p.dirty && p.ready) {
            let device = |n: u32| (f64::from(n) * p.scale).round().max(1.) as i32;
            let (w, h) = (device(p.size.0), device(p.size.1));
            let (buffer, data) = self
                .pool
                .create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)?;
            Canvas::paint(data, w, h, p.scale, |c| {
                c.skin.set(super::view::skin(&self.settings, "popups"));
                p.content.draw(c, &self.settings, p.body)
            });
            p.extra
                .present(p.popup.wl_surface(), p.size, p.scale, &buffer)?;
            p.dirty = false;
        }
        Ok(())
    }
}

impl PopupHandler for Shell {
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        popup: &XdgPopup,
        config: PopupConfigure,
    ) {
        if let Some(p) = self.popups.iter_mut().find(|p| p.popup == *popup) {
            p.ready = true;
            p.dirty = true;
            if config.width > 0 && config.height > 0 {
                // The compositor may shrink a menu that does not fit the screen.
                let (w, h) = (config.width as u32, config.height as u32);
                p.body[2] -= f64::from(p.size.0.saturating_sub(w));
                p.body[3] -= f64::from(p.size.1.saturating_sub(h));
                p.size = (w, h);
            }
        }
    }
    fn done(&mut self, _: &Connection, _: &QueueHandle<Self>, popup: &XdgPopup) {
        if let Some(i) = self.popups.iter().position(|p| p.popup == *popup) {
            self.close_popups(i);
        }
    }
}


#[test]
fn menus_and_tips_size_to_their_rows_and_skip_what_cannot_be_chosen() {
    let settings = Settings::read("");
    let act = || Some(Action::Close);
    let rows = vec![
        Row::text("Pin", act()),
        Row::rule(),
        Row::text("Unavailable", None),
        Row::text("Close", act()),
    ];
    let menu = Content::Menu(rows.clone(), None, None);
    assert_eq!(menu.size(&settings, 240.), (240., 3. * 32. + 10. + 12.));
    assert_eq!(
        (
            row_at(&rows, 5.),
            row_at(&rows, 6.),
            row_at(&rows, 48.),
            row_at(&rows, 117.)
        ),
        (None, Some(0), Some(2), None)
    );
    assert_eq!(
        (
            step(&rows, None, false),
            step(&rows, Some(0), false),
            step(&rows, Some(0), true)
        ),
        (Some(0), Some(3), Some(3))
    );
    assert_eq!(
        (step(&[], None, false), step(&[Row::rule()], None, true)),
        (None, None)
    );
    let long = Row::text(&"wide ".repeat(100), act());
    assert_eq!(
        Content::Menu(vec![long], None, None)
            .size(&settings, 240.)
            .0,
        420.
    );
    // Long tips wrap to three lines at most.
    let (w, h) = Content::Tip(Tip::Text("word ".repeat(200))).size(&settings, 0.);
    let one = Content::Tip(Tip::Text("word".into())).size(&settings, 0.);
    assert!(w <= 306. && h > one.1 * 1.5 && h < one.1 * 3.);
    let table = Content::Tip(Tip::Table(vec![
        ("Volume", "30%".into()),
        ("Device", "x".repeat(200)),
    ]))
    .size(&settings, 0.);
    assert!(table.0 <= 306. && table.1 > one.1);
}

#[test]
fn menus_follow_the_style_of_the_bar() {
    let row = Row { label: "Open".into(), action: Some(Action::Close), glyph: "pin", submenu: false };
    let menu = Content::Menu(vec![row], Some(0), None);
    let drawn = |text: &str| {
        let settings = Settings::read(text);
        let mut pixels = vec![0; 160 * 60 * 4];
        Canvas::paint(&mut pixels, 160, 60, 1, |c| {
            c.skin.set(super::view::skin(&settings, "popups"));
            menu.draw(c, &settings, [0., 0., 160., 60.]);
        });
        pixels
    };
    let of = |style: &str| drawn(&format!("bar.default.widget_style='{style}'"));
    let all: std::collections::HashSet<_> = super::bar::STYLES.into_iter().map(of).collect();
    assert_eq!(all.len(), super::bar::STYLES.len());
    let own = "bar.default.widget_style='box'\nshell.surface_style.popups='glass'";
    assert_eq!(drawn(own), of("glass"));
}
