//! The quick switcher for the look: the window switcher's carousel, with a small desktop for each saved look or bar.
use super::*;
use appearance::Colors;
use draw::Rect;
use preferences::{Change, bars};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
};
use style::{FONT_CAPTION, SPACE_LG, SPACE_MD, SPACE_XS};
use switcher::Carousel;
use view::View;

/// How much larger than windows these are shown.
const GROW: f64 = 2.;
/// How wide the desktop of a saved bar is before it shrinks into its card.
const DESK: f64 = 1280.;
const HINT: f64 = 28.;
/// The panels: glyph, name and id.
const TABS: [(&str, &str, &str); 2] = [("palette", "Looks", "looks"), ("crop-3-2", "Bars", "bars")];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Use(usize),
    Tab(&'static str),
    /// To where bars are saved.
    Settings,
}

pub fn is(panel: Option<&str>) -> bool {
    panel.is_some_and(|p| TABS.iter().any(|t| t.2 == p))
}

enum What {
    Look {
        id: String,
        colors: Colors,
        light: bool,
        /// The picture its colours may come from.
        lead: PathBuf,
        shades: Option<themes::Look>,
    },
    Bar {
        /// The settings as they would be with it.
        settings: Box<Settings>,
        changes: Vec<Change>,
    },
}

struct Saved {
    name: String,
    about: String,
    on: bool,
    wall: PathBuf,
    what: What,
    /// The desktop as painted, until something about it changes.
    art: RefCell<Option<draw::Icon>>,
}

#[derive(Default)]
pub struct Panel {
    saved: Vec<Saved>,
    row: Carousel,
    output: String,
    /// Letting go of the modifiers uses the one in front.
    held: bool,
    /// The bar there is now would be lost, and was asked about.
    asked: bool,
}

fn looks(settings: &Settings, output: &str, wall: &Path) -> Vec<Saved> {
    let themes = &settings.themes;
    themes
        .presets
        .iter()
        .map(|preset| {
            let mut about = vec![preset.colors.title()];
            about.extend(preset.mode.as_ref().map(|mode| format!("{mode} mode")));
            about.extend(preset.bar.as_ref().map(|_| "with its bar".into()));
            let light = preset.light(settings);
            let lead = preset
                .leading()
                .map_or_else(|| settings.leading(), Path::to_owned);
            Saved {
                name: preset.name().into(),
                about: about.join("  ·  "),
                on: preset.id == themes.applied && preset.worn(settings),
                wall: preset.picture_on(output).unwrap_or(wall).into(),
                what: What::Look {
                    id: preset.id.clone(),
                    shades: shades(&preset.colors, light, &lead),
                    colors: preset.colors.clone(),
                    light,
                    lead,
                },
                art: Default::default(),
            }
        })
        .collect()
}

/// `None` also while the colours are still being taken from the picture.
fn shades(colors: &Colors, light: bool, lead: &Path) -> Option<themes::Look> {
    Some(themes::look(&colors.palette(Some(lead))?, light))
}

/// The saved bars among the user's settings. Those that cannot be used are left out.
fn bars(user: &toml::Value, now: &Settings, output: &str, wall: &Path) -> Vec<Saved> {
    let all = settings::all(user.clone());
    let current = settings::bar_in(&all, &now.bar_id);
    let id = now.bar_id.trim_start_matches("bar.");
    all.get("bar_presets")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
        .filter_map(|(name, preset)| {
            let changes = bars::changes(preset, id)?;
            let mut values = user.clone();
            for (path, value) in &changes {
                crate::config::editor::put(&mut values, path, value.clone()).ok()?;
            }
            let mut settings = Settings::from_values(&values)
                .inspect_err(|err| tracing::warn!(%err, name, "this saved bar can't be used"))
                .ok()?;
            (settings.palette, settings.light) = (now.palette.clone(), now.light);
            let bar = settings.bars.get(output);
            let count: usize = bar.lanes().iter().map(|lane| lane.len()).sum();
            Some(Saved {
                name: name.clone(),
                about: format!(
                    "{:?}  ·  {count} widget{}",
                    bar.position,
                    if count == 1 { "" } else { "s" }
                ),
                on: bars::worn(preset, current.as_ref()),
                wall: wall.into(),
                what: What::Bar {
                    settings: Box::new(settings),
                    changes,
                },
                art: Default::default(),
            })
        })
        .collect()
}

