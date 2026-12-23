//! What appears on its own: notification cards and the level indicator.
use super::*;
use draw::{Icon, Rect};
use std::ffi::CString;
use status::Level;
use style::{ANIM_NORMAL, FONT_BODY, FONT_CAPTION, FONT_MINI, FONT_TITLE, SPACE_MD, SPACE_SM, SPACE_XS};
use ui::Action;
use view::{Variant, View};

const ICON: f64 = 45.;
const CLOSE: f64 = 20.;
const TALLEST: f64 = 320.;
const ACTION: f64 = 38.;
const LINE: f64 = 3.;

/// A notification on screen, or waiting for room there.
#[derive(Default)]
pub struct Toast {
    /// Matches the history entry.
    pub key: u64,
    /// The id its sender knows it by.
    pub id: Option<u32>,
    pub app: String,
    pub icon: String,
    pub image: Option<Icon>,
    pub title: String,
    pub body: String,
    pub action: Option<CString>,
    pub buttons: Vec<(CString, String)>,
    pub timeout: Option<Duration>,
    /// 0 low, 1 normal, 2 critical.
    pub urgency: u8,
    pub(super) height: f64,
    /// Distance from the end the stack starts at, while it has room.
    pub(super) at: Option<f64>,
    pub(super) shown: Option<Instant>,
    /// Time it was on screen before `since`, which is unset while the pointer rests on it.
    pub(super) spent: Duration,
    pub(super) since: Option<Instant>,
    pub(super) leaving: Option<Instant>,
}

impl Toast {
    fn time(&self) -> Duration { self.spent + self.since.map_or(Duration::ZERO, |s| s.elapsed()) }

    fn rest(&mut self, rest: bool) {
        match (rest, self.since) {
            (true, Some(since)) => { self.spent += since.elapsed(); self.since = None; }
            (false, None) if self.at.is_some() && self.leaving.is_none() => self.since = Some(Instant::now()),
            _ => (),
        }
    }

    /// Draws the card and returns its height. `hits` is empty handed when only measuring.
    fn draw(&self, v: &mut View, [x, y, w, h]: Rect, apps: &[App], paint: bool) -> f64 {
        let (c, settings) = (v.c, v.settings);
        let cfg = &settings.notification;
        let (fg, soft) = (settings.role("on_surface"), settings.role("on_surface_variant"));
        let mut top = y;
        if self.timeout.is_some() || self.urgency == 2 {
            if paint {
                let left = self.timeout.map_or(1., |t| 1. - self.time().as_secs_f64() / t.as_secs_f64()).clamp(0., 1.);
                let wide = (w - 2. * SPACE_MD) * left;
                let color = match self.urgency { 2 => settings.role("error"), 0 => style::alpha(fg, 0.9), _ => settings.role("primary") };
                c.fill([x + (w - wide) / 2., y, wide, LINE], [LINE / 2.; 4], color);
            }
            top += LINE;
        }
        let (left, room) = (x + SPACE_MD + ICON + SPACE_SM, w - 2. * SPACE_MD - ICON - SPACE_SM);
        let mut at = top + SPACE_MD;
        let closes = settings.shell.show_close_buttons;
        if paint {
            let icon = [x + SPACE_MD, at, ICON, ICON];
            let round = settings.radius(6. * ICON / 36.);
            let file = std::path::Path::new(self.icon.strip_prefix("file://").unwrap_or(&self.icon));
            let app = || [&self.icon, &self.app].into_iter().find_map(|id| App::find(apps, id)).and_then(|i| apps[i].icon());
            if let Some(image) = &self.image { c.clip(icon, [round; 4], || c.fitted(image, icon)); }
            else if !(file.is_absolute() && draw::with_image(file, |image| c.clip(icon, [round; 4], || c.fitted(image, icon))).is_some()) {
                match app() {
                    Some(found) => c.picture(found, icon[0], icon[1], ICON, 1.),
                    None => { c.glyph(style::glyph("bell"), 24., icon[0] + ICON / 2., icon[1] + ICON / 2., soft); }
                }
            }
            if closes { v.tool([x + w - SPACE_MD - CLOSE, y + SPACE_MD, CLOSE, CLOSE], "close", FONT_CAPTION - 1., "", Variant::Ghost, Some(Action::Dismiss(self.key))); }
        }
        let mut write = |text: &str, size, weight, room, rows, color| {
            let block = c.block(v.font(size, weight), text.trim_start_matches(['\n', '\r']), room, rows);
            if paint { c.write(&block, left, at, color); }
            at += block.h;
        };
        write(&self.title, FONT_TITLE, 700, if closes { room - CLOSE - SPACE_SM } else { room }, 2, fg);
        if !self.body.trim().is_empty() { write(&self.body, FONT_BODY, 400, room, 3, soft); }
        if cfg.show_actions && !self.buttons.is_empty() {
            at += SPACE_XS;
            let mut from = left;
            for (i, (_, label)) in self.buttons.iter().enumerate() {
                let label = c.line(v.font(FONT_CAPTION, 500), if label.trim().is_empty() { "Open" } else { label }, Some(room - 2. * SPACE_MD));
                let wide = label.w + 2. * SPACE_MD;
                if from > left && from + wide > left + room { from = left; at += ACTION + SPACE_XS; }
                if paint {
                    let rect = [from, at, wide, ACTION];
                    let (fill, ink) = v.colors(Variant::Default, v.over(rect), false);
                    c.fill(rect, [settings.radius(6.); 4], fill);
                    c.write(&label, from + SPACE_MD, at + (ACTION - label.h) / 2., ink);
                    v.hits.push(bar::hit(rect, Action::Invoke(self.key, Some(i))));
                }
                from += wide + SPACE_XS;
            }
            at += ACTION + SPACE_SM + SPACE_XS;
        }
        if cfg.show_app_name && !self.app.trim().is_empty() {
            let name = c.line(v.font(FONT_MINI, 400), &self.app, Some(room - 2. * SPACE_XS));
            if paint { c.write(&name, left + room - SPACE_XS - name.w, at + SPACE_XS, soft); }
            at += name.h + 2. * SPACE_XS;
        }
        if paint { v.hits.push(bar::hit([x, y, w, h], Action::Invoke(self.key, None))); }
        (at.max(top + SPACE_MD + ICON) + SPACE_MD - y).ceil().min(TALLEST)
    }
}

