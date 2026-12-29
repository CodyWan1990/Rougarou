//! What appears on its own: notification cards and the level indicator.
use super::*;
use draw::{Icon, Rect};
use std::ffi::CString;
use style::{ANIM_NORMAL, FONT_BODY, FONT_CAPTION, FONT_TITLE, SPACE_MD, SPACE_SM, SPACE_XS};
use ui::Action;
use view::{Variant, View};

const ICON: f64 = 45.;
const CLOSE: f64 = 20.;
const TALLEST: f64 = 320.;
const ACTION: f64 = 38.;
const LINE: f64 = 3.;

/// `[notification.filter.*]`: what to do with notifications of some app or about something.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Filter {
    enabled: bool,
    /// Part of the app's name, or its whole desktop entry or category.
    #[serde(rename = "match")]
    who: String,
    /// A regular expression for the title or the text.
    match_content: String,
    show_toast: bool,
    save_history: bool,
    play_sound: bool,
    bypass_dnd: bool,
    allow_permanent: bool,
    /// In milliseconds; 0 is for good.
    override_duration: Option<i64>,
    /// None lets every urgency through.
    allowed_urgencies: Vec<String>,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            enabled: true,
            who: String::new(),
            match_content: String::new(),
            show_toast: true,
            save_history: true,
            play_sound: true,
            bypass_dnd: false,
            allow_permanent: true,
            override_duration: None,
            allowed_urgencies: vec![],
        }
    }
}

#[link(name = "glib-2.0")]
unsafe extern "C" {
    fn g_regex_match_simple(
        pattern: *const std::ffi::c_char,
        text: *const std::ffi::c_char,
        compile: i32,
        how: i32,
    ) -> i32;
    fn g_regex_new(pattern: *const c_char, compile: i32, how: i32, error: *mut Ptr) -> Ptr;
    fn g_regex_unref(regex: Ptr);
    fn g_regex_match(regex: Ptr, text: *const c_char, how: i32, found: *mut Ptr) -> i32;
    fn g_match_info_get_match_count(found: Ptr) -> i32;
    fn g_match_info_fetch(found: Ptr, group: i32) -> *mut c_char;
    fn g_match_info_free(found: Ptr);
}

type Ptr = *mut std::ffi::c_void;
use std::ffi::c_char;

/// What a regular expression finds in a text: all of it, then its groups. Nothing if it has a mistake.
pub fn groups(pattern: &str, text: &str) -> Option<Vec<String>> {
    let (pattern, text) = (CString::new(pattern).ok()?, CString::new(text).ok()?);
    let null: Ptr = std::ptr::null_mut();
    // SAFETY: the text outlives the match, what is fetched is ours to free, and so are the match and the expression.
    unsafe {
        let regex = g_regex_new(pattern.as_ptr(), 0, 0, null.cast());
        if regex.is_null() {
            return None;
        }
        let mut found: Ptr = null;
        let any = g_regex_match(regex, text.as_ptr(), 0, &mut found) != 0;
        let groups = any.then(|| {
            (0..g_match_info_get_match_count(found))
                .map(|i| {
                    let raw = g_match_info_fetch(found, i);
                    if raw.is_null() {
                        return String::new();
                    }
                    let text = std::ffi::CStr::from_ptr(raw).to_string_lossy().into_owned();
                    draw::g_free(raw.cast());
                    text
                })
                .collect()
        });
        g_match_info_free(found);
        g_regex_unref(regex);
        groups
    }
}

/// Whether a regular expression is found in a text, ignoring case. One with a mistake never is.
pub fn found(pattern: &str, text: &str) -> bool {
    const CASELESS: i32 = 1;
    let (Ok(pattern), Ok(text)) = (CString::new(pattern), CString::new(text)) else {
        return false;
    };
    // SAFETY: both strings outlive the call.
    unsafe { g_regex_match_simple(pattern.as_ptr(), text.as_ptr(), CASELESS, 0) != 0 }
}

impl Filter {
    fn matches(&self, t: &Toast) -> bool {
        let clean = |s: &str| s.trim().to_lowercase();
        let (who, content) = (clean(&self.who), self.match_content.trim());
        self.enabled
            && !(who.is_empty() && content.is_empty())
            && (who.is_empty()
                || clean(&t.app).contains(&who)
                || clean(&t.entry) == who
                || clean(&t.category) == who)
            && (content.is_empty() || found(content, &t.title) || found(content, &t.body))
    }

    fn lets(&self, urgency: u8) -> bool {
        let name = ["low", "normal", "critical"][usize::from(urgency.min(2))];
        self.allowed_urgencies.is_empty()
            || self
                .allowed_urgencies
                .iter()
                .any(|u| u.trim().eq_ignore_ascii_case(name))
    }
}

/// The first filter that is about a notification.
fn filter_for<'a>(cfg: &'a look::Notification, t: &Toast) -> Option<&'a Filter> {
    let place = |name: &String| {
        cfg.filter_order
            .iter()
            .position(|n| n == name)
            .unwrap_or(usize::MAX)
    };
    let mut all: Vec<_> = cfg.filter.iter().collect();
    all.sort_by_key(|(name, _)| place(name));
    all.into_iter().map(|(_, f)| f).find(|f| f.matches(t))
}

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
    pub category: String,
    /// The app's desktop entry.
    pub entry: String,
    /// The answer being typed, and what its field says while it is empty.
    pub reply: Option<String>,
    pub prompt: String,
    /// The answer is a password.
    pub secret: bool,
    /// Set on the shell's own questions: a newer one takes the place of an older with the same tag.
    /// Their buttons are shell commands.
    pub tag: String,
    /// Shown in spite of Do Not Disturb.
    pub through: bool,
    pub(super) height: f64,
    /// Distance from the end the stack starts at, while it has room.
    pub(super) at: Option<f64>,
    pub(super) shown: Option<Instant>,
    /// Time it was on screen before `since`, which is unset while the pointer rests on it.
    pub(super) spent: Duration,
    pub(super) since: Option<Instant>,
    pub(super) leaving: Option<Instant>,
}

