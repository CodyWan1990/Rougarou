//! The Wallpaper panel: a folder of pictures to choose the background from.
use super::{*, appearance::image_file, draw::Rect, style::{FONT_BODY, FONT_CAPTION, FONT_TITLE, SPACE_MD, SPACE_SM, SPACE_XS}, ui::Action, view::{Variant, View}};
use std::{cell::Cell, cmp::Ordering, path::{Path, PathBuf}, time::SystemTime};

pub const SIZE: (f64, f64) = (980., 700.);
const BUTTON: f64 = 32.;
const LEAST: f64 = 180.;
/// The text under a picture and the space above it.
const CAPTION: f64 = SPACE_XS + FONT_CAPTION * 1.4;
const CELL: f64 = LEAST * 0.78;
/// Name in the state file, glyph and description.
const SORTS: [(&str, &str, &str); 5] = [
    ("name_asc", "sort-a-z", "Sort by name (A-Z)"), ("name_desc", "sort-z-a", "Sort by name (Z-A)"),
    ("date_asc", "sort-ascending-2", "Sort by date (oldest first)"), ("date_desc", "sort-descending-2", "Sort by date (newest first)"),
    ("random", "arrows-random", "Sort by random (shuffle)"),
];
/// Folders are read while the panel waits, so there is an end to it.
const MOST: usize = 5000;

#[derive(Clone, Debug, PartialEq)]
pub enum Act { Pick(usize), Star(usize), StarCurrent, Up, Flatten, Sort, Refresh, Monitors, Monitor(Option<String>), Palettes, Palette(String), FromPicture, Mode(&'static str) }

#[derive(Clone, Debug, PartialEq)]
struct Entry { path: PathBuf, name: String, folder: bool, modified: Option<SystemTime> }

impl Entry {
    fn new(path: PathBuf, folder: bool) -> Self {
        let modified = path.metadata().and_then(|m| m.modified()).ok();
        Self { name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(), path, folder, modified }
    }
}

#[derive(Default)]
pub struct Panel {
    /// The monitor pictures are chosen for, or all of them.
    monitor: Option<String>,
    /// The root folder and those opened from it.
    folders: Vec<PathBuf>,
    found: Vec<Entry>,
    shown: Vec<Entry>,
    chosen: Option<usize>,
    flatten: bool,
    sort: usize,
    seed: u64,
    columns: Cell<usize>,
    offset: Cell<f64>,
    limit: Cell<f64>,
    follow: Cell<bool>,
}

fn state_file() -> Result<PathBuf> { Ok(settings::root("STATE", ".local/state")?.join("state.toml")) }

/// The images and folders in a folder, or with `flatten` the images anywhere below it.
fn scan(folder: &Path, flatten: bool) -> Vec<Entry> {
    let (mut found, mut left) = (vec![], vec![folder.to_path_buf()]);
    while let Some(dir) = left.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if found.len() >= MOST { return found; }
            if entry.file_name().as_encoded_bytes().starts_with(b".") { continue; }
            let path = entry.path();
            if image_file(&path) { found.push(Entry::new(path, false)); }
            // Links are not followed when going deeper: they can lead back up.
            else if flatten { if entry.file_type().is_ok_and(|t| t.is_dir()) { left.push(path); } }
            else if path.is_dir() { found.push(Entry::new(path, true)); }
        }
    }
    found
}

/// The images in a folder, and with `deep` those below it.
pub fn pictures(folder: &Path, deep: bool) -> Vec<PathBuf> { scan(folder, deep).into_iter().filter(|e| !e.folder).map(|e| e.path).collect() }

/// Compares names without case, and the numbers in them by value.
fn natural(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    let (mut x, mut y) = (a.as_str(), b.as_str());
    loop {
        let (Some(p), Some(q)) = (x.chars().next(), y.chars().next()) else { return x.len().cmp(&y.len()) };
        if p.is_ascii_digit() && q.is_ascii_digit() {
            let number = |s: &str| s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
            let ((n, x2), (m, y2)) = (x.split_at(number(x)), y.split_at(number(y)));
            let (n, m) = (n.trim_start_matches('0'), m.trim_start_matches('0'));
            let order = n.len().cmp(&m.len()).then_with(|| n.cmp(m));
            if order.is_ne() { return order; }
            (x, y) = (x2, y2);
        } else {
            if p != q { return p.cmp(&q); }
            (x, y) = (&x[p.len_utf8()..], &y[q.len_utf8()..]);
        }
    }
}

