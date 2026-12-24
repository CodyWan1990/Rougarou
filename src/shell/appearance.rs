use super::{settings::{self, Settings}, Value};
use std::{fs, path::{Path, PathBuf}};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Themes {
    pub presets: Vec<Preset>,
    pub applied: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Preset {
    pub id: String,
    pub title: String,
    /// Empty when its colours do not come from a bundled palette.
    pub palette: String,
    pub wallpapers: Vec<PathBuf>,
    pub index: usize,
    pub screenshot: Option<PathBuf>,
}

fn adjacent(current: Option<usize>, count: usize, direction: &str) -> Option<usize> {
    if count == 0 { return None; }
    Some(match direction {
        "previous" => (current.unwrap_or(0) + count - 1) % count,
        "random" => {
            use std::hash::{BuildHasher, RandomState};
            // A random offset avoids immediately repeating the current wallpaper.
            let n = RandomState::new().hash_one(current);
            (current.unwrap_or(count - 1) + 1 + n as usize % (count - usize::from(current.is_some())).max(1)) % count
        }
        _ => current.map_or(0, |i| (i + 1) % count),
    })
}

pub fn image_file(path: &Path) -> bool {
    path.is_absolute() && path.extension().is_some_and(|s| matches!(s.to_string_lossy().to_ascii_lowercase().as_str(),"jpg"|"jpeg"|"png"|"webp"|"bmp"|"gif"|"tif"|"tiff"|"jxl")) && path.is_file()
}

impl Themes {
    /// The theme Rougarou comes with.
    pub const DEFAULT: &str = "rougarou";

    pub fn read(doc: &Value) -> Self {
        let mut themes = Self {
            applied: doc["lastAppliedId"].as_str().unwrap_or_default().into(),
            presets: Vec::new(),
        };
        for item in doc["themes"].as_array().into_iter().flatten() {
            let title = item["title"].as_str().unwrap_or_default();
            let id = item["id"].as_str().filter(|s| !s.is_empty()).unwrap_or(title);
            if id.is_empty() || themes.presets.iter().any(|p| p.id == id) { continue; }
            let mut wallpapers: Vec<PathBuf> = item["wallpapers"].as_array().into_iter().flatten()
                .filter_map(Value::as_str).filter(|s| !s.is_empty()).map(PathBuf::from).collect();
            if wallpapers.is_empty() && let Some(path) = item["wallpaperPath"].as_str().filter(|s| !s.is_empty()) {
                wallpapers.push(path.into());
            }
            let index = item["wallpaperIndex"].as_u64().filter(|i| *i < wallpapers.len() as u64).unwrap_or(0) as usize;
            let palette = match item["source"].as_str() {
                None | Some("builtin") => item["palette"].as_str().unwrap_or_default(),
                _ => "",
            };
            themes.presets.push(Preset { id: id.into(), title: title.into(), palette: palette.into(), wallpapers, index,
                screenshot: item["screenshotPath"].as_str().filter(|s| !s.is_empty()).map(PathBuf::from) });
        }
        themes
    }

    /// Puts the look Rougarou comes with first, unless a saved theme took its place.
    pub fn offer_default(&mut self, applied: bool) {
        if !self.presets.iter().any(|p| p.id == Self::DEFAULT) {
            self.presets.insert(0, Preset { id: Self::DEFAULT.into(), title: "Rougarou".into(), palette: settings::DEFAULT_PALETTE.into(),
                wallpapers: vec![settings::asset("rougarou-default-bg.png")], index: 0, screenshot: None });
        }
        if applied { self.applied = Self::DEFAULT.into(); }
    }

    pub fn current(&self) -> Option<&Preset> { self.presets.iter().find(|p| p.id == self.applied) }

    /// Remembers which theme is applied and which of its wallpapers shows, keeping everything else in the file.
    pub fn save(&self) -> super::Result<()> { Self::edit(|doc| self.record(doc)) }

    /// Changes the file with the saved themes. One that cannot be read is left alone.
    pub fn edit(change: impl FnOnce(&mut Value)) -> super::Result<()> {
        let path = settings::root("STATE", ".local/state")?.join("themes.json");
        let mut doc: Value = match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => serde_json::json!({"version": 1, "themes": []}),
            Err(error) => return Err(error.into()),
        };
        change(&mut doc);
        Ok(crate::config::editor::write(&path, &serde_json::to_string_pretty(&doc)?)?)
    }

    /// Whether a saved entry goes by this id.
    fn is(item: &Value, id: &str) -> bool { item["id"].as_str().filter(|s| !s.is_empty()).or(item["title"].as_str()) == Some(id) }

    /// Saves colours and a picture under a name and applies them. A theme of that name keeps its other pictures.
    pub fn keep(doc: &mut Value, name: &str, palette: &str, picture: &Path) {
        if !doc["themes"].is_array() { doc["themes"] = serde_json::json!([]); }
        let themes = doc["themes"].as_array_mut().expect("made above");
        let same = |item: &Value| item["title"].as_str().filter(|t| !t.is_empty()).or(item["id"].as_str()).is_some_and(|t| t.to_lowercase() == name.to_lowercase());
        let i = themes.iter().position(same).unwrap_or_else(|| {
            let slug = name.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("-");
            let slug = if slug.is_empty() { "theme".into() } else { slug };
            let id = (1..).map(|n| if n == 1 { slug.clone() } else { format!("{slug}-{n}") }).find(|id| !themes.iter().any(|t| Self::is(t, id))).expect("numbers do not run out");
            themes.push(serde_json::json!({"id": id, "title": name}));
            themes.len() - 1
        });
        let item = &mut themes[i];
        let (picture, mut all) = (Value::from(picture.to_string_lossy()), item["wallpapers"].as_array().cloned().unwrap_or_default());
        if all.is_empty() && item["wallpaperPath"].as_str().is_some_and(|p| !p.is_empty()) { all.push(item["wallpaperPath"].clone()); }
        // An older picture of the theme no longer shows how it looks.
        for (key, value) in [("source", "builtin".into()), ("palette", palette.into()), ("screenshotPath", "".into())] { item[key] = value; }
        let at = all.iter().position(|p| *p == picture).unwrap_or_else(|| { all.push(picture); all.len() - 1 });
        (item["wallpapers"], item["wallpaperIndex"]) = (all.into(), at.into());
        let id = item["id"].as_str().filter(|s| !s.is_empty()).or(item["title"].as_str()).unwrap_or_default().to_owned();
        doc["lastAppliedId"] = id.into();
    }

    pub fn rename(doc: &mut Value, id: &str, name: &str) {
        let Some(item) = doc["themes"].as_array_mut().and_then(|list| list.iter_mut().find(|t| Self::is(t, id))) else { return };
        // One that was only known by its title keeps that as its id.
        (item["id"], item["title"]) = (id.into(), name.into());
    }

    pub fn remove(doc: &mut Value, id: &str) {
        if let Some(list) = doc["themes"].as_array_mut() { list.retain(|t| !Self::is(t, id)); }
        if doc["lastAppliedId"] == id { doc["lastAppliedId"] = "".into(); }
    }

    /// A name like this one that no theme has.
    pub fn free(&self, name: &str) -> String {
        (1..).map(|n| if n == 1 { name.to_owned() } else { format!("{name} {n}") }).find(|name| !self.presets.iter().any(|p| p.name().to_lowercase() == name.to_lowercase())).expect("numbers do not run out")
    }

    fn record(&self, doc: &mut Value) {
        doc["lastAppliedId"] = self.applied.clone().into();
        let Some(preset) = self.current() else { return };
        for item in doc["themes"].as_array_mut().into_iter().flatten() {
            if Self::is(item, &preset.id) { item["wallpaperIndex"] = preset.index.into(); return; }
        }
    }

    fn find(&self, query: &str) -> Option<usize> {
        let q = query.trim().to_lowercase();
        if q.is_empty() { return None; }
        if let Some(i) = self.presets.iter().position(|p| p.id.to_lowercase() == q)
            .or_else(|| self.presets.iter().position(|p| p.title.to_lowercase() == q)) {
            return Some(i);
        }
        let mut matches = self.presets.iter().enumerate()
            .filter(|(_, p)| p.title.to_lowercase().contains(&q) || p.id.to_lowercase().contains(&q));
        let (i, _) = matches.next()?;
        matches.next().is_none().then_some(i)
    }

    pub fn list(&self) -> String {
        if self.presets.is_empty() { return "(no saved themes)\n".into(); }
        self.presets.iter().map(|p| format!("{} {}\t{}\n", if p.id == self.applied { "*" } else { " " }, p.id, p.title)).collect()
    }
}