/// Buttons for `Toast::buttons`: what they do, then their label.
pub fn choices(list: &[(&str, &str)]) -> Vec<(CString, String)> {
    list.iter()
        .filter_map(|(command, label)| Some((CString::new(*command).ok()?, (*label).into())))
        .collect()
}

impl Toast {
    fn time(&self) -> Duration {
        self.spent + self.since.map_or(Duration::ZERO, |s| s.elapsed())
    }

    fn rest(&mut self, rest: bool) {
        match (rest, self.since) {
            (true, Some(since)) => {
                self.spent += since.elapsed();
                self.since = None;
            }
            (false, None) if self.at.is_some() && self.leaving.is_none() => {
                self.since = Some(Instant::now())
            }
            _ => (),
        }
    }

    /// Draws the card and returns its height. `hits` is empty handed when only measuring.
    fn draw(&self, v: &mut View, [x, y, w, h]: Rect, apps: &[App], paint: bool) -> f64 {
        let (c, settings) = (v.c, v.settings);
        let cfg = &settings.notification;
        let (fg, soft) = (
            settings.role("on_surface"),
            settings.role("on_surface_variant"),
        );
        let color = settings.role(match self.urgency {
            2 => "error",
            0 => "on_surface_variant",
            _ => "primary",
        });
        if paint {
            c.clip([x, y, w, h], [settings.radius(12.); 4], || {
                c.gradient(
                    [x, y, w, h],
                    [0.; 4],
                    false,
                    &[
                        (0., style::alpha(color, 0.2)),
                        (0.6, style::alpha(color, 0.)),
                    ],
                );
                c.fill([x, y, LINE, h], [0.; 4], color);
                // The time it has left runs out along the bottom.
                if let Some(t) = self.timeout {
                    c.fill(
                        [
                            x + LINE,
                            y + h - 2.,
                            (w - LINE)
                                * (1. - self.time().as_secs_f64() / t.as_secs_f64()).clamp(0., 1.),
                            2.,
                        ],
                        [0.; 4],
                        style::alpha(color, 0.7),
                    );
                }
            });
        }
        let top = y;
        let (left, room) = (
            x + SPACE_MD + ICON + SPACE_SM,
            w - 2. * SPACE_MD - ICON - SPACE_SM,
        );
        let mut at = top + SPACE_MD;
        let closes = settings.shell.show_close_buttons;
        if paint {
            let icon = [x + SPACE_MD, at, ICON, ICON];
            let round = settings.radius(6. * ICON / 36.);
            let file =
                std::path::Path::new(self.icon.strip_prefix("file://").unwrap_or(&self.icon));
            let app = || {
                [&self.icon, &self.app]
                    .into_iter()
                    .find_map(|id| App::find(apps, id))
                    .and_then(|i| apps[i].icon())
            };
            if let Some(image) = &self.image {
                c.clip(icon, [round; 4], || c.fitted(image, icon));
            } else if !(file.is_absolute()
                && draw::with_image(file, |image| {
                    c.clip(icon, [round; 4], || c.fitted(image, icon))
                })
                .is_some())
            {
                match app() {
                    Some(found) => c.picture(found, icon[0], icon[1], ICON, 1.),
                    None => v.badge([icon[0], icon[1], ICON], "bell", color, false),
                }
            }
            if closes {
                v.tool(
                    [x + w - SPACE_MD - CLOSE, y + SPACE_MD, CLOSE, CLOSE],
                    "close",
                    FONT_CAPTION - 1.,
                    "",
                    Variant::Ghost,
                    Some(Action::Dismiss(self.key)),
                );
            }
        }
        let mut write = |text: &str, size, weight, room, rows, color| {
            let block = c.block(
                v.font(size, weight),
                text.trim_start_matches(['\n', '\r']),
                room,
                rows,
            );
            if paint {
                c.write(&block, left, at, color);
            }
            at += block.h;
        };
        if cfg.show_app_name && !self.app.trim().is_empty() {
            write(
                &self.app,
                FONT_CAPTION,
                700,
                if closes {
                    room - CLOSE - SPACE_SM
                } else {
                    room
                },
                1,
                color,
            );
        }
        write(
            &self.title,
            FONT_BODY,
            700,
            if closes {
                room - CLOSE - SPACE_SM
            } else {
                room
            },
            2,
            fg,
        );
        if !self.body.trim().is_empty() {
            write(&self.body, FONT_BODY, 400, room, 3, soft);
        }
        if let Some(text) = &self.reply {
            at += SPACE_SM;
            if paint {
                let send = [left + room - ACTION, at, ACTION, ACTION];
                let prompt = if self.prompt.is_empty() {
                    "Reply"
                } else {
                    &self.prompt
                };
                let dots = "•".repeat(text.chars().count());
                v.field(
                    [left, at, room - ACTION - SPACE_XS, ACTION],
                    if self.secret { &dots } else { text },
                    prompt,
                    1.,
                    true,
                );
                v.tool(
                    send,
                    "send",
                    FONT_BODY,
                    "",
                    Variant::Default,
                    Some(Action::Answer(self.key)),
                );
            }
            at += ACTION + SPACE_SM + SPACE_XS;
        } else if (cfg.show_actions || !self.tag.is_empty()) && !self.buttons.is_empty() {
            at += SPACE_SM;
            let mut from = left;
            for (i, (_, label)) in self.buttons.iter().enumerate() {
                let label = c.line(
                    v.font(FONT_CAPTION, 500),
                    if label.trim().is_empty() {
                        "Open"
                    } else {
                        label
                    },
                    Some(room - 2. * SPACE_MD),
                );
                let wide = label.w + 2. * SPACE_MD;
                if from > left && from + wide > left + room {
                    from = left;
                    at += ACTION + SPACE_XS;
                }
                if paint {
                    let rect = [from, at, wide, ACTION];
                    let ink = match i {
                        0 => v.face(rect, 10., (super::view::State::On, v.over(rect)), color).0,
                        _ => v.lit(rect, color, false, v.over(rect)),
                    };
                    c.write(&label, from + SPACE_MD, at + (ACTION - label.h) / 2., ink);
                    v.hits
                        .push(bar::hit(rect, Action::Invoke(self.key, Some(i))));
                }
                from += wide + SPACE_XS;
            }
            at += ACTION + SPACE_SM + SPACE_XS;
        }
        if paint {
            v.hits
                .push(bar::hit([x, y, w, h], Action::Invoke(self.key, None)));
        }
        (at.max(top + SPACE_MD + ICON) + SPACE_MD - y)
            .ceil()
            .min(TALLEST)
    }
}