fn favorite<'a>(settings: &'a Settings, path: &Path) -> Option<&'a toml::Table> {
    settings.favorites.iter().find(|f| f["path"].as_str().is_some_and(|p| Path::new(p) == path))
}

/// The wallpaper in use, which is the bundled one until another is chosen.
pub fn on_screen(settings: &Settings, monitor: Option<&String>) -> PathBuf { monitor.and_then(|m| settings.walls.get(m)).or(settings.wallpaper.as_ref()).cloned().unwrap_or_else(|| settings::asset("rougarou-default-bg.png")) }

/// Dark, light or by the time of day.
pub fn modes() -> [(&'static str, &'static str, Action); 3] {
    [("moon", "Dark", "dark"), ("sun", "Light", "light"), ("contrast-filled", "Auto", "auto")].map(|(glyph, name, id)| (glyph, name, Action::Wall(Act::Mode(id))))
}

/// Which of them is on.
pub fn mode(settings: &Settings) -> usize { if settings.auto_mode { 2 } else { usize::from(settings.light) } }

impl Panel {
    fn configure(&mut self) {
        let doc: toml::Value = state_file().ok().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| toml::from_str(&t).ok()).unwrap_or(toml::Value::Boolean(false));
        let get = |key| doc.get("wallpaper_panel").and_then(|t| t.get(key));
        self.flatten = get("flatten").and_then(toml::Value::as_bool).unwrap_or(false);
        self.sort = get("sort").and_then(toml::Value::as_str).and_then(|s| SORTS.iter().position(|m| m.0 == s)).unwrap_or(0);
    }

    fn reload(&mut self, settings: &Settings, query: &str) {
        self.found = self.folders.last().map(|dir| scan(dir, self.flatten)).unwrap_or_default();
        self.filter(settings, query);
    }

    fn filter(&mut self, settings: &Settings, query: &str) {
        use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
        let query = query.to_lowercase();
        let fits = |e: &Entry| query.is_empty() || e.name.to_lowercase().contains(&query);
        // Favourites come first, wherever they are when at the top.
        let here = |path: &Path| match self.folders.as_slice() {
            [_] => true,
            [.., dir] if self.flatten => path.starts_with(dir),
            [.., dir] => path.parent() == Some(dir),
            [] => false,
        };
        let mut pinned: Vec<_> = settings.favorites.iter().filter_map(|f| f["path"].as_str()).map(PathBuf::from)
            .filter(|p| here(p) && image_file(p)).map(|p| Entry::new(p, false)).filter(fits).collect();
        let mut rest: Vec<_> = self.found.iter().filter(|e| fits(e) && (e.folder || favorite(settings, &e.path).is_none())).cloned().collect();
        let hasher = BuildHasherDefault::<DefaultHasher>::default();
        let order = |a: &Entry, b: &Entry| b.folder.cmp(&a.folder).then_with(|| match self.sort {
            1 => natural(&b.name, &a.name),
            2 if !a.folder => a.modified.cmp(&b.modified),
            3 if !a.folder => b.modified.cmp(&a.modified),
            4 if !a.folder => hasher.hash_one((self.seed, &a.path)).cmp(&hasher.hash_one((self.seed, &b.path))),
            _ => Ordering::Equal,
        }).then_with(|| natural(&a.name, &b.name));
        pinned.sort_by(order);
        rest.sort_by(order);
        pinned.append(&mut rest);
        self.shown = pinned;
        self.chosen = None;
        self.offset.set(0.);
    }

    pub fn draw(&self, v: &mut View, [x, y, w, h]: Rect, query: &str, pictures: &pictures::Pictures, opacity: f64, cursor: bool) {
        let settings = v.settings;
        let act = |a| Action::Wall(a);
        let (left, end, mut top) = (x + center::PAD, x + w - center::PAD, y + center::PAD);
        let middle = top + BUTTON / 2.;
        let square = |at: f64, top: f64| [at, top, BUTTON, BUTTON];

        v.badge([left, top, BUTTON], "photo", settings.role("primary"), true);
        let mut at = left + BUTTON + SPACE_SM;
        at += v.text("Wallpaper", (FONT_TITLE, 700), at, middle, 200., settings.role("on_surface")) + SPACE_MD;
        v.field([at, top, 210., BUTTON], query, "Filter…", opacity, cursor);
        at += 210. + SPACE_SM;
        v.button(square(at, top), "palette", "", Variant::Secondary, Action::Open("themes"));
        if self.folders.len() > 1 { v.button(square(at + BUTTON + SPACE_SM, top), "arrow-big-up", "", Variant::Secondary, act(Act::Up)); }
        at = end;
        let mut next = |wide: f64| { at -= wide; let from = at; at -= SPACE_SM; from };
        if settings.shell.show_close_buttons { v.button(square(next(BUTTON), top), "close", "", Variant::Default, Action::Close); }
        v.button(square(next(BUTTON), top), "refresh", "", Variant::Default, act(Act::Refresh));
        v.button(square(next(BUTTON), top), SORTS[self.sort].1, "", Variant::Default, act(Act::Sort));
        // shortcut: plain colours cannot be the background, enable this with the Settings window's colour picker
        v.tool(square(next(BUTTON), top), "color-picker", FONT_BODY, "", Variant::Default, None);
        v.select([next(136.), top, 136., BUTTON], self.monitor.as_deref().unwrap_or("ALL"), (FONT_BODY, SPACE_MD), opacity, act(Act::Monitors));
        let right = at;
        let wide = v.toggle(right, middle, false, self.flatten, Some(act(Act::Flatten)));
        let line = v.c.line(v.font(FONT_BODY, 400), "Flatten", None);
        v.c.write(&line, right - wide - SPACE_SM - line.w, middle - line.h / 2., settings.role("on_surface_variant"));

        top += BUTTON + SPACE_SM;
        let sources = [("", "Presets", act(Act::Palettes)), ("", "Wallpaper", act(Act::FromPicture))];
        let wide = v.tabs_width(&sources);
        v.tabs([left, top, wide, BUTTON], &sources, Some(0), false, false);
        at = left + wide + SPACE_SM;
        v.select([at, top, 168., BUTTON], &settings.palette_name, (FONT_CAPTION, SPACE_SM), opacity, act(Act::Palettes));
        let starred = favorite(settings, &on_screen(settings, self.monitor.as_ref())).is_some();
        v.button(square(at + 168. + SPACE_SM, top), if starred { "star-filled" } else { "star" }, "", Variant::Default, act(Act::StarCurrent));
        let modes = modes();
        let wide = v.tabs_width(&modes);
        v.tabs([end - wide, top, wide, BUTTON], &modes, Some(mode(settings)), false, false);

        top += BUTTON + SPACE_SM;
        let area = [left, top, end - left, y + h - center::PAD - top];
        let names = settings.shell.panel.wallpaper_show_names;
        let cell = CELL - if names { 0. } else { CAPTION };
        let room = area[2] - 6. - SPACE_SM;
        let columns = (((room + SPACE_MD) / (LEAST + SPACE_MD)) as usize).max(1);
        self.columns.set(columns);
        let total = self.shown.len().div_ceil(columns) as f64 * (cell + SPACE_MD) - SPACE_MD;
        let limit = (total - area[3]).max(0.);
        self.limit.set(limit);
        if self.follow.replace(false) && let Some(i) = self.chosen {
            let at = (i / columns) as f64 * (cell + SPACE_MD);
            self.offset.set(self.offset.get().min(at).max(at + cell - area[3]));
        }
        let offset = self.offset.get().clamp(0., limit);
        self.offset.set(offset);
        v.scroll(area, offset, limit > 0., |v, left, top, room| {
            let wide = (room + SPACE_MD) / columns as f64 - SPACE_MD;
            for (i, entry) in self.shown.iter().enumerate() {
                let rect = [left + (i % columns) as f64 * (wide + SPACE_MD), top + (i / columns) as f64 * (cell + SPACE_MD), wide, cell];
                if rect[1] + cell < area[1] || rect[1] > area[1] + area[3] { continue; }
                self.tile(v, i, entry, rect, names, pictures);
            }
            top + total
        });
    }

    fn tile(&self, v: &mut View, i: usize, entry: &Entry, rect: Rect, names: bool, pictures: &pictures::Pictures) {
        let (c, settings) = (v.c, v.settings);
        let [x, y, w, h] = rect;
        let frame = [x + SPACE_XS, y + SPACE_XS, w - 2. * SPACE_XS, h - 2. * SPACE_XS - if names { CAPTION } else { 0. }];
        let [fx, fy, fw, fh] = frame;
        let star = [fx + fw - BUTTON, fy, BUTTON, BUTTON];
        let current = !entry.folder && on_screen(settings, self.monitor.as_ref()) == entry.path;
        let (chosen, hot) = (self.chosen == Some(i), v.over(rect));
        let (width, role) = if chosen { (3., "primary") } else if current { (3., "secondary") } else if hot { (3., "hover") } else { (1., "outline") };
        let round = [settings.radius(9.); 4];
        let kept = if entry.folder { None } else { favorite(settings, &entry.path) };
        let factor = if chosen || current { 1.04 } else if hot { 1.025 } else { 1. };
        c.scaled(fx + fw / 2., fy + fh / 2., factor, || {
            c.fill(frame, round, settings.role("surface_variant"));
            let sign = |glyph: &str, part: f64, ink: u32| { c.glyph(style::glyph(glyph), fw.min(fh) * part, fx + fw / 2., fy + fh / 2., ink); };
            if entry.folder { sign("folder", 0.45, settings.role("primary")); }
            else {
                match pictures.draw(c, &entry.path, frame, round) {
                    None => sign("hourglass-empty", 0.32, style::alpha(settings.role("on_surface"), 0.5)),
                    Some(false) => sign("photo-off", 0.32, style::alpha(settings.role("on_surface"), 0.5)),
                    Some(true) => (),
                }
            }
            c.border(frame, round, width, settings.role(role));
            if entry.folder { return; }
            let (glyph, ink) = if kept.is_some() { ("star-filled", settings.role("primary")) } else { ("star", if v.over(star) { settings.role("primary") } else { settings.role("on_surface") }) };
            let (cx, cy) = (star[0] + BUTTON / 2., star[1] + BUTTON / 2.);
            c.fill([cx - 12., cy - 12., 24., 24.], [settings.radius(6.); 4], style::alpha(settings.role("surface"), 0.88));
            c.glyph(style::glyph(glyph), FONT_BODY, cx, cy, ink);
            if let Some(mode) = kept.and_then(|f| f.get("theme_mode")).and_then(toml::Value::as_str).filter(|m| *m != "auto") {
                let side = FONT_CAPTION + 2. * SPACE_XS;
                let badge = [fx + (BUTTON - side) / 2., fy + fh - (BUTTON + side) / 2., side, side];
                c.fill(badge, [settings.radius(3.); 4], settings.role("primary"));
                c.glyph(style::glyph(if mode == "light" { "sun" } else { "moon" }), FONT_CAPTION, badge[0] + side / 2., badge[1] + side / 2., settings.role("on_primary"));
            }
        });
        if names {
            let line = c.line(v.font(FONT_CAPTION, if current || chosen { 700 } else { 400 }), &entry.name, Some(fw));
            c.write(&line, fx + (fw - line.w) / 2., fy + fh + SPACE_XS, settings.role(if current { "secondary" } else { "on_surface_variant" }));
        }
        if !entry.folder { v.hits.push(bar::hit(star, Action::Wall(Act::Star(i)))); }
        v.hits.push(bar::hit(rect, Action::Wall(Act::Pick(i))));
    }
}