pub struct Choice {
    pub label: String,
    pub command: String,
    pub swatches: Option<[u32; 3]>,
}

impl Settings {
    pub fn wallpaper_dir(&self) -> Option<PathBuf> {
        self.wall_dirs[if self.light { 1 } else { 2 }].clone()
            .or_else(|| self.wall_dirs[0].clone())
            // The bundled wallpaper sits among the program's own files.
            .or_else(|| self.wallpaper.as_ref().filter(|p| **p != settings::asset("rougarou-default-bg.png"))?.parent().map(Path::to_owned))
            .or_else(|| std::env::home_dir().map(|p| p.join("Pictures")))
    }

    /// The folder with a monitor's own pictures, or the general one.
    pub fn wallpaper_dir_of(&self, output: Option<&str>) -> Option<PathBuf> {
        let own = output.filter(|_| self.wall.per_monitor_directories).and_then(|name| self.wall.monitor.get(name)).and_then(|m| {
            [if self.light { &m.directory_light } else { &m.directory_dark }, &m.directory].into_iter().find(|d| !d.is_empty())
        });
        own.map(|d| settings::expand(d)).or_else(|| self.wallpaper_dir())
    }

    fn wallpapers(&self, output: Option<&str>) -> Vec<PathBuf> {
        let mut paths = self.wallpaper_dir_of(output).map(|d| super::wallpapers::pictures(&d, self.wall.automation.recursive)).unwrap_or_default();
        paths.sort();
        paths
    }