/// Puts cards of these heights one after another, leaving out those without room and the oldest beyond `most`.
fn stack(heights: &[f64], room: f64, most: usize) -> Vec<Option<f64>> {
    let skip = if most > 0 { heights.len().saturating_sub(most) } else { 0 };
    let mut from = 0.;
    heights.iter().enumerate().map(|(i, h)| (i >= skip && from + h <= room).then(|| { let at = from; from += h + SPACE_SM; at })).collect()
}

/// Which end a popup grows from, as a direction.
fn from(position: &str) -> (f64, f64) {
    if position.ends_with("_left") { (-1., 0.) } else if position.ends_with("_right") { (1., 0.) } else if position.starts_with("bottom_") { (0., 1.) } else { (0., -1.) }
}

/// The part of a card that shows, and how visible its contents are.
fn reveal([x, y, w, h]: Rect, (sx, sy): (f64, f64), part: f64) -> (Rect, f64) {
    let (vw, vh) = (if sx == 0. { w } else { (w * part).round() }, if sy == 0. { h } else { (h * part).round() });
    ([if sx > 0. { x + w - vw } else { x }, if sy > 0. { y + h - vh } else { y }, vw, vh], ((part - 0.15) / 0.85).clamp(0., 1.))
}

/// Anchor and margins of a popup. Its surface has `pad` more on both sides.
fn anchored(position: &str, offset: (f64, f64), pad: f64) -> (Anchor, [i32; 4]) {
    let (side, down) = ((offset.0 - pad).max(0.) as i32, offset.1.max(0.) as i32);
    let across = if position.ends_with("_left") { Anchor::LEFT } else if position.ends_with("_right") { Anchor::RIGHT } else { Anchor::empty() };
    let along = if position.starts_with("top_") { Anchor::TOP } else if position.starts_with("bottom_") { Anchor::BOTTOM } else { Anchor::empty() };
    (across | along, [down, side, down, side])
}

fn pad(offset: f64) -> f64 { offset.clamp(0., SPACE_MD) }

const OSD: (f64, f64) = (252., 46.);

fn osd_shape(cfg: &look::Osd) -> (bool, (f64, f64), &str) {
    if cfg.orientation == "vertical" { (true, (66., OSD.0), &cfg.position_vertical) } else { (false, OSD, &cfg.position) }
}