/// Puts cards of these heights one after another, leaving out those without room and the oldest beyond `most`.
/// A card that already has a place keeps it.
fn stack(cards: &[(f64, Option<f64>)], room: f64, most: usize) -> Vec<Option<f64>> {
    let skip = if most > 0 {
        cards.len().saturating_sub(most)
    } else {
        0
    };
    let mut from = 0.;
    cards
        .iter()
        .enumerate()
        .map(|(i, (h, kept))| {
            let at = kept.unwrap_or(from);
            (i >= skip && at + h <= room).then(|| {
                from = at + h + SPACE_SM;
                at
            })
        })
        .collect()
}

/// Which end a popup grows from, as a direction.
fn from(position: &str) -> (f64, f64) {
    if position.ends_with("_left") {
        (-1., 0.)
    } else if position.ends_with("_right") {
        (1., 0.)
    } else if position.starts_with("bottom_") {
        (0., 1.)
    } else {
        (0., -1.)
    }
}

/// The part of a card that shows, and how visible its contents are.
fn reveal([x, y, w, h]: Rect, (sx, sy): (f64, f64), part: f64) -> (Rect, f64) {
    let (vw, vh) = (
        if sx == 0. { w } else { (w * part).round() },
        if sy == 0. { h } else { (h * part).round() },
    );
    (
        [
            if sx > 0. { x + w - vw } else { x },
            if sy > 0. { y + h - vh } else { y },
            vw,
            vh,
        ],
        ((part - 0.15) / 0.85).clamp(0., 1.),
    )
}

/// Anchor and margins of a popup. Its surface has `pad` more on both sides.
fn anchored(position: &str, offset: (f64, f64), pad: f64) -> (Anchor, [i32; 4]) {
    let (side, down) = ((offset.0 - pad).max(0.) as i32, offset.1.max(0.) as i32);
    let across = if position.ends_with("_left") {
        Anchor::LEFT
    } else if position.ends_with("_right") {
        Anchor::RIGHT
    } else {
        Anchor::empty()
    };
    let along = if position.starts_with("top_") {
        Anchor::TOP
    } else if position.starts_with("bottom_") {
        Anchor::BOTTOM
    } else {
        Anchor::empty()
    };
    (across | along, [down, side, down, side])
}

fn pad(offset: f64) -> f64 {
    offset.clamp(0., SPACE_MD)
}

const OSD: (f64, f64) = (280., 60.);

/// Words need the wide shape whatever the levels use.
fn osd_shape<'a>(cfg: &'a look::Osd, shown: Option<&Shown>) -> (bool, (f64, f64), &'a str) {
    if cfg.orientation == "vertical" && !matches!(shown, Some(Shown::Text { .. })) {
        (true, (72., 252.), &cfg.position_vertical)
    } else {
        (false, OSD, &cfg.position)
    }
}

fn osd_draw(c: &Canvas, settings: &Settings, shown: &Shown, size: (f64, f64), part: f64) -> Rect {
    let cfg = &settings.osd;
    let (vertical, (w, h), position) = osd_shape(cfg, Some(shown));
    let y = if position.starts_with("bottom_") {
        size.1 - h
    } else if position.starts_with("center_") {
        (size.1 - h) / 2.
    } else {
        0.
    };
    let full = [(size.0 - w) / 2., y, w, h];
    let (seen, opacity) = reveal(full, from(position), part);
    if seen[2] < 1. || seen[3] < 1. {
        return seen;
    }
    let round = [settings.radius(12.).min(w.min(h) / 2.); 4];
    c.fill(
        seen,
        round,
        style::alpha(
            settings.role("surface"),
            cfg.background_opacity.clamp(0., 1.),
        ),
    );
    if cfg.border {
        c.border(
            seen,
            round,
            cfg.border_width.max(0.),
            settings
                .spec(&cfg.border_color)
                .unwrap_or(settings.role("outline")),
        );
    }
    const SIDE: f64 = 36.;
    let pad = SPACE_MD;
    let font = |size, weight| draw::Font {
        family: &settings.font_family,
        size,
        weight,
    };
    let glow = |color: u32| {
        c.gradient(
            seen,
            round,
            false,
            &[
                (0., style::alpha(color, 0.22)),
                (1., style::alpha(color, 0.04)),
            ],
        )
    };
    let mut none = vec![];
    let v = View {
        c,
        settings,
        pointer: None,
        hits: &mut none,
    };
    // The square is lit like what is switched on elsewhere.
    let badge = |at @ [x, y, size]: [f64; 3], glyph: &str, color: u32, on: bool| {
        if !on {
            return v.badge(at, glyph, color, false);
        }
        let (_, tint) = v.face([x, y, size, size], size / 4., (super::view::State::On, false), color);
        c.glyph(style::glyph(glyph), (size * 0.56).round(), x + size / 2., y + size / 2., tint);
    };
    let (device, level) = match shown {
        Shown::Level(device, level) => (*device, level),
        Shown::Text {
            glyph, text, lit, ..
        } => {
            let color = settings.role(if *lit {
                "primary"
            } else {
                "on_surface_variant"
            });
            c.clip(seen, round, || {
                c.transition(opacity, || {
                    glow(color);
                    let line = c.line(font(FONT_BODY, 700), text, Some(w - 3. * pad - SIDE));
                    let middle = full[1] + h / 2.;
                    badge(
                        [full[0] + pad, middle - SIDE / 2., SIDE],
                        glyph,
                        color,
                        *lit,
                    );
                    c.write(
                        &line,
                        full[0] + 2. * pad + SIDE,
                        middle - line.h / 2.,
                        settings.role("on_surface"),
                    );
                })
            });
            return seen;
        }
    };
    let share = f64::from(level.percent) / 100.;
    let color = settings.role(if level.percent > 100 {
        "error"
    } else if level.muted {
        "on_surface_variant"
    } else {
        "primary"
    });
    let ink = if level.percent > 100 || level.muted {
        color
    } else {
        settings.role("on_surface")
    };
    let glyph = match device {
        Device::Speakers if level.muted || level.percent <= 0 => "volume-mute",
        Device::Speakers => {
            if share < 0.4 {
                "volume-low"
            } else {
                "volume-high"
            }
        }
        Device::Microphone => {
            if level.muted {
                "microphone-mute"
            } else {
                "microphone"
            }
        }
        Device::Brightness => {
            if share < 0.4 {
                "brightness-low"
            } else {
                "brightness-high"
            }
        }
        Device::Keyboard => {
            if level.percent <= 0 {
                "keyboard-off"
            } else {
                "keyboard"
            }
        }
    };
    c.clip(seen, round, || {
        c.transition(opacity, || {
            glow(color);
            let value = c.line(font(FONT_TITLE, 700), &format!("{}%", level.percent), None);
            let (share, track) = (share.clamp(0., 1.), settings.role("surface_variant"));
            let r = [settings.radius(4.); 4];
            if vertical {
                let cx = full[0] + w / 2.;
                badge([cx - SIDE / 2., y + pad, SIDE], glyph, color, !level.muted);
                c.write(&value, cx - value.w / 2., y + h - pad - value.h, ink);
                let (top, bottom) = (y + 2. * pad + SIDE, y + h - 2. * pad - value.h);
                let long = bottom - top;
                c.fill([cx - 5., top, 10., long], r, track);
                c.fill(
                    [cx - 5., bottom - long * share, 10., long * share],
                    r,
                    color,
                );
            } else {
                let (left, right, middle) = (full[0] + pad, full[0] + w - pad, full[1] + h / 2.);
                badge([left, middle - SIDE / 2., SIDE], glyph, color, !level.muted);
                let from = left + SIDE + pad;
                let name = match device {
                    Device::Speakers => "Volume",
                    Device::Microphone => "Microphone",
                    Device::Brightness => "Brightness",
                    Device::Keyboard => "Keyboard Light",
                };
                let name = c.line(
                    font(FONT_CAPTION, 400),
                    name,
                    Some(right - from - value.w - SPACE_SM),
                );
                let top = middle - (value.h + SPACE_XS + 8.) / 2.;
                c.write(
                    &name,
                    from,
                    top + (value.h - name.h) / 2.,
                    settings.role("on_surface_variant"),
                );
                c.write(&value, right - value.w, top, ink);
                c.fill([from, top + value.h + SPACE_XS, right - from, 8.], r, track);
                c.fill(
                    [from, top + value.h + SPACE_XS, (right - from) * share, 8.],
                    r,
                    color,
                );
            }
        })
    });
    seen
}

