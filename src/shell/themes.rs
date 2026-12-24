//! The Themes panel: saved themes, and the wallpapers of the one in use.
use super::{*, draw::Rect, style::{FONT_BODY, FONT_CAPTION, FONT_TITLE, SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XS}, ui::Action, view::{Variant, View}};
use std::{cell::Cell, path::{Path, PathBuf}};

pub const SIZE: (f64, f64) = (920., 412.);
const CARD: f64 = 260.;
const PICTURE: f64 = 146.;
const BUTTON: f64 = 38.;
const INSET: f64 = center::PAD + SPACE_LG;
const HINT: &str = "←/→ choose   Enter apply   Right-click edit   Tab switch view   Esc close";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act { View(bool), Pick(usize), Random, Edit }

#[derive(Default)]
pub struct Panel {
    /// Shows the wallpapers of the applied theme.
    pub wallpapers: bool,
    chosen: usize,
    offset: Cell<f64>,
    limit: Cell<f64>,
    /// What was chosen when the cards were last drawn.
    seen: Cell<Option<usize>>,
}

/// The surface colour and accents of a palette.
pub fn swatches(settings: &Settings, palette: &str) -> Option<[u32; 5]> {
    let data = settings::palette(palette).ok()?;
    Some(["mSurface", "mPrimary", "mSecondary", "mTertiary", "mError"].map(|key| settings::color(&data, settings.light, key, 0xff808080)))
}

impl Panel {
    fn count(&self, settings: &Settings) -> usize {
        if self.wallpapers { settings.themes.current().map_or(0, |p| p.wallpapers.len()) } else { settings.themes.presets.len() + 1 }
    }

    pub fn draw(&self, v: &mut View, [x, y, w, h]: Rect, pictures: &pictures::Pictures, opacity: f64) {
        let settings = v.settings;
        let (left, right, mut top) = (x + INSET, x + w - INSET, y + INSET);
        let middle = top + BUTTON / 2.;
        v.c.glyph(style::glyph("palette"), FONT_TITLE, left + FONT_TITLE / 2., middle, settings.role("primary"));
        v.text("Themes", (FONT_TITLE, 700), left + FONT_TITLE + SPACE_SM, middle, 200., settings.role("on_surface"));
        let mut edge = right;
        let act = |a| Action::Theme(a);
        let tint = style::alpha(settings.role("surface_variant"), opacity);
        let views = [("palette", "Themes", act(Act::View(false))), ("photo", "Wallpapers", act(Act::View(true)))];
        edge -= v.strip_width(&views, SPACE_MD);
        v.strip([edge, top, right - edge, BUTTON], &views, Some(usize::from(self.wallpapers)), tint, SPACE_MD);
        if self.wallpapers {
            for (glyph, label, action) in [("folder", "Browse folder", Action::Open("wallpapers")), ("arrows-shuffle", "Random", act(Act::Random))] {
                let wide = v.wide(glyph, label);
                edge -= wide + SPACE_SM;
                v.wide_button([edge, top, wide, BUTTON], glyph, label, Variant::Outline, action);
            }
        }
        let hint = v.c.line(v.font(FONT_CAPTION, 400), HINT, Some(right - left));
        let bottom = y + h - INSET - hint.h;
        v.c.write(&hint, left + (right - left - hint.w) / 2., bottom, settings.role("on_surface_variant"));

        top += BUTTON + SPACE_MD;
        let (from, room) = (left + SPACE_XS, right - left - 2. * SPACE_XS);
        let count = self.count(settings);
        if count == 0 {
            self.limit.set(0.);
            let text = if settings.themes.current().is_some() { "The applied theme has no wallpapers." } else { "No theme applied yet." };
            let line = v.c.line(v.font(FONT_BODY, 400), text, Some(room));
            return v.c.write(&line, from, top + SPACE_SM, settings.role("on_surface_variant"));
        }
        let limit = (count as f64 * (CARD + SPACE_MD) - SPACE_MD - room).max(0.);
        self.limit.set(limit);
        if self.seen.replace(Some(self.chosen)) != Some(self.chosen) {
            let at = self.chosen as f64 * (CARD + SPACE_MD);
            self.offset.set(self.offset.get().min(at).max(at + CARD - room));
        }
        let offset = self.offset.get().clamp(0., limit);
        self.offset.set(offset);
        let clip = [left, top, right - left, bottom - SPACE_MD - top];
        let mut hits = vec![];
        let pointer = v.pointer.filter(|&(px, py)| draw::inside(clip, px, py));
        v.c.clip(clip, [0.; 4], || {
            let mut inside = View { c: v.c, settings, pointer, hits: &mut hits };
            for i in 0..count {
                let at = from + i as f64 * (CARD + SPACE_MD) - offset;
                if at + CARD >= left && at <= right { self.card(&mut inside, i, [at, top + SPACE_SM], pictures, opacity); }
            }
        });
        for mut hit in hits {
            let (a, b) = (f64::from(hit.x).max(left).ceil() as i32, f64::from(hit.x + hit.w).min(right).floor() as i32);
            (hit.x, hit.w) = (a, b - a);
            if hit.w > 0 { v.hits.push(hit); }
        }
        if limit > 0. {
            let (track, at) = (room, bottom - SPACE_MD - 6. - SPACE_SM);
            let thumb = (track * room / (room + limit)).max(32.);
            v.c.fill([from, at, track, 6.], [3.; 4], style::alpha(settings.role("outline"), 0.5));
            v.c.fill([from + (track - thumb) * offset / limit, at, thumb, 6.], [3.; 4], style::alpha(settings.role("on_surface_variant"), 0.5));
        }
    }