pub fn hint(action: &Action, settings: &Settings, panel: &Panel) -> Option<&'static str> {
    Some(match action {
        Action::Open("themes") => "Themes",
        Action::Close => "Close",
        Action::Wall(act) => match act {
            Act::Up => "Go to parent folder",
            Act::Sort => SORTS[panel.sort].2,
            Act::Refresh => "Refresh wallpapers",
            Act::StarCurrent if favorite(settings, &on_screen(settings, panel.monitor.as_ref())).is_some() => "Remove current wallpaper from favorites",
            Act::StarCurrent => "Add current wallpaper to favorites",
            Act::Star(i) if panel.shown.get(*i).is_some_and(|e| favorite(settings, &e.path).is_some()) => "Remove from favorites",
            Act::Star(_) => "Add to favorites",
            _ => return None,
        },
        _ => return None,
    })
}

/// The favourites with a picture added, or removed if it was one.
fn toggled(settings: &Settings, path: &Path) -> Vec<toml::Table> {
    let mut list = settings.favorites.clone();
    let before = list.len();
    list.retain(|f| f["path"].as_str().is_none_or(|p| Path::new(p) != path));
    if list.len() == before {
        let mut entry = toml::Table::new();
        entry.insert("path".into(), path.to_string_lossy().into_owned().into());
        // The one on screen brings its look along.
        if on_screen(settings, None) == path {
            let mode = if settings.auto_mode { "auto" } else if settings.light { "light" } else { "dark" };
            for (key, value) in [("theme_mode", mode), ("palette_source", "builtin"), ("builtin_palette", &settings.palette_name)] { entry.insert(key.into(), value.into()); }
        }
        list.push(entry);
    }
    list
}

