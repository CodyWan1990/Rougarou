//! Controls shared by panels: they draw themselves and leave a hit for the pointer.
use super::{
    Canvas, Settings, bar,
    draw::{Font, Radii, Rect},
    generate::{contrast, readable},
    look::Edge,
    style,
    ui::{Action, Hit},
};
use style::{FONT_BODY, FONT_CAPTION, SPACE_MD, SPACE_SM, SPACE_XS};

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Variant {
    #[default]
    Default,
    Primary,
    Secondary,
    Destructive,
    Outline,
    Ghost,
}

pub struct View<'a> {
    pub c: &'a Canvas,
    pub settings: &'a Settings,
    pub pointer: Option<(f64, f64)>,
    pub hits: &'a mut Vec<Hit>,
}

/// What a highlight says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    /// Something to click, at rest.
    Rest,
    Hover,
    /// The current row or tab, which gets a mark as well.
    Chosen,
    /// Switched on, without a mark.
    On,
}

/// The style highlights follow: that of the bar all others are based on, shown or not.
pub fn skin(settings: &Settings) -> &'static str {
    let style = settings.bars.base.style();
    bar::STYLES.into_iter().find(|s| *s == style).unwrap_or("none")
}

/// A highlight in a style of the bar.
fn dress(settings: &Settings, style: &str, state: State, accent: u32, hot: bool) -> bar::Capsule {
    use State::*;
    let (a, light) = (style::alpha, settings.role("on_surface"));
    let mut look = bar::preset(settings, &settings.bars.base, style, accent);
    // No text reads on both ends of the bar's gradient in every palette.
    look.fill[1] = if style == "solid" { accent } else { look.fill[1] };
    if matches!(style, "none" | "solid") && matches!(state, Rest | Hover) {
        look.under = None;
        look.fill = [match (state, style) {
            (Rest, _) => settings.role("surface_variant"),
            (_, "none") => a(accent, 0.11),
            _ => a(accent, 0.18),
        }; 2];
    }
    let more = if hot { 0.05 } else { 0. };
    let veil = match (style, state) {
        ("none", Rest | Hover) | ("solid", _) => 0,
        // Its fill is the color of cards.
        ("capsule", Rest) => a(light, 0.08),
        ("capsule", Hover) => a(light, 0.14),
        (_, Rest) => 0,
        (_, Hover) => a(light, 0.06),
        // Glass is light already, and has its rim to show that it is on.
        (_, Chosen) | ("glass", On) => a(accent, 0.14 + more),
        (_, On) => a(accent, 0.2 + more),
    };
    look.fill = look.fill.map(|color| style::over(veil, color));
    look.border = match (style, state) {
        ("box", On) => Some((accent, 2.)),
        ("box", Chosen) => Some((accent, 1.)),
        ("glass", Chosen) => Some((a(accent, 0.6), 1.)),
        ("solid" | "underline", On) => None,
        (_, On) => Some((a(accent, 0.8), 1.)),
        _ => look.border,
    };
    look.underline = look.underline.and_then(|(color, width)| match state {
        Rest => None,
        Hover => Some((a(color, 0.4), width)),
        _ => Some((color, width)),
    });
    look
}

/// Text and accent that can be read on a highlight, on the window as well as on a card.
fn inks(settings: &Settings, look: &bar::Capsule, accent: u32) -> (u32, u32) {
    let backs = ["surface", "surface_variant"].map(|role| settings.role(role) | 0xff00_0000);
    let all = backs.map(|back| look.fill.map(|fill| style::over(fill, back)));
    let least = |ink: u32| all.iter().flatten().map(|on| contrast(ink, *on)).fold(f64::MAX, f64::min);
    // The nearest color that reads on all of it, or else what comes closest.
    let on = |ink: u32, wanted: f64| {
        let near = all.iter().flatten().map(|on| readable(ink, *on, wanted));
        let tries = [ink].into_iter().chain(near).chain([0xffff_ffff, 0xff00_0000]);
        tries.clone().find(|c| least(*c) >= wanted).unwrap_or_else(|| {
            tries.max_by(|a, b| least(*a).total_cmp(&least(*b))).unwrap_or(ink)
        })
    };
    match look.under {
        Some(_) => [on(settings.role("on_primary"), 4.5); 2].into(),
        None => (on(settings.role("on_surface"), 4.5), on(accent, 3.)),
    }
}

/// Whether the chosen row or tab gets a mark. The others are clear without one.
fn marked(style: &str) -> bool {
    !matches!(style, "box" | "underline" | "solid")
}

