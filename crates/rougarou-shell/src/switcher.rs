//! The window switcher: a carousel of the open windows over the whole output, or a compact row of them.
use super::*;
use draw::{Icon, Rect};
use smithay_client_toolkit::{
    reexports::protocols::ext::{
        foreign_toplevel_list::v1::client::{
            ext_foreign_toplevel_handle_v1::{
                self as handle, ExtForeignToplevelHandleV1 as Handle,
            },
            ext_foreign_toplevel_list_v1::{self as list, ExtForeignToplevelListV1 as List},
        },
        image_capture_source::v1::client::ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1 as Sources,
        image_copy_capture::v1::client::{
            ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1 as Frame},
            ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1 as Manager, Options},
            ext_image_copy_capture_session_v1::{
                self as session, ExtImageCopyCaptureSessionV1 as Session,
            },
        },
    },
    shm::slot::Buffer,
};
use style::{ANIM_NORMAL, FONT_BODY, FONT_CAPTION, SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XS};
use ui::{Action, Hit};
use view::{Variant, View};
use wayland_client::{Dispatch, Proxy, WEnum, globals::GlobalList};

pub const SHOWN: usize = 5;
const MARGIN: f64 = 32.;
pub const COUNT: (f64, f64) = (88., 32.);
const CAPTION: f64 = 44.;
/// Widths of the selected card and those next to it, and how far they tuck under each other.
const WIDTHS: [f64; 3] = [500., 380., 280.];
const OVERLAP: f64 = 60.;
const COMPACT: f64 = 220.;
const CLOSE: f64 = 24.;
/// Holding one of these keeps a switcher open.
pub const MODIFIERS: [&str; 3] = [xkb::MOD_NAME_CTRL, xkb::MOD_NAME_ALT, xkb::MOD_NAME_LOGO];

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct Config {
    /// `carousel` or `compact`.
    pub style: String,
    pub mru: bool,
    pub show_caption: bool,
    pub show_count: bool,
    pub show_app_icon: bool,
    pub show_all_outputs: bool,
    pub current_workspace_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Card {
    pub index: usize,
    /// How many places it is from the front one.
    pub slot: isize,
    pub rect: Rect,
    caption: bool,
}

pub struct Layout {
    panel: Rect,
    boxed: bool,
    pub count: (f64, f64),
    pub strip: Rect,
    pub cards: Vec<Card>,
}

/// The height of a card without its caption.
fn tall(width: f64) -> f64 {
    (width - 2. * SPACE_XS).max(0.) / 1.6 + 2. * SPACE_XS
}

/// `grow` makes the cards of a carousel that much larger where there is room for `most` of them, or fewer.
pub fn layout(
    cfg: &Config,
    room: (f64, f64),
    count: usize,
    chosen: usize,
    grow: f64,
    most: usize,
) -> Layout {
    let boxed = cfg.style == "compact";
    let mut shown = count.clamp(1, most);
    let (wide, high) = (
        (room.0 - 2. * MARGIN).max(1.),
        (room.1 - 2. * MARGIN).max(1.),
    );
    let head = if cfg.show_count {
        COUNT.1 + SPACE_MD
    } else {
        0.
    };
    let foot = if cfg.show_caption {
        SPACE_MD + CAPTION
    } else {
        0.
    };
    let pad = if boxed { SPACE_LG } else { 0. };
    let (mut widths, mut overlap) = (WIDTHS.map(|w| w * grow), OVERLAP * grow);
    if boxed {
        let gaps = SPACE_MD * (shown - 1) as f64;
        let mut width =
            COMPACT * ((wide - 2. * pad - gaps).max(1.) / (COMPACT * shown as f64)).min(1.);
        let (fixed, card) = (2. * pad + head, tall(width) + foot);
        if fixed + card > high {
            width *= ((high - fixed).max(1.) / card).min(1.);
        }
        (widths, overlap) = ([width; 3], -SPACE_MD);
    } else {
        let wanted = |shown: usize| {
            (1..=shown / 2)
                .map(|i| 2. * (widths[i] - overlap))
                .sum::<f64>()
                + widths[0]
        };
        while shown > 3 && wide / wanted(shown) < 0.72 {
            shown -= 1;
        }
        let mut factor = (wide / wanted(shown)).min(1.);
        for _ in 0..2 {
            let strip = tall(widths[0] * factor) + foot;
            if head + strip > high {
                factor *= ((high - head).max(1.) / strip).min(1.);
            }
        }
        widths = widths.map(|w| w * factor);
        overlap *= factor;
    }
    let width = if boxed {
        widths[0] * shown as f64 + SPACE_MD * (shown - 1) as f64
    } else {
        widths[0]
            + (1..=shown / 2)
                .map(|i| 2. * (widths[i] - overlap))
                .sum::<f64>()
    };
    let size = (width + 2. * pad, 2. * pad + head + tall(widths[0]) + foot);
    let panel = [
        ((room.0 - size.0) / 2.).round(),
        ((room.1 - size.1) / 2.).round(),
        size.0,
        size.1,
    ];
    let strip = [
        panel[0] + pad,
        panel[1] + pad + head,
        width,
        tall(widths[0]) + foot,
    ];
    let shown = shown.min(count);
    let middle = (shown / 2) as isize;
    let cards = (0..shown as isize)
        .map(|i| {
            let slot = i - middle;
            let index = (chosen as isize + slot).rem_euclid(count as isize) as usize;
            let w = widths[slot.unsigned_abs()];
            let x = if boxed {
                i as f64 * (w + SPACE_MD)
            } else {
                let start = (width - widths[0]) / 2.;
                // Each one further out starts where the one before it ends, less the overlap.
                let out: f64 = (1..slot.unsigned_abs()).map(|n| widths[n] - overlap).sum();
                match slot.signum() {
                    0 => start,
                    -1 => start - out - w + overlap,
                    _ => start + widths[0] - overlap + out,
                }
            };
            Card {
                index,
                slot,
                rect: [
                    strip[0] + x,
                    strip[1] + (tall(widths[0]) - tall(w)) / 2.,
                    w,
                    tall(w),
                ],
                caption: cfg.show_caption && (boxed || slot == 0),
            }
        })
        .collect();
    Layout {
        panel,
        boxed,
        count: (panel[0] + (size.0 - COUNT.0) / 2., panel[1] + pad),
        strip,
        cards,
    }
}

fn id(window: &Value) -> u64 {
    window["id"].as_u64().unwrap_or(u64::MAX)
}

/// The windows to list, the focused one first. `recent` puts the last used in front.
fn windows(cfg: &Config, state: &Value, output: &str, recent: &[u64]) -> Vec<Value> {
    let outputs = state["outputs"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut found: Vec<_> = ui::windows(state)
        .iter()
        .filter(|w| cfg.show_all_outputs || w["output"] == output)
        .filter(|w| {
            !cfg.current_workspace_only
                || w["minimized"] != true
                    && outputs
                        .iter()
                        .any(|o| o["name"] == w["output"] && o["active"] == w["workspace"])
        })
        .cloned()
        .collect();
    found.sort_by_key(|w| {
        (
            w["focused"] != true,
            recent
                .iter()
                .position(|r| cfg.mru && *r == id(w))
                .unwrap_or(usize::MAX),
            w["workspace"].as_u64(),
        )
    });
    found
}

/// Where the card of a window, or of whatever else has this key, is on screen, and how visible.
type Shown = (u64, Rect, f64);

/// Cards in a row, which glide to their new places when another one comes to the front.
#[derive(Default)]
pub struct Carousel {
    pub chosen: usize,
    from: Vec<Shown>,
    moved: Option<Instant>,
    shown: std::cell::RefCell<Vec<Shown>>,
}

#[derive(Default)]
pub struct Panel {
    windows: Vec<Value>,
    row: Carousel,
    output: String,
    /// Letting go of the modifiers picks the window.
    held: bool,
}

fn between(from: Rect, to: Rect, part: f64) -> Rect {
    std::array::from_fn(|i| from[i] + (to[i] - from[i]) * part)
}

/// A card a step out of its place, smaller, as it comes and goes.
fn aside([x, y, w, h]: Rect, by: f64) -> Rect {
    [x + by * w, y + 0.05 * h, 0.9 * w, 0.9 * h]
}

impl Carousel {
    pub fn moving(&self) -> bool {
        self.moved.is_some_and(|m| m.elapsed().as_millis() < 1000)
    }

    pub fn go(&mut self, by: isize, count: usize) {
        if count == 0 {
            return;
        }
        // Cards still on their way in stay solid when hurried along.
        self.from = self
            .shown
            .borrow()
            .iter()
            .map(|s| (s.0, s.1, if self.moving() && s.2 > 0. { 1. } else { s.2 }))
            .collect();
        self.chosen = (self.chosen as isize + by).rem_euclid(count as isize) as usize;
        self.moved = Some(Instant::now());
    }

    /// How far the cards are on their way, up to 1.
    pub fn part(&self, settings: &Settings) -> f64 {
        match self.moved {
            Some(m) if settings.animations => {
                1. - (1.
                    - m.elapsed().as_secs_f64() * 1000. * settings.animation_speed
                        / ANIM_NORMAL as f64)
                    .max(0.)
                    .powi(3)
            }
            _ => 1.,
        }
    }

    /// The cards where they are right now, those that leave included. The front one comes last.
    pub fn cards(
        &self,
        at: &Layout,
        settings: &Settings,
        room: f64,
        keys: &[u64],
    ) -> Vec<(Card, Shown)> {
        let part = self.part(settings);
        let mut cards: Vec<(Card, Shown)> = at
            .cards
            .iter()
            .map(|card| {
                let key = keys[card.index];
                let old = self.from.iter().find(|f| f.0 == key).filter(|_| part < 1.);
                let (from, seen) = if self.moved.is_none() {
                    (card.rect, 1.)
                } else {
                    old.map_or_else(
                        || (aside(card.rect, 0.25 * card.slot.signum() as f64), 0.),
                        |o| (o.1, o.2),
                    )
                };
                (
                    *card,
                    (
                        key,
                        between(from, card.rect, part),
                        seen + (1. - seen) * part,
                    ),
                )
            })
            .collect();
        if part < 1. {
            for old in self
                .from
                .iter()
                .filter(|f| f.2 > 0. && !cards.iter().any(|c| c.1.0 == f.0))
                .copied()
                .collect::<Vec<_>>()
            {
                let Some(index) = keys.iter().position(|k| *k == old.0) else {
                    continue;
                };
                let side = if old.1[0] + old.1[2] / 2. < room / 2. {
                    -1.
                } else {
                    1.
                };
                cards.push((
                    Card {
                        index,
                        slot: 3 * side as isize,
                        rect: old.1,
                        caption: false,
                    },
                    (
                        old.0,
                        between(old.1, aside(old.1, 0.3 * side), part),
                        old.2 * (1. - part),
                    ),
                ));
            }
        }
        self.shown.replace(cards.iter().map(|c| c.1).collect());
        // The outermost first, so those nearer the middle cover them.
        cards.sort_by_key(|c| std::cmp::Reverse(c.0.slot.abs()));
        cards
    }
}

/// The frame of a card. Returns the area inside for what it shows, and how round that is.
pub fn frame(v: &View, card: &Card, rect: Rect, hovered: bool, accent: u32) -> (Rect, f64) {
    let (c, settings) = (v.c, v.settings);
    let role = |name| settings.role(name);
    let round = settings.radius(12.);
    let shadow = &settings.shadow;
    if card.slot == 0 && shadow.alpha > 0. {
        // Stretched from the size it ends at: working one out for each size on the way is slow.
        let [_, _, w, h] = card.rect;
        c.scaled(rect[0], rect[1], rect[2] / w, || {
            c.shadow(
                [rect[0], rect[1], w, h],
                [round; 4],
                shadow.size,
                shadow.offset(),
                style::alpha(0xff000000, shadow.alpha.clamp(0., 1.)),
            )
        });
    }
    c.fill(rect, [round; 4], role("surface"));
    let (width, line) = match () {
        _ if card.slot == 0 => (3., accent),
        _ if hovered => (3., role("hover")),
        _ => (1., style::alpha(role("outline"), 0.5)),
    };
    c.border(rect, [round; 4], width, line);
    let view = [
        rect[0] + SPACE_XS,
        rect[1] + SPACE_XS,
        rect[2] - 2. * SPACE_XS,
        rect[3] - 2. * SPACE_XS,
    ];
    let inner = (round - SPACE_XS).max(0.);
    c.fill(view, [inner; 4], role("surface_variant"));
    (view, inner)
}

/// Fades a card or its caption. Only a layer as large as that is needed, not one for the whole screen.
pub fn fade(c: &Canvas, [x, y, w, h]: Rect, seen: f64, draw: impl FnOnce()) {
    if seen >= 1. {
        return draw();
    }
    // With room for the shadow and the caption.
    let room = [x - 64., y - 64., w + 128., h + 128.];
    c.clip(room, [0.; 4], || c.transition(seen, draw));
}

/// Darkens what a card shows the further it is from the front.
pub fn recede(v: &View, slot: isize, view: Rect, round: f64) {
    let dark = match slot.abs() {
        0 => 0.,
        1 => 0.125,
        _ => 0.25,
    };
    let color = style::alpha(v.settings.role("shadow"), dark);
    v.c.fill(view, [round; 4], color);
}

/// A title and a line about it below a card, on a fill and in the inks of both.
pub fn caption(v: &View, rect: Rect, [title, about]: [&str; 2], [fill, ink, faint]: [u32; 3]) {
    let (c, round) = (v.c, [v.settings.radius(12.); 4]);
    let badge = [rect[0], rect[1] + rect[3] + SPACE_MD, rect[2], CAPTION];
    c.fill(badge, round, fill);
    c.border(
        badge,
        round,
        1.,
        style::alpha(v.settings.role("outline"), 0.5),
    );
    let room = Some((badge[2] - 2. * SPACE_LG).max(0.));
    let title = c.line(v.font(FONT_BODY, 700), title, room);
    let about = c.line(v.font(FONT_CAPTION, 400), about, room);
    let top = badge[1] + (CAPTION - title.h - about.h) / 2.;
    c.write(&title, badge[0] + (badge[2] - title.w) / 2., top, ink);
    c.write(
        &about,
        badge[0] + (badge[2] - about.w) / 2.,
        top + title.h,
        faint,
    );
}

impl Panel {
    pub fn moving(&self) -> bool {
        self.row.moving()
    }

    pub fn draw(
        &self,
        v: &mut View,
        room: (f64, f64),
        opened: f64,
        apps: &[App],
        pictures: &[(u64, Icon)],
    ) {
        let (c, settings) = (v.c, v.settings);
        let cfg = &settings.shell.window_switcher;
        let role = |name| settings.role(name);
        let faint = style::alpha(role("outline"), 0.5);
        let at = layout(cfg, room, self.windows.len(), self.row.chosen, 1., SHOWN);
        c.fill(
            [0., 0., room.0, room.1],
            [0.; 4],
            style::alpha(role("shadow"), 0.3 * opened),
        );
        let keys: Vec<_> = self.windows.iter().map(id).collect();
        let cards = self.row.cards(&at, settings, room.0, &keys);
        let pointer = v.pointer;
        let hovered = cards
            .iter()
            .rev()
            .find(|card| v.over(card.1.1))
            .map(|card| card.1.0);
        let mut hits = vec![];
        c.transition(opened, || {
            c.scaled(room.0 / 2., room.1 / 2., 0.95 + 0.05 * opened, || {
                let round = [settings.radius(12.); 4];
                if at.boxed {
                    c.fill(at.panel, round, role("surface"));
                    c.border(at.panel, round, 1., faint);
                }
                if cfg.show_count {
                    let badge = [at.count.0, at.count.1, COUNT.0, COUNT.1];
                    let round = [settings.radius(6.); 4];
                    c.fill(badge, round, role("surface"));
                    c.border(badge, round, 1., faint);
                    let text = if self.windows.is_empty() {
                        "0 windows".into()
                    } else {
                        format!("{} / {}", self.row.chosen + 1, self.windows.len())
                    };
                    let line = c.line(v.font(FONT_CAPTION, 500), &text, None);
                    c.write(
                        &line,
                        badge[0] + (COUNT.0 - line.w) / 2.,
                        badge[1] + (COUNT.1 - line.h) / 2.,
                        role("on_surface_variant"),
                    );
                }
                if self.windows.is_empty() {
                    let line = c.line(v.font(style::FONT_BODY, 400), "No open windows", None);
                    c.write(
                        &line,
                        at.strip[0] + (at.strip[2] - line.w) / 2.,
                        at.strip[1] + (at.strip[3] - line.h) / 2.,
                        role("on_surface_variant"),
                    );
                }
                for (card, (key, rect, seen)) in &cards {
                    let window = &self.windows[card.index];
                    fade(c, *rect, *seen, || {
                        self.card(
                            v,
                            window,
                            card,
                            *rect,
                            hovered == Some(*key),
                            pointer,
                            apps,
                            pictures,
                            &mut hits,
                        )
                    });
                }
            })
        });
        // The front card was drawn last and takes the pointer first.
        v.hits.extend(hits.into_iter().rev());
    }

    #[allow(clippy::too_many_arguments)]
    fn card(
        &self,
        v: &View,
        window: &Value,
        card: &Card,
        rect: Rect,
        hovered: bool,
        pointer: Option<(f64, f64)>,
        apps: &[App],
        pictures: &[(u64, Icon)],
        hits: &mut Vec<Hit>,
    ) {
        let (c, settings) = (v.c, v.settings);
        let role = |name| settings.role(name);
        let (view, inner) = frame(v, card, rect, hovered, role("primary"));
        let picture = pictures.iter().find(|p| p.0 == id(window)).map(|p| &p.1);
        if let Some(picture) = picture {
            c.clip(view, [inner; 4], || c.fitted(picture, view));
        }
        recede(v, card.slot, view, inner);
        let name = window["app_id"].as_str().unwrap_or_default();
        let app = App::for_window(apps, name).map(|i| &apps[i]);
        if settings.shell.window_switcher.show_app_icon {
            let size = view[2].min(view[3]) * if picture.is_some() { 0.12 } else { 0.28 };
            let (mut x, mut y) = (
                view[0] + (view[2] - size) / 2.,
                view[1] + (view[3] - size) / 2.,
            );
            if picture.is_some() {
                x = if card.slot > 0 {
                    view[0] + view[2] - size - SPACE_SM
                } else {
                    view[0] + SPACE_SM
                };
                y = view[1] + view[3] - size - SPACE_SM;
            }
            match app.and_then(App::icon) {
                Some(icon) => c.picture(icon, x.round(), y.round(), size, 1.),
                None => {
                    c.glyph(
                        style::glyph("app-window"),
                        size,
                        x + size / 2.,
                        y + size / 2.,
                        role("on_surface_variant"),
                    );
                }
            }
        }
        hits.push(bar::hit(rect, Action::Window(id(window))));
        if hovered {
            let x = if card.slot < 0 {
                view[0] + SPACE_XS
            } else {
                view[0] + view[2] - CLOSE - SPACE_XS
            };
            let rect = [x.round(), (view[1] + SPACE_XS).round(), CLOSE, CLOSE];
            let hot = pointer.is_some_and(|(x, y)| draw::inside(rect, x, y));
            let (fill, ink) = v.colors(Variant::Outline, hot, false);
            let round = [settings.radius(6.); 4];
            c.fill(rect, round, fill);
            if settings.shell.button_borders {
                c.border(rect, round, 1., role("outline"));
            }
            c.glyph(
                style::glyph("close"),
                FONT_CAPTION,
                rect[0] + CLOSE / 2.,
                rect[1] + CLOSE / 2.,
                ink,
            );
            hits.push(bar::hit(
                rect,
                Action::Command(json!({"cmd":"close-window","id":id(window)})),
            ));
        }
        if card.caption {
            caption(
                v,
                rect,
                [
                    &ui::window_name(window),
                    app.map_or(name, |a| a.name.as_str()),
                ],
                [
                    role("surface"),
                    role("on_surface"),
                    role("on_surface_variant"),
                ],
            );
        }
    }
}

impl Shell {
    /// Opens the switcher, or moves on if it is open. `hold` picks the window once the modifiers are let go.
    pub fn switch_windows(&mut self, hold: bool) {
        if self.panel.as_deref() == Some("windows") {
            return self.switcher_scroll(if self.held(&[xkb::MOD_NAME_SHIFT]) {
                -1
            } else {
                1
            });
        }
        self.open("windows", "", None);
        self.switcher.held = hold;
    }

    pub fn held(&self, names: &[&str]) -> bool {
        self.keys.as_ref().is_some_and(|k| {
            names
                .iter()
                .any(|name| k.mod_name_is_active(*name, xkb::STATE_MODS_EFFECTIVE))
        })
    }

    pub fn switcher_open(&mut self, output: &WlOutput) {
        self.switcher.output = output_name(&self.outputs, output);
        self.switcher.windows = windows(
            &self.settings.shell.window_switcher,
            &self.snapshot,
            &self.switcher.output,
            &self.recent,
        );
        let list = &self.switcher.windows;
        self.switcher.row.chosen = usize::from(list.len() > 1 && list[0]["focused"] == true);
        self.thumbs.queue = list.iter().map(id).collect();
        self.next_thumb();
    }

    /// Follows the compositor's windows: their order of use, and the open switcher.
    pub fn switcher_update(&mut self) {
        let all = ui::windows(&self.snapshot);
        if self.panel.as_deref() != Some("windows") {
            self.recent.retain(|r| all.iter().any(|w| id(w) == *r));
            if let Some(now) = all.iter().find(|w| w["focused"] == true).map(id) {
                self.recent.retain(|r| *r != now);
                self.recent.insert(0, now);
            }
            return;
        }
        let p = &mut self.switcher;
        let chosen = p.windows.get(p.row.chosen).map(id);
        // Those listed keep their places while it is open.
        let found = windows(
            &self.settings.shell.window_switcher,
            &self.snapshot,
            &p.output,
            &self.recent,
        );
        let order: Vec<_> = p.windows.iter().map(id).collect();
        p.windows = found;
        p.windows
            .sort_by_key(|w| order.iter().position(|o| *o == id(w)).unwrap_or(usize::MAX));
        p.row.chosen = p
            .windows
            .iter()
            .position(|w| Some(id(w)) == chosen)
            .unwrap_or(p.row.chosen.min(p.windows.len().saturating_sub(1)));
        self.redraw();
    }

    pub fn switcher_pick(&mut self, window: Option<u64>) {
        let window = window.or_else(|| self.switcher.windows.get(self.switcher.row.chosen).map(id));
        self.close();
        if let Some(window) = window {
            self.control
                .action(json!({"cmd":"focus-window","id":window}));
        }
    }

    pub fn switcher_key(&mut self, key: xkb::Keysym) {
        use xkb::Keysym as K;
        let by = match key {
            K::Escape => return self.close(),
            K::Return | K::KP_Enter => return self.switcher_pick(None),
            K::Left | K::Up | K::ISO_Left_Tab => -1,
            K::Tab if self.held(&[xkb::MOD_NAME_SHIFT]) => -1,
            K::Right | K::Down | K::Tab => 1,
            _ => return,
        };
        self.switcher_scroll(by);
    }

    pub fn switcher_scroll(&mut self, steps: isize) {
        if steps != 0 {
            let count = self.switcher.windows.len();
            self.switcher.row.go(steps.signum(), count);
            self.redraw();
        }
    }

    pub fn switcher_modifiers(&mut self) {
        if self.panel.as_deref() != Some("windows") {
            return;
        }
        let held = self.held(&MODIFIERS);
        if self.switcher.held && !held {
            return self.switcher_pick(None);
        }
        self.switcher.held |= held;
    }
}

/// Pictures of the windows, taken one at a time when the switcher opens.
#[derive(Default)]
pub struct Thumbs {
    managers: Option<(Sources, Manager, List)>,
    handles: Vec<(Handle, String)>,
    queue: std::collections::VecDeque<u64>,
    shot: Option<Shot>,
    pub done: Vec<(u64, Icon)>,
}

struct Shot {
    window: u64,
    session: Session,
    size: (u32, u32),
    frame: Option<(Frame, Buffer)>,
    started: Instant,
}

impl Drop for Shot {
    fn drop(&mut self) {
        if let Some((frame, _)) = self.frame.take() {
            frame.destroy();
        }
        self.session.destroy();
    }
}

impl Thumbs {
    pub fn busy(&self) -> bool {
        self.shot.is_some()
    }
    pub fn new(globals: &GlobalList, qh: &QueueHandle<Shell>) -> Self {
        let managers = (|| {
            Some((
                globals.bind(qh, 1..=1, ()).ok()?,
                globals.bind(qh, 1..=1, ()).ok()?,
                globals.bind(qh, 1..=1, ()).ok()?,
            ))
        })();
        Self {
            managers,
            ..Self::default()
        }
    }

    pub fn clear(&mut self) {
        (self.queue, self.shot, self.done) = Default::default();
    }
}

/// Shrinks a picture `by` times, averaging the pixels that fall together.
pub fn shrink(pixels: &[u8], w: usize, h: usize, stride: usize, by: usize) -> wallpaper::Image {
    let (tw, th) = ((w / by).max(1), (h / by).max(1));
    let mut out = Vec::with_capacity(tw * th);
    for y in 0..th {
        for x in 0..tw {
            let mut sum = [0usize; 4];
            let (rows, cols) = (y * by..((y + 1) * by).min(h), x * by..((x + 1) * by).min(w));
            let count = rows.len() * cols.len();
            for row in rows {
                for col in cols.clone() {
                    let at = row * stride + col * 4;
                    for (s, p) in sum.iter_mut().zip(&pixels[at..at + 4]) {
                        *s += usize::from(*p);
                    }
                }
            }
            let [b, g, r, a] = sum.map(|s| (s / count.max(1)) as u32);
            out.push(a << 24 | r << 16 | g << 8 | b);
        }
    }
    wallpaper::Image {
        w: tw as i32,
        h: th as i32,
        pixels: out,
    }
}

impl Shell {
    /// Takes pictures of these windows too.
    pub fn want_thumbs(&mut self, windows: &[u64]) {
        self.thumbs.queue.extend(windows);
        if !self.thumbs.busy() {
            self.next_thumb();
        }
    }

    fn next_thumb(&mut self) {
        self.thumbs.shot = None;
        let Some((sources, manager, _)) = &self.thumbs.managers else {
            return;
        };
        while let Some(window) = self.thumbs.queue.pop_front() {
            let Some(name) = self
                .switcher
                .windows
                .iter()
                .chain(
                    self.snapshot["scratchpads"]
                        .as_array()
                        .into_iter()
                        .flatten(),
                )
                .find(|w| id(w) == window && w["minimized"] != true)
                .and_then(|w| w["identifier"].as_str())
            else {
                continue;
            };
            let Some((handle, _)) = self.thumbs.handles.iter().find(|h| h.1 == name) else {
                continue;
            };
            let source = sources.create_source(handle, &self.qh, ());
            let session = manager.create_session(&source, Options::empty(), &self.qh, window);
            source.destroy();
            self.thumbs.shot = Some(Shot {
                window,
                session,
                size: (0, 0),
                frame: None,
                started: Instant::now(),
            });
            return;
        }
    }

    /// Gives up on a window that never answers.
    pub fn poll_thumbs(&mut self) {
        if self
            .thumbs
            .shot
            .as_ref()
            .is_some_and(|s| s.started.elapsed() > Duration::from_secs(1))
        {
            self.next_thumb();
        }
    }
}

wayland_client::delegate_noop!(Shell: ignore Sources);

impl Dispatch<List, ()> for Shell {
    fn event(
        state: &mut Self,
        _: &List,
        event: list::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let list::Event::Toplevel { toplevel } = event {
            state.thumbs.handles.push((toplevel, String::new()));
        }
    }
    wayland_client::event_created_child!(Shell, List, [list::EVT_TOPLEVEL_OPCODE => (Handle, ())]);
}

impl Dispatch<Handle, ()> for Shell {
    fn event(
        state: &mut Self,
        handle: &Handle,
        event: handle::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            handle::Event::Identifier { identifier } => {
                if let Some(h) = state.thumbs.handles.iter_mut().find(|h| &h.0 == handle) {
                    h.1 = identifier;
                }
            }
            handle::Event::Closed => {
                state.thumbs.handles.retain(|h| &h.0 != handle);
                handle.destroy();
            }
            _ => (),
        }
    }
}

impl Dispatch<Session, u64> for Shell {
    fn event(
        state: &mut Self,
        session: &Session,
        event: session::Event,
        window: &u64,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let Some(shot) = state.thumbs.shot.as_mut().filter(|s| &s.session == session) else {
            return;
        };
        match event {
            session::Event::BufferSize { width, height } if shot.frame.is_none() => {
                shot.size = (width, height)
            }
            session::Event::Done if shot.frame.is_none() => {
                let (w, h) = shot.size;
                let sized = w > 0 && h > 0 && u64::from(w) * u64::from(h) <= 40_000_000;
                let (w, h) = (w as i32, h as i32);
                let Some((buffer, _)) = sized
                    .then(|| {
                        state
                            .pool
                            .create_buffer(w, h, w * 4, wl_shm::Format::Xrgb8888)
                            .ok()
                    })
                    .flatten()
                else {
                    return state.next_thumb();
                };
                let frame = session.create_frame(qh, *window);
                frame.attach_buffer(buffer.wl_buffer());
                frame.damage_buffer(0, 0, w, h);
                frame.capture();
                shot.frame = Some((frame, buffer));
            }
            session::Event::Stopped => state.next_thumb(),
            _ => (),
        }
    }
}

impl Dispatch<Frame, u64> for Shell {
    fn event(
        state: &mut Self,
        frame: &Frame,
        event: frame::Event,
        _: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(shot) = state
            .thumbs
            .shot
            .as_ref()
            .filter(|s| s.frame.as_ref().is_some_and(|f| f.0.id() == frame.id()))
        else {
            return;
        };
        match event {
            frame::Event::Ready => {
                let (w, h) = (shot.size.0 as usize, shot.size.1 as usize);
                let picture = shot
                    .frame
                    .as_ref()
                    .and_then(|f| f.1.canvas(&mut state.pool))
                    .map(|data| {
                        shrink(
                            data,
                            w,
                            h,
                            w * 4,
                            (w as f64 / 1000.).max(h as f64 / 640.).ceil().max(1.) as usize,
                        )
                    })
                    .map(|mut image| {
                        // Windows leave this byte unset.
                        image.pixels.iter_mut().for_each(|p| *p |= 0xff000000);
                        image
                    });
                if let Some(icon) = picture.and_then(|p| Icon::from_image(&p)) {
                    state.thumbs.done.push((shot.window, icon));
                }
                state.next_thumb();
                state.redraw();
            }
            frame::Event::Failed {
                reason: WEnum::Value(_) | WEnum::Unknown(_),
            } => state.next_thumb(),
            _ => (),
        }
    }
}

#[test]
fn cards_are_placed_as_in_the_original() {
    let cfg = Config::default();
    let three = layout(&cfg, (1698., 1382.), 3, 1, 1., SHOWN);
    let round = |[x, y, w, h]: Rect| [x.floor(), y.floor(), w.round(), h.round()];
    assert_eq!(
        three
            .cards
            .iter()
            .map(|c| (c.index, c.slot, round(c.rect)))
            .collect::<Vec<_>>(),
        [
            (0, -1, [279., 564., 380., 241.]),
            (1, 0, [599., 527., 500., 316.]),
            (2, 1, [1039., 564., 380., 241.]),
        ]
    );
    assert_eq!(
        (
            three.count,
            three.cards.iter().filter(|c| c.caption).count()
        ),
        ((805., 483.), 1)
    );
    assert_eq!(
        layout(&cfg, (1698., 1382.), 9, 0, 1., SHOWN)
            .cards
            .iter()
            .map(|c| c.index)
            .collect::<Vec<_>>(),
        [7, 8, 0, 1, 2]
    );
    // A narrow output shows fewer, and nothing leaves a small one.
    assert_eq!(layout(&cfg, (1000., 900.), 9, 0, 1., SHOWN).cards.len(), 3);
    for (style, room) in [
        ("carousel", (640., 360.)),
        ("compact", (640., 360.)),
        ("compact", (1698., 1382.)),
    ] {
        let at = layout(
            &Config {
                style: style.into(),
                ..Config::default()
            },
            room,
            7,
            3,
            1.,
            SHOWN,
        );
        assert!(
            at.cards.iter().all(|c| c.rect[0] >= 0.
                && c.rect[1] >= 0.
                && c.rect[0] + c.rect[2] <= room.0
                && c.rect[1] + c.rect[3] <= room.1),
            "{style} {room:?}"
        );
        assert!(at.panel[1] >= 0. && at.panel[1] + at.panel[3] <= room.1);
    }
    assert!(
        layout(&cfg, (1698., 1382.), 0, 0, 1., SHOWN)
            .cards
            .is_empty()
    );
}

#[test]
fn windows_are_listed_focused_first_and_filtered() {
    let state = json!({"outputs":[{"name":"A","active":0},{"name":"B","active":1}],"windows":[
        {"id":1,"output":"A","workspace":0},{"id":2,"output":"A","workspace":1},{"id":3,"output":"B","workspace":1,"focused":true},{"id":4,"output":"A","workspace":0}]});
    let ids = |cfg: Config| {
        windows(&cfg, &state, "A", &[3, 4, 1])
            .iter()
            .map(id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(Config::default()), [3, 1, 4, 2]);
    assert_eq!(
        ids(Config {
            mru: true,
            ..Config::default()
        }),
        [3, 4, 1, 2]
    );
    assert_eq!(
        ids(Config {
            show_all_outputs: false,
            ..Config::default()
        }),
        [1, 4, 2]
    );
    assert_eq!(
        ids(Config {
            current_workspace_only: true,
            ..Config::default()
        }),
        [3, 1, 4]
    );
}

#[test]
fn window_pictures_shrink_by_averaging() {
    let image = shrink(&[10, 20, 30, 128].repeat(2000 * 4), 2000, 4, 8000, 2);
    assert_eq!((image.w, image.h, image.pixels[0]), (1000, 2, 0x801e140a));
}