/// Where on a screen a bar goes, with a body that does not depend on the canvas.
fn settle(place: &bar::Place, room: (f64, f64)) -> ((f64, f64), bar::Place) {
    let [top, right, bottom, left] = place.margin.map(f64::from);
    let along = |size: u32, room: f64, margins: f64| match size {
        0 => room - margins,
        size => size.into(),
    };
    let (w, h) = (
        along(place.size.0, room.0, left + right),
        along(place.size.1, room.1, top + bottom),
    );
    let x = if place.anchor.contains(Anchor::LEFT) {
        left
    } else {
        room.0 - w - right
    };
    let y = if place.anchor.contains(Anchor::TOP) {
        top
    } else {
        room.1 - h - bottom
    };
    let body = place.body(w, h);
    ((x, y), bar::Place { body, ..*place })
}

impl Panel {
    pub fn moving(&self) -> bool {
        self.row.moving()
    }

    /// Paints the desktops anew, as a picture or colours have arrived.
    pub fn repaint(&mut self) {
        for saved in &mut self.saved {
            saved.art.take();
        }
    }

    fn go(&mut self, by: isize) {
        self.asked = false;
        self.row.go(by, self.saved.len());
    }

    /// `live` has what the widgets of a bar show right now.
    pub fn draw(
        &self,
        v: &mut View,
        panel: &str,
        room: (f64, f64),
        opened: f64,
        pictures: &pictures::Pictures,
        live: &bar::Bar,
    ) {
        let (c, settings) = (v.c, v.settings);
        let role = |name| settings.role(name);
        let at = switcher::layout(
            &switcher::Config::default(),
            room,
            self.saved.len(),
            self.row.chosen,
            GROW,
            // A fourth card would have nothing across from it.
            if self.saved.len() == 4 {
                3
            } else {
                switcher::SHOWN
            },
        );
        c.fill(
            [0., 0., room.0, room.1],
            [0.; 4],
            style::alpha(role("shadow"), 0.5 * opened),
        );
        let keys: Vec<_> = (0..self.saved.len() as u64).collect();
        let cards = self.row.cards(&at, settings, room.0, &keys);
        let hovered = cards
            .iter()
            .rev()
            .find(|card| v.over(card.1.1))
            .map(|card| card.0.index);
        // All are painted once, as large as the one in front, and only shrunk from then on.
        let full = at.cards.iter().find(|card| card.slot == 0);
        c.transition(opened, || {
            c.scaled(room.0 / 2., room.1 / 2., 0.95 + 0.05 * opened, || {
                self.tabs(v, panel, at.count.1, room.0);
                let Some(full) = full else {
                    return self.empty(v, at.strip);
                };
                for (card, (_, rect, seen)) in &cards {
                    let saved = &self.saved[card.index];
                    let accent = match &saved.what {
                        What::Look {
                            shades: Some(look), ..
                        } => look[3],
                        _ => role("primary"),
                    };
                    switcher::fade(c, *rect, *seen, || {
                        let hot = hovered == Some(card.index);
                        let (view, round) = switcher::frame(v, card, *rect, hot, accent);
                        let size = [full.rect[2], full.rect[3]].map(|n| n - 2. * SPACE_XS);
                        let mut art = saved.art.borrow_mut();
                        if art.is_none() {
                            *art = paint(v, size, |v, rect| saved.draw(v, rect, pictures, live));
                        }
                        if let Some(art) = &*art {
                            c.clip(view, [round; 4], || c.glide(art, view));
                        }
                        switcher::recede(v, card.slot, view, round);
                    });
                }
                self.about(v, full.rect);
                self.hint(v, panel, at.strip, room);
            })
        });
        v.hits.extend(
            cards
                .iter()
                .rev()
                .map(|card| bar::hit(card.1.1, ui::Action::Picker(Act::Use(card.0.index)))),
        );
    }