fn osd_draw(c: &Canvas, settings: &Settings, device: Device, level: Level, size: (f64, f64), part: f64) -> Rect {
    let cfg = &settings.osd;
    let (vertical, (w, h), position) = osd_shape(cfg);
    let y = if position.starts_with("bottom_") { size.1 - h } else if position.starts_with("center_") { (size.1 - h) / 2. } else { 0. };
    let full = [(size.0 - w) / 2., y, w, h];
    let (seen, opacity) = reveal(full, from(position), part);
    if seen[2] < 1. || seen[3] < 1. { return seen; }
    let round = [settings.radius(12.).min(w.min(h) / 2.); 4];
    c.fill(seen, round, style::alpha(settings.role("surface"), cfg.background_opacity.clamp(0., 1.)));
    if cfg.border { c.border(seen, round, cfg.border_width.max(0.), settings.spec(&cfg.border_color).unwrap_or(settings.role("outline"))); }
    let share = f64::from(level.percent) / 100.;
    let color = settings.role(if level.percent > 100 { "error" } else if level.muted { "on_surface_variant" } else { "primary" });
    let ink = if level.percent > 100 || level.muted { color } else { settings.role("on_surface") };
    let glyph = match device {
        Device::Speakers if level.muted || level.percent <= 0 => "volume-mute",
        Device::Speakers => if share < 0.4 { "volume-low" } else { "volume-high" },
        Device::Microphone => if level.muted { "microphone-mute" } else { "microphone" },
        Device::Brightness => if share < 0.4 { "brightness-low" } else { "brightness-high" },
        Device::Keyboard => if level.percent <= 0 { "keyboard-off" } else { "keyboard" },
    };
    const GLYPH: f64 = 20.;
    const GAP: f64 = 10.;
    c.clip(seen, round, || c.transition(opacity, || {
        let font = draw::Font { family: &settings.font_family, size: FONT_BODY, weight: 700 };
        let value = c.line(font, &format!("{}%", level.percent), None);
        let (middle, track) = (full[1] + h / 2., settings.role("surface_variant"));
        let share = share.clamp(0., 1.);
        if vertical {
            let (cx, wide) = (full[0] + w / 2., 10.5);
            c.glyph(style::glyph(glyph), GLYPH, cx, y + SPACE_MD + GLYPH / 2., color);
            c.write(&value, cx - value.w / 2., y + h - SPACE_MD - value.h, ink);
            let (top, bottom) = (y + SPACE_MD + GLYPH + GAP, y + h - SPACE_MD - value.h - GAP);
            let (long, r) = (bottom - top, [settings.radius(3.); 4]);
            c.fill([cx - wide / 2., top, wide, long], r, track);
            c.fill([cx - wide / 2., bottom - long * share, wide, long * share], r, color);
        } else {
            let (left, right) = (full[0] + SPACE_MD, full[0] + w - SPACE_MD);
            c.glyph(style::glyph(glyph), GLYPH, left + GLYPH / 2., middle, color);
            c.write(&value, right - value.w, middle - value.h / 2., ink);
            let (from, to) = (left + GLYPH + GAP, right - c.line(font, "100%", None).w.max(value.w) - GAP);
            let r = [settings.radius(3.); 4];
            c.fill([from, middle - 3., to - from, 6.], r, track);
            c.fill([from, middle - 3., (to - from) * share, 6.], r, color);
        }
    }));
    seen
}

type Osd = Option<(Device, Level, Instant)>;