/// What to save to use a picture, with the look a favourite brings.
fn choice(settings: &Settings, path: &Path, monitor: Option<&str>) -> Vec<(Vec<String>, Option<toml::Value>)> {
    let key = |key: &str| key.split('.').map(String::from).collect::<Vec<_>>();
    let text = Some(path.to_string_lossy().into_owned().into());
    let mut changes = match monitor {
        Some(name) => vec![(vec!["wallpaper".into(), "outputs".into(), name.into(), "path".into()], text)],
        // Every monitor: none keeps a picture of its own.
        None => vec![(key("wallpaper.default.path"), text), (key("wallpaper.outputs"), None)],
    };
    if let Some(kept) = favorite(settings, path) {
        let text = |key: &str| kept.get(key).and_then(toml::Value::as_str);
        if let Some(mode @ ("dark" | "light" | "auto")) = text("theme_mode") { changes.push((key("theme.mode"), Some(mode.into()))); }
        if text("palette_source") == Some("builtin") && let Some(name) = text("builtin_palette").filter(|n| settings::palette(n).is_ok()) {
            changes.extend([(key("theme.source"), Some("builtin".into())), (key("theme.builtin"), Some(name.into()))]);
        }
    }
    changes
}

impl Shell {
    pub fn walls_open(&mut self) { self.walls_for(None); }