type Osd = Option<(Shown, Instant)>;

/// Draws the cards and returns where they are, and whether something still moves.
pub fn draw_toasts(
    settings: &Settings,
    toasts: &[Toast],
    apps: &[App],
    c: &Canvas,
    s: &Surface,
    motion: &mut motion::Motion,
    hits: &mut Vec<ui::Hit>,
) -> (Vec<Rect>, bool) {
    let cfg = &settings.notification;
    let (scale, mut moving, mut seen) = (cfg.scale, false, vec![]);
    let tall = f64::from(s.size.1) / scale;
    let eased = |since: Instant| {
        motion::ease_out(since, ANIM_NORMAL as f64, settings.animation_speed, settings.animations)
    };
    let mut inner = vec![];
    c.scaled(0., 0., scale, || {
        for t in toasts {
            let (Some(at), Some(shown)) = (t.at, t.shown) else {
                continue;
            };
            let at = motion.ease(&t.key.to_string(), at, ANIM_NORMAL);
            let part = eased(shown) * (1. - t.leaving.map_or(0., eased));
            moving |= part < 1. || t.leaving.is_some();
            if part >= 1. && t.leaving.is_none() && t.since.is_some() && t.timeout.is_some() {
                motion.again(Duration::from_millis(66));
            }
            let bottom = cfg.position.starts_with("bottom_");
            let card = [
                pad(cfg.offset_x),
                if bottom { tall - at - t.height } else { at },
                cfg.width,
                t.height,
            ];
            let side = from(&cfg.position);
            let (area, opacity) = reveal(card, side, part);
            if area[2] < 1. || area[3] < 1. {
                continue;
            }
            seen.push(area.map(|n| n * scale));
            c.clip(area, [0.; 4], || {
                let round = [settings.radius(12.); 4];
                c.fill(
                    card,
                    round,
                    style::alpha(
                        settings.role("surface"),
                        cfg.background_opacity.clamp(0., 1.),
                    ),
                );
                let (width, color) = if t.urgency == 2 {
                    (cfg.border_width.max(3.), settings.role("error"))
                } else {
                    (
                        cfg.border_width.max(0.),
                        settings
                            .spec(&cfg.border_color)
                            .unwrap_or(settings.role("outline")),
                    )
                };
                if cfg.border {
                    c.border(card, round, width, color);
                }
                let slide = (12. * (1. - part)).round();
                c.shift(side.0 * slide, side.1 * slide, || {
                    c.transition(opacity, || {
                        let mut own = vec![];
                        t.draw(
                            &mut View {
                                c,
                                settings,
                                pointer: s.pointer.map(|(x, y)| (x / scale, y / scale)),
                                hits: &mut own,
                            },
                            card,
                            apps,
                            true,
                        );
                        if t.leaving.is_none() {
                            inner.extend(own);
                        }
                    })
                });
            });
        }
    });
    hits.extend(inner.into_iter().map(|h: ui::Hit| {
        let r = h.rect().map(|n| n * scale);
        bar::hit(r, h.action)
    }));
    (seen, moving)
}

/// How far through hiding the level indicator is: nothing yet at 0, gone at 1.
fn osd_leaving(settings: &Settings, osd: &Osd) -> f64 {
    let Some((_, start)) = osd else { return 1. };
    let past = start.elapsed().as_secs_f64() * 1000. - settings.osd_delay_ms as f64;
    if past <= 0. {
        0.
    } else if settings.animations {
        (past * settings.animation_speed / ANIM_NORMAL as f64).min(1.)
    } else {
        1.
    }
}

