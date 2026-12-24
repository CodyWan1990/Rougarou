//! The Themes panel: saved themes, the palettes to choose from and the pictures of the theme in use,
//! each drawn as a small desktop, and a way to keep the look there is now.
use super::{*, appearance::Themes, draw::Rect, style::*, ui::Action, view::{Variant, View}};
use std::{cell::{Cell, RefCell}, path::{Path, PathBuf}};

pub const SIZE: (f64, f64) = (980., 600.);
const SIDE: f64 = 360.;
const LEAST: f64 = 164.;
const NAME: f64 = 34.;
const TOOL: f64 = 24.;
const BUTTON: f64 = 38.;
const LONGEST: usize = 40;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tab { #[default] Themes, Colours, Pictures }

#[derive(Clone, Debug, PartialEq)]
pub enum Act { Show(Tab), Pick(usize), Random, Name(Option<String>), Submit, Cancel, Remove(String) }

/// Surface, its variant, text, and the four accents of a palette.
type Look = [u32; 7];

#[derive(Default)]
pub struct Panel {
    tab: Tab,
    chosen: Option<usize>,
    offset: Cell<f64>,
    limit: Cell<f64>,
    columns: Cell<usize>,
    /// Brings the chosen card into view when it is drawn next.
    follow: Cell<bool>,
    /// A name is being typed: for the look there is now, or for a saved theme.
    naming: Option<Option<String>>,
    /// The theme that goes when its button is clicked once more.
    armed: Option<String>,
    monitor: Option<String>,
    /// The palettes by name, for the light or the dark mode.
    palettes: RefCell<(bool, Vec<(String, Look)>)>,
}

fn look(palette: &Value, light: bool) -> Look {
    ["mSurface", "mSurfaceVariant", "mOnSurface", "mPrimary", "mSecondary", "mTertiary", "mError"].map(|key| settings::color(palette, light, key, 0xff808080))
}

/// The surface colour and accents of a palette.
pub fn swatches(settings: &Settings, palette: &str) -> Option<[u32; 5]> {
    let [surface, _, _, a, b, c, d] = look(&settings::palette(palette).ok()?, settings.light);
    Some([surface, a, b, c, d])
}

/// What one card stands for.
struct Card<'a> { name: String, look: Option<Look>, picture: Option<&'a Path>, current: bool, id: Option<&'a str> }

impl Panel {
    pub fn naming(&self) -> bool { self.naming.is_some() }

    fn load(&self, settings: &Settings) {
        let mut all = self.palettes.borrow_mut();
        if all.0 == settings.light && !all.1.is_empty() { return; }
        let names = settings.browse("themes").into_iter().filter_map(|c| c.command.strip_prefix("color-scheme-set builtin ").map(str::to_owned));
        *all = (settings.light, names.filter_map(|name| { let colors = look(&settings::palette(&name).ok()?, settings.light); Some((name, colors)) }).collect());
    }

    fn look(&self, palette: &str) -> Option<Look> { self.palettes.borrow().1.iter().find(|p| p.0 == palette).map(|p| p.1) }

    fn count(&self, settings: &Settings) -> usize {
        match self.tab {
            Tab::Themes => settings.themes.presets.len(),
            Tab::Colours => { self.load(settings); self.palettes.borrow().1.len() }
            Tab::Pictures => settings.themes.current().map_or(0, |p| p.wallpapers.len()),
        }
    }

    fn card<'a>(&self, settings: &'a Settings, wall: &'a Path, i: usize) -> Option<Card<'a>> {
        match self.tab {
            Tab::Themes => {
                let p = settings.themes.presets.get(i)?;
                Some(Card { name: p.name().into(), look: self.look(&p.palette), picture: p.picture().or(Some(wall)), current: p.id == settings.themes.applied, id: Some(&p.id) })
            }
            Tab::Colours => {
                let (name, look) = self.palettes.borrow().1.get(i)?.clone();
                Some(Card { current: name == settings.palette_name, name, look: Some(look), picture: Some(wall), id: None })
            }
            Tab::Pictures => {
                let p = settings.themes.current()?;
                let path = p.wallpapers.get(i)?;
                Some(Card { name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(), look: self.look(&settings.palette_name), picture: Some(path), current: path == wall, id: None })
            }
        }
    }

    /// Whether the look on screen is the applied theme as it was saved.
    fn saved<'a>(&self, settings: &'a Settings, wall: &Path) -> Option<&'a appearance::Preset> {
        settings.themes.current().filter(|p| p.palette == settings.palette_name && p.wallpapers.get(p.index).is_none_or(|w| w == wall))
    }

    pub fn draw(&self, v: &mut View, [x, y, w, h]: Rect, query: &str, cursor: bool, pictures: &pictures::Pictures, opacity: f64) {
        self.load(v.settings);
        let settings = v.settings;
        let role = |name: &str| settings.role(name);
        let act = |a| Action::Theme(a);
        let wall = wallpapers::on_screen(settings, self.monitor.as_ref());
        let pad = SPACE_LG;
        let (left, right, mut top) = (x + pad, x + w - pad, y + pad);
        let small = center::BUTTON;
        let middle = top + small / 2.;
        v.badge([left, top, small], "palette", role("primary"), true);
        let from = left + small + SPACE_MD;
        let used = v.text("Themes", (FONT_TITLE, 700), from, middle, 200., role("on_surface"));
        let state = match self.saved(settings, &wall) { Some(p) => format!("{} is on", p.name()), None => "What you see now isn't saved yet".into() };
        v.text(&state, (FONT_CAPTION, 400), from + used + SPACE_MD, middle, right - from - used - SPACE_MD - small, role("on_surface_variant"));
        if settings.shell.show_close_buttons { v.button([right - small, top, small, small], "close", "", Variant::Default, Action::Close); }
        top += small + SPACE_MD;

        // The cards on the right.
        let grid = left + SIDE + SPACE_LG;
        let tabs = [("palette", "Themes", act(Act::Show(Tab::Themes))), ("brush", "Colors", act(Act::Show(Tab::Colours))), ("photo", "Pictures", act(Act::Show(Tab::Pictures)))];
        v.tabs([grid, top, right - grid, small], &tabs, Some(self.tab as usize), false, false);
        match self.tab {
            Tab::Themes => (),
            Tab::Colours => {
                let modes = wallpapers::modes();
                let wide = modes.len() as f64 * (small + SPACE_XS) - SPACE_XS;
                v.tabs([right - wide, top, wide, small], &modes, Some(wallpapers::mode(settings)), true, true);
            }
            Tab::Pictures => {
                let mut end = right;
                for (glyph, action) in [("folder", Action::Open("wallpapers")), ("arrows-shuffle", act(Act::Random))] {
                    v.button([end - small, top, small, small], glyph, "", Variant::Default, action);
                    end -= small + SPACE_XS;
                }
            }
        }
        let area = [grid, top + small + SPACE_MD, right - grid, y + h - pad - top - small - SPACE_MD];
        let mut over = None;
        let count = self.count(settings);
        if count == 0 {
            self.limit.set(0.);
            v.blank(area, "photo", "No pictures", if settings.themes.current().is_some() { "This theme has none of its own. Pick a wallpaper and save the look again." } else { "Use a theme first, and its pictures show here." });
        } else {
            let room = area[2] - 6. - SPACE_SM;
            let columns = (((room + SPACE_SM) / (LEAST + SPACE_SM)) as usize).max(1);
            self.columns.set(columns);
            let each = (room + SPACE_SM) / columns as f64 - SPACE_SM;
            let tall = (each * 0.56).round() + NAME;
            let total = count.div_ceil(columns) as f64 * (tall + SPACE_SM) - SPACE_SM;
            let limit = (total - area[3]).max(0.);
            self.limit.set(limit);
            if self.follow.replace(false) && let Some(i) = self.chosen {
                let at = (i / columns) as f64 * (tall + SPACE_SM);
                self.offset.set(self.offset.get().min(at).max(at + tall - area[3]));
            }
            let offset = self.offset.get().clamp(0., limit);
            self.offset.set(offset);
            v.scroll(area, offset, limit > 0., |v, left, from, _| {
                for i in 0..count {
                    let rect = [left + (i % columns) as f64 * (each + SPACE_SM), from + (i / columns) as f64 * (tall + SPACE_SM), each, tall];
                    if rect[1] + tall < area[1] || rect[1] > area[1] + area[3] { continue; }
                    let Some(card) = self.card(settings, &wall, i) else { continue };
                    if v.over(rect) { over = Some(i); }
                    self.tile(v, i, &card, rect, pictures);
                }
                from + total
            });
        }

        // What a card would look like, or the desktop as it is.
        let now = Card { name: self.saved(settings, &wall).map_or("Your look now".into(), |p| p.name().into()), look: self.look(&settings.palette_name), picture: Some(&wall), current: self.saved(settings, &wall).is_some(), id: None };
        let shown = if self.naming == Some(None) { None } else { over.or(self.chosen).and_then(|i| self.card(settings, &wall, i)) }.unwrap_or(now);
        let picture = [left, top, SIDE, (SIDE * 0.5625).round()];
        self.scene(v, picture, &shown, pictures);
        v.c.border(picture, [settings.radius(8.); 4], 1., style::alpha(role("primary"), 0.5));
        let mut at = picture[1] + picture[3] + SPACE_MD;
        if let Some(target) = &self.naming {
            let title = if target.is_some() { "Rename this theme" } else { "Save this look" };
            let tall = v.height(FONT_TITLE);
            v.text(title, (FONT_TITLE, 700), left, at + tall / 2., SIDE, role("on_surface"));
            at += tall + SPACE_SM;
            v.field([left, at, SIDE, BUTTON], query, "Name…", opacity, cursor);
            at += BUTTON + SPACE_SM;
            let there = settings.themes.presets.iter().find(|p| p.name().to_lowercase() == query.trim().to_lowercase() && target.as_ref() != Some(&p.id));
            let (label, note) = match (target, there) {
                (None, Some(p)) => ("Replace", format!("Updates {} with these colors and adds this picture to it.", p.name())),
                (None, _) => ("Save", format!("Keeps {} and this picture as one theme.", settings.palette_name)),
                (_, Some(p)) => ("Rename", format!("There is a {} already.", p.name())),
                _ => ("Rename", String::new()),
            };
            let half = (SIDE - SPACE_SM) / 2.;
            let ready = !query.trim().is_empty() && (target.is_none() || there.is_none());
            v.wide_button([left, at, half, BUTTON], "check", label, Variant::Primary, ready.then(|| act(Act::Submit)));
            v.wide_button([left + half + SPACE_SM, at, half, BUTTON], "", "Cancel", Variant::Default, act(Act::Cancel));
            at += BUTTON + SPACE_SM;
            let note = v.c.block(v.font(FONT_CAPTION, 400), &note, SIDE, 3);
            return v.c.write(&note, left, at, role("on_surface_variant"));
        }
        let tall = v.height(FONT_HEADER);
        let badge = if shown.current { FONT_HEADER + SPACE_SM } else { 0. };
        let used = v.text(&shown.name, (FONT_HEADER, 700), left, at + tall / 2., SIDE - badge, role("on_surface"));
        if shown.current { v.c.glyph(style::glyph("circle-check"), FONT_HEADER, left + used + SPACE_SM + FONT_HEADER / 2., at + tall / 2., role("primary")); }
        at += tall + SPACE_SM;
        if let Some(look) = shown.look {
            let each = (SIDE - 6. * SPACE_XS) / 7.;
            for (i, color) in look.into_iter().enumerate() {
                let dot = [left + i as f64 * (each + SPACE_XS), at, each, 22.];
                v.c.fill(dot, [settings.radius(5.); 4], color);
                v.c.border(dot, [settings.radius(5.); 4], 1., style::alpha(role("outline"), 0.7));
            }
            at += 22. + SPACE_MD;
        } else {
            let note = v.c.block(v.font(FONT_CAPTION, 400), "This one takes its colors from its picture, which doesn't work yet. Pick colors and save the look under the same name to fix it.", SIDE, 3);
            v.c.write(&note, left, at, role("error"));
            at += note.h + SPACE_MD;
        }
        let fresh = self.saved(settings, &wall).is_none();
        v.wide_button([left, at, SIDE, BUTTON], "device-floppy", "Save this look", if fresh { Variant::Primary } else { Variant::Default }, act(Act::Name(None)));
        at += BUTTON + SPACE_MD;
        let hint = match self.tab {
            Tab::Themes => "Click a theme to use it. Change the colors or the wallpaper as you like, then save what you see.",
            Tab::Colours => "Click colors to try them with your wallpaper. Save the look when you like it.",
            Tab::Pictures => "The pictures that belong to this theme. Save a look under its name to add one.",
        };
        let hint = v.c.block(v.font(FONT_CAPTION, 400), hint, SIDE, 4);
        v.c.write(&hint, left, at, role("on_surface_variant"));
        let keys = v.c.line(v.font(FONT_MINI, 400), "Arrows choose · Enter uses · Tab switches", Some(SIDE));
        if at + hint.h + SPACE_SM + keys.h < y + h - pad { v.c.write(&keys, left, y + h - pad - keys.h, style::alpha(role("on_surface_variant"), 0.7)); }
    }

    fn tile(&self, v: &mut View, i: usize, card: &Card, rect @ [x, y, w, h]: Rect, pictures: &pictures::Pictures) {
        let settings = v.settings;
        let (chosen, hot) = (self.chosen == Some(i), v.over(rect));
        v.slab(rect, card.current, hot || chosen);
        self.scene(v, [x + 5., y + 5., w - 10., h - NAME - 5.], card, pictures);
        let middle = y + h - NAME / 2.;
        let mut end = x + w - 6.;
        let own = card.id.filter(|id| *id != Themes::DEFAULT && (hot || chosen));
        if let Some(id) = own {
            let armed = self.armed.as_deref() == Some(id);
            for (glyph, variant, action) in [(if armed { "check" } else { "trash" }, if armed { Variant::Destructive } else { Variant::Ghost }, Act::Remove(id.into())), ("pencil", Variant::Ghost, Act::Name(Some(id.into())))] {
                v.tool([end - TOOL, middle - TOOL / 2., TOOL, TOOL], glyph, FONT_BODY, "", variant, Some(Action::Theme(action)));
                end -= TOOL + 2.;
            }
            v.hits.push(bar::hit([x, y, w, h - NAME], Action::Theme(Act::Pick(i))));
            v.hits.push(bar::hit([x, y + h - NAME, end - x, NAME], Action::Theme(Act::Pick(i))));
            if armed { v.text("Delete?", (FONT_CAPTION, 700), x + SPACE_SM, middle, end - x - SPACE_SM, settings.role("error")); return; }
        } else {
            if card.current { v.c.glyph(style::glyph("check"), FONT_BODY, end - 8., middle, settings.role("primary")); end -= 20.; }
            v.hits.push(bar::hit(rect, Action::Theme(Act::Pick(i))));
        }
        v.text(&card.name, (FONT_CAPTION, if card.current { 700 } else { 400 }), x + SPACE_SM, middle, end - x - SPACE_SM - SPACE_XS, settings.role("on_surface"));
    }

    /// A small desktop in the colours of a card, over its picture.
    fn scene(&self, v: &View, rect @ [x, y, w, h]: Rect, card: &Card, pictures: &pictures::Pictures) {
        let (c, settings) = (v.c, v.settings);
        let round = [settings.radius(8.); 4];
        let [surface, variant, ink, a, b, d, e] = card.look.unwrap_or_else(|| ["surface", "surface_variant", "on_surface", "outline", "outline", "outline", "outline"].map(|r| settings.role(r)));
        c.gradient(rect, round, true, &[(0., variant), (1., surface)]);
        if let Some(path) = card.picture { pictures.draw(c, path, rect, round); }
        // Everything is drawn as if the desktop were 320 wide.
        let k = w / 320.;
        let r = |n: f64| [settings.radius(n) * k; 4];
        let block = |[bx, by, bw, bh]: Rect, radius: f64, color: u32| c.fill([x + bx * k, y + by * k, bw * k, bh * k], r(radius), color);
        let (long, tall) = (320., h / k);
        c.clip(rect, round, || {
            block([0., 0., long, 13.], 0., surface);
            block([5., 3.5, 14., 6.], 3., a);
            for i in 0..3 { block([22. + 9. * f64::from(i), 3.5, 6., 6.], 3., variant); }
            block([142., 4.5, 36., 4.], 2., ink);
            for (i, color) in [b, d, a].into_iter().enumerate() { block([288. + 9. * i as f64, 3.5, 6., 6.], 3., color); }
            // A window, a card beside it and the dock.
            let foot = tall - 34.;
            block([26., 30., 158., foot - 30.], 6., surface);
            c.border([x + 26. * k, y + 30. * k, 158. * k, (foot - 30.) * k], r(6.), 1., a);
            block([26., 30., 158., 12.], 6., variant);
            for (i, color) in [e, b, d].into_iter().enumerate() { block([31. + 8. * i as f64, 33.5, 5., 5.], 2.5, color); }
            for (i, (wide, color)) in [(0.5, a), (0.85, ink), (0.7, ink), (0.4, b), (0.62, ink), (0.3, d)].into_iter().enumerate() {
                let at = 51. + 12. * i as f64;
                if at + 8. < foot { block([36., at, 138. * wide, 4.], 2., if color == ink { style::alpha(ink, 0.6) } else { color }); }
            }
            block([200., 30., 96., 50.], 6., surface);
            block([207., 37., 16., 16.], 4., a);
            block([229., 39., 54., 4.], 2., ink);
            block([229., 47., 36., 4.], 2., style::alpha(ink, 0.5));
            block([207., 62., 82., 5.], 2.5, variant);
            block([207., 62., 50., 5.], 2.5, a);
            block([121., tall - 25., 78., 20.], 6., surface);
            for (i, color) in [a, b, d, e].into_iter().enumerate() { block([126. + 18. * i as f64, tall - 21., 13., 13.], 4., color); }
        });
    }
}