    fn card(&self, v: &mut View, i: usize, [x, y]: [f64; 2], pictures: &pictures::Pictures, opacity: f64) {
        let (c, settings) = (v.c, v.settings);
        let themes = &settings.themes;
        let preset = if self.wallpapers { None } else { themes.presets.get(i) };
        let wallpaper = themes.current().filter(|_| self.wallpapers);
        let title = c.room(v.font(if self.wallpapers { FONT_CAPTION } else { FONT_BODY }, if preset.is_some() { 700 } else { 400 }));
        let disc = 11.;
        let strip = disc + 8.;
        let height = 3. * SPACE_SM + PICTURE + title + if preset.is_some() { SPACE_XS + strip } else { 0. };
        let card = [x, y, CARD, height];
        let current = match (preset, wallpaper) { (Some(p), _) => p.id == themes.applied, (_, Some(p)) => p.index == i, _ => false };
        let fill = if i == self.chosen || v.over(card) { settings.role("hover") } else if current { style::alpha(settings.role("surface"), opacity) } else { 0 };
        c.fill(card, [settings.radius(9.); 4], fill);
        if current && settings.shell.button_borders { c.border(card, [settings.radius(9.); 4], 1., settings.role("outline")); }
        let picture = match (preset, wallpaper) {
            (Some(p), _) => p.picture(),
            (_, Some(p)) => p.wallpapers.get(i).map(PathBuf::as_path),
            _ => None,
        };
        if let Some(path) = picture { pictures.draw(c, path, [x + SPACE_SM, y + SPACE_SM, CARD - 2. * SPACE_SM, PICTURE], [6.; 4]); }
        let (left, room, text) = (x + SPACE_SM, CARD - 2. * SPACE_SM, y + 2. * SPACE_SM + PICTURE);
        let (ink, soft) = (settings.role("on_surface"), settings.role("on_surface_variant"));
        v.hits.push(bar::hit(card, Action::Theme(Act::Pick(i))));
        if let Some(p) = preset {
            let line = c.line(v.font(FONT_BODY, 700), p.name(), Some(room));
            c.write(&line, left, text + (title - line.h) / 2., ink);
            let below = text + title + SPACE_XS;
            if let Some([surface, colors @ ..]) = swatches(settings, &p.palette) {
                let bar = [left, below, room, strip];
                c.fill(bar, [strip / 2.; 4], surface);
                c.border(bar, [strip / 2.; 4], 1., settings.role("outline"));
                for (n, color) in colors.into_iter().enumerate() {
                    c.fill([left + 4. + n as f64 * (disc + 4.), below + 4., disc, disc], [disc / 2.; 4], color);
                }
            } else {
                c.write(&c.line(v.font(FONT_CAPTION, 400), "Colours from the wallpaper", Some(room)), left, below, soft);
            }
            v.wide_button([x, y + height + SPACE_XS, CARD, BUTTON], "pencil", "Edit", Variant::Ghost, Action::Theme(Act::Edit));
        } else if let Some(path) = picture {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            c.write(&c.line(v.font(FONT_CAPTION, 400), &name, Some(room)), left, text, ink);
        } else {
            let line = c.line(v.font(FONT_BODY, 400), "New theme", Some(room));
            let start = left + (room - line.w - FONT_BODY - SPACE_XS) / 2.;
            c.glyph(style::glyph("plus"), FONT_BODY, start + FONT_BODY / 2., text + title / 2., settings.role("primary"));
            c.write(&line, start + FONT_BODY + SPACE_XS, text + (title - line.h) / 2., ink);
        }
    }
}