    fn tabs(&self, v: &mut View, panel: &str, y: f64, room: f64) {
        let items = TABS.map(|(glyph, name, id)| (glyph, name, ui::Action::Picker(Act::Tab(id))));
        let wide = v.tabs_width(&items);
        let rect = [((room - wide) / 2.).round(), y, wide, switcher::COUNT.1];
        let round = [v.settings.radius(8.); 4];
        v.c.fill(rect, round, v.settings.role("surface"));
        v.c.border(
            rect,
            round,
            1.,
            style::alpha(v.settings.role("outline"), 0.5),
        );
        let chosen = TABS.iter().position(|t| t.2 == panel);
        v.tabs(rect, &items, chosen, false, false);
    }

    /// Only bars can be missing: one look always comes along.
    fn empty(&self, v: &mut View, strip: Rect) {
        let rect = [strip[0] + strip[2] / 2. - 200., strip[1], 400., 200.];
        v.card(rect, 1.);
        v.blank(
            rect,
            "crop-3-2",
            "No saved bars yet",
            "Save the bar you have now in Settings, Bar, Presets. Click here to go there.",
        );
        v.hits
            .push(bar::hit(rect, ui::Action::Picker(Act::Settings)));
    }

    /// What the one in front is, in its own colours.
    fn about(&self, v: &View, rect: Rect) {
        let saved = &self.saved[self.row.chosen];
        let role = |name| v.settings.role(name);
        let used = format!("In use  ·  {}", saved.about);
        let (about, colors) = match &saved.what {
            _ if self.asked => (
                "The bar you have now isn't saved. Use this one anyway?",
                [role("error"), role("on_error"), role("on_error")],
            ),
            What::Look {
                shades: Some([surface, _, ink, ..]),
                ..
            } => (
                saved.about.as_str(),
                [*surface, *ink, style::alpha(*ink, 0.75)],
            ),
            _ => (
                saved.about.as_str(),
                [
                    role("surface"),
                    role("on_surface"),
                    role("on_surface_variant"),
                ],
            ),
        };
        let about = if saved.on { &used } else { about };
        let below = [rect[0], rect[1] + rect[3], rect[2], 0.];
        switcher::fade(v.c, below, self.row.part(v.settings), || {
            switcher::caption(v, rect, [&saved.name, about], colors)
        });
    }

    fn hint(&self, v: &View, panel: &str, strip: Rect, room: (f64, f64)) {
        let y = strip[1] + strip[3] + SPACE_MD;
        if y + HINT > room.1 {
            return;
        }
        let other = if panel == "looks" { "Bars" } else { "Looks" };
        let text = format!(
            "{} / {}     ← →  Browse     Enter  Use     Tab  {other}     Esc  Close",
            self.row.chosen + 1,
            self.saved.len()
        );
        let line = v.c.line(
            v.font(FONT_CAPTION, 500),
            &text,
            Some(room.0 - 2. * SPACE_LG),
        );
        let wide = line.w + 2. * SPACE_MD;
        let rect = [((room.0 - wide) / 2.).round(), y, wide, HINT];
        let round = [v.settings.radius(8.); 4];
        v.c.fill(rect, round, v.settings.role("surface"));
        v.c.write(
            &line,
            rect[0] + SPACE_MD,
            y + (HINT - line.h) / 2.,
            v.settings.role("on_surface_variant"),
        );
    }
}

impl Saved {
    fn draw(&self, v: &View, rect: Rect, pictures: &pictures::Pictures, live: &bar::Bar) {
        match &self.what {
            What::Look { shades, .. } => themes::scene(v, rect, *shades, &[&self.wall], pictures),
            What::Bar { settings, .. } => desk(v, rect, settings, &self.wall, None, pictures, live),
        }
    }
}

/// A picture, this large, of what `draw` draws.
pub fn paint(v: &View, [w, h]: [f64; 2], draw: impl FnOnce(&View, Rect)) -> Option<draw::Icon> {
    let (pw, ph) = ((w * v.c.scale).ceil() as i32, (h * v.c.scale).ceil() as i32);
    let mut data = vec![0; pw as usize * ph as usize * 4];
    Canvas::paint(&mut data, pw, ph, v.c.scale, |c| {
        let v = View {
            c,
            settings: v.settings,
            pointer: None,
            hits: &mut vec![],
        };
        draw(&v, [0., 0., w, h])
    });
    let pixels = data.as_chunks::<4>().0;
    draw::Icon::from_image(&wallpaper::Image {
        w: pw,
        h: ph,
        pixels: pixels.iter().map(|p| u32::from_ne_bytes(*p)).collect(),
    })
}

