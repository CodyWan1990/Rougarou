//! What lies on the desktop itself, above the wallpaper and below every window: the files of the desktop folder and
//! a few widgets.
use super::{
    Kind, Shell, calendar,
    draw::{Icon, Rect},
    icons, popup, style,
    ui::Action,
    view::View,
};
use serde::Deserialize;
use smithay_client_toolkit::{
    seat::pointer::{PointerEvent, PointerEventKind},
    shell::WaylandSurface,
};
use std::{
    collections::HashMap,
    ffi::{CStr, CString, c_char, c_int},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant, SystemTime},
};
use style::{FONT_BODY, FONT_CAPTION, FONT_TITLE, SPACE_MD, SPACE_SM, SPACE_XS};

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Icons {
    pub enabled: bool,
    pub size: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Widgets {
    pub enabled: bool,
    pub show: Vec<String>,
    pub corner: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    Open(PathBuf),
    /// Into the trash, from where it can come back.
    Trash(PathBuf),
    NewFolder,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum What {
    Folder,
    /// A desktop file, and whether it may run.
    App(bool),
    Picture,
    File,
}

struct Entry {
    path: PathBuf,
    name: String,
    what: What,
    icon: Option<Rc<Icon>>,
}

#[derive(Default)]
pub struct Desk {
    entries: Vec<Entry>,
    folder: PathBuf,
    changed: Option<SystemTime>,
    chosen: Option<PathBuf>,
    clicked: Option<Instant>,
    /// What was drawn last, in short.
    seen: String,
}

/// More than fits on any screen.
const MOST: usize = 400;
const MARGIN: f64 = 24.;
const WIDE: f64 = 280.;

#[link(name = "gio-2.0")]
unsafe extern "C" {
    fn g_content_type_guess(
        name: *const c_char,
        data: *const u8,
        size: usize,
        unsure: *mut c_int,
    ) -> *mut c_char;
    fn g_content_type_get_generic_icon_name(kind: *const c_char) -> *mut c_char;
}

fn taken(text: *mut c_char) -> String {
    if text.is_null() {
        return String::new();
    }
    unsafe {
        let out = CStr::from_ptr(text).to_string_lossy().into_owned();
        super::draw::g_free(text.cast());
        out
    }
}

/// The type of a file by its name, and the name of the icon for all of its sort.
fn kind(name: &str) -> (String, String) {
    let Ok(name) = CString::new(name) else {
        return Default::default();
    };
    unsafe {
        let kind = taken(g_content_type_guess(
            name.as_ptr(),
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
        ));
        let Ok(typed) = CString::new(kind.as_str()) else {
            return Default::default();
        };
        (
            kind,
            taken(g_content_type_get_generic_icon_name(typed.as_ptr())),
        )
    }
}

/// The desktop folder that `user-dirs.dirs` names.
fn folder(text: &str, home: &Path) -> PathBuf {
    text.lines()
        .find_map(|l| l.trim().strip_prefix("XDG_DESKTOP_DIR="))
        .map(|v| v.trim_matches('"'))
        .and_then(|v| match v.strip_prefix("$HOME") {
            Some(rest) => Some(home.join(rest.trim_start_matches('/'))),
            None => v.starts_with('/').then(|| v.into()),
        })
        // Without a desktop folder it is the home folder, which nobody wants to see here.
        .filter(|path| path != home)
        .unwrap_or_else(|| home.join("Desktop"))
}

fn read(folder: &Path) -> Vec<Entry> {
    let mut icons: HashMap<String, Option<Rc<Icon>>> = HashMap::new();
    let mut icon = |names: &[&str]| {
        names.iter().filter(|n| !n.is_empty()).find_map(|name| {
            icons
                .entry((*name).into())
                .or_insert_with(|| icons::load(name, name).map(Rc::new))
                .clone()
        })
    };
    let mut out = vec![];
    for item in std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .take(MOST)
    {
        let path = item.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') || name.ends_with('~') || name.chars().any(char::is_control) {
            continue;
        }
        let Ok(info) = std::fs::metadata(&path) else {
            continue;
        };
        let (mut name, mut what) = (name.to_owned(), What::File);
        let shown = if info.is_dir() {
            what = What::Folder;
            icon(&["folder", "inode-directory"])
        } else if name.ends_with(".desktop") && info.len() < 1 << 20 {
            // Like other desktops: what was only downloaded does not run, and shows its real name.
            let trusted = info.permissions().mode() & 0o111 != 0;
            what = What::App(trusted);
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let value = |key| icons::raw(&text, "Desktop Entry", key).unwrap_or_default();
            if trusted && !value("Name").is_empty() {
                name = value("Name").into();
            }
            icon(&[
                if trusted { value("Icon") } else { "" },
                "application-x-executable",
            ])
        } else {
            let (kind, generic) = kind(&name);
            if ["png", "jpeg", "webp", "gif", "bmp"]
                .iter()
                .any(|k| kind == format!("image/{k}"))
            {
                what = What::Picture;
            }
            icon(&[&kind.replace('/', "-"), &generic, "text-x-generic"])
        };
        out.push(Entry {
            path,
            name,
            what,
            icon: shown,
        });
    }
    out.sort_by_key(|e| (e.what != What::Folder, e.name.to_lowercase()));
    out
}

/// A name in `folder` that is not taken yet.
fn free(folder: &Path, name: &str) -> PathBuf {
    (1..)
        .map(|n| match n {
            1 => folder.join(name),
            n => folder.join(format!("{name} {n}")),
        })
        .find(|path| path.symlink_metadata().is_err())
        .unwrap_or_default()
}

/// The place of the `i`th icon: down the side first, then on to the next column.
fn cell(i: usize, [w, h]: [f64; 2], size: f64, right: bool) -> Option<Rect> {
    let (wide, tall) = (size + 48., size + 52.);
    let rows = ((h - 2. * MARGIN) / tall).floor().max(1.) as usize;
    let across = (i / rows) as f64 * wide;
    let x = if right {
        w - MARGIN - wide - across
    } else {
        MARGIN + across
    };
    (x >= 0. && x + wide <= w).then_some([
        x,
        MARGIN + (i % rows) as f64 * tall,
        wide - 8.,
        tall - 8.,
    ])
}

/// What is still to come today.
fn today(center: &super::center::Center) -> Vec<calendar::Occurrence<'_>> {
    let now = style::now();
    let (_, end) = calendar::day_of(now);
    center.calendar.between(now, end)
}