    fn walls_for(&mut self, monitor: Option<String>) {
        self.walls = Panel { folders: self.settings.wallpaper_dir_of(monitor.as_deref()).into_iter().collect(), monitor, ..Default::default() };
        self.walls.configure();
        self.reseed_walls();
        self.walls.reload(&self.settings, "");
    }

    fn reseed_walls(&mut self) {
        use std::hash::{BuildHasher, RandomState};
        self.walls.seed = RandomState::new().hash_one(0);
    }

    fn save_look(&mut self, changes: &[(&str, toml::Value)]) {
        let changes: Vec<_> = changes.iter().map(|(key, value)| (key.split('.').map(String::from).collect(), Some(value.clone()))).collect();
        self.save_changes(&changes);
    }

    fn save_changes(&mut self, changes: &[preferences::Change]) {
        if changes.iter().any(|(key, _)| key[0] == "wallpaper") { self.rotated = None; }
        let error = match settings::edit(changes) {
            Ok(()) => Some(self.message("config-reload")).filter(|r| r.starts_with("error:")),
            Err(err) => Some(err.to_string()),
        };
        if let Some(error) = error { self.notify("Wallpaper".into(), error); }
    }

    /// Remembers a choice made in the panel for the next time.
    fn save_state(&mut self, key: &str, value: toml::Value) {
        let write = || -> Result<()> {
            let path = state_file()?;
            let mut doc = match std::fs::read_to_string(&path) {
                Ok(text) => toml::from_str(&text)?,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => toml::Value::Table(Default::default()),
                Err(err) => return Err(err.into()),
            };
            crate::config::editor::set(&mut doc, &format!("wallpaper_panel.{key}"), Some(value))?;
            Ok(crate::config::editor::write(&path, &toml::to_string_pretty(&doc)?)?)
        };
        if let Err(err) = write() { self.notify("Wallpaper".into(), err.to_string()); }
    }

