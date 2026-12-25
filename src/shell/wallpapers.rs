//! The pictures to choose a wallpaper from: a folder, sorted and searched, with the favourites first.
use super::{appearance::image_file, preferences::Change, *};
use std::{
    cmp::Ordering,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Name in the state file, glyph and description.
pub const SORTS: [(&str, &str, &str); 5] = [
    ("name_asc", "sort-a-z", "By name (A-Z)"),
    ("name_desc", "sort-z-a", "By name (Z-A)"),
    ("date_asc", "sort-ascending-2", "Oldest first"),
    ("date_desc", "sort-descending-2", "Newest first"),
    ("random", "arrows-random", "Shuffled"),
];
/// Folders are read while the window waits, so there is an end to it.
const MOST: usize = 5000;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub folder: bool,
    modified: Option<SystemTime>,
}

impl Entry {
    fn new(path: PathBuf, folder: bool) -> Self {
        let modified = path.metadata().and_then(|m| m.modified()).ok();
        Self {
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            path,
            folder,
            modified,
        }
    }
}

#[derive(Default)]
pub struct Browser {
    /// The root folder and those opened from it.
    pub folders: Vec<PathBuf>,
    found: Vec<Entry>,
    pub shown: Vec<Entry>,
    /// Pictures of the folders below, too.
    pub flatten: bool,
    pub sort: usize,
    seed: u64,
    pub query: String,
}

fn state_file() -> Result<PathBuf> {
    Ok(settings::root("STATE", ".local/state")?.join("state.toml"))
}

/// The images and folders in a folder, or with `flatten` the images anywhere below it.
fn scan(folder: &Path, flatten: bool) -> Vec<Entry> {
    let (mut found, mut left) = (vec![], vec![folder.to_path_buf()]);
    while let Some(dir) = left.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if found.len() >= MOST {
                return found;
            }
            if entry.file_name().as_encoded_bytes().starts_with(b".") {
                continue;
            }
            let path = entry.path();
            if image_file(&path) {
                found.push(Entry::new(path, false));
            }
            // Links are not followed when going deeper: they can lead back up.
            else if flatten {
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    left.push(path);
                }
            } else if path.is_dir() {
                found.push(Entry::new(path, true));
            }
        }
    }
    found
}

/// The images in a folder, and with `deep` those below it.
pub fn pictures(folder: &Path, deep: bool) -> Vec<PathBuf> {
    scan(folder, deep)
        .into_iter()
        .filter(|e| !e.folder)
        .map(|e| e.path)
        .collect()
}

/// Compares names without case, and the numbers in them by value.
fn natural(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    let (mut x, mut y) = (a.as_str(), b.as_str());
    loop {
        let (Some(p), Some(q)) = (x.chars().next(), y.chars().next()) else {
            return x.len().cmp(&y.len());
        };
        if p.is_ascii_digit() && q.is_ascii_digit() {
            let number = |s: &str| s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
            let ((n, x2), (m, y2)) = (x.split_at(number(x)), y.split_at(number(y)));
            let (n, m) = (n.trim_start_matches('0'), m.trim_start_matches('0'));
            let order = n.len().cmp(&m.len()).then_with(|| n.cmp(m));
            if order.is_ne() {
                return order;
            }
            (x, y) = (x2, y2);
        } else {
            if p != q {
                return p.cmp(&q);
            }
            (x, y) = (&x[p.len_utf8()..], &y[q.len_utf8()..]);
        }
    }
}

pub fn favorite<'a>(settings: &'a Settings, path: &Path) -> Option<&'a toml::Table> {
    settings
        .favorites
        .iter()
        .find(|f| f["path"].as_str().is_some_and(|p| Path::new(p) == path))
}

/// The wallpaper in use, which is the bundled one until another is chosen.
pub fn on_screen(settings: &Settings, monitor: Option<&String>) -> PathBuf {
    monitor
        .and_then(|m| settings.walls.get(m))
        .or(settings.wallpaper.as_ref())
        .cloned()
        .unwrap_or_else(super::wallpaper::default_asset)
}

