//! Controls shared by panels: they draw themselves and leave a hit for the pointer.
use super::{Canvas, Settings, bar, draw::{Font, Rect}, style, ui::{Action, Hit}};
use style::{FONT_BODY, FONT_CAPTION, SPACE_MD, SPACE_SM, SPACE_XS};

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Variant { #[default] Default, Primary, Secondary, Destructive, Outline, Ghost }

pub struct View<'a> {
    pub c: &'a Canvas,
    pub settings: &'a Settings,
    pub pointer: Option<(f64, f64)>,
    pub hits: &'a mut Vec<Hit>,
}

impl View<'_> {
    pub fn font(&self, size: f64, weight: i32) -> Font<'_> { Font { family: &self.settings.font_family, size, weight } }

    pub fn over(&self, rect: Rect) -> bool { self.pointer.is_some_and(|(x, y)| super::draw::inside(rect, x, y)) }

    /// The height of a line of text.
    pub fn height(&self, size: f64) -> f64 { self.c.line(self.font(size, 400), "H", None).h }

    /// The same rectangle with its edges on whole pixels.
    fn snap(&self, [x, y, w, h]: Rect) -> Rect {
        let on = |n: f64| (n * self.c.scale).round() / self.c.scale;
        [on(x), on(y), on(x + w) - on(x), on(y + h) - on(y)]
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

    pub fn pressed(&self, variant: Variant) -> (u32, u32) {
        match variant {
            Variant::Destructive => self.colors(variant, false, false),
            Variant::Ghost => self.colors(Variant::Default, false, false),
            _ => self.colors(Variant::Primary, false, false),
        }
    }

    /// One line of text, centred on `middle`. Returns its width.
    pub fn text(&self, text: &str, (size, weight): (f64, i32), x: f64, middle: f64, max: f64, color: u32) -> f64 {
        let line = self.c.line(self.font(size, weight), text, Some(max.max(0.)));
        self.c.write(&line, x, middle - line.h / 2., color);
        line.w.min(max)
    }

    /// The width a text button needs.
    pub fn button_width(&self, glyph: &str, label: &str) -> f64 {
        let icon = if glyph.is_empty() { 0. } else { FONT_CAPTION + SPACE_XS };
        self.c.line(self.font(FONT_CAPTION, 500), label, None).w + icon + 2. * SPACE_SM
    }

    /// A button with a glyph, a label or both.
    pub fn button(&mut self, rect: Rect, glyph: &str, label: &str, variant: Variant, action: Action) {
        self.tool(rect, glyph, FONT_BODY, label, variant, Some(action));
    }

    /// A button whose glyph has its own size; without an action it is disabled.
    pub fn tool(&mut self, rect: Rect, glyph: &str, size: f64, label: &str, variant: Variant, action: Option<Action>) {
        let rect = self.snap(rect);
        let (settings, hot) = (self.settings, action.is_some() && self.over(rect));
        let (fill, ink) = self.colors(variant, hot, false);
        let dim = if action.is_some() { 1. } else { 0.55 };
        let (fill, ink) = (style::alpha(fill, dim), style::alpha(ink, dim));
        let round = [settings.radius(if label.is_empty() { 6. } else { 3. }); 4];
        self.c.fill(rect, round, fill);
        if settings.shell.button_borders { self.c.border(rect, round, 1., style::alpha(settings.role("outline"), dim)); }
        let [x, y, w, h] = rect;
        let middle = y + h / 2.;
        if label.is_empty() {
            self.c.glyph(style::glyph(glyph), size, x + w / 2., middle, ink);
        } else {
            let mut left = x + SPACE_SM;
            if !glyph.is_empty() {
                self.c.glyph(style::glyph(glyph), FONT_CAPTION, left + FONT_CAPTION / 2., middle, ink);
                left += FONT_CAPTION + SPACE_XS;
            }
            self.text(label, (FONT_CAPTION, 500), left, middle, x + w - left, ink);
        }
        if let Some(action) = action { self.hits.push(bar::hit(rect, action)); }
    }

    /// The panel section every tab is built from.
    pub fn card(&self, rect: Rect, opacity: f64) {
        let rect = self.snap(rect);
        let round = [self.settings.radius(12.); 4];
        self.c.fill(rect, round, style::alpha(self.settings.role("surface_variant"), opacity));
        if self.settings.shell.card_borders { self.c.border(rect, round, 1., self.settings.role("outline")); }
    }

    /// Joined buttons of equal width, one of them chosen, with text of the given size.
    pub fn segmented(&mut self, [x, y, w, h]: Rect, items: &[(&str, &str, Action)], chosen: Option<usize>, fill: u32, size: f64) {
        let settings = self.settings;
        let r = settings.radius(6.);
        self.c.fill([x, y, w, h], [r; 4], fill);
        // The separators take a pixel each.
        let each = (w - (items.len().max(1) - 1) as f64) / items.len().max(1) as f64;
        for (i, (glyph, label, action)) in items.iter().enumerate() {
            let rect = self.snap([x + i as f64 * (each + 1.), y, each, h]);
            let (on, hot) = (chosen == Some(i), self.over(rect));
            let round = [if i == 0 { r } else { 0. }, if i + 1 == items.len() { r } else { 0. }];
            if on || hot { self.c.fill(rect, [round[0], round[1], round[1], round[0]], settings.role(if on { "primary" } else { "hover" })); }
            if i > 0 { self.rule([rect[0] - 1., y, 1., h]); }
            let ink = settings.role(if on { "on_primary" } else if hot { "on_hover" } else { "on_surface" });
            let line = self.c.line(self.font(size, 400), label, Some(each - 2. * SPACE_SM));
            let icon = if glyph.is_empty() { 0. } else { size + SPACE_XS };
            let left = rect[0] + (each - icon - line.w) / 2.;
            if icon > 0. { self.c.glyph(style::glyph(glyph), size, left + size / 2., y + h / 2., ink); }
            self.c.write(&line, left + icon, y + (h - line.h) / 2., ink);
            self.hits.push(bar::hit(rect, action.clone()));
        }
    }

    /// Choices in one strip, as wide as their contents or, with `fill`, dividing the whole width and shortening their labels.
    pub fn tabs(&mut self, [x, y, w, h]: Rect, items: &[(&str, &str, Action)], chosen: Option<usize>, card: u32, fill: bool, icons: bool) {
        let count = items.len().max(1) as f64;
        let each = (w - count + 1.) / count;
        let rows: Vec<_> = items.iter().map(|(_, label, _)| (!icons && !label.is_empty()).then(|| {
            self.c.line(self.font(FONT_BODY, 400), label, fill.then_some((each - 2. * SPACE_SM - FONT_BODY - SPACE_XS).max(0.)))
        })).collect();
        let content = |row: &Option<super::draw::Line>| FONT_BODY + row.as_ref().map_or(0., |l| SPACE_XS + l.w);
        let widths: Vec<f64> = rows.iter().map(|row| if fill { each } else { 2. * SPACE_SM + content(row) }).collect();
        let (settings, r) = (self.settings, self.settings.radius(6.));
        self.c.fill([x, y, widths.iter().sum::<f64>() + count - 1., h], [r; 4], card);
        let mut left = x;
        for (i, ((glyph, _, action), wide)) in items.iter().zip(widths).enumerate() {
            let rect = [left, y, wide, h];
            let (on, hot) = (chosen == Some(i), self.over(rect));
            let (start, end) = (if i == 0 { r } else { 0. }, if i + 1 == items.len() { r } else { 0. });
            if on || hot { self.c.fill(rect, [start, end, end, start], settings.role(if on { "primary" } else { "hover" })); }
            if i > 0 && !fill { self.rule([left - 1., y, 1., h]); }
            let ink = settings.role(if on { "on_primary" } else if hot { "on_hover" } else { "on_surface" });
            let at = left + (wide - content(&rows[i])) / 2. + FONT_BODY / 2.;
            self.c.glyph(style::glyph(glyph), FONT_BODY, at, y + h / 2., ink);
            if let Some(line) = &rows[i] { self.c.write(line, at + FONT_BODY / 2. + SPACE_XS, y + (h - line.h) / 2., ink); }
            self.hits.push(bar::hit(rect, action.clone()));
            left += wide + 1.;
        }
    }

    /// The width of buttons in one strip, each as wide as its contents and `pad` on both sides.
    pub fn strip_width(&self, items: &[(&str, &str, Action)], pad: f64) -> f64 {
        items.iter().map(|(glyph, label, _)| self.wide(glyph, label) - 2. * SPACE_MD + 2. * pad).sum::<f64>() + (items.len().max(1) - 1) as f64
    }

    /// Joined buttons, each as wide as its contents, one of them chosen.
    pub fn strip(&mut self, [x, y, w, h]: Rect, items: &[(&str, &str, Action)], chosen: Option<usize>, card: u32, pad: f64) {
        let (settings, r) = (self.settings, self.settings.radius(6.));
        self.c.fill([x, y, w, h], [r; 4], card);
        let mut left = x;
        for (i, (glyph, label, action)) in items.iter().enumerate() {
            let rect = [left, y, self.wide(glyph, label) - 2. * SPACE_MD + 2. * pad, h];
            let (on, hot) = (chosen == Some(i), self.over(rect));
            let (start, end) = (if i == 0 { r } else { 0. }, if i + 1 == items.len() { r } else { 0. });
            if on || hot { self.c.fill(rect, [start, end, end, start], settings.role(if on { "primary" } else { "hover" })); }
            if i > 0 { self.rule([left - 1., y, 1., h]); }
            let ink = settings.role(if on { "on_primary" } else if hot { "on_hover" } else { "on_surface" });
            self.label([left + pad, y, rect[2] - 2. * pad, h], glyph, label, ink);
            self.hits.push(bar::hit(rect, action.clone()));
            left += rect[2] + 1.;
        }
    }

    /// A glyph and text, centred.
    fn label(&self, [x, y, w, h]: Rect, glyph: &str, text: &str, ink: u32) {
        let line = self.c.line(self.font(FONT_BODY, 400), text, None);
        let icon = if glyph.is_empty() { 0. } else { FONT_BODY + SPACE_XS };
        let left = x + (w - icon - line.w) / 2.;
        if icon > 0. { self.c.glyph(style::glyph(glyph), FONT_BODY, left + FONT_BODY / 2., y + h / 2., ink); }
        self.c.write(&line, left + icon, y + (h - line.h) / 2., ink);
    }

    /// The width of a button of the usual height.
    pub fn wide(&self, glyph: &str, text: &str) -> f64 {
        self.c.line(self.font(FONT_BODY, 400), text, None).w + if glyph.is_empty() { 0. } else { FONT_BODY + SPACE_XS } + 2. * SPACE_MD
    }

    pub fn wide_button(&mut self, rect: Rect, glyph: &str, text: &str, variant: Variant, action: impl Into<Option<Action>>) {
        let action = action.into();
        let (fill, ink) = self.colors(variant, action.is_some() && self.over(rect), false);
        // Without an action it is disabled.
        let (fill, ink) = if action.is_some() { (fill, ink) } else { (style::alpha(fill, 0.55), style::alpha(ink, 0.55)) };
        let round = [self.settings.radius(6.); 4];
        self.c.fill(rect, round, fill);
        if self.settings.shell.button_borders { self.c.border(rect, round, 1., self.settings.role("outline")); }
        self.label(rect, glyph, text, ink);
        if let Some(action) = action { self.hits.push(bar::hit(rect, action)); }
    }

    /// A choice that opens a list, showing the current one.
    pub fn select(&mut self, rect: Rect, text: &str, (size, pad): (f64, f64), opacity: f64, action: Action) {
        let (settings, [x, y, w, h]) = (self.settings, rect);
        let hot = self.over(rect);
        self.c.fill(rect, [settings.radius(6.); 4], if hot { settings.role("hover") } else { style::alpha(settings.role("surface_variant"), opacity) });
        let ink = settings.role(if hot { "on_hover" } else { "on_surface" });
        self.c.glyph(style::glyph("chevron-down"), size, x + w - pad - size / 2., y + h / 2., ink);
        let empty = text == super::preferences::catalog::tr("ui.controls.select.placeholder");
        self.text(text, (size, 400), x + pad, y + h / 2., w - 2. * pad - size - SPACE_XS, if empty && !hot { style::alpha(settings.role("on_surface_variant"), 0.68) } else { ink });
        self.hits.push(bar::hit(rect, action));
    }

    /// A separator that fades out at both ends.
    pub fn rule(&self, rect: Rect) {
        let ink = self.settings.role("outline");
        self.c.gradient(rect, [0.; 4], rect[3] > rect[2], &[(0., style::alpha(ink, 0.)), (0.5, ink), (1., style::alpha(ink, 0.))]);
    }

    /// A slider on `middle`. `None` means it cannot be moved. `size` is the track and thumb height.
    pub fn slider(&mut self, [x, middle, w]: [f64; 3], (track, thumb): (f64, f64), value: Option<f64>, action: Action) {
        let (settings, left, room) = (self.settings, x + 2., w - 4.);
        let bar = |w: f64| [left, middle - track / 2., w, track];
        let round = [settings.radius(track / 2.).max(track / 2.); 4];
        let Some(value) = value else { return self.c.fill(bar(room), round, style::alpha(settings.role("outline"), 0.5)) };
        let value = value.clamp(0., 1.);
        self.c.fill(bar(room), round, settings.role("outline"));
        self.c.fill(bar(room * value), round, settings.role("primary"));
        let at = [(left + room * value - thumb / 2.).clamp(left, (left + room - thumb).max(left)), middle - thumb / 2., thumb, thumb];
        self.c.fill(at, [thumb / 2.; 4], settings.role("on_primary"));
        self.c.border(at, [thumb / 2.; 4], 1., settings.role("outline"));
        self.hits.push(bar::hit([left, middle - 16., room, 32.], action));
    }

    /// An on/off switch ending at `right`. Returns its width.
    pub fn toggle(&mut self, right: f64, middle: f64, small: bool, on: bool, action: Option<Action>) -> f64 {
        let settings = self.settings;
        let (thumb, inset, travel) = if small { (14., 3., 12.) } else { (18., 3., 16.) };
        let (w, h) = (2. * inset + thumb + travel, 2. * inset + thumb);
        let rect = [right - w, middle - h / 2., w, h];
        let dim = if action.is_some() { 1. } else { 0.55 };
        self.c.fill(rect, [h / 2.; 4], style::alpha(settings.role(if on { "primary" } else { "outline" }), dim));
        if action.is_some() && self.over(rect) { self.c.border(rect, [h / 2.; 4], 1., settings.role("hover")); }
        let at = rect[0] + inset + if on { travel } else { 0. };
        self.c.fill([at, middle - thumb / 2., thumb, thumb], [thumb / 2.; 4], style::alpha(settings.role("on_primary"), dim));
        if let Some(action) = action { self.hits.push(bar::hit(rect, action)); }
        w
    }

    /// Draws content taller than `area`, moved up by `offset`. `draw` gets the left edge, top and
    /// width and returns where it ended. Returns how far the content can scroll.
    pub fn scroll(&mut self, area: Rect, offset: f64, overflows: bool, draw: impl FnOnce(&mut View, f64, f64, f64) -> f64) -> f64 {
        let [x, y, w, h] = area;
        let pointer = self.pointer.filter(|_| self.over(area));
        let mut hits = vec![];
        let mut end = y;
        self.c.clip(area, [0.; 4], || {
            let mut inside = View { c: self.c, settings: self.settings, pointer, hits: &mut hits };
            end = draw(&mut inside, x, y - offset, if overflows { w - 6. - SPACE_SM } else { w });
        });
        for mut hit in hits {
            let [_, top, _, height] = hit.rect();
            let (from, to) = (top.max(y), (top + height).min(y + h));
            (hit.y, hit.h) = (from.ceil() as i32, (to.floor() - from.ceil()) as i32);
            if hit.h > 0 { self.hits.push(hit); }
        }
        let length = end - (y - offset);
        self.scrollbar([x + w - 6., y, 6., h], length, offset);
        (length - h).max(0.)
    }

    /// A focused text field.
    pub fn field(&self, rect: Rect, text: &str, placeholder: &str, opacity: f64, cursor: bool) {
        let (settings, [x, y, w, h]) = (self.settings, rect);
        let round = [settings.radius(6.); 4];
        self.c.fill(rect, round, style::alpha(settings.role("surface"), opacity));
        self.c.border(rect, round, 2., settings.role("secondary"));
        let (left, room, middle) = (x + SPACE_MD + 3., w - 2. * SPACE_MD - 3., y + h / 2.);
        let mut end = left;
        if text.is_empty() {
            self.text(placeholder, (FONT_BODY, 400), left, middle, room, style::alpha(settings.role("on_surface_variant"), 0.68));
        } else {
            let line = self.c.line(self.font(FONT_BODY, 400), text, None);
            // Long text shows its end, where typing happens.
            let from = left + (room - 2. - line.w).min(0.);
            self.c.clip([left, y, room, h], [0.; 4], || self.c.write(&line, from, middle - line.h / 2., settings.role("on_surface")));
            end = from + line.w;
        }
        if cursor { self.c.fill([end, middle - 9., 1.25, 18.], [0.; 4], settings.role("primary")); }
    }

    /// The scroll position of `length` px of content in a strip `[x, y, w, h]`.
    pub fn scrollbar(&self, [x, y, w, h]: Rect, length: f64, offset: f64) {
        if length <= h { return; }
        let thumb = (h * h / length).max(32.).min(h);
        let top = y + (h - thumb) * (offset / (length - h)).clamp(0., 1.);
        self.c.fill([x, y, w, h], [w / 2.; 4], style::alpha(self.settings.role("outline"), 0.5));
        self.c.fill([x, top, w, thumb], [w / 2.; 4], style::alpha(self.settings.role("on_surface_variant"), 0.5));
    }
}