pub fn draw_osd(
    settings: &Settings,
    osd: &Osd,
    c: &Canvas,
    s: &Surface,
    opened: f64,
) -> (Vec<Rect>, bool) {
    let Some((shown, _)) = osd else {
        return (vec![], false);
    };
    let (scale, leaving) = (settings.osd.scale, osd_leaving(settings, osd));
    let mut seen = [0.; 4];
    c.scaled(0., 0., scale, || {
        seen = osd_draw(
            c,
            settings,
            shown,
            (f64::from(s.size.0) / scale, f64::from(s.size.1) / scale),
            opened * (1. - leaving),
        )
    });
    (vec![seen.map(|n| n * scale)], opened < 1. || leaving > 0.)
}

impl Shell {
    /// The outputs popups go to: the focused one, those named, or all.
    fn popup_outputs(&self, focused: bool, names: &[String]) -> Vec<WlOutput> {
        if focused {
            return self
                .focused()
                .or_else(|| self.outputs.outputs().next())
                .into_iter()
                .collect();
        }
        let named: Vec<_> = self
            .outputs
            .outputs()
            .filter(|o| {
                self.outputs.info(o).is_some_and(|i| {
                    names.iter().any(|n| {
                        i.name.as_deref() == Some(n)
                            || i.description
                                .as_deref()
                                .is_some_and(|d| d.contains(n.as_str()))
                    })
                })
            })
            .collect();
        if named.is_empty() {
            self.outputs.outputs().collect()
        } else {
            named
        }
    }

    /// Layer, anchor, size and margins of a popup's surface.
    pub fn popup_place(&self, kind: Kind) -> (Layer, Anchor, (u32, u32), [i32; 4]) {
        if kind == Kind::Osd {
            let cfg = &self.settings.osd;
            let (_, (w, h), position) = osd_shape(cfg, self.status.osd.as_ref().map(|o| &o.0));
            let (anchor, margin) = anchored(
                position,
                (cfg.offset_x, cfg.offset_y),
                pad(cfg.offset_x) * cfg.scale,
            );
            return (
                Layer::Overlay,
                anchor,
                (
                    ((w + 2. * pad(cfg.offset_x)) * cfg.scale).ceil() as u32,
                    ((h + 16.) * cfg.scale).ceil() as u32,
                ),
                margin,
            );
        }
        let cfg = &self.settings.notification;
        let (anchor, margin) = anchored(
            &cfg.position,
            (cfg.offset_x, cfg.offset_y),
            pad(cfg.offset_x) * cfg.scale,
        );
        let tall = self
            .toasts
            .iter()
            .filter_map(|t| t.at.map(|at| at + t.height))
            .fold(1., f64::max)
            + SPACE_MD;
        let level = if cfg.layer == "overlay" {
            Layer::Overlay
        } else {
            Layer::Top
        };
        (
            level,
            anchor,
            (
                ((cfg.width + 2. * pad(cfg.offset_x)) * cfg.scale).ceil() as u32,
                (tall * cfg.scale).ceil() as u32,
            ),
            margin,
        )
    }

    fn popup_show(&mut self, kind: Kind) {
        let outputs = if kind == Kind::Osd {
            self.popup_outputs(
                self.settings.osd.follow_focused_output,
                &self.settings.osd.monitors,
            )
        } else {
            self.popup_outputs(
                self.settings.notification.follow_focused_output,
                &self.settings.notification.monitors,
            )
        };
        if !self.surfaces.iter().any(|s| s.kind == kind) {
            for output in outputs {
                self.add(output, kind);
            }
        }
    }

    // ---- Notifications ----

    /// Shows one of the shell's own messages.
    pub fn notify(&mut self, title: String, body: String) {
        self.push_toast(Toast {
            app: "Rougarou".into(),
            title,
            body,
            timeout: Some(Duration::from_secs(5)),
            urgency: 1,
            ..Toast::default()
        });
    }

    /// Asks something with buttons or a field, in place of the last question about the same thing.
    pub fn ask(&mut self, toast: Toast) {
        self.unask(&toast.tag);
        let typing = toast.reply.is_some();
        self.push_toast(Toast {
            app: "Rougarou".into(),
            urgency: 1,
            ..toast
        });
        if typing {
            self.write_reply(Some(self.status.noted));
        }
    }

    /// Takes a question back that nobody has to answer any more.
    pub fn unask(&mut self, tag: &str) {
        for key in self
            .toasts
            .iter()
            .filter(|t| t.tag == tag)
            .map(|t| t.key)
            .collect::<Vec<_>>()
        {
            self.dismiss_toast(key, 3);
        }
    }

    /// Adds a notification to the history and, unless they are silenced, to the screen.
    pub fn push_toast(&mut self, mut toast: Toast) {
        let rule = filter_for(&self.settings.notification, &toast)
            .cloned()
            .unwrap_or_default();
        let (show, save) = if rule.lets(toast.urgency) {
            (rule.show_toast, rule.save_history)
        } else {
            (false, false)
        };
        // What the shell asks was asked for by the user, just now.
        let show = show || !toast.tag.is_empty();
        toast.through = rule.bypass_dnd || !toast.tag.is_empty();
        if let Some(ms) = rule.override_duration {
            toast.timeout = u64::try_from(ms)
                .ok()
                .filter(|ms| *ms > 0)
                .map(Duration::from_millis);
        }
        if !rule.allow_permanent {
            toast.timeout.get_or_insert(Duration::from_secs(6));
        }
        let show = show && (!self.status.dnd || toast.through);
        if save && toast.tag.is_empty() {
            self.status.remember(&toast.title, &toast.body);
        } else {
            self.status.noted += 1;
        }
        toast.key = self.status.noted;
        if save
            && toast.tag.is_empty()
            && let Some(note) = self.status.history.front_mut() {
            if !toast.app.is_empty() {
                note.app.clone_from(&toast.app);
            }
            note.icon.clone_from(&toast.icon);
            if show {
                note.id = toast.id;
                note.buttons = toast.buttons.iter().map(|b| b.1.clone()).collect();
            }
        }
        self.redraw();
        if !show {
            return self.toast_closed(toast.id, 1);
        }
        if rule.play_sound {
            self.play("message-new-instant");
        }
        toast.height = self.toast_height(&toast);
        self.toasts.push(toast);
        self.arrange_toasts();
    }