impl appearance::Preset {
    pub fn name(&self) -> &str { if self.title.is_empty() { &self.id } else { &self.title } }
    fn picture(&self) -> Option<&Path> { self.wallpapers.get(self.index).map(PathBuf::as_path).or(self.screenshot.as_deref()) }
}

impl Shell {
    pub fn themes_open(&mut self, pictures: bool) {
        let monitor = self.panel_surface().map(|s| s.output.clone()).or_else(|| self.focused()).map(|o| output_name(&self.outputs, &o));
        self.gallery = Panel { tab: if pictures { Tab::Pictures } else { Tab::Themes }, monitor, ..Default::default() };
        self.query.clear();
    }

    /// Saves and applies a change of theme or wallpaper.
    pub fn apply_look(&mut self, cmd: &str) {
        if !cmd.starts_with("color-scheme-") { self.rotated = None; }
        let done = self.settings.persist_action(cmd).map(|_| ());
        self.look_changed(done);
    }

    fn look_changed(&mut self, done: Result<()>) {
        let error = match done {
            Ok(()) => Some(self.message("config-reload")).filter(|reply| reply.starts_with("error:")),
            Err(err) => Some(err.to_string()),
        };
        if let Some(error) = error { self.notify("Appearance".into(), error); }
    }

    pub fn theme_act(&mut self, act: Act) {
        let armed = self.gallery.armed.take();
        match act {
            Act::Show(tab) => {
                let panel = &mut self.gallery;
                (panel.tab, panel.chosen, panel.naming) = (tab, None, None);
                panel.offset.set(0.);
                self.query.clear();
            }
            Act::Random => return self.apply_look("theme-wallpaper-random"),
            Act::Pick(i) => {
                (self.gallery.chosen, self.gallery.naming) = (Some(i), None);
                self.query.clear();
                let command = match self.gallery.tab {
                    Tab::Themes => self.settings.themes.presets.get(i).map(|p| format!("theme-apply {}", p.id)),
                    Tab::Colours => self.gallery.palettes.borrow().1.get(i).map(|p| format!("color-scheme-set builtin {}", p.0)),
                    Tab::Pictures => Some(format!("theme-wallpaper-show {i}")),
                };
                if let Some(command) = command { return self.apply_look(&command); }
            }
            Act::Name(target) => {
                let themes = &self.settings.themes;
                self.query = match &target {
                    Some(id) => themes.presets.iter().find(|p| p.id == *id).map(|p| p.name().to_owned()).unwrap_or_default(),
                    // A theme that was changed is most likely the one to update.
                    None => themes.current().filter(|p| p.id != Themes::DEFAULT && self.gallery.saved(&self.settings, &wallpapers::on_screen(&self.settings, self.gallery.monitor.as_ref())).is_none())
                        .map_or_else(|| themes.free(&self.settings.palette_name), |p| p.name().to_owned()),
                };
                self.gallery.naming = Some(target);
            }
            Act::Cancel => { self.gallery.naming = None; self.query.clear(); }
            Act::Submit => {
                let name = self.query.trim().to_owned();
                if name.is_empty() { return; }
                let wall = wallpapers::on_screen(&self.settings, self.gallery.monitor.as_ref());
                let done = match self.gallery.naming.take() {
                    None => return,
                    Some(Some(id)) => Themes::edit(|doc| Themes::rename(doc, &id, &name)),
                    Some(None) => Themes::edit(|doc| Themes::keep(doc, &name, &self.settings.palette_name, &wall)),
                };
                self.query.clear();
                self.gallery.tab = Tab::Themes;
                self.look_changed(done);
                self.gallery.chosen = self.settings.themes.presets.iter().position(|p| p.name() == name);
                self.gallery.follow.set(true);
            }
            Act::Remove(id) => if armed.as_ref() == Some(&id) {
                self.gallery.chosen = None;
                let done = Themes::edit(|doc| Themes::remove(doc, &id));
                return self.look_changed(done);
            } else { self.gallery.armed = Some(id); },
        }
        self.redraw();
    }