/// Draws the cards and returns where they are, and whether something still moves.
pub fn draw_toasts(settings: &Settings, toasts: &[Toast], apps: &[App], c: &Canvas, s: &Surface, motion: &mut motion::Motion, hits: &mut Vec<ui::Hit>) -> (Vec<Rect>, bool) {
    let cfg = &settings.notification;
    let (scale, mut moving, mut seen) = (cfg.scale, false, vec![]);
    let tall = f64::from(s.size.1) / scale;
    let eased = |since: Instant| if settings.animations { 1. - (1. - since.elapsed().as_secs_f64() * 1000. * settings.animation_speed / ANIM_NORMAL as f64).max(0.).powi(3) } else { 1. };
    let mut inner = vec![];
    c.scaled(0., 0., scale, || for t in toasts {
        let (Some(at), Some(shown)) = (t.at, t.shown) else { continue };
        let at = motion.ease(&t.key.to_string(), at, ANIM_NORMAL);
        let part = eased(shown) * (1. - t.leaving.map_or(0., eased));
        moving |= part < 1. || t.since.is_some() && t.timeout.is_some();
        let bottom = cfg.position.starts_with("bottom_");
        let card = [pad(cfg.offset_x), if bottom { tall - at - t.height } else { at }, cfg.width, t.height];
        let side = from(&cfg.position);
        let (area, opacity) = reveal(card, side, part);
        if area[2] < 1. || area[3] < 1. { continue; }
        seen.push(area.map(|n| n * scale));
        c.clip(area, [0.; 4], || {
            let round = [settings.radius(12.); 4];
            c.fill(card, round, style::alpha(settings.role("surface"), cfg.background_opacity.clamp(0., 1.)));
            let (width, color) = if t.urgency == 2 { (cfg.border_width.max(3.), settings.role("error")) } else { (cfg.border_width.max(0.), settings.spec(&cfg.border_color).unwrap_or(settings.role("outline"))) };
            if cfg.border { c.border(card, round, width, color); }
            let slide = (12. * (1. - part)).round();
            c.shift(side.0 * slide, side.1 * slide, || c.transition(opacity, || {
                let mut own = vec![];
                t.draw(&mut View { c, settings, pointer: s.pointer.map(|(x, y)| (x / scale, y / scale)), hits: &mut own }, card, apps, true);
                if t.leaving.is_none() { inner.extend(own); }
            }));
        });
    });
    hits.extend(inner.into_iter().map(|h: ui::Hit| { let r = h.rect().map(|n| n * scale); bar::hit(r, h.action) }));
    (seen, moving)
}

/// How far through hiding the level indicator is: nothing yet at 0, gone at 1.
fn osd_leaving(settings: &Settings, osd: Osd) -> f64 {
    let Some((_, _, start)) = osd else { return 1. };
    let past = start.elapsed().as_secs_f64() * 1000. - settings.osd_delay_ms as f64;
    if past <= 0. { 0. } else if settings.animations { (past * settings.animation_speed / ANIM_NORMAL as f64).min(1.) } else { 1. }
}

pub fn draw_osd(settings: &Settings, osd: Osd, c: &Canvas, s: &Surface, opened: f64) -> (Vec<Rect>, bool) {
    let Some((device, level, _)) = osd else { return (vec![], false) };
    let (scale, leaving) = (settings.osd.scale, osd_leaving(settings, osd));
    let mut seen = [0.; 4];
    c.scaled(0., 0., scale, || seen = osd_draw(c, settings, device, level, (f64::from(s.size.0) / scale, f64::from(s.size.1) / scale), opened * (1. - leaving)));
    (vec![seen.map(|n| n * scale)], opened < 1. || leaving > 0.)
}

impl Shell {
    /// The outputs popups go to: the focused one, those named, or all.
    fn popup_outputs(&self, focused: bool, names: &[String]) -> Vec<WlOutput> {
        if focused { return self.focused().or_else(|| self.outputs.outputs().next()).into_iter().collect(); }
        let named: Vec<_> = self.outputs.outputs().filter(|o| self.outputs.info(o).is_some_and(|i| names.iter()
            .any(|n| i.name.as_deref() == Some(n) || i.description.as_deref().is_some_and(|d| d.contains(n.as_str()))))).collect();
        if named.is_empty() { self.outputs.outputs().collect() } else { named }
    }

    /// Layer, anchor, size and margins of a popup's surface.
    pub fn popup_place(&self, kind: Kind) -> (Layer, Anchor, (u32, u32), [i32; 4]) {
        if kind == Kind::Osd {
            let cfg = &self.settings.osd;
            let (_, (w, h), position) = osd_shape(cfg);
            let (anchor, margin) = anchored(position, (cfg.offset_x, cfg.offset_y), pad(cfg.offset_x) * cfg.scale);
            return (Layer::Overlay, anchor, (((w + 2. * pad(cfg.offset_x)) * cfg.scale).ceil() as u32, ((h + 16.) * cfg.scale).ceil() as u32), margin);
        }
        let cfg = &self.settings.notification;
        let (anchor, margin) = anchored(&cfg.position, (cfg.offset_x, cfg.offset_y), pad(cfg.offset_x) * cfg.scale);
        let tall = self.toasts.iter().filter_map(|t| t.at.map(|at| at + t.height)).fold(1., f64::max) + SPACE_MD;
        let level = if cfg.layer == "overlay" { Layer::Overlay } else { Layer::Top };
        (level, anchor, (((cfg.width + 2. * pad(cfg.offset_x)) * cfg.scale).ceil() as u32, (tall * cfg.scale).ceil() as u32), margin)
    }