    fn toast_height(&self, toast: &Toast) -> f64 {
        let (settings, mut height) = (&self.settings, 0.);
        Canvas::paint(&mut [0; 4], 1, 1, 1, |c| {
            height = toast.draw(
                &mut View {
                    c,
                    settings,
                    pointer: None,
                    hits: &mut vec![],
                },
                [0., 0., settings.notification.width, 0.],
                &self.apps,
                false,
            );
        });
        height
    }

    /// Opens the field for an answer on one card, or closes it on all of them.
    fn write_reply(&mut self, key: Option<u64>) {
        for i in 0..self.toasts.len() {
            let open = Some(self.toasts[i].key) == key;
            if open != self.toasts[i].reply.is_some() {
                self.toasts[i].reply = open.then(String::new);
                self.toasts[i].height = self.toast_height(&self.toasts[i]);
            }
        }
        // One surface gets the keyboard: the one under the pointer.
        let at = self
            .surfaces
            .iter()
            .position(|s| s.kind == Kind::Toast && s.pointer.is_some())
            .or_else(|| self.surfaces.iter().position(|s| s.kind == Kind::Toast));
        for (i, s) in self.surfaces.iter().enumerate() {
            if s.kind == Kind::Toast {
                s.layer
                    .set_keyboard_interactivity(if key.is_some() && Some(i) == at {
                        KeyboardInteractivity::Exclusive
                    } else {
                        KeyboardInteractivity::None
                    });
                s.layer.commit();
            }
        }
        self.arrange_toasts();
    }

    pub fn replying(&self) -> bool {
        self.toasts
            .iter()
            .any(|t| t.reply.is_some() && t.leaving.is_none())
    }

    pub fn reply_key(&mut self, key: xkb::Keysym, text: &str) {
        let Some(t) = self.toasts.iter_mut().find(|t| t.reply.is_some()) else {
            return;
        };
        let id = t.key;
        let reply = t.reply.get_or_insert_default();
        match key {
            // A question without buttons goes with its field.
            xkb::Keysym::Escape if !t.tag.is_empty() => return self.dismiss_toast(id, 2),
            xkb::Keysym::Escape => return self.write_reply(None),
            xkb::Keysym::Return | xkb::Keysym::KP_Enter => return self.answer(id),
            xkb::Keysym::BackSpace => {
                reply.pop();
            }
            _ if !text.chars().any(char::is_control) && reply.len() < 4096 => reply.push_str(text),
            _ => return,
        }
        self.arrange_toasts();
    }

    /// Sends the answer that was typed.
    pub fn answer(&mut self, key: u64) {
        let Some(t) = self.toasts.iter().find(|t| t.key == key) else {
            return;
        };
        let text = t.reply.as_deref().unwrap_or_default();
        if !t.tag.is_empty() {
            let (tag, text) = (t.tag.clone(), text.to_owned());
            if text.is_empty() {
                return;
            }
            if tag == pairing::TAG {
                self.pairing(Some(text));
            } else {
                self.unlock_drive(&tag, text);
            }
            return self.dismiss_toast(key, 2);
        }
        let text = text.trim();
        if let (Some(id), Ok(text), Some(service)) = (t.id, CString::new(text), &self.notifications)
            && !text.is_empty()
        {
            service.answer(id, text);
            self.write_reply(None);
            self.dismiss_toast(key, 2);
        }
    }

    fn toast_closed(&mut self, id: Option<u32>, reason: u32) {
        let Some(id) = id else { return };
        if let Some(service) = &self.notifications {
            service.closed(id, reason);
        }
        // Nobody is listening for its buttons any more.
        for n in self.status.history.iter_mut().filter(|n| n.id == Some(id)) {
            n.id = None;
        }
    }

    fn arrange_toasts(&mut self) {
        let cfg = &self.settings.notification;
        let room = self
            .focused()
            .or_else(|| self.outputs.outputs().next())
            .and_then(|o| self.outputs.info(&o))
            .and_then(|i| i.logical_size)
            .map_or(800., |s| f64::from(s.1));
        let bar = &self.settings.bars.base;
        let room = (room
            - 2. * cfg.offset_y
            - if self.settings.bar {
                bar.thickness + bar.margin_edge
            } else {
                0.
            })
            / cfg.scale
            - SPACE_MD;
        let staying: Vec<_> = self
            .toasts
            .iter()
            .filter(|t| t.leaving.is_none())
            .map(|t| (t.height, t.at.filter(|_| !cfg.collapse_on_dismiss)))
            .collect();
        let mut places = stack(&staying, room, cfg.max_visible).into_iter();
        for t in self.toasts.iter_mut().filter(|t| t.leaving.is_none()) {
            t.at = places.next().flatten();
            if t.at.is_none() {
                t.rest(true);
                t.shown = None;
            } else if t.shown.is_none() {
                t.shown = Some(Instant::now());
                t.rest(false);
            }
        }
        if self.toasts.is_empty() {
            return self.surfaces.retain(|s| s.kind != Kind::Toast);
        }
        self.popup_show(Kind::Toast);
        let (_, _, size, _) = self.popup_place(Kind::Toast);
        for s in self.surfaces.iter_mut().filter(|s| s.kind == Kind::Toast) {
            s.dirty = true;
            // It only grows while cards are up, so those leaving are not cut off.
            if s.size.1 < size.1 {
                s.layer.set_size(size.0, size.1);
                s.layer.commit();
            }
        }
    }