    pub fn themes_scroll(&mut self, pixels: f64) {
        self.gallery.offset.set((self.gallery.offset.get() + pixels).clamp(0., self.gallery.limit.get()));
        self.redraw();
    }

    pub fn themes_key(&mut self, key: xkb::Keysym, text: String) {
        use xkb::Keysym as K;
        let enter = matches!(key, K::Return | K::KP_Enter);
        if self.gallery.naming() {
            let taken = self.gallery.naming.as_ref().and_then(Option::as_ref).is_some_and(|id| self.settings.themes.presets.iter().any(|p| p.id != *id && p.name().to_lowercase() == self.query.trim().to_lowercase()));
            match key {
                K::Escape => return self.theme_act(Act::Cancel),
                _ if enter => return if !taken { self.theme_act(Act::Submit) },
                K::BackSpace => { self.query.pop(); }
                _ if !text.is_empty() && !text.chars().any(char::is_control) && self.query.chars().count() < LONGEST => self.query.push_str(&text),
                _ => return,
            }
            return self.redraw();
        }
        let across = self.gallery.columns.get().max(1) as isize;
        let by = match key {
            K::Escape => return self.close(),
            K::Tab => return self.theme_act(Act::Show(match self.gallery.tab { Tab::Themes => Tab::Colours, Tab::Colours => Tab::Pictures, Tab::Pictures => Tab::Themes })),
            K::ISO_Left_Tab => return self.theme_act(Act::Show(match self.gallery.tab { Tab::Themes => Tab::Pictures, Tab::Colours => Tab::Themes, Tab::Pictures => Tab::Colours })),
            _ if enter => return if let Some(i) = self.gallery.chosen { self.theme_act(Act::Pick(i)) },
            K::Left => -1, K::Right => 1, K::Up => -across, K::Down => across,
            _ => return,
        };
        self.gallery.chosen = frame::step(self.gallery.chosen, by, self.gallery.count(&self.settings));
        self.gallery.armed = None;
        self.gallery.follow.set(true);
        self.redraw();
    }
}