pub fn card(c: &Canvas, settings: &Settings, rect: Rect, radius: f64, opacity: f64) {
    let round = [settings.radius(radius); 4];
    let base = style::alpha(settings.role("surface_variant"), opacity);
    let top = style::mix(base, settings.role("primary"), 0.09);
    c.gradient(rect, round, true, &[(0., top), (1., base)]);
    if settings.shell.card_borders {
        c.border(rect, round, 1., settings.role("outline"));
    }
}

impl View<'_> {
    /// Goes through `front` without drawing, to learn how much room it takes.
    pub fn measure<T>(&mut self, mut front: impl FnMut(&mut View) -> T) -> T {
        let (c, mut out) = (self.c, None);
        let nested = c.measuring.replace(true);
        c.clip([0.; 4], [0.; 4], || {
            out = Some(front(&mut View {
                c,
                settings: self.settings,
                pointer: self.pointer,
                hits: &mut vec![],
            }));
        });
        c.measuring.set(nested);
        out.expect("clip runs its closure")
    }

    /// Draws `front` over a `back` that depends on how much room `front` takes.
    pub fn behind<T>(&mut self, mut front: impl FnMut(&mut View) -> T, back: impl FnOnce(&T)) -> T {
        if !self.c.measuring.get() {
            back(&self.measure(&mut front));
        }
        front(self)
    }

    pub fn font(&self, size: f64, weight: i32) -> Font<'_> {
        Font {
            family: &self.settings.font_family,
            size,
            weight,
        }
    }

    pub fn over(&self, rect: Rect) -> bool {
        self.pointer
            .is_some_and(|(x, y)| super::draw::inside(rect, x, y))
    }

    /// The height of a line of text.
    pub fn height(&self, size: f64) -> f64 {
        self.c.line(self.font(size, 400), "H", None).h
    }

    /// The same rectangle with its edges on whole pixels.
    fn snap(&self, [x, y, w, h]: Rect) -> Rect {
        let on = |n: f64| (n * self.c.scale).round() / self.c.scale;
        [on(x), on(y), on(x + w) - on(x), on(y + h) - on(y)]
    }

    /// Corners of a highlight this high. Capsules are rounder than the rest.
    fn round(&self, radius: f64, high: f64) -> f64 {
        let own = self.settings.radius(radius);
        match self.c.skin.get() {
            Some("capsule") => own.max((high / 2.).min(14.)),
            _ => own,
        }
    }

    /// Draws a highlight in `style`. Returns what text and accents on it are drawn in.
    fn face(
        &self,
        rect: Rect,
        round: Radii,
        style: &str,
        (state, hot): (State, bool),
        accent: u32,
    ) -> (u32, u32) {
        let look = dress(self.settings, style, state, accent, hot);
        look.paint(self.c, rect, round, 1., Edge::Top);
        inks(self.settings, &look, accent)
    }

    /// The pointer is on this part of something. Returns the color of what is on it.
    pub fn hover(&self, rect: Rect, round: Radii) -> u32 {
        let style = self.c.skin.get().unwrap_or("none");
        let accent = self.settings.role("primary");
        self.face(rect, round, style, (State::Hover, false), accent).0
    }

    /// What is behind a button. Returns the color of what is on it.
    fn back(&self, rect: Rect, variant: Variant, live: bool) -> u32 {
        let (settings, hot) = (self.settings, live && self.over(rect));
        let round = [self.round(6., rect[3]); 4];
        let plain = matches!(variant, Variant::Default | Variant::Outline | Variant::Ghost);
        if let Some(style) = self.c.skin.get().filter(|_| live && plain) {
            if variant == Variant::Ghost && !hot {
                return settings.role("on_surface");
            }
            let state = if hot { State::Hover } else { State::Rest };
            return self.face(rect, round, style, (state, false), settings.role("primary")).0;
        }
        let (mut fill, mut ink) = self.colors(variant, hot && self.c.skin.get().is_none(), false);
        if hot && self.c.skin.get().is_some() {
            fill = style::mix(fill, ink, 0.12);
            ink = readable(ink, fill, 4.5);
        }
        let dim = if live { 1. } else { 0.55 };
        self.c.fill(rect, round, style::alpha(fill, dim));
        if settings.shell.button_borders {
            self.c
                .border(rect, round, 1., style::alpha(settings.role("outline"), dim));
        }
        style::alpha(ink, dim)
    }

    /// Fill and ink of a button.
    pub fn colors(&self, variant: Variant, hot: bool, chosen: bool) -> (u32, u32) {
        let pair = |fill: &str, ink: &str| (self.settings.role(fill), self.settings.role(ink));
        match variant {
            _ if chosen => pair("primary", "on_primary"),
            _ if hot => pair("hover", "on_hover"),
            Variant::Default => pair("surface_variant", "on_surface"),
            Variant::Primary => pair("primary", "on_primary"),
            Variant::Secondary => pair("secondary", "on_secondary"),
            Variant::Destructive => pair("error", "on_error"),
            Variant::Outline => pair("surface", "on_surface"),
            Variant::Ghost => (0, self.settings.role("on_surface")),
        }
    }

    /// One line of text, centred on `middle`. Returns its width.
    pub fn text(
        &self,
        text: &str,
        (size, weight): (f64, i32),
        x: f64,
        middle: f64,
        max: f64,
        color: u32,
    ) -> f64 {
        let line = self
            .c
            .line(self.font(size, weight), text, Some(max.max(0.)));
        self.c.write(&line, x, middle - line.h / 2., color);
        line.w.min(max)
    }

    /// The width a text button needs.
    pub fn button_width(&self, glyph: &str, label: &str) -> f64 {
        let icon = if glyph.is_empty() {
            0.
        } else {
            FONT_CAPTION + SPACE_XS
        };
        self.c.line(self.font(FONT_CAPTION, 500), label, None).w + icon + 2. * SPACE_SM
    }

    /// A button with a glyph, a label or both.
    pub fn button(
        &mut self,
        rect: Rect,
        glyph: &str,
        label: &str,
        variant: Variant,
        action: Action,
    ) {
        self.tool(rect, glyph, FONT_BODY, label, variant, Some(action));
    }

    /// A button whose glyph has its own size; without an action it is disabled.
    pub fn tool(
        &mut self,
        rect: Rect,
        glyph: &str,
        size: f64,
        label: &str,
        variant: Variant,
        action: Option<Action>,
    ) {
        let rect = self.snap(rect);
        let ink = self.back(rect, variant, action.is_some());
        let [x, y, w, h] = rect;
        let middle = y + h / 2.;
        if label.is_empty() {
            self.c
                .glyph(style::glyph(glyph), size, x + w / 2., middle, ink);
        } else {
            let mut left = x + SPACE_SM + ((w - self.button_width(glyph, label)) / 2.).max(0.);
            if !glyph.is_empty() {
                self.c.glyph(
                    style::glyph(glyph),
                    FONT_CAPTION,
                    left + FONT_CAPTION / 2.,
                    middle,
                    ink,
                );
                left += FONT_CAPTION + SPACE_XS;
            }
            self.text(label, (FONT_CAPTION, 500), left, middle, x + w - left, ink);
        }
        if let Some(action) = action {
            self.hits.push(bar::hit(rect, action));
        }
    }

    /// The panel section every tab is built from.
    pub fn card(&self, rect: Rect, opacity: f64) {
        card(self.c, self.settings, self.snap(rect), 12., 0.84 * opacity);
    }

    /// The back of something to click, in its own colour while it is on.
    pub fn lit(&self, rect: Rect, color: u32, on: bool, hot: bool) {
        let round = [self.settings.radius(10.); 4];
        if !on {
            let base = self.settings.role("surface_variant");
            let opacity = if hot { 0.98 } else { 0.75 };
            self.c.fill(rect, round, style::alpha(base, opacity));
        }
        if let Some(style) = self.c.skin.get().filter(|_| on || hot) {
            // There are pictures on it, which a filled one would hide.
            let style = if style == "solid" { "none" } else { style };
            let mut look = dress(self.settings, style, State::Chosen, color, hot);
            if !on {
                look = dress(self.settings, style, State::Hover, color, false);
            } else if style != "underline" {
                look.border = Some((color, if style == "box" { 2. } else { 1. }));
            }
            look.paint(self.c, rect, round, 1., Edge::Top);
        } else if on || hot {
            let strength = match (on, hot) {
                (true, true) => 0.34,
                (true, false) => 0.26,
                _ => 0.14,
            };
            self.c.gradient(
                rect,
                round,
                true,
                &[
                    (0., style::alpha(color, strength)),
                    (1., style::alpha(color, strength * 0.5)),
                ],
            );
            self.c.border(
                rect,
                round,
                1.,
                style::alpha(color, if hot { 0.8 } else { 0.45 }),
            );
        } else if self.settings.shell.card_borders {
            self.c
                .border(rect, round, 1., self.settings.role("outline"));
        }
    }

    pub fn slab(&self, rect: Rect, on: bool, hot: bool) {
        self.lit(rect, self.settings.role("primary"), on, hot);
    }

    /// A row of a list: marked at its start when it is the chosen one. Returns the color of its text and its icon.
    pub fn pick(&self, rect: Rect, chosen: bool, hot: bool) -> (u32, u32) {
        let (accent, round) = (self.settings.role("primary"), [self.round(6., rect[3]); 4]);
        let rest = (
            self.settings.role("on_surface"),
            self.settings.role("on_surface_variant"),
        );
        if let Some(style) = self.c.skin.get() {
            return match (chosen, hot) {
                (true, _) => {
                    let inks = self.face(rect, round, style, (State::Chosen, hot), accent);
                    if marked(style) {
                        let [x, y, _, h] = rect;
                        let length = (h - 2. * SPACE_SM).clamp(4., 28.);
                        let bar = [x + 3., y + (h - length) / 2., 3., length];
                        self.c.fill(bar, [1.5; 4], inks.1);
                    }
                    inks
                }
                (_, true) => self.face(rect, round, style, (State::Hover, false), accent),
                _ => rest,
            };
        }
        if chosen {
            self.c.gradient(
                rect,
                round,
                false,
                &[
                    (0., style::alpha(accent, if hot { 0.32 } else { 0.24 })),
                    (1., style::alpha(accent, 0.10)),
                ],
            );
            let [x, y, _, h] = rect;
            let length = (h - 2. * SPACE_SM).clamp(4., 28.);
            self.c
                .fill([x, y + (h - length) / 2., 3., length], [1.5; 4], accent);
        } else if hot {
            self.c.fill(rect, round, style::alpha(accent, 0.11));
        }
        rest
    }

    /// A glyph on a square of its colour, which `solid` fills.
    pub fn badge(&self, [x, y, size]: [f64; 3], glyph: &str, color: u32, solid: bool) {
        self.c.fill(
            [x, y, size, size],
            [self.settings.radius(size / 4.); 4],
            if solid {
                color
            } else {
                style::alpha(color, 0.18)
            },
        );
        self.c.glyph(
            style::glyph(glyph),
            (size * 0.56).round(),
            x + size / 2.,
            y + size / 2.,
            if solid {
                self.settings.role("surface")
            } else {
                color
            },
        );
    }

    /// A badge that does something.
    pub fn press(
        &mut self,
        at @ [x, y, size]: [f64; 3],
        glyph: &str,
        color: u32,
        solid: bool,
        action: Action,
    ) {
        let rect = [x, y, size, size];
        self.badge(at, glyph, color, solid);
        if self.over(rect) {
            self.c
                .border(rect, [self.settings.radius(size / 4.); 4], 1., color);
        }
        self.hits.push(bar::hit(rect, action));
    }

    /// Says that there is nothing here, in the middle of the area.
    pub fn blank(&self, [x, y, w, h]: Rect, glyph: &str, title: &str, text: &str) {
        const SIDE: f64 = 56.;
        let (room, ink) = (w - 2. * SPACE_MD, self.settings.role("on_surface_variant"));
        let title = self.c.line(self.font(FONT_BODY, 700), title, Some(room));
        let text = self.c.block(self.font(FONT_CAPTION, 400), text, room, 3);
        let badge = h > SIDE + 2. * SPACE_MD + title.h + text.h;
        let mut top =
            y + (h - title.h - SPACE_XS - text.h - if badge { SIDE + SPACE_MD } else { 0. }) / 2.;
        if badge {
            self.badge(
                [x + (w - SIDE) / 2., top, SIDE],
                glyph,
                self.settings.role("primary"),
                false,
            );
            top += SIDE + SPACE_MD;
        }
        self.c.write(
            &title,
            x + (w - title.w) / 2.,
            top,
            self.settings.role("on_surface"),
        );
        self.c
            .centred(&text, x + SPACE_MD, top + title.h + SPACE_XS, room, ink);
    }

    /// One of several tabs. Returns the color of its text and its icon.
    pub fn tab(&self, rect @ [x, y, w, h]: Rect, on: bool) -> (u32, u32) {
        let accent = self.settings.role("primary");
        let round = [self.round(8., h); 4];
        let rest = (
            self.settings.role("on_surface"),
            self.settings.role("on_surface_variant"),
        );
        if let Some(style) = self.c.skin.get() {
            return match on {
                true => {
                    let inks = self.face(rect, round, style, (State::Chosen, self.over(rect)), accent);
                    if marked(style) {
                        let side = SPACE_SM.max(round[0]);
                        let bar = [x + side, y + h - 3., w - 2. * side, 2.];
                        self.c.fill(bar, [1.; 4], inks.1);
                    }
                    inks
                }
                _ if self.over(rect) => self.face(rect, round, style, (State::Hover, false), accent),
                _ => rest,
            };
        }
        if on {
            self.c.gradient(
                rect,
                round,
                true,
                &[
                    (0., style::alpha(accent, 0.09)),
                    (1., style::alpha(accent, 0.23)),
                ],
            );
            self.c.fill(
                [x + SPACE_SM, y + h - 3., w - 2. * SPACE_SM, 3.],
                [1.5; 4],
                accent,
            );
            return (accent, accent);
        }
        if self.over(rect) {
            self.c.fill(rect, round, style::alpha(accent, 0.11));
        }
        rest
    }

    /// Separate buttons, one of them chosen, as wide as their contents or, with `fill`, sharing the whole width.
    pub fn tabs(
        &mut self,
        [x, y, w, h]: Rect,
        items: &[(&str, &str, Action)],
        chosen: Option<usize>,
        fill: bool,
        icons: bool,
    ) {
        let count = items.len().max(1) as f64;
        let each = (w - (count - 1.) * SPACE_XS) / count;
        let mut left = x;
        for (i, (glyph, label, action)) in items.iter().enumerate() {
            let icon = if glyph.is_empty() { 0. } else { FONT_BODY };
            let gap = if glyph.is_empty() { 0. } else { SPACE_XS };
            let row = (!icons && !label.is_empty()).then(|| {
                self.c.line(
                    self.font(FONT_CAPTION, 700),
                    label,
                    fill.then_some((each - 2. * SPACE_XS - icon - gap).max(0.)),
                )
            });
            let content = icon + row.as_ref().map_or(0., |l| gap + l.w);
            let wide = if fill { each } else { 2. * SPACE_MD + content };
            let rect = [left, y, wide, h];
            let on = chosen == Some(i);
            let (ink, tint) = self.tab(rect, on);
            let at = left + (wide - content) / 2.;
            if icon > 0. {
                self.c.glyph(
                    style::glyph(glyph),
                    FONT_BODY,
                    at + icon / 2.,
                    y + h / 2.,
                    tint,
                );
            }
            if let Some(line) = &row {
                self.c
                    .write(line, at + icon + gap, y + (h - line.h) / 2., ink);
            }
            self.hits.push(bar::hit(rect, action.clone()));
            left += wide + SPACE_XS;
        }
    }

    /// How wide tabs are that do not share a given width.
    pub fn tabs_width(&self, items: &[(&str, &str, Action)]) -> f64 {
        items
            .iter()
            .map(|(glyph, label, _)| {
                self.c.line(self.font(FONT_CAPTION, 700), label, None).w
                    + if glyph.is_empty() {
                        0.
                    } else {
                        FONT_BODY + SPACE_XS
                    }
                    + 2. * SPACE_MD
                    + SPACE_XS
            })
            .sum::<f64>()
            - SPACE_XS
    }

    /// The width of buttons in one strip, each as wide as its contents and `pad` on both sides.
    pub fn strip_width(&self, items: &[(&str, &str, Action)], pad: f64) -> f64 {
        items
            .iter()
            .map(|(glyph, label, _)| self.wide(glyph, label) - 2. * SPACE_MD + 2. * pad)
            .sum::<f64>()
            + (items.len().max(1) - 1) as f64
    }

    /// Joined buttons, each as wide as its contents, one of them chosen.
    pub fn strip(
        &mut self,
        [x, y, w, h]: Rect,
        items: &[(&str, &str, Action)],
        chosen: Option<usize>,
        card: u32,
        pad: f64,
    ) {
        let (settings, r) = (self.settings, self.round(6., h));
        self.c.fill([x, y, w, h], [r; 4], card);
        let mut left = x;
        for (i, (glyph, label, action)) in items.iter().enumerate() {
            let rect = [
                left,
                y,
                self.wide(glyph, label) - 2. * SPACE_MD + 2. * pad,
                h,
            ];
            let (on, hot) = (chosen == Some(i), self.over(rect));
            let (start, end) = (
                if i == 0 { r } else { 0. },
                if i + 1 == items.len() { r } else { 0. },
            );
            if i > 0 {
                self.rule([left - 1., y, 1., h]);
            }
            let ink = match self.c.skin.get() {
                _ if !on && !hot => settings.role("on_surface"),
                Some(style) => {
                    let state = if on { State::On } else { State::Hover };
                    self.face(rect, [r; 4], style, (state, on && hot), settings.role("primary")).0
                }
                None => {
                    let (fill, ink) = self.colors(Variant::Default, hot, on);
                    self.c.fill(rect, [start, end, end, start], fill);
                    ink
                }
            };
            self.label(rect, glyph, label, ink);
            self.hits.push(bar::hit(rect, action.clone()));
            left += rect[2] + 1.;
        }
    }

    /// A glyph and text, centred.
    fn label(&self, [x, y, w, h]: Rect, glyph: &str, text: &str, ink: u32) {
        let icon = if glyph.is_empty() {
            0.
        } else {
            FONT_BODY + SPACE_XS
        };
        let line = self
            .c
            .line(self.font(FONT_BODY, 400), text, Some((w - icon).max(0.)));
        let left = x + (w - icon - line.w) / 2.;
        if icon > 0. {
            self.c.glyph(
                style::glyph(glyph),
                FONT_BODY,
                left + FONT_BODY / 2.,
                y + h / 2.,
                ink,
            );
        }
        self.c.write(&line, left + icon, y + (h - line.h) / 2., ink);
    }

    /// The width of a button of the usual height.
    pub fn wide(&self, glyph: &str, text: &str) -> f64 {
        self.c.line(self.font(FONT_BODY, 400), text, None).w
            + if glyph.is_empty() {
                0.
            } else {
                FONT_BODY + SPACE_XS
            }
            + 2. * SPACE_MD
    }

    pub fn wide_button(
        &mut self,
        rect: Rect,
        glyph: &str,
        text: &str,
        variant: Variant,
        action: impl Into<Option<Action>>,
    ) {
        let action = action.into();
        // Without an action it is disabled.
        let ink = self.back(rect, variant, action.is_some());
        self.label(rect, glyph, text, ink);
        if let Some(action) = action {
            self.hits.push(bar::hit(rect, action));
        }
    }

    /// A choice that opens a list, showing the current one.
    pub fn select(
        &mut self,
        rect: Rect,
        text: &str,
        (size, pad): (f64, f64),
        opacity: f64,
        action: Action,
    ) {
        let (settings, [x, y, w, h]) = (self.settings, rect);
        let hot = self.over(rect);
        let ink = if self.c.skin.get().is_some() {
            self.back(rect, Variant::Default, true)
        } else {
            let round = [settings.radius(6.); 4];
            self.c.fill(
                rect,
                round,
                if hot {
                    settings.role("hover")
                } else {
                    style::alpha(settings.role("surface_variant"), opacity)
                },
            );
            if !hot {
                self.c.border(
                    rect,
                    round,
                    1.,
                    style::alpha(settings.role("outline"), 0.65 * opacity),
                );
            }
            settings.role(if hot { "on_hover" } else { "on_surface" })
        };
        self.c.glyph(
            style::glyph("chevron-down"),
            size,
            x + w - pad - size / 2.,
            y + h / 2.,
            ink,
        );
        let empty = text == super::preferences::catalog::tr("ui.controls.select.placeholder");
        self.text(
            text,
            (size, 400),
            x + pad,
            y + h / 2.,
            w - 2. * pad - size - SPACE_XS,
            if empty && !hot {
                settings.role("on_surface_variant")
            } else {
                ink
            },
        );
        self.hits.push(bar::hit(rect, action));
    }

    /// A separator that fades out at both ends.
    pub fn rule(&self, rect: Rect) {
        let ink = self.settings.role("outline");
        self.c.gradient(
            rect,
            [0.; 4],
            rect[3] > rect[2],
            &[
                (0., style::alpha(ink, 0.)),
                (0.5, ink),
                (1., style::alpha(ink, 0.)),
            ],
        );
    }

    /// A slider on `middle`. `None` means it cannot be moved. `size` is the track and thumb height.
    pub fn slider(
        &mut self,
        [x, middle, w]: [f64; 3],
        (track, thumb): (f64, f64),
        value: Option<f64>,
        action: Action,
    ) {
        let (settings, left, room) = (self.settings, x + 2., w - 4.);
        let bar = |w: f64| [left, middle - track / 2., w, track];
        let round = [settings.radius(track / 2.).max(track / 2.); 4];
        let Some(value) = value else {
            return self.c.fill(
                bar(room),
                round,
                style::alpha(settings.role("outline"), 0.5),
            );
        };
        let value = value.clamp(0., 1.);
        self.c.fill(bar(room), round, settings.role("outline"));
        self.c
            .fill(bar(room * value), round, settings.role("primary"));
        let at = [
            (left + room * value - thumb / 2.).clamp(left, (left + room - thumb).max(left)),
            middle - thumb / 2.,
            thumb,
            thumb,
        ];
        let target = [left, middle - 16., room, 32.];
        if self.over(target) {
            let halo = thumb / 2. + 4.;
            self.c.fill(
                [at[0] - 4., at[1] - 4., 2. * halo, 2. * halo],
                [halo; 4],
                style::alpha(settings.role("primary"), 0.2),
            );
        }
        self.c.fill(at, [thumb / 2.; 4], settings.role("primary"));
        self.c
            .border(at, [thumb / 2.; 4], 2., settings.role("surface"));
        self.hits.push(bar::hit(target, action));
    }

    /// A slider like the lights of a mixing desk. `top` is the loudness at its end, past 1 is too loud.
    pub fn meter(
        &mut self,
        [x, middle, w]: [f64; 3],
        high: f64,
        top: f64,
        value: Option<f64>,
        action: Action,
    ) {
        const STEP: f64 = 7.;
        let settings = self.settings;
        let count = ((w + 2.) / STEP).floor().max(1.);
        // Exactly from end to end.
        let step = (w + 2.) / count;
        let level = value.unwrap_or(0.).clamp(0., 1.);
        for i in 0..count as i32 {
            let loud = f64::from(i + 1) / count * top;
            let color = settings.role(match () {
                _ if loud > 1.001 => "error",
                _ if loud > 0.8 => "tertiary",
                _ => "primary",
            });
            let part = (level * count - f64::from(i)).clamp(0., 1.);
            self.c.fill(
                [x + f64::from(i) * step, middle - high / 2., step - 2., high],
                [1.5; 4],
                style::mix(style::alpha(settings.role("outline"), 0.55), color, part),
            );
        }
        if value.is_none() {
            return;
        }
        let knob = [(x + w * level - 2.5).clamp(x, x + w - 5.), middle - high / 2. - 4., 5., high + 8.];
        self.c.fill(knob, [2.5; 4], settings.role("on_surface"));
        self.c.border([knob[0] - 1.5, knob[1] - 1.5, 8., high + 11.], [4.; 4], 1.5, settings.role("surface"));
        self.hits.push(bar::hit([x, middle - 16., w, 32.], action));
    }

    /// An on/off switch ending at `right`. Returns its width.
    pub fn toggle(
        &mut self,
        right: f64,
        middle: f64,
        small: bool,
        on: bool,
        action: Option<Action>,
    ) -> f64 {
        let settings = self.settings;
        let (thumb, inset, travel) = if small {
            (14., 3., 12.)
        } else {
            (18., 3., 16.)
        };
        let (w, h) = (2. * inset + thumb + travel, 2. * inset + thumb);
        let rect = [right - w, middle - h / 2., w, h];
        let dim = if action.is_some() { 1. } else { 0.55 };
        self.c.fill(
            rect,
            [h / 2.; 4],
            style::alpha(settings.role(if on { "primary" } else { "outline" }), dim),
        );
        if !on {
            self.c.border(
                rect,
                [h / 2.; 4],
                1.,
                style::alpha(settings.role("on_surface_variant"), 0.55 * dim),
            );
        }
        if action.is_some() && self.over(rect) {
            self.c
                .border(rect, [h / 2.; 4], 1., settings.role("on_surface"));
        }
        let at = rect[0] + inset + if on { travel } else { 0. };
        self.c.fill(
            [at, middle - thumb / 2., thumb, thumb],
            [thumb / 2.; 4],
            style::alpha(
                settings.role(if on { "on_primary" } else { "on_surface" }),
                dim,
            ),
        );
        if let Some(action) = action {
            self.hits.push(bar::hit(rect, action));
        }
        w
    }

    /// Draws content taller than `area`, moved up by `offset`. `draw` gets the left edge, top and
    /// width and returns where it ended. Returns how far the content can scroll.
    pub fn scroll(
        &mut self,
        area: Rect,
        offset: f64,
        overflows: bool,
        draw: impl FnOnce(&mut View, f64, f64, f64) -> f64,
    ) -> f64 {
        let [x, y, w, h] = area;
        let pointer = self.pointer.filter(|_| self.over(area));
        let mut hits = vec![];
        let mut end = y;
        self.c.clip(area, [0.; 4], || {
            let mut inside = View {
                c: self.c,
                settings: self.settings,
                pointer,
                hits: &mut hits,
            };
            end = draw(
                &mut inside,
                x,
                y - offset,
                if overflows { w - 6. - SPACE_SM } else { w },
            );
        });
        for mut hit in hits {
            let [_, top, _, height] = hit.rect();
            let (from, to) = (top.max(y), (top + height).min(y + h));
            (hit.y, hit.h) = (from.ceil() as i32, (to.floor() - from.ceil()) as i32);
            if hit.h > 0 {
                self.hits.push(hit);
            }
        }
        let length = end - (y - offset);
        self.scrollbar([x + w - 6., y, 6., h], length, offset);
        (length - h).max(0.)
    }

    /// A focused text field.
    pub fn field(&self, rect: Rect, text: &str, placeholder: &str, opacity: f64, cursor: bool) {
        let (settings, [x, y, w, h]) = (self.settings, rect);
        let round = [settings.radius(6.); 4];
        self.c
            .fill(rect, round, style::alpha(settings.role("surface"), opacity));
        self.c.border(rect, round, 2., settings.role("primary"));
        let (left, room, middle) = (x + SPACE_MD + 3., w - 2. * SPACE_MD - 3., y + h / 2.);
        let mut end = left;
        if text.is_empty() {
            self.text(
                placeholder,
                (FONT_BODY, 400),
                left,
                middle,
                room,
                settings.role("on_surface_variant"),
            );
        } else {
            let line = self.c.line(self.font(FONT_BODY, 400), text, None);
            // Long text shows its end, where typing happens.
            let from = left + (room - 2. - line.w).min(0.);
            self.c.clip([left, y, room, h], [0.; 4], || {
                self.c.write(
                    &line,
                    from,
                    middle - line.h / 2.,
                    settings.role("on_surface"),
                )
            });
            end = from + line.w;
        }
        if cursor {
            self.c.fill(
                [end, middle - 9., 1.25, 18.],
                [0.; 4],
                settings.role("primary"),
            );
        }
    }

    /// The scroll position of `length` px of content in a strip `[x, y, w, h]`.
    pub fn scrollbar(&self, [x, y, w, h]: Rect, length: f64, offset: f64) {
        if length <= h {
            return;
        }
        let thumb = (h * h / length).max(32.).min(h);
        let top = y + (h - thumb) * (offset / (length - h)).clamp(0., 1.);
        self.c.fill(
            [x, y, w, h],
            [w / 2.; 4],
            style::alpha(self.settings.role("outline"), 0.5),
        );
        self.c.fill(
            [x, top, w, thumb],
            [w / 2.; 4],
            style::alpha(self.settings.role("on_surface_variant"), 0.5),
        );
    }
}