pub struct Look<'a> {
    pub desk: &'a Desk,
    pub settings: &'a super::settings::Settings,
    pub center: &'a super::center::Center,
    pub pictures: &'a super::pictures::Pictures,
}

impl Look<'_> {
    pub fn draw(&self, v: &View, [w, h]: [f64; 2]) {
        let widgets = &self.settings.desktop_widgets;
        let corner = if widgets.enabled {
            widgets.corner.as_str()
        } else {
            ""
        };
        if self.settings.desktop_icons.enabled {
            let size = self.settings.desktop_icons.size.clamp(32., 128.);
            for (i, entry) in self.desk.entries.iter().enumerate() {
                // The widgets have their side to themselves.
                let Some(rect) = cell(i, [w, h], size, corner.ends_with("left")) else {
                    break;
                };
                self.entry(v, entry, rect, size);
            }
        }
        if !widgets.enabled {
            return;
        }
        let list: Vec<_> = widgets
            .show
            .iter()
            .filter_map(|name| {
                self.widget(v, name, [0., 0.], false)
                    .map(|tall| (name, tall))
            })
            .collect();
        let total: f64 = list.iter().map(|(_, tall)| tall + SPACE_MD).sum::<f64>() - SPACE_MD;
        let x = if corner.ends_with("left") {
            MARGIN
        } else {
            w - MARGIN - WIDE
        };
        let mut y = if corner.starts_with("bottom") {
            (h - MARGIN - total).max(MARGIN)
        } else {
            MARGIN
        };
        for (name, tall) in list {
            if y + tall > h {
                break;
            }
            self.widget(v, name, [x, y], true);
            y += tall + SPACE_MD;
        }
    }

    fn entry(&self, v: &View, entry: &Entry, rect: Rect, size: f64) {
        let [x, y, w, _] = rect;
        let round = [self.settings.radius(8.); 4];
        if self.desk.chosen.as_ref() == Some(&entry.path) {
            v.c.fill(
                rect,
                round,
                style::alpha(self.settings.role("primary"), 0.35),
            );
            v.c.border(rect, round, 1., self.settings.role("primary"));
        }
        let at = [x + (w - size) / 2., y + SPACE_XS, size, size];
        let drawn = entry.what == What::Picture
            && self
                .pictures
                .draw(v.c, &entry.path, at, [self.settings.radius(6.); 4])
                == Some(true);
        if !drawn {
            match &entry.icon {
                Some(icon) => v.c.picture(icon, at[0], at[1], size, 1.),
                None => {
                    let glyph = if entry.what == What::Folder {
                        "folder"
                    } else {
                        "file"
                    };
                    v.c.glyph(
                        style::glyph(glyph),
                        size * 0.8,
                        x + w / 2.,
                        at[1] + size / 2.,
                        0xffffffff,
                    );
                }
            }
        }
        // Any picture can be behind the name.
        let name = v.c.block(v.font(FONT_CAPTION, 600), &entry.name, w - 4., 2);
        let below = at[1] + size + 4.;
        for (dx, dy) in [(1., 1.), (-1., 1.), (1., -1.), (-1., -1.), (0., 1.5)] {
            v.c.centred(&name, x + 2. + dx, below + dy, w - 4., 0xa0000000);
        }
        v.c.centred(&name, x + 2., below, w - 4., 0xffffffff);
    }

    /// Draws a widget, or only tells how high it is. Those with nothing to say are left out.
    fn widget(&self, v: &View, name: &str, [x, y]: [f64; 2], draw: bool) -> Option<f64> {
        let role = |name: &str| self.settings.role(name);
        let inner = WIDE - 2. * SPACE_MD;
        let left = x + SPACE_MD;
        let (body, small) = (v.height(FONT_BODY), v.height(FONT_CAPTION));
        match name {
            "clock" => {
                let now = style::now();
                let time = v.c.line(
                    v.font(56., 700),
                    &style::time(&self.settings.shell.time_format),
                    Some(inner),
                );
                let date = v.c.line(
                    v.font(FONT_TITLE, 400),
                    &style::date(&self.settings.shell.date_format, now),
                    Some(inner),
                );
                let tall = time.h + date.h + 2. * SPACE_MD;
                if draw {
                    v.card([x, y, WIDE, tall], 1.);
                    v.c.write(
                        &time,
                        x + (WIDE - time.w) / 2.,
                        y + SPACE_MD,
                        role("primary"),
                    );
                    v.c.write(
                        &date,
                        x + (WIDE - date.w) / 2.,
                        y + SPACE_MD + time.h,
                        role("on_surface"),
                    );
                }
                Some(tall)
            }
            "weather" => {
                let weather = self.center.feed.weather.as_ref()?;
                let tall = 48. + 2. * SPACE_MD;
                if draw {
                    let (glyph, degrees) = weather.now(self.settings);
                    v.card([x, y, WIDE, tall], 1.);
                    v.badge([left, y + SPACE_MD, 48.], glyph, role("primary"), false);
                    let (from, room) = (left + 48. + SPACE_MD, inner - 48. - SPACE_MD);
                    let middle = y + tall / 2.;
                    v.text(
                        &degrees,
                        (22., 700),
                        from,
                        middle - small / 2.,
                        room,
                        role("on_surface"),
                    );
                    v.text(
                        &weather.place,
                        (FONT_CAPTION, 400),
                        from,
                        middle + 14.,
                        room,
                        role("on_surface_variant"),
                    );
                }
                Some(tall)
            }
            "events" => {
                let list = today(self.center);
                let count = list.len().min(4);
                let row = body + small + SPACE_SM;
                let tall = body + 2. * SPACE_MD + SPACE_SM + row * count.max(1) as f64 - SPACE_SM;
                if !draw {
                    return self.settings.calendar.enabled.then_some(tall);
                }
                v.card([x, y, WIDE, tall], 1.);
                v.text(
                    "Today",
                    (FONT_BODY, 700),
                    left,
                    y + SPACE_MD + body / 2.,
                    inner,
                    role("primary"),
                );
                let mut at = y + SPACE_MD + body + SPACE_SM;
                if count == 0 {
                    v.text(
                        "Nothing more today",
                        (FONT_BODY, 400),
                        left,
                        at + body / 2.,
                        inner,
                        role("on_surface_variant"),
                    );
                }
                for e in &list[..count] {
                    let when = if e.all_day {
                        "All day".into()
                    } else {
                        style::time_at(&self.settings.calendar.event_time_format, e.start)
                    };
                    v.text(
                        e.title,
                        (FONT_BODY, 600),
                        left,
                        at + body / 2.,
                        inner,
                        role("on_surface"),
                    );
                    v.text(
                        &when,
                        (FONT_CAPTION, 400),
                        left,
                        at + body + small / 2.,
                        inner,
                        role("on_surface_variant"),
                    );
                    at += row;
                }
                Some(tall)
            }
            _ => None,
        }
    }
}