#[test]
fn cards_stay_inside_and_the_chosen_one_is_shown() {
    let mut settings = Settings::read("theme.builtin='One'");
    settings.themes = Themes::read(&json!({"lastAppliedId":"t2","themes":(0..30).map(|i| json!({"id":format!("t{i}"),"title":"","palette":"One","wallpapers":["/a.png","/b.png"]})).collect::<Vec<_>>()}));
    let shown = |panel: &Panel, pointer: Option<(f64, f64)>| {
        let (w, h) = (SIZE.0 as i32, SIZE.1 as i32);
        let (mut data, mut hits) = (vec![0; (w * h * 4) as usize], vec![]);
        Canvas::paint(&mut data, w, h, 1, |c| panel.draw(&mut View { c, settings: &settings, pointer, hits: &mut hits }, [0., 0., SIZE.0, SIZE.1], "t3", true, &Default::default(), 1.));
        ui::assert_separate(&hits, w, h);
        hits.into_iter().filter_map(|h| if let Action::Theme(act) = h.action { Some(act) } else { None }).collect::<Vec<_>>()
    };
    let first = shown(&Panel::default(), None);
    assert!(first.contains(&Act::Pick(0)) && first.contains(&Act::Name(None)) && !first.contains(&Act::Pick(29)));
    let last = shown(&Panel { chosen: Some(29), follow: Cell::new(true), ..Default::default() }, None);
    assert!([Act::Pick(29), Act::Remove("t29".into()), Act::Name(Some("t29".into()))].iter().all(|a| last.contains(a)), "the chosen one can be changed");
    assert!(shown(&Panel { tab: Tab::Pictures, ..Default::default() }, Some((500., 200.))).contains(&Act::Pick(1)));
    assert!(shown(&Panel { tab: Tab::Colours, ..Default::default() }, None).contains(&Act::Pick(3)));
    assert!(shown(&Panel { naming: Some(None), ..Default::default() }, None).contains(&Act::Submit), "saving over another one is allowed");
    assert!(!shown(&Panel { naming: Some(Some("t1".into())), ..Default::default() }, None).contains(&Act::Submit), "two of one name are not");
}