/// A small desktop with the bar of these settings, and with `style` the windows of it.
pub fn desk(
    v: &View,
    [x, y, w, h]: Rect,
    settings: &Settings,
    wall: &Path,
    style: Option<&toml::Table>,
    pictures: &pictures::Pictures,
    live: &bar::Bar,
) {
    let c = v.c;
    let k = w / DESK;
    let room = (DESK, h / k);
    c.scaled(x, y, k, || {
        c.shift(x, y, || {
            let screen = [0., 0., room.0, room.1];
            c.gradient(
                screen,
                [0.; 4],
                true,
                &[
                    (0., settings.role("surface_variant")),
                    (1., settings.role("surface")),
                ],
            );
            pictures.draw(c, wall, screen, [0.; 4]);
            let cfg = settings.bars.get(live.output);
            let place = bar::place(cfg, &settings.shadow, true, false);
            let ((x, y), place) = settle(&place, room);
            if let Some(style) = style {
                windows(c, settings, style, room, [y, place.body[1], place.body[3]]);
            }
            c.shift(x, y, || {
                bar::Bar { settings, ..*live }.draw(
                    c,
                    &place,
                    &mut Default::default(),
                    &mut vec![],
                )
            });
        })
    });
}

/// Windows the way a style places them, in the room its bar leaves. They show what they are, not what is in them.
fn windows(c: &Canvas, settings: &Settings, style: &toml::Table, room: (f64, f64), [y, top, high]: [f64; 3]) {
    let look = &style["appearance"];
    let n = |key: &str| look.get(key).and_then(toml::Value::as_integer).unwrap_or(0) as f64;
    let (gap, ring, round) = (n("gaps"), n("focus_ring_width"), n("corner_radius"));
    let titled = look.get("titlebars").and_then(toml::Value::as_bool) == Some(true);
    // The bar is at the top or the bottom in all of them.
    let low = settings.bars.base.position == look::Edge::Bottom;
    let (from, to) = if low { (0., y + top) } else { (y + top + high, room.1) };
    let dock = settings.dock && !settings.docks.base.in_bar;
    let to = if dock { to - 64. } else { to };
    let [x, y, w, h] = [gap, from + gap, room.0 - 2. * gap, to - from - 2. * gap];
    let (half, tall) = ((w - gap) / 2., (h - gap) / 2.);
    let layout = style["layout"]["default"].as_str().unwrap_or_default();
    // The one in use comes last, on top.
    let all: Vec<Rect> = match layout {
        "floating" => vec![
            [x + 0.3 * w, y + 0.08 * h, 0.58 * w, 0.62 * h],
            [x + 0.12 * w, y + 0.26 * h, 0.56 * w, 0.64 * h],
        ],
        "scrolling" => vec![[x + half + gap, y, half, h], [x, y, half, h]],
        "dwindle" => vec![
            [x + half + gap, y, half, tall],
            [x + half + gap, y + tall + gap, (half - gap) / 2., tall],
            [x + half + gap + (half + gap) / 2., y + tall + gap, (half - gap) / 2., tall],
            [x, y, half, h],
        ],
        _ => {
            let main = 0.6 * (w - gap);
            vec![
                [x + main + gap, y, w - gap - main, tall],
                [x + main + gap, y + tall + gap, w - gap - main, tall],
                [x, y, main, h],
            ]
        }
    };
    let role = |name| settings.role(name);
    let ink = style::alpha(role("on_surface"), 0.35);
    for (i, rect @ [x, y, w, _]) in all.iter().copied().enumerate() {
        let on = i + 1 == all.len();
        let head = if titled { 30. } else { 0. };
        c.fill(rect, [round; 4], role("surface"));
        if titled {
            c.fill([x, y, w, head], [round, round, 0., 0.], role("surface_variant"));
            c.fill([x + w - 24., y + 9., 12., 12.], [6.; 4], role("error"));
        }
        for (line, part) in [0.5, 0.75, 0.35, 0.6].into_iter().enumerate() {
            let at = y + head + 24. + 26. * line as f64;
            c.fill([x + 24., at, (w - 48.) * part, 10.], [5.; 4], ink);
        }
        let edge = role(if on { "primary" } else { "outline" });
        // Thinner lines would be gone once the picture is small.
        c.border(rect, [round; 4], ring.max(2.), edge);
    }
    if dock {
        let size = 48.;
        let wide = 5. * size + 16.;
        let left = (room.0 - wide) / 2.;
        c.fill([left, to, wide, size + 8.], [settings.docks.base.radius; 4], role("surface"));
        for (i, name) in ["primary", "secondary", "tertiary", "error", "primary"].into_iter().enumerate() {
            let at = left + 16. + size * i as f64;
            c.fill([at, to + 12., 32., 32.], [settings.radius(8.); 4], role(name));
        }
    }
}