    /// Takes a notification off the screen. `reason` is what its sender hears: 1 expired, 2 dismissed, 3 withdrawn.
    pub fn dismiss_toast(&mut self, key: u64, reason: u32) {
        let Some(t) = self
            .toasts
            .iter_mut()
            .find(|t| t.key == key && t.leaving.is_none())
        else {
            return;
        };
        t.rest(true);
        t.leaving = Some(Instant::now());
        let (id, tag) = (t.id.take(), t.tag.clone());
        if t.reply.is_some() {
            self.write_reply(None);
        }
        // Does nothing once it was answered.
        if tag == pairing::TAG && reason != 3 {
            self.pairing(None);
        }
        self.toast_closed(id, reason);
        if reason == 2 && !self.settings.notification.keep_dismissed_in_history {
            self.status.history.retain(|n| n.key != key);
        }
        self.arrange_toasts();
    }

    /// Takes away what Do Not Disturb silences.
    pub fn silence(&mut self) {
        for key in self
            .toasts
            .iter()
            .filter(|t| !t.through)
            .map(|t| t.key)
            .collect::<Vec<_>>()
        {
            self.dismiss_toast(key, 1);
        }
    }

    pub fn dismiss(&mut self) {
        for key in self.toasts.iter().map(|t| t.key).collect::<Vec<_>>() {
            self.dismiss_toast(key, 2);
        }
    }

    /// Runs an action of a notification: a button, or what clicking the card does.
    pub fn invoke_notice(&mut self, key: u64, index: Option<usize>) -> bool {
        let Some(t) = self
            .toasts
            .iter()
            .find(|t| t.key == key && t.leaving.is_none())
        else {
            return false;
        };
        let name = match index {
            None => t.action.as_ref(),
            Some(i) => t.buttons.get(i).map(|b| &b.0),
        };
        if !t.tag.is_empty() {
            let Some(line) = name.and_then(|n| n.to_str().ok()).map(str::to_owned) else {
                return false;
            };
            self.command(&line, None);
            self.dismiss_toast(key, 2);
            return true;
        }
        let (Some(id), Some(name), Some(service)) = (t.id, name, &self.notifications) else {
            return false;
        };
        if name.as_c_str() == notifications::REPLY {
            self.write_reply(Some(key));
            return true;
        }
        service.invoke(id, name.clone());
        self.dismiss_toast(key, 2);
        true
    }

    /// The newest notification that can be clicked.
    pub fn latest_notice(&self) -> Option<u64> {
        self.toasts
            .iter()
            .rev()
            .find(|t| t.action.is_some() && t.leaving.is_none())
            .map(|t| t.key)
    }

    pub fn toast_replace(&mut self, id: u32) {
        let Some(i) = self.toasts.iter().position(|t| t.id == Some(id)) else {
            return;
        };
        let key = self.toasts.remove(i).key;
        self.status.history.retain(|h| h.key != key);
        self.status.unread = self.status.unread.saturating_sub(1);
    }

    pub fn toast_withdraw(&mut self, id: u32) {
        if let Some(key) = self.toasts.iter().find(|t| t.id == Some(id)).map(|t| t.key) {
            self.dismiss_toast(key, 3);
        }
    }

    pub fn poll_toasts(&mut self) {
        let over: Vec<_> = self
            .surfaces
            .iter()
            .filter(|s| s.kind == Kind::Toast)
            .filter_map(|s| {
                s.pointer.and_then(|(x, y)| {
                    s.hits.iter().rfind(|h| {
                        matches!(h.action, Action::Invoke(_, None))
                            && h.contains(x as i32, y as i32)
                    })
                })
            })
            .filter_map(|h| {
                if let Action::Invoke(key, _) = h.action {
                    Some(key)
                } else {
                    None
                }
            })
            .collect();
        for t in &mut self.toasts {
            t.rest(t.reply.is_some() || over.contains(&t.key));
        }
        for key in self
            .toasts
            .iter()
            .filter(|t| t.timeout.is_some_and(|end| t.time() >= end))
            .map(|t| t.key)
            .collect::<Vec<_>>()
        {
            self.dismiss_toast(key, 1);
        }
        let gone = Duration::from_secs_f64(
            ANIM_NORMAL as f64 / 1000. / self.settings.animation_speed.max(0.05),
        );
        let count = self.toasts.len();
        self.toasts.retain(|t| {
            t.leaving
                .is_none_or(|l| self.settings.animations && l.elapsed() < gone)
        });
        if self.toasts.len() != count {
            self.arrange_toasts();
        }
    }

    // ---- Levels ----

    pub fn hide_osd(&mut self) {
        self.status.osd = None;
        self.surfaces.retain(|s| s.kind != Kind::Osd);
    }

    pub fn show_osd(&mut self, shown: Shown) {
        let kind = match shown {
            Shown::Level(device, _) => self.settings.osd_kinds[device as usize],
            Shown::Text { kind, .. } => self.settings.osd_texts[kind],
        };
        if !self.osd_enabled || !self.settings.osd.enabled || !kind {
            return;
        }
        let shape = |shown: Option<&Shown>| osd_shape(&self.settings.osd, shown).0;
        if self
            .status
            .osd
            .as_ref()
            .is_some_and(|old| shape(Some(&old.0)) != shape(Some(&shown)))
        {
            self.hide_osd();
        }
        self.status.osd = Some((shown, Instant::now()));
        self.popup_show(Kind::Osd);
        for s in self.surfaces.iter_mut().filter(|s| s.kind == Kind::Osd) {
            s.dirty = true;
        }
    }

    pub fn poll_osd(&mut self) {
        if self.status.osd.is_none() {
            return;
        }
        let leaving = osd_leaving(&self.settings, &self.status.osd);
        if leaving >= 1. {
            self.hide_osd();
        } else if leaving > 0. {
            for s in self.surfaces.iter_mut().filter(|s| s.kind == Kind::Osd) {
                s.dirty = true;
            }
        }
    }