    /// Moves on to the `next`, `previous` or a `random` picture, for each of these outputs if they have folders of their own.
    pub fn turn(&mut self, how: &str, outputs: &[String]) -> Result<(), &'static str> {
        let pick = |s: &Self, output: Option<&str>, now: Option<&PathBuf>| {
            let paths = s.wallpapers(output);
            adjacent(paths.iter().position(|p| Some(p) == now), paths.len(), how).map(|i| paths[i].clone())
        };
        if self.wall.per_monitor_directories {
            let next: Vec<_> = outputs.iter().filter_map(|name| Some((name.clone(), pick(self, Some(name), self.walls.get(name).or(self.wallpaper.as_ref()))?))).collect();
            if next.is_empty() { return Err("no wallpapers in these directories"); }
            self.walls.extend(next);
        } else {
            self.wallpaper = Some(pick(self, None, self.wallpaper.as_ref()).ok_or("no wallpapers in this directory")?);
            self.walls.clear();
        }
        Ok(())
    }

    pub fn browse(&self, panel: &str) -> Vec<Choice> {
        if panel == "wallpapers" {
            return self.wallpapers(None).into_iter().filter_map(|path| {
                Some(Choice { label: path.file_name()?.to_str()?.into(), command: format!("wallpaper-set {}", path.to_str()?), swatches: None })
            }).collect();
        }
        let swatches = |name: &str| settings::palette(name).ok().map(|data| {
            ["mPrimary", "mSecondary", "mTertiary"].map(|key| settings::color(&data, self.light, key, 0xff808080))
        });
        let mut rows: Vec<_> = self.themes.presets.iter().map(|p| {
            let label = if p.title.is_empty() { &p.id } else { &p.title };
            Choice { label: format!("Saved    {label}"), command: format!("theme-apply {}", p.id), swatches: swatches(&p.palette) }
        }).collect();
        let mut palettes = Vec::new();
        if let Some(dir) = settings::asset("palettes/One.json").parent()
            && let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().is_some_and(|s| s == "json") && let Some(name) = path.file_stem().and_then(|s| s.to_str()) {
                    palettes.push(Choice { label: name.into(), command: format!("color-scheme-set builtin {name}"), swatches: swatches(name) });
                }
            }
        }
        palettes.sort_by(|a,b| a.label.cmp(&b.label));
        rows.extend(palettes);
        rows
    }

    pub fn appearance(&mut self, line: &str) -> Result<(), &'static str> {
        let (cmd, arg) = line.trim().split_once(char::is_whitespace).unwrap_or((line.trim(), ""));
        let current = self.themes.presets.iter().position(|p| p.id == self.themes.applied);
        match cmd {
            "color-scheme-set" => {
                let name = arg.trim().strip_prefix("builtin ").ok_or("expected builtin palette")?.trim();
                self.palette = Some(settings::palette(name).map_err(|_| "unknown palette")?);
                self.palette_name = name.into();
                self.themes.applied.clear();
            }
            "theme-apply" | "theme-next" | "theme-previous" => {
                let index = if cmd == "theme-apply" { self.themes.find(arg) }
                    else { adjacent(current, self.themes.presets.len(), cmd.trim_start_matches("theme-")) }.ok_or("unknown or ambiguous theme")?;
                let preset = &self.themes.presets[index];
                let palette = settings::palette(&preset.palette).map_err(|_| "This theme takes its colors from its picture, which doesn't work yet. Pick colors and save the look under the same name.")?;
                if let Some(path) = preset.wallpapers.get(preset.index) {
                    if !image_file(path) { return Err("theme wallpaper must be an available image"); }
                    self.wallpaper = Some(path.clone());
                }
                self.palette = Some(palette);
                self.palette_name.clone_from(&preset.palette);
                self.themes.applied.clone_from(&preset.id);
            }
            "theme-wallpaper-next" | "theme-wallpaper-previous" | "theme-wallpaper-random" | "theme-wallpaper-show" => {
                let preset = &mut self.themes.presets[current.ok_or("no applied theme")?];
                let i = if cmd == "theme-wallpaper-show" { arg.trim().parse().ok().filter(|i| *i < preset.wallpapers.len()) } else { adjacent(Some(preset.index), preset.wallpapers.len(), cmd.trim_start_matches("theme-wallpaper-")) }.ok_or("no theme wallpapers")?;
                if !image_file(&preset.wallpapers[i]) { return Err("theme wallpaper must be an available image"); }
                preset.index = i;
                self.wallpaper = Some(preset.wallpapers[i].clone());
            }
            "wallpaper-default" => self.wallpaper = None,
            "wallpaper-set" => {
                let path = PathBuf::from(arg.trim_start());
                if !image_file(&path) { return Err("expected an absolute image file path"); }
                self.wallpaper = Some(path);
            }
            "wallpaper-next" | "wallpaper-previous" | "wallpaper-random" => {
                self.turn(cmd.trim_start_matches("wallpaper-"), &[])?;
            }
            _ => return Err("unsupported appearance command"),
        }
        Ok(())
    }
}