impl Shell {
    /// Whether anything is on the desktop.
    pub fn has_desk(&self) -> bool {
        let widgets = &self.settings.desktop_widgets;
        self.settings.desktop_icons.enabled || widgets.enabled && !widgets.show.is_empty()
    }

    /// Looks for new files and other reasons to draw the desktop again.
    pub fn poll_desk(&mut self) {
        if !self.has_desk() {
            return;
        }
        let mut seen = format!(
            "{:?}{:?}",
            self.settings.desktop_icons, self.settings.desktop_widgets
        );
        if self.settings.desktop_icons.enabled {
            if self.desk.folder.as_os_str().is_empty() {
                let home = std::env::home_dir().unwrap_or_default();
                let config = std::env::var_os("XDG_CONFIG_HOME")
                    .map_or_else(|| home.join(".config"), PathBuf::from);
                let text =
                    std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
                self.desk.folder = folder(&text, &home);
            }
            let changed = std::fs::metadata(&self.desk.folder)
                .and_then(|m| m.modified())
                .ok();
            if self.desk.changed != changed || changed.is_none() && !self.desk.entries.is_empty() {
                self.desk.changed = changed;
                self.desk.entries = read(&self.desk.folder);
            }
            seen += &format!("{changed:?}{:?}", self.desk.chosen);
        }
        let widgets = &self.settings.desktop_widgets;
        if widgets.enabled {
            let shows = |name: &str| widgets.show.iter().any(|w| w == name);
            if shows("weather") {
                self.center.feed.update_weather(&self.settings);
                seen += &format!(
                    "{:?}",
                    self.center
                        .feed
                        .weather
                        .as_ref()
                        .map(|w| w.now(&self.settings))
                );
            }
            if shows("events") {
                seen += &format!("{:?}", today(&self.center));
            }
            seen += &style::date("%F %R", style::now());
        }
        if self.desk.seen != seen {
            self.desk.seen = seen;
            self.desk_dirty();
        }
    }