    fn popup_show(&mut self, kind: Kind) {
        let outputs = if kind == Kind::Osd { self.popup_outputs(self.settings.osd.follow_focused_output, &self.settings.osd.monitors) }
            else { self.popup_outputs(self.settings.notification.follow_focused_output, &self.settings.notification.monitors) };
        if !self.surfaces.iter().any(|s| s.kind == kind) { for output in outputs { self.add(output, kind); } }
    }

    // ---- Notifications ----

    /// Shows one of the shell's own messages.
    pub fn notify(&mut self, title: String, body: String) {
        self.push_toast(Toast { app: "Rougarou".into(), title, body, timeout: Some(Duration::from_secs(5)), urgency: 1, ..Toast::default() });
    }

    /// Adds a notification to the history and, unless they are silenced, to the screen.
    pub fn push_toast(&mut self, mut toast: Toast) {
        self.status.remember(&toast.title, &toast.body);
        toast.key = self.status.noted;
        if let Some(note) = self.status.history.front_mut() {
            if !toast.app.is_empty() { note.app.clone_from(&toast.app); }
            note.icon.clone_from(&toast.icon);
            if !self.status.dnd {
                note.id = toast.id;
                note.buttons = toast.buttons.iter().map(|b| b.1.clone()).collect();
            }
        }
        self.redraw();
        if self.status.dnd { return self.toast_closed(toast.id, 1); }
        let settings = &self.settings;
        Canvas::paint(&mut [0; 4], 1, 1, 1, |c| {
            toast.height = toast.draw(&mut View { c, settings, pointer: None, hits: &mut vec![] }, [0., 0., settings.notification.width, 0.], &self.apps, false);
        });
        self.toasts.push(toast);
        self.arrange_toasts();
    }

    fn toast_closed(&mut self, id: Option<u32>, reason: u32) {
        let Some(id) = id else { return };
        if let Some(service) = &self.notifications { service.closed(id, reason); }
        // Nobody is listening for its buttons any more.
        for n in self.status.history.iter_mut().filter(|n| n.id == Some(id)) { n.id = None; }
    }

    fn arrange_toasts(&mut self) {
        let cfg = &self.settings.notification;
        let room = self.focused().or_else(|| self.outputs.outputs().next()).and_then(|o| self.outputs.info(&o)).and_then(|i| i.logical_size).map_or(800., |s| f64::from(s.1));
        let bar = &self.settings.bars.base;
        let room = (room - 2. * cfg.offset_y - if self.settings.bar { bar.thickness + bar.margin_edge } else { 0. }) / cfg.scale - SPACE_MD;
        let staying: Vec<_> = self.toasts.iter().filter(|t| t.leaving.is_none()).map(|t| t.height).collect();
        let mut places = stack(&staying, room, cfg.max_visible).into_iter();
        for t in self.toasts.iter_mut().filter(|t| t.leaving.is_none()) {
            t.at = places.next().flatten();
            if t.at.is_none() { t.rest(true); t.shown = None; } else if t.shown.is_none() { t.shown = Some(Instant::now()); t.rest(false); }
        }
        if self.toasts.is_empty() { return self.surfaces.retain(|s| s.kind != Kind::Toast); }
        self.popup_show(Kind::Toast);
        let (_, _, size, _) = self.popup_place(Kind::Toast);
        for s in self.surfaces.iter_mut().filter(|s| s.kind == Kind::Toast) {
            s.dirty = true;
            // It only grows while cards are up, so those leaving are not cut off.
            if s.size.1 != 0 && s.size.1 < size.1 { s.layer.set_size(size.0, size.1); s.layer.commit(); }
        }
    }