    /// Opens a list under the control that was pressed.
    fn walls_menu(&mut self, act: &Act, rows: Vec<popup::Row>) {
        let Some(s) = self.panel_surface() else { return };
        // The palettes also belong to the "Presets" button, but the list hangs from the wider control.
        let Some(rect) = s.hits.iter().filter(|h| matches!(&h.action, Action::Wall(a) if a == act)).map(|h| h.rect()).max_by(|a, b| a[2].total_cmp(&b[2])) else { return };
        let surface = s.layer.wl_surface().clone();
        self.close_popups(0);
        self.popup(&surface, rect, look::Edge::Bottom, SPACE_XS, rect[2], popup::Content::Menu(rows, None, None));
    }

    pub fn wall_act(&mut self, act: Act) {
        match act {
            Act::Pick(i) => {
                let Some(entry) = self.walls.shown.get(i).cloned() else { return };
                if entry.folder {
                    self.walls.folders.push(entry.path);
                    self.query.clear();
                    self.walls.reload(&self.settings, "");
                } else {
                    self.save_changes(&choice(&self.settings, &entry.path, self.walls.monitor.as_deref()));
                }
            }
            Act::Star(_) | Act::StarCurrent => {
                let path = if let Act::Star(i) = act { self.walls.shown.get(i).map(|e| e.path.clone()) } else { Some(on_screen(&self.settings, self.walls.monitor.as_ref())) };
                let Some(path) = path else { return };
                let list: Vec<toml::Value> = toggled(&self.settings, &path).into_iter().map(Into::into).collect();
                let offset = self.walls.offset.get();
                self.save_look(&[("wallpaper.favorite", list.into())]);
                self.walls.filter(&self.settings, &self.query);
                self.walls.offset.set(offset);
            }
            Act::Up => if self.walls.folders.len() > 1 { self.walls.folders.pop(); self.walls.reload(&self.settings, &self.query); },
            Act::Flatten => {
                self.walls.flatten = !self.walls.flatten;
                self.save_state("flatten", self.walls.flatten.into());
                self.walls.reload(&self.settings, &self.query);
            }
            Act::Sort => {
                self.walls.sort = (self.walls.sort + 1) % SORTS.len();
                self.save_state("sort", SORTS[self.walls.sort].0.into());
                self.reseed_walls();
                self.walls.filter(&self.settings, &self.query);
            }
            Act::Refresh => { self.pictures.clear(); self.walls.reload(&self.settings, &self.query); }
            Act::Monitors => {
                let names: Vec<_> = self.outputs.outputs().filter_map(|o| self.outputs.info(&o)?.name).collect();
                let rows = std::iter::once(popup::Row::text("ALL", Some(Action::Wall(Act::Monitor(None))))).chain(names.iter().map(|n| popup::Row::text(n, Some(Action::Wall(Act::Monitor(Some(n.clone()))))))).collect();
                self.walls_menu(&Act::Monitors, rows);
            }
            Act::Monitor(name) => { self.query.clear(); self.walls_for(name); }
            Act::Palettes => {
                let rows = self.settings.browse("themes").iter().filter_map(|c| c.command.strip_prefix("color-scheme-set builtin "))
                    .map(|name| popup::Row::text(name, Some(Action::Wall(Act::Palette(name.into()))))).collect();
                self.walls_menu(&Act::Palettes, rows);
            }
            Act::Palette(name) => self.save_look(&[("theme.source", "builtin".into()), ("theme.builtin", name.into())]),
            Act::FromPicture => self.notify("Wallpaper".into(), "Colours taken from the wallpaper are not available yet.".into()),
            Act::Mode(mode) => self.save_look(&[("theme.mode", mode.into())]),
        }
        self.redraw();
    }