    /// Lets the pointer through beside the cards and blurs what is behind them.
    pub fn popup_regions(&mut self, i: usize, cards: &[Rect]) {
        let opacity = if self.surfaces[i].kind == Kind::Osd {
            self.settings.osd.background_opacity
        } else {
            self.settings.notification.background_opacity
        };
        let radius = self.settings.radius(12.);
        let key: Vec<[i32; 4]> = cards.iter().map(|r| r.map(|n| n.round() as i32)).collect();
        let state = (opacity.to_bits(), radius.to_bits(), key);
        if self.surfaces[i].popup_region.as_ref() == Some(&state) {
            return;
        }
        let s = &self.surfaces[i];
        let region = |rects: &mut dyn Iterator<Item = [i32; 4]>| {
            Region::new(&self.compositor)
                .ok()
                .inspect(|r| rects.for_each(|[x, y, w, h]| r.add(x, y, w, h)))
        };
        let input = region(&mut state.2.iter().filter(|_| s.kind == Kind::Toast).copied());
        s.layer
            .wl_surface()
            .set_input_region(input.as_ref().map(Region::wl_region));
        if let Some(effect) = &s.extra.blur {
            let round = [radius; 4];
            let area = (opacity > 0. && opacity < 1. && !cards.is_empty())
                .then(|| region(&mut cards.iter().flat_map(|r| draw::rounded_rows(*r, round))))
                .flatten();
            effect.set_blur_region(area.as_ref().map(Region::wl_region));
        }
        self.surfaces[i].popup_region = Some(state);
    }
}

#[test]
fn cards_stack_with_gaps_and_wait_for_room() {
    let new = |heights: [f64; 3]| heights.map(|h| (h, None));
    assert_eq!(
        stack(&new([97., 50., 60.]), 400., 0),
        [Some(0.), Some(105.), Some(163.)]
    );
    assert_eq!(
        stack(&new([97., 200., 60.]), 250., 0),
        [Some(0.), None, Some(105.)]
    );
    assert_eq!(
        stack(&new([97., 50., 60.]), 400., 2),
        [None, Some(0.), Some(58.)]
    );
    // With cards that stay where they are, a new one goes below them.
    assert_eq!(
        stack(&[(50., Some(105.)), (60., None)], 400., 0),
        [Some(105.), Some(163.)]
    );
    assert_eq!(
        reveal([10., 5., 100., 40.], from("top_right"), 0.5).0,
        [60., 5., 50., 40.]
    );
    assert_eq!(
        reveal([10., 5., 100., 40.], from("bottom_center"), 0.5).0,
        [10., 25., 100., 20.]
    );
    assert_eq!(
        anchored("top_right", (20., 8.), 12.),
        (Anchor::TOP | Anchor::RIGHT, [8, 8, 8, 8])
    );
}

#[test]
fn a_card_is_as_tall_as_its_contents_and_every_button_has_its_own_target() {
    let settings = Settings::read("");
    let button = |label: &str| (CString::new("x").unwrap(), label.to_string());
    let plain = Toast {
        key: 1,
        app: "App".into(),
        title: "Lunch".into(),
        body: "In ten minutes".into(),
        timeout: Some(Duration::from_secs(5)),
        ..Toast::default()
    };
    let full = Toast {
        key: 2,
        title: "Long title ".repeat(20),
        body: "Body ".repeat(200),
        buttons: vec![
            button("Reply"),
            button("Mark as read"),
            button(&"Something long ".repeat(4)),
        ],
        ..Toast::default()
    };
    let mut heights = vec![];
    for toast in [&plain, &full] {
        let (mut data, mut hits) = (vec![0; 360 * 320 * 4], vec![]);
        Canvas::paint(&mut data, 360, 320, 1, |c| {
            let v = &mut View {
                c,
                settings: &settings,
                pointer: None,
                hits: &mut hits,
            };
            let h = toast.draw(v, [0., 0., 360., 0.], &[], false);
            toast.draw(v, [0., 0., 360., h], &[], true);
            heights.push(h);
        });
        // The card itself comes last, under its buttons.
        assert!(matches!(
            hits.pop().unwrap().action,
            Action::Invoke(_, None)
        ));
        assert_eq!(hits.len(), 1 + toast.buttons.len());
        ui::assert_separate(&hits, 360, 320);
    }
    assert!(
        (76. ..=88.).contains(&heights[0]) && heights[1] > 200. && heights[1] <= TALLEST,
        "{heights:?}"
    );
}

#[test]
fn the_level_bar_fills_the_requested_share() {
    let settings = Settings::read("");
    let filled = |percent, muted| {
        let mut data = vec![0; 280 * 60 * 4];
        Canvas::paint(&mut data, 280, 60, 1, |c| {
            osd_draw(
                c,
                &settings,
                &Shown::Level(Device::Speakers, Level { percent, muted }),
                OSD,
                1.,
            );
        });
        let row: Vec<_> = data[42 * 280 * 4..43 * 280 * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| u32::from_ne_bytes(*p))
            .collect();
        let bar = &row[60..268];
        bar.iter()
            .filter(|p| {
                **p == settings.role(if muted {
                    "on_surface_variant"
                } else {
                    "primary"
                })
            })
            .count()
    };
    let (half, all) = (filled(50, false), filled(100, false));
    assert!(all > 120 && half.abs_diff(all / 2) <= 2, "{half} of {all}");
    assert_eq!((filled(0, false), filled(100, true)), (0, all));
}

#[test]
fn the_first_filter_about_a_notification_decides() {
    let settings = Settings::read(
        "[notification]\nfilter_order=['off','text','app']\n[notification.filter.app]\nmatch='chat'\nshow_toast=false\n\
        [notification.filter.text]\nmatch='Chat'\nmatch_content='^build \\d+'\nplay_sound=false\nallowed_urgencies=['critical']\n[notification.filter.off]\nenabled=false\nmatch='chat'\n\
        [notification.filter.entry]\nmatch='org.mail'\n[notification.filter.empty]\n[notification.filter.broken]\nmatch_content='('\n",
    );
    let find = |app: &str, title: &str, entry: &str| {
        filter_for(
            &settings.notification,
            &Toast {
                app: app.into(),
                title: title.into(),
                entry: entry.into(),
                ..Default::default()
            },
        )
        .cloned()
    };
    let text = find("My Chat App", "Build 12 done", "").unwrap();
    assert!(!text.play_sound && text.show_toast && text.lets(2) && !text.lets(1));
    assert!(!find("My Chat App", "Hello", "").unwrap().show_toast);
    // A desktop entry has to be the whole one, and neither an empty nor a broken filter is about anything.
    assert!(
        find("Mail", "Hi", "org.mail").is_some() && find("Mail", "Hi", "org.mail.other").is_none()
    );
}