impl Browser {
    /// Shows the pictures for a monitor, or for all, the way that was chosen last.
    pub fn open(settings: &Settings, monitor: Option<&str>) -> Self {
        let mut new = Self {
            folders: settings.wallpaper_dir_of(monitor).into_iter().collect(),
            ..Default::default()
        };
        new.configure();
        new.reload(settings);
        new
    }

    fn configure(&mut self) {
        let doc: toml::Value = state_file()
            .ok()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or(toml::Value::Boolean(false));
        let get = |key| doc.get("wallpaper_panel").and_then(|t| t.get(key));
        self.flatten = get("flatten")
            .and_then(toml::Value::as_bool)
            .unwrap_or(false);
        self.sort = get("sort")
            .and_then(toml::Value::as_str)
            .and_then(|s| SORTS.iter().position(|m| m.0 == s))
            .unwrap_or(0);
    }

    pub fn reload(&mut self, settings: &Settings) {
        use std::hash::{BuildHasher, RandomState};
        self.seed = RandomState::new().hash_one(0);
        self.found = self
            .folders
            .last()
            .map(|dir| scan(dir, self.flatten))
            .unwrap_or_default();
        self.filter(settings);
    }

    pub fn filter(&mut self, settings: &Settings) {
        use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
        let query = self.query.trim().to_lowercase();
        let fits = |e: &Entry| query.is_empty() || e.name.to_lowercase().contains(&query);
        // Favourites come first, wherever they are when at the top.
        let here = |path: &Path| match self.folders.as_slice() {
            [_] => true,
            [.., dir] if self.flatten => path.starts_with(dir),
            [.., dir] => path.parent() == Some(dir),
            [] => false,
        };
        let mut pinned: Vec<_> = settings
            .favorites
            .iter()
            .filter_map(|f| f["path"].as_str())
            .map(PathBuf::from)
            .filter(|p| here(p) && image_file(p))
            .map(|p| Entry::new(p, false))
            .filter(fits)
            .collect();
        let mut rest: Vec<_> = self
            .found
            .iter()
            .filter(|e| fits(e) && (e.folder || favorite(settings, &e.path).is_none()))
            .cloned()
            .collect();
        let hasher = BuildHasherDefault::<DefaultHasher>::default();
        let order = |a: &Entry, b: &Entry| {
            b.folder
                .cmp(&a.folder)
                .then_with(|| match self.sort {
                    1 => natural(&b.name, &a.name),
                    2 if !a.folder => a.modified.cmp(&b.modified),
                    3 if !a.folder => b.modified.cmp(&a.modified),
                    4 if !a.folder => hasher
                        .hash_one((self.seed, &a.path))
                        .cmp(&hasher.hash_one((self.seed, &b.path))),
                    _ => Ordering::Equal,
                })
                .then_with(|| natural(&a.name, &b.name))
        };
        pinned.sort_by(order);
        rest.sort_by(order);
        pinned.append(&mut rest);
        self.shown = pinned;
    }

    /// Remembers the order and whether folders are left out for the next time.
    pub fn remember(&self) -> Result<()> {
        let path = state_file()?;
        let mut doc = match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text)?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                toml::Value::Table(Default::default())
            }
            Err(err) => return Err(err.into()),
        };
        crate::config::editor::set(
            &mut doc,
            "wallpaper_panel.flatten",
            Some(self.flatten.into()),
        )?;
        crate::config::editor::set(
            &mut doc,
            "wallpaper_panel.sort",
            Some(SORTS[self.sort].0.into()),
        )?;
        Ok(crate::config::editor::write(
            &path,
            &toml::to_string_pretty(&doc)?,
        )?)
    }
}