    /// Takes a notification off the screen. `reason` is what its sender hears: 1 expired, 2 dismissed, 3 withdrawn.
    pub fn dismiss_toast(&mut self, key: u64, reason: u32) {
        let Some(t) = self.toasts.iter_mut().find(|t| t.key == key && t.leaving.is_none()) else { return };
        t.rest(true);
        t.leaving = Some(Instant::now());
        let id = t.id.take();
        self.toast_closed(id, reason);
        self.arrange_toasts();
    }

    pub fn dismiss(&mut self) { for key in self.toasts.iter().map(|t| t.key).collect::<Vec<_>>() { self.dismiss_toast(key, 2); } }

    /// Runs an action of a notification: a button, or what clicking the card does.
    pub fn invoke_notice(&mut self, key: u64, index: Option<usize>) -> bool {
        let Some(t) = self.toasts.iter().find(|t| t.key == key && t.leaving.is_none()) else { return false };
        let name = match index { None => t.action.as_ref(), Some(i) => t.buttons.get(i).map(|b| &b.0) };
        let (Some(id), Some(name), Some(service)) = (t.id, name, &self.notifications) else { return false };
        service.invoke(id, name.clone());
        self.dismiss_toast(key, 2);
        true
    }

    /// The newest notification that can be clicked.
    pub fn latest_notice(&self) -> Option<u64> { self.toasts.iter().rev().find(|t| t.action.is_some() && t.leaving.is_none()).map(|t| t.key) }

    pub fn toast_replace(&mut self, id: u32) {
        let Some(i) = self.toasts.iter().position(|t| t.id == Some(id)) else { return };
        let key = self.toasts.remove(i).key;
        self.status.history.retain(|h| h.key != key);
        self.status.unread = self.status.unread.saturating_sub(1);
    }

    pub fn toast_withdraw(&mut self, id: u32) { if let Some(key) = self.toasts.iter().find(|t| t.id == Some(id)).map(|t| t.key) { self.dismiss_toast(key, 3); } }

    pub fn poll_toasts(&mut self) {
        let over: Vec<_> = self.surfaces.iter().filter(|s| s.kind == Kind::Toast)
            .filter_map(|s| s.pointer.and_then(|(x, y)| s.hits.iter().rfind(|h| matches!(h.action, Action::Invoke(_, None)) && h.contains(x as i32, y as i32))))
            .filter_map(|h| if let Action::Invoke(key, _) = h.action { Some(key) } else { None }).collect();
        for t in &mut self.toasts { t.rest(over.contains(&t.key)); }
        for key in self.toasts.iter().filter(|t| t.timeout.is_some_and(|end| t.time() >= end)).map(|t| t.key).collect::<Vec<_>>() { self.dismiss_toast(key, 1); }
        let gone = Duration::from_secs_f64(ANIM_NORMAL as f64 / 1000. / self.settings.animation_speed.max(0.05));
        let count = self.toasts.len();
        self.toasts.retain(|t| t.leaving.is_none_or(|l| self.settings.animations && l.elapsed() < gone));
        if self.toasts.len() != count { self.arrange_toasts(); }
    }

    // ---- Levels ----

    pub fn hide_osd(&mut self) {
        self.status.osd = None;
        self.surfaces.retain(|s| s.kind != Kind::Osd);
    }

    pub fn show_osd(&mut self, device: Device, level: Level) {
        if !self.osd_enabled || !self.settings.osd.enabled || !self.settings.osd_kinds[device as usize] { return; }
        self.status.osd = Some((device, level, Instant::now()));
        self.popup_show(Kind::Osd);
        for s in self.surfaces.iter_mut().filter(|s| s.kind == Kind::Osd) { s.dirty = true; }
    }

    pub fn poll_osd(&mut self) {
        if self.status.osd.is_none() { return; }
        let leaving = osd_leaving(&self.settings, self.status.osd);
        if leaving >= 1. { self.hide_osd(); }
        else if leaving > 0. { for s in self.surfaces.iter_mut().filter(|s| s.kind == Kind::Osd) { s.dirty = true; } }
    }