    pub fn walls_scroll(&mut self, pixels: f64) {
        self.walls.offset.set((self.walls.offset.get() + pixels).clamp(0., self.walls.limit.get()));
        self.redraw();
    }

    pub fn walls_key(&mut self, key: xkb::Keysym, text: String) {
        let across = self.walls.columns.get().max(1) as isize;
        let by = match key {
            xkb::Keysym::Escape => return self.close(),
            xkb::Keysym::Left => -1,
            xkb::Keysym::Right => 1,
            xkb::Keysym::Up => -across,
            xkb::Keysym::Down => across,
            xkb::Keysym::Return | xkb::Keysym::KP_Enter => return if let Some(i) = self.walls.chosen { self.wall_act(Act::Pick(i)) },
            xkb::Keysym::BackSpace => { self.query.pop(); 0 }
            _ if !text.is_empty() && !text.chars().any(char::is_control) && self.query.len() < 256 => { self.query.push_str(&text); 0 }
            _ => return,
        };
        if by == 0 { self.walls.filter(&self.settings, &self.query); }
        else {
            self.walls.chosen = frame::step(self.walls.chosen, by, self.walls.shown.len());
            self.walls.follow.set(true);
        }
        self.redraw();
    }
}

#[test]
fn names_sort_by_number_and_favourites_and_folders_come_first() {
    let mut names = ["b10.png", "B2.png", "a.png", "b02.png"];
    names.sort_by(|a, b| natural(a, b));
    assert_eq!(names, ["a.png", "B2.png", "b02.png", "b10.png"]);

    let root = crate::dirs::Tree::new("walls");
    std::fs::create_dir_all(root.join("more")).unwrap();
    for file in ["b10.png", "B2.png", "more/deep.jpg", "note.txt", ".hidden.png"] { std::fs::write(root.join(file), "").unwrap(); }
    let mut settings = Settings::read("theme.builtin='One'");
    settings.wallpaper = Some(root.join("b10.png"));
    settings.favorites = toggled(&settings, &root.join("b10.png"));
    assert_eq!(settings.favorites[0]["builtin_palette"].as_str(), Some("One"));
    let mut panel = Panel { folders: vec![root.to_path_buf()], ..Default::default() };
    let list = |panel: &Panel| panel.shown.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
    panel.reload(&settings, "");
    assert_eq!(list(&panel), ["b10.png", "more", "B2.png"]);
    assert_eq!(choice(&settings, &root.join("b10.png"), None).len(), 5);
    assert_eq!(choice(&settings, &root.join("B2.png"), None).len(), 2);
    // One monitor leaves the others alone.
    let one = choice(&settings, &root.join("B2.png"), Some("DP-1"));
    assert_eq!((one.len(), one[0].0.join(".").as_str()), (1, "wallpaper.outputs.DP-1.path"));
    panel.filter(&settings, "b2");
    assert_eq!(list(&panel), ["B2.png"]);
    panel.flatten = true;
    panel.reload(&settings, "");
    assert_eq!(list(&panel), ["b10.png", "B2.png", "deep.jpg"]);
    assert!(toggled(&settings, &root.join("b10.png")).is_empty());

    let (w, h) = (SIZE.0 as i32, SIZE.1 as i32);
    let (mut data, mut hits) = (vec![0; (w * h * 4) as usize], vec![]);
    Canvas::paint(&mut data, w, h, 1, |c| panel.draw(&mut View { c, settings: &settings, pointer: None, hits: &mut hits }, [0., 0., SIZE.0, SIZE.1], "", &Default::default(), 1., false));
    // A star lies on its picture and is found first.
    let star = hits.iter().position(|h| matches!(h.action, Action::Wall(Act::Star(0)))).unwrap();
    assert!(star < hits.iter().position(|h| matches!(h.action, Action::Wall(Act::Pick(0)))).unwrap());
}