#[test]
fn the_default_look_is_always_a_theme() {
    let mut s = Settings::read("theme.builtin='Nord'");
    s.themes = Themes::read(&serde_json::json!({"lastAppliedId":"mine","themes":[{"id":"mine","palette":"One"}]}));
    s.themes.offer_default(false);
    s.themes.offer_default(false);
    assert_eq!((s.themes.presets.len(), s.themes.applied.as_str()), (2, "mine"));
    s.appearance("theme-apply rougarou").unwrap();
    assert_eq!((s.palette_name.as_str(), s.wallpaper.clone()), (settings::DEFAULT_PALETTE, Some(settings::asset("rougarou-default-bg.png"))));
    assert_ne!(s.wallpaper_dir().as_deref(), settings::asset("rougarou-default-bg.png").parent());
    let mut new = Themes::default();
    new.offer_default(true);
    assert_eq!(new.current().unwrap().name(), "Rougarou");
}

#[test]
fn looks_are_saved_updated_renamed_and_removed() {
    let mut doc = serde_json::json!({"version": 1, "extra": 1, "themes": [{"title": "Old One", "palette": "x", "source": "wallpaper", "wallpaperPath": "/a.png", "own": 2}]});
    Themes::keep(&mut doc, "Night Owl!", "Nord", Path::new("/n.png"));
    Themes::keep(&mut doc, "night-owl", "One", Path::new("/n.png"));
    let themes = Themes::read(&doc);
    assert_eq!(themes.presets.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["Old One", "night-owl", "night-owl-2"]);
    assert_eq!((themes.applied.as_str(), themes.free("night owl!"), themes.free("New")), ("night-owl-2", "night owl! 2".into(), "New".into()));
    // Saving over one keeps its pictures and what else is in the file.
    Themes::keep(&mut doc, "old one", "Nord", Path::new("/b.png"));
    let old = Themes::read(&doc).current().unwrap().clone();
    assert_eq!((old.palette.as_str(), old.index, old.wallpapers.len()), ("Nord", 1, 2));
    assert_eq!((&doc["themes"][0]["own"], &doc["extra"]), (&2.into(), &1.into()));
    Themes::rename(&mut doc, "Old One", "New One");
    assert_eq!(Themes::read(&doc).current().unwrap().name(), "New One");
    Themes::remove(&mut doc, "Old One");
    let left = Themes::read(&doc);
    assert_eq!((left.presets.len(), left.applied.as_str()), (2, ""));
}