#[test]
fn hovering_an_unselected_tile_strengthens_its_background() {
    let settings = Settings::read("");
    let opacity = |hot| {
        let mut pixels = [0; 32 * 32 * 4];
        Canvas::paint(&mut pixels, 32, 32, 1., |c| {
            View {
                c,
                settings: &settings,
                pointer: None,
                hits: &mut vec![],
            }
            .slab([0., 0., 32., 32.], false, hot);
        });
        u32::from_ne_bytes(pixels.as_chunks::<4>().0[16 * 32 + 16]) >> 24
    };
    let (idle, hovered) = (opacity(false), opacity(true));
    assert!(hovered > idle, "idle {idle}, hovered {hovered}");
}

#[test]
fn highlights_follow_the_bar_and_stay_readable() {
    let mut poor = vec![];
    for palette in super::settings::palettes(false) {
        for (light, strong) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut settings = Settings::read(&format!(
                "theme.builtin='{palette}'\naccessibility.high_contrast={strong}"
            ));
            settings.light = light;
            let accent = settings.role("primary");
            let backs = ["surface", "surface_variant"].map(|r| settings.role(r) | 0xff00_0000);
            for style in bar::STYLES {
                for state in [State::Rest, State::Hover, State::Chosen, State::On] {
                    for hot in [false, true] {
                        let look = dress(&settings, style, state, accent, hot);
                        let (ink, tint) = inks(&settings, &look, accent);
                        for back in backs {
                            for fill in look.fill {
                                let on = style::over(fill, back);
                                if contrast(ink, on) < 4.5 || contrast(tint, on) < 3. {
                                    poor.push(format!("{palette} light={light} {style} {state:?}"));
                                }
                            }
                        }
                    }
                }
                // What is chosen never looks like what the pointer is on.
                let [hover, chosen] = [State::Hover, State::Chosen]
                    .map(|state| dress(&settings, style, state, accent, false));
                assert_ne!(hover.fill, chosen.fill, "{palette} {style}");
            }
        }
    }
    poor.dedup();
    assert!(poor.is_empty(), "{} hard to read: {poor:#?}", poor.len());

    let style = |text: &str| skin(&Settings::read(text));
    assert_eq!(style(""), "glass");
    assert_eq!(style("bar.default.widget_style='solid'"), "solid");
    assert_eq!(style("bar.default.enabled=false\nbar.default.widget_style='box'"), "box");
    assert_eq!(style("bar.default.widget_style='no such style'"), "none");
    let one = "bar.default.monitor.DP-1.widget_style='solid'\nbar.default.widget_style='tint'";
    assert_eq!(style(one), "tint");
}