    pub fn desk_dirty(&mut self) {
        for s in self.surfaces.iter_mut().filter(|s| s.kind == Kind::Desk) {
            s.dirty = true;
        }
    }

    /// Clicks on the desktop. Tells whether the event was on it.
    pub fn desk_pointer(&mut self, event: &PointerEvent) -> bool {
        let Some(s) = self
            .surfaces
            .iter()
            .find(|s| s.kind == Kind::Desk && s.layer.wl_surface() == &event.surface)
        else {
            return false;
        };
        let PointerEventKind::Press { button, serial, .. } = event.kind else {
            return !matches!(event.kind, PointerEventKind::Enter { .. });
        };
        let area = [f64::from(s.size.0), f64::from(s.size.1)];
        let icons = self.settings.desktop_icons.enabled;
        let size = self.settings.desktop_icons.size.clamp(32., 128.);
        let widgets = &self.settings.desktop_widgets;
        let right = widgets.enabled && widgets.corner.ends_with("left");
        let (x, y) = event.position;
        let hit = self
            .desk
            .entries
            .iter()
            .enumerate()
            .filter(|_| icons)
            .find(|(i, _)| {
                cell(*i, area, size, right).is_some_and(|r| super::draw::inside(r, x, y))
            })
            .map(|(_, e)| (e.path.clone(), e.what));
        self.serial = Some(serial);
        if self.panel.is_some() {
            self.close();
        }
        let path = hit.as_ref().map(|h| h.0.clone());
        let again = path.is_some()
            && self.desk.chosen == path
            && self
                .desk
                .clicked
                .is_some_and(|at| at.elapsed() < Duration::from_millis(400));
        self.desk.chosen.clone_from(&path);
        self.desk.clicked = None;
        match (button, path) {
            (0x110, Some(path)) if again => self.desk_act(Act::Open(path)),
            (0x110, _) => self.desk.clicked = Some(Instant::now()),
            (0x111, path) => {
                let act = |label: &str, glyph, act| popup::Row {
                    glyph,
                    ..popup::Row::text(label, Some(Action::Desk(act)))
                };
                let mut rows = vec![];
                match path {
                    Some(path) => rows.extend([
                        act("Open", "external-link", Act::Open(path.clone())),
                        act("Move to Trash", "trash", Act::Trash(path)),
                    ]),
                    None => {
                        if icons {
                            rows.extend([
                                act("New Folder", "folder-plus", Act::NewFolder),
                                act(
                                    "Open Desktop Folder",
                                    "folder",
                                    Act::Open(self.desk.folder.clone()),
                                ),
                                popup::Row::rule(),
                            ]);
                        }
                        let say = |label: &str, glyph, line| popup::Row {
                            glyph,
                            ..popup::Row::text(label, Some(Action::Message(line)))
                        };
                        rows.extend([
                            say("Change Wallpaper", "photo", "settings-open wallpapers"),
                            say("Desktop Settings", "settings", "settings-open desktop"),
                        ]);
                    }
                }
                self.open_menu(&event.surface, (x, y), 2., 0., 200., rows, None);
            }
            _ => (),
        }
        self.poll_desk();
        true
    }