impl Shell {
    /// Opens the switcher with looks or bars, or moves on if it shows them.
    pub fn switch_saved(&mut self, panel: &'static str) {
        if self.panel.as_deref() != Some(panel) {
            return self.open(panel, "", None);
        }
        self.picker_go(1);
        // Pressed again without letting go of the modifiers: they decide from here on.
        self.picker.held = self.held(&switcher::MODIFIERS);
    }

    pub fn picker_open(&mut self, output: &WlOutput) {
        self.picker.output = output_name(&self.outputs, output);
        self.picker_load();
    }

    /// The wallpaper on a monitor.
    pub fn front_picture(&self, output: &str) -> PathBuf {
        let settings = &self.settings;
        let own = settings.walls.get(output).or(settings.wallpaper.as_ref());
        own.cloned().unwrap_or_else(wallpaper::default_asset)
    }

    /// Reads what there is to choose from. The one in use comes to the front.
    pub fn picker_load(&mut self) {
        let output = std::mem::take(&mut self.picker.output);
        let wall = self.front_picture(&output);
        let saved = if self.panel.as_deref() == Some("looks") {
            looks(&self.settings, &output, &wall)
        } else {
            settings::read_values(None)
                .inspect_err(|err| tracing::warn!(%err, "no saved bars"))
                .map(|user| bars(&user, &self.settings, &output, &wall))
                .unwrap_or_default()
        };
        self.picker = Panel {
            saved,
            output,
            ..Default::default()
        };
        let on = self.picker.saved.iter().position(|s| s.on);
        self.picker.row.chosen = on.unwrap_or(0);
    }

    /// Colours from a picture can take a moment.
    pub fn poll_picker(&mut self) {
        let mut new = false;
        for saved in &mut self.picker.saved {
            if let What::Look {
                colors,
                light,
                lead,
                shades: missing @ None,
                ..
            } = &mut saved.what
                && colors.is_from_picture()
            {
                *missing = shades(colors, *light, lead);
                new |= missing.is_some();
            }
        }
        if new {
            self.picker.repaint();
            self.panel_dirty();
        }
    }

    pub fn picker_go(&mut self, steps: isize) {
        if steps != 0 {
            self.picker.go(steps.signum());
            self.redraw();
        }
    }

    pub fn picker_act(&mut self, act: Act) {
        match act {
            Act::Use(index) => {
                if index != self.picker.row.chosen {
                    self.picker
                        .go(index as isize - self.picker.row.chosen as isize);
                }
                self.picker_use();
            }
            Act::Tab(panel) => {
                if self.panel.as_deref() != Some(panel) {
                    self.panel = Some(panel.into());
                    self.picker_load();
                    self.redraw();
                }
            }
            Act::Settings => {
                self.close();
                self.open_preferences("bar-presets");
            }
        }
    }

    fn picker_use(&mut self) {
        let p = &mut self.picker;
        p.held = false;
        let Some(saved) = p.saved.get(p.row.chosen) else {
            return self.picker_act(Act::Settings);
        };
        // A bar that was never saved would be gone, so that takes a second time.
        let kept = p.saved.iter().any(|s| s.on);
        if matches!(saved.what, What::Bar { .. }) && !kept && !p.asked {
            p.asked = true;
            return self.redraw();
        }
        let saved = p.saved.swap_remove(p.row.chosen);
        self.close();
        let done = match saved.what {
            _ if saved.on => return,
            What::Look { id, .. } => self.apply_look(&format!("theme-apply {id}")),
            What::Bar { changes, .. } => self.restyle(&changes, None, vec![]),
        };
        if let Err(err) = done {
            self.notify(saved.name, err.to_string());
        }
    }