    /// Lets the pointer through beside the cards and blurs what is behind them.
    pub fn popup_regions(&self, i: usize, cards: &[Rect]) {
        let s = &self.surfaces[i];
        let region = |rects: &mut dyn Iterator<Item = [i32; 4]>| Region::new(&self.compositor).ok().inspect(|r| rects.for_each(|[x, y, w, h]| r.add(x, y, w, h)));
        let whole = |r: &Rect| r.map(|n| n.round() as i32);
        let input = region(&mut cards.iter().filter(|_| s.kind == Kind::Toast).map(whole));
        s.layer.wl_surface().set_input_region(input.as_ref().map(Region::wl_region));
        if let Some(effect) = &s.extra.blur {
            let opacity = if s.kind == Kind::Osd { self.settings.osd.background_opacity } else { self.settings.notification.background_opacity };
            let round = [self.settings.radius(12.); 4];
            let area = (opacity > 0. && opacity < 1. && !cards.is_empty()).then(|| region(&mut cards.iter().flat_map(|r| draw::rounded_rows(*r, round)))).flatten();
            effect.set_blur_region(area.as_ref().map(Region::wl_region));
        }
    }
}

#[test]
fn cards_stack_with_gaps_and_wait_for_room() {
    assert_eq!(stack(&[97., 50., 60.], 400., 0), [Some(0.), Some(105.), Some(163.)]);
    assert_eq!(stack(&[97., 200., 60.], 250., 0), [Some(0.), None, Some(105.)]);
    assert_eq!(stack(&[97., 50., 60.], 400., 2), [None, Some(0.), Some(58.)]);
    assert_eq!(reveal([10., 5., 100., 40.], from("top_right"), 0.5).0, [60., 5., 50., 40.]);
    assert_eq!(reveal([10., 5., 100., 40.], from("bottom_center"), 0.5).0, [10., 25., 100., 20.]);
    assert_eq!(anchored("top_right", (20., 8.), 12.), (Anchor::TOP | Anchor::RIGHT, [8, 8, 8, 8]));
}

#[test]
fn a_card_is_as_tall_as_its_contents_and_every_button_has_its_own_target() {
    let settings = Settings::from_values(&toml::Value::Table(Default::default())).unwrap();
    let button = |label: &str| (CString::new("x").unwrap(), label.to_string());
    let plain = Toast { key: 1, app: "App".into(), title: "Lunch".into(), body: "In ten minutes".into(), timeout: Some(Duration::from_secs(5)), ..Toast::default() };
    let full = Toast { key: 2, title: "Long title ".repeat(20), body: "Body ".repeat(200), buttons: vec![button("Reply"), button("Mark as read"), button(&"Something long ".repeat(4))], ..Toast::default() };
    let mut heights = vec![];
    for toast in [&plain, &full] {
        let (mut data, mut hits) = (vec![0; 360 * 320 * 4], vec![]);
        Canvas::paint(&mut data, 360, 320, 1, |c| {
            let v = &mut View { c, settings: &settings, pointer: None, hits: &mut hits };
            let h = toast.draw(v, [0., 0., 360., 0.], &[], false);
            toast.draw(v, [0., 0., 360., h], &[], true);
            heights.push(h);
        });
        // The card itself comes last, under its buttons.
        assert!(matches!(hits.pop().unwrap().action, Action::Invoke(_, None)));
        assert_eq!(hits.len(), 1 + toast.buttons.len());
        ui::assert_separate(&hits, 360, 320);
    }
    assert!((94. ..=100.).contains(&heights[0]) && heights[1] > 200. && heights[1] <= TALLEST, "{heights:?}");
}

#[test]
fn the_level_bar_fills_the_requested_share() {
    let settings = Settings::from_values(&toml::Value::Table(Default::default())).unwrap();
    let filled = |percent, muted| {
        let mut data = vec![0; 252 * 46 * 4];
        Canvas::paint(&mut data, 252, 46, 1, |c| { osd_draw(c, &settings, Device::Speakers, Level { percent, muted }, (252., 46.), 1.); });
        let row: Vec<_> = data[23 * 252 * 4..24 * 252 * 4].chunks_exact(4).map(|p| u32::from_ne_bytes(p.try_into().unwrap())).collect();
        let bar = &row[42..200];
        bar.iter().filter(|p| **p == settings.role(if muted { "on_surface_variant" } else { "primary" })).count()
    };
    let (half, all) = (filled(50, false), filled(100, false));
    assert!(all > 120 && half.abs_diff(all / 2) <= 2, "{half} of {all}");
    assert_eq!((filled(0, false), filled(100, true)), (0, all));
}