    pub fn desk_act(&mut self, act: Act) {
        match act {
            Act::Open(path) => {
                let what = self
                    .desk
                    .entries
                    .iter()
                    .find(|e| e.path == path)
                    .map(|e| e.what);
                match what {
                    Some(What::App(true)) => {
                        let spawned = std::process::Command::new("gio")
                            .arg("launch")
                            .arg(&path)
                            .envs(super::templates::environment())
                            .stdin(std::process::Stdio::null())
                            .spawn();
                        match spawned {
                            Ok(child) => crate::push_child(child),
                            Err(error) => {
                                self.notify("Could not start this".into(), format!("gio: {error}"))
                            }
                        }
                    }
                    Some(What::App(false)) => self.notify(
                        "This starter is not trusted".into(),
                        format!(
                            "If you know where it is from, allow it to run with: chmod +x '{}'",
                            path.display()
                        ),
                    ),
                    _ => self.open_file(&path),
                }
            }
            Act::Trash(path) => self.work(
                move || {
                    super::feed::exec(
                        &[
                            "gio".into(),
                            "trash".into(),
                            "--".into(),
                            path.to_string_lossy().into(),
                        ],
                        None,
                        20,
                    )
                },
                |shell, done| {
                    if let Err(error) = done {
                        shell.notify("Could not move this to the trash".into(), error);
                    }
                    shell.poll_desk();
                },
            ),
            Act::NewFolder => {
                let path = free(&self.desk.folder, "New Folder");
                match std::fs::create_dir(&path) {
                    Ok(()) => self.desk.chosen = Some(path),
                    Err(error) => self.notify("Could not make a folder".into(), error.to_string()),
                }
                self.poll_desk();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_folder_is_never_the_home_folder() {
        let home = Path::new("/home/kim");
        assert_eq!(
            folder("XDG_DESKTOP_DIR=\"$HOME/Bureau\"\n", home),
            home.join("Bureau")
        );
        assert_eq!(
            folder("XDG_DESKTOP_DIR=\"/data/desk\"", home),
            Path::new("/data/desk")
        );
        for text in ["", "XDG_DESKTOP_DIR=\"$HOME/\"", "XDG_DESKTOP_DIR=\"desk\""] {
            assert_eq!(folder(text, home), home.join("Desktop"), "{text}");
        }
    }

    #[test]
    fn icons_fill_columns_and_stay_on_the_screen() {
        let area = [1000., 500.];
        let all: Vec<_> = (0..200).map_while(|i| cell(i, area, 56., false)).collect();
        assert_eq!(
            (all.len(), all[1][0], all[4][0]),
            (36, all[0][0], all[0][0] + 104.)
        );
        assert!(
            all.iter()
                .all(|r| r[0] + r[2] <= 1000. && r[1] + r[3] <= 500.)
        );
        assert!(cell(0, area, 56., true).unwrap()[0] > 800.);
    }

    #[test]
    fn files_are_listed_and_downloaded_starters_do_not_run() {
        let dir = std::env::temp_dir().join(format!("rougarou-desk-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Zoo")).unwrap();
        for (name, mode) in [("a.desktop", 0o644), ("b.desktop", 0o755)] {
            std::fs::write(
                dir.join(name),
                "[Desktop Entry]\nName=Safe File.pdf\nExec=x\n",
            )
            .unwrap();
            std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(mode))
                .unwrap();
        }
        std::fs::write(dir.join("pic.png"), "").unwrap();
        std::fs::write(dir.join(".hidden"), "").unwrap();
        let found: Vec<_> = read(&dir).into_iter().map(|e| (e.name, e.what)).collect();
        assert_eq!(free(&dir, "Zoo"), dir.join("Zoo 2"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            found,
            [
                ("Zoo".into(), What::Folder),
                ("a.desktop".into(), What::App(false)),
                ("pic.png".into(), What::Picture),
                ("Safe File.pdf".into(), What::App(true)),
            ]
        );
    }
}