    pub fn picker_key(&mut self, key: xkb::Keysym) {
        use xkb::Keysym as K;
        match key {
            K::Escape => self.close(),
            K::Return | K::KP_Enter => self.picker_use(),
            K::Left => self.picker_go(-1),
            K::Right => self.picker_go(1),
            K::Tab | K::ISO_Left_Tab | K::Up | K::Down => {
                let other = TABS.iter().find(|t| self.panel.as_deref() != Some(t.2));
                self.picker_act(Act::Tab(other.expect("there are two").2));
            }
            _ => (),
        }
    }

    pub fn picker_modifiers(&mut self) {
        if self.picker.held && !self.held(&switcher::MODIFIERS) {
            self.picker_use();
        }
    }
}

#[test]
fn bars_stand_at_their_edge_of_the_screen() {
    let at = |text: &str| {
        let settings = Settings::read(text);
        let place = bar::place(&settings.bars.base, &settings.shadow, true, false);
        let ((x, y), place) = settle(&place, (1280., 800.));
        let [bx, by, w, h] = place.body;
        [x + bx, y + by, w, h]
    };
    assert_eq!(
        at("bar.default.position='bottom'\nbar.default.thickness=30\nbar.default.margin_ends=0"),
        [0., 770., 1280., 30.]
    );
    assert_eq!(
        at("bar.default.position='right'\nbar.default.thickness=40\nbar.default.margin_ends=0"),
        [1240., 0., 40., 800.]
    );
    assert_eq!(
        at("bar.default.thickness=30\nbar.default.margin_edge=8\nbar.default.margin_ends=100"),
        [100., 8., 1080., 30.]
    );
}

#[test]
fn saved_bars_and_looks_are_offered_as_they_would_be() {
    let mut user: toml::Value = toml::from_str(
        "[bar.default]\nposition='left'\n[bar_presets.Low.settings]\nposition='bottom'\nstart=['clock']\ncenter=[]\nend=[]\n[bar_presets.Broken.settings]\nposition='middle'\n[bar_presets.Empty]",
    )
    .unwrap();
    let side = settings::bar_in(&settings::all(user.clone()), "bar.default");
    crate::config::editor::put(&mut user, &["bar_presets", "Side"], side).unwrap();
    let mut now = Settings::from_values(&user).unwrap();
    now.light = true;
    let wall = wallpaper::default_asset();
    let saved = bars(&user, &now, "DP-1", &wall);
    let shown: Vec<_> = saved
        .iter()
        .map(|s| (s.name.as_str(), s.on, s.about.as_str()))
        .collect();
    // The built-in one is always there.
    assert_eq!((shown.len(), shown[0].0, shown[0].1), (3, "Default", false));
    assert_eq!(shown[1], ("Low", false, "Bottom  ·  1 widget"));
    assert_eq!((shown[2].0, shown[2].1), ("Side", true));
    let What::Bar { settings, .. } = &saved[1].what else {
        panic!("a bar")
    };
    assert!(settings.light && settings.bars.base.position == look::Edge::Bottom);

    now.themes = appearance::Themes::read(&json!({"themes":[
        {"id":"a","palette":"Nord","mode":"dark"},{"id":"b","palette":"gone"}]}));
    let row = Panel {
        saved: looks(&now, "DP-1", &wall),
        ..Default::default()
    };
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
    let (mut data, mut hits) = (vec![0; 800 * 600 * 4], vec![]);
    let pictures = pictures::Pictures::default();
    Canvas::paint(&mut data, 800, 600, 1, |c| {
        let v = &mut View {
            c,
            settings: &now,
            pointer: None,
            hits: &mut hits,
        };
        row.draw(v, "looks", (800., 600.), 1., &pictures, &live)
    });
    // The one in front takes the pointer where the cards overlap.
    let acts: Vec<_> = hits
        .iter()
        .filter_map(|h| match h.action {
            ui::Action::Picker(act) => Some(act),
            _ => None,
        })
        .collect();
    assert_eq!(
        acts,
        [
            Act::Tab("looks"),
            Act::Tab("bars"),
            Act::Use(0),
            Act::Use(1)
        ]
    );
}