/// The favourites with a picture added, or removed if it was one.
pub fn toggled(settings: &Settings, path: &Path) -> Vec<toml::Table> {
    let mut list = settings.favorites.clone();
    let before = list.len();
    list.retain(|f| f["path"].as_str().is_none_or(|p| Path::new(p) != path));
    if list.len() == before {
        let mut entry = toml::Table::new();
        entry.insert("path".into(), path.to_string_lossy().into_owned().into());
        // The one on screen brings its look along.
        if on_screen(settings, None) == path {
            let colors = settings.theme.colors();
            let mode = if settings.auto_mode {
                "auto"
            } else if settings.light {
                "light"
            } else {
                "dark"
            };
            for (key, value) in [
                ("theme_mode", mode),
                ("palette_source", colors.source.as_str()),
                (
                    if colors.source == "custom" {
                        "custom_palette"
                    } else {
                        "builtin_palette"
                    },
                    colors.name.as_str(),
                ),
            ] {
                entry.insert(key.into(), value.into());
            }
        }
        list.push(entry);
    }
    list
}

/// What to save to use a picture, with the look a favourite brings.
pub fn choice(settings: &Settings, path: &Path, monitor: Option<&str>) -> Vec<Change> {
    let key = |key: &str| key.split('.').map(String::from).collect::<Vec<_>>();
    let text = Some(path.to_string_lossy().into_owned().into());
    let mut changes = match monitor {
        Some(name) => vec![(
            vec![
                "wallpaper".into(),
                "outputs".into(),
                name.into(),
                "path".into(),
            ],
            text,
        )],
        // Every monitor: none keeps a picture of its own.
        None => vec![
            (key("wallpaper.default.path"), text),
            (key("wallpaper.outputs"), None),
        ],
    };
    if let Some(kept) = favorite(settings, path) {
        let text = |key: &str| kept.get(key).and_then(toml::Value::as_str);
        if let Some(mode @ ("dark" | "light" | "auto")) = text("theme_mode") {
            changes.push((key("theme.mode"), Some(mode.into())));
        }
        let source = text("palette_source").unwrap_or_default();
        let colors = appearance::Colors::new(
            source,
            text(if source == "custom" {
                "custom_palette"
            } else {
                "builtin_palette"
            })
            .unwrap_or_default(),
        );
        if !source.is_empty() && !colors.is_from_picture() && colors.palette(None).is_some() {
            changes.extend(colors.changes());
        }
    }
    changes
}

#[test]
fn names_sort_by_number_and_favourites_and_folders_come_first() {
    let mut names = ["b10.png", "B2.png", "a.png", "b02.png"];
    names.sort_by(|a, b| natural(a, b));
    assert_eq!(names, ["a.png", "B2.png", "b02.png", "b10.png"]);

    let root = crate::dirs::Tree::new("walls");
    std::fs::create_dir_all(root.join("more")).unwrap();
    for file in [
        "b10.png",
        "B2.png",
        "more/deep.jpg",
        "note.txt",
        ".hidden.png",
    ] {
        std::fs::write(root.join(file), "").unwrap();
    }
    let mut settings = Settings::read("theme.builtin='One'");
    settings.wallpaper = Some(root.join("b10.png"));
    settings.favorites = toggled(&settings, &root.join("b10.png"));
    assert_eq!(
        settings.favorites[0]["builtin_palette"].as_str(),
        Some("One")
    );
    let mut panel = Browser {
        folders: vec![root.to_path_buf()],
        ..Default::default()
    };
    let list = |panel: &Browser| {
        panel
            .shown
            .iter()
            .map(|e| e.name.clone())
            .collect::<Vec<_>>()
    };
    panel.reload(&settings);
    assert_eq!(list(&panel), ["b10.png", "more", "B2.png"]);
    assert_eq!(choice(&settings, &root.join("b10.png"), None).len(), 5);
    assert_eq!(choice(&settings, &root.join("B2.png"), None).len(), 2);
    // One monitor leaves the others alone.
    let one = choice(&settings, &root.join("B2.png"), Some("DP-1"));
    assert_eq!(
        (one.len(), one[0].0.join(".").as_str()),
        (1, "wallpaper.outputs.DP-1.path")
    );
    panel.query = "b2".into();
    panel.filter(&settings);
    assert_eq!(list(&panel), ["B2.png"]);
    panel.query.clear();
    panel.flatten = true;
    panel.reload(&settings);
    assert_eq!(list(&panel), ["b10.png", "B2.png", "deep.jpg"]);
    assert!(toggled(&settings, &root.join("b10.png")).is_empty());
}