#[test]
fn saved_theme_lookup_and_atomic_apply() {
    let mut s = Settings::read("theme.builtin='One'");
    let path = settings::asset("rougarou-default-bg.png");
    s.themes = Themes::read(&serde_json::json!({"themes":[
        {"id":"ocean","title":"Blue Ocean","palette":"Nord","wallpaperPath":path},
        {"id":"sky","title":"Blue Sky","palette":"One","wallpapers":["/missing.png"]}
    ]}));
    assert!(s.appearance("theme-apply blue").is_err());
    s.appearance("theme-apply OCE").unwrap();
    assert!(s.themes.list().starts_with("* ocean"));
    assert_eq!(s.wallpaper, Some(path));
    // The picture is already the general one, but monitors with their own still need it.
    assert!(s.for_every_monitor(&s, "theme-apply") && !s.for_every_monitor(&s, "color-scheme-set"));
    s.appearance("theme-wallpaper-next").unwrap();
    s.appearance("theme-wallpaper-show 0").unwrap();
    assert!(s.appearance("theme-wallpaper-show 1").is_err());
    let mut doc = serde_json::json!({"lastAppliedId":"sky","extra":1,"themes":[{"id":"sky","wallpaperIndex":3},{"id":"ocean","wallpaperIndex":3}]});
    s.themes.record(&mut doc);
    assert_eq!(doc, serde_json::json!({"lastAppliedId":"ocean","extra":1,"themes":[{"id":"sky","wallpaperIndex":3},{"id":"ocean","wallpaperIndex":0}]}));
    assert!(s.appearance("theme-next").is_err());
    assert_eq!(s.palette_name, "Nord");
    assert!(s.browse("themes").iter().any(|choice| choice.label == "One" && choice.swatches.is_some()));
    assert_eq!(adjacent(None, 0, "next"), None);
    assert_eq!(adjacent(Some(0), 3, "previous"), Some(2));
    assert_eq!(adjacent(Some(2), 3, "next"), Some(0));
    assert_ne!(adjacent(Some(1), 3, "random"), Some(1));
}

#[test]
fn monitors_with_folders_of_their_own_turn_on_their_own() {
    let dir = crate::dirs::Tree::new("own walls");
    let bundled = settings::asset("rougarou-default-bg.png");
    for name in ["all/1.png", "all/deep/2.png", "own/3.png", "own/4.png"] {
        fs::create_dir_all(dir.join(name).parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&bundled, dir.join(name)).unwrap();
    }
    let mut s = Settings::read(&format!("[wallpaper]\ndirectory='{0}/all'\nautomation.recursive=true\nmonitor.B.directory='{0}/own'", dir.display()));
    let names = ["A".to_owned(), "B".to_owned()];
    s.turn("next", &names).unwrap();
    s.turn("next", &names).unwrap();
    assert_eq!((s.wallpaper.clone(), s.walls.len()), (Some(dir.join("all/deep/2.png")), 0));
    s.wall.per_monitor_directories = true;
    s.turn("next", &names).unwrap();
    assert_eq!((&s.walls["A"], &s.walls["B"]), (&dir.join("all/1.png"), &dir.join("own/3.png")));
    s.turn("next", &names).unwrap();
    assert_eq!((&s.walls["A"], &s.walls["B"]), (&dir.join("all/deep/2.png"), &dir.join("own/4.png")));
}

#[test]
fn wallpaper_directories_follow_mode_and_preserve_paths_with_spaces() {
    let mut s = Settings::read("wallpaper.directory_light='/missing/empty'");
    let bundled = settings::asset("rougarou-default-bg.png");
    s.wall_dirs[0] = bundled.parent().map(Path::to_owned);
    s.appearance("wallpaper-next").unwrap();
    assert_eq!(s.wallpaper.as_ref(), Some(&bundled));
    s.light = true;
    assert!(s.appearance("wallpaper-previous").is_err());
    assert_eq!(s.wallpaper.as_ref(), Some(&bundled));
    let dir = crate::dirs::Tree::new("a wallpaper");
    let path = dir.join("a b.png");
    std::os::unix::fs::symlink(&bundled, &path).unwrap();
    s.appearance(&format!("wallpaper-set {}", path.display())).unwrap();
    assert_eq!(s.wallpaper, Some(path));
}