impl appearance::Preset {
    pub fn name(&self) -> &str { if self.title.is_empty() { &self.id } else { &self.title } }
    fn picture(&self) -> Option<&Path> { self.screenshot.as_deref().or_else(|| self.wallpapers.get(self.index).map(PathBuf::as_path)) }
}

impl Shell {
    pub fn themes_open(&mut self, wallpapers: bool) { self.gallery = Panel { wallpapers, ..Default::default() }; }

    /// Saves and applies a change of theme or wallpaper.
    pub fn apply_look(&mut self, cmd: &str) {
        if !cmd.starts_with("color-scheme-") { self.rotated = None; }
        match self.settings.persist_action(cmd) {
            Ok(_) => {
                let reply = self.message("config-reload");
                if reply.starts_with("error:") { self.notify("Appearance".into(), reply); }
            }
            Err(err) => self.notify("Appearance".into(), err.to_string()),
        }
    }

    pub fn theme_act(&mut self, act: Act) {
        match act {
            Act::View(wallpapers) => self.themes_open(wallpapers),
            // shortcut: there is no theme editor, add one with the Settings window's colour pickers
            Act::Edit => return self.open_preferences("appearance"),
            Act::Random => return self.apply_look("theme-wallpaper-random"),
            Act::Pick(i) => {
                self.gallery.chosen = i;
                if self.gallery.wallpapers { return self.apply_look(&format!("theme-wallpaper-show {i}")); }
                let Some(id) = self.settings.themes.presets.get(i).map(|p| p.id.clone()) else { return self.theme_act(Act::Edit) };
                return self.apply_look(&format!("theme-apply {id}"));
            }
        }
        self.redraw();
    }

    pub fn themes_scroll(&mut self, pixels: f64) {
        self.gallery.offset.set((self.gallery.offset.get() + pixels).clamp(0., self.gallery.limit.get()));
        self.redraw();
    }

    pub fn themes_key(&mut self, key: xkb::Keysym) {
        let last = self.gallery.count(&self.settings).saturating_sub(1);
        match key {
            xkb::Keysym::Escape => return self.close(),
            xkb::Keysym::Left => self.gallery.chosen = self.gallery.chosen.saturating_sub(1),
            xkb::Keysym::Right => self.gallery.chosen = (self.gallery.chosen + 1).min(last),
            xkb::Keysym::Tab => return self.theme_act(Act::View(!self.gallery.wallpapers)),
            xkb::Keysym::Return | xkb::Keysym::KP_Enter if self.gallery.count(&self.settings) > 0 => return self.theme_act(Act::Pick(self.gallery.chosen)),
            _ => return,
        }
        self.redraw();
    }
}

#[test]
fn cards_stay_inside_and_the_chosen_one_is_shown() {
    let mut settings = Settings::read("theme.builtin='One'");
    settings.themes = appearance::Themes::read(&json!({"lastAppliedId":"t2","themes":(0..6).map(|i| json!({"id":format!("t{i}"),"title":"","palette":"One","wallpapers":["/a.png","/b.png"]})).collect::<Vec<_>>()}));
    let shown = |panel: &Panel| {
        let (w, h) = (SIZE.0 as i32, SIZE.1 as i32);
        let (mut data, mut hits) = (vec![0; (w * h * 4) as usize], vec![]);
        Canvas::paint(&mut data, w, h, 1, |c| panel.draw(&mut View { c, settings: &settings, pointer: None, hits: &mut hits }, [0., 0., SIZE.0, SIZE.1], &Default::default(), 1.));
        ui::assert_separate(&hits, w, h);
        hits.iter().filter_map(|h| if let Action::Theme(Act::Pick(i)) = h.action { Some(i) } else { None }).collect::<Vec<_>>()
    };
    assert_eq!(shown(&Panel::default()), [0, 1, 2, 3]);
    // The last card makes a new theme.
    assert_eq!(shown(&Panel { chosen: 6, ..Default::default() }).last(), Some(&6));
    assert_eq!(shown(&Panel { wallpapers: true, ..Default::default() }), [0, 1]);
}
