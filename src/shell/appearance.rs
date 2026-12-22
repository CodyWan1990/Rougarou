use super::{settings::{self, Settings}, Value};
use std::{fs, path::{Path, PathBuf}};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Themes {
    presets: Vec<Preset>,
    applied: String,
}

#[derive(Debug, Clone, PartialEq)]
struct Preset {
    id: String,
    title: String,
    palette: String,
    wallpapers: Vec<PathBuf>,
    index: usize,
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

fn image_file(path: &Path) -> bool {
    path.is_absolute() && path.extension().is_some_and(|s| matches!(s.to_string_lossy().to_ascii_lowercase().as_str(),"jpg"|"jpeg"|"png"|"webp"|"bmp"|"gif"|"tif"|"tiff"|"jxl")) && path.is_file()
}

impl Themes {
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
            themes.presets.push(Preset { id: id.into(), title: title.into(), palette: palette.into(), wallpapers, index });
        }
        themes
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
    fn wallpapers(&self) -> Vec<PathBuf> {
        let dir = self.wall_dirs[if self.light { 1 } else { 2 }].clone()
            .or_else(|| self.wall_dirs[0].clone())
            .or_else(|| self.wallpaper.as_ref()?.parent().map(Path::to_owned))
            .or_else(|| std::env::home_dir().map(|p| p.join("Pictures")));
        let mut paths: Vec<_> = dir.and_then(|d| fs::read_dir(d).ok()).into_iter().flatten()
            .filter_map(Result::ok).map(|entry| entry.path()).filter(|p| image_file(p)).collect();
        paths.sort();
        paths
    }

    pub fn browse(&self, panel: &str) -> Vec<Choice> {
        if panel == "wallpapers" {
            return self.wallpapers().into_iter().filter_map(|path| {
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
                let palette = settings::palette(&preset.palette).map_err(|_| "theme needs a supported builtin palette")?;
                if let Some(path) = preset.wallpapers.get(preset.index) {
                    if !image_file(path) { return Err("theme wallpaper must be an available image"); }
                    self.wallpaper = Some(path.clone());
                }
                self.palette = Some(palette);
                self.palette_name.clone_from(&preset.palette);
                self.themes.applied.clone_from(&preset.id);
            }
            "theme-wallpaper-next" | "theme-wallpaper-previous" | "theme-wallpaper-random" => {
                let preset = &mut self.themes.presets[current.ok_or("no applied theme")?];
                let i = adjacent(Some(preset.index), preset.wallpapers.len(), cmd.trim_start_matches("theme-wallpaper-")).ok_or("no theme wallpapers")?;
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
                let paths = self.wallpapers();
                let index = paths.iter().position(|p| Some(p) == self.wallpaper.as_ref());
                let i = adjacent(index, paths.len(), cmd.trim_start_matches("wallpaper-")).ok_or("no wallpapers in this directory")?;
                self.wallpaper = Some(paths[i].clone());
            }
            _ => return Err("unsupported appearance command"),
        }
        Ok(())
    }
}

#[test]
fn saved_theme_lookup_and_atomic_apply() {
    let mut s = Settings::from_values(&toml::from_str("theme.builtin='One'").unwrap()).unwrap();
    let path = settings::asset("paw2-default-bg.png");
    s.themes = Themes::read(&serde_json::json!({"themes":[
        {"id":"ocean","title":"Blue Ocean","palette":"Nord","wallpaperPath":path},
        {"id":"sky","title":"Blue Sky","palette":"One","wallpapers":["/missing.png"]}
    ]}));
    assert!(s.appearance("theme-apply blue").is_err());
    s.appearance("theme-apply OCE").unwrap();
    assert!(s.themes.list().starts_with("* ocean"));
    assert_eq!(s.wallpaper, Some(path));
    s.appearance("theme-wallpaper-next").unwrap();
    assert!(s.appearance("theme-next").is_err());
    assert_eq!(s.palette_name, "Nord");
    assert!(s.browse("themes").iter().any(|choice| choice.label == "One" && choice.swatches.is_some()));
    assert_eq!(adjacent(None, 0, "next"), None);
    assert_eq!(adjacent(Some(0), 3, "previous"), Some(2));
    assert_eq!(adjacent(Some(2), 3, "next"), Some(0));
    assert_ne!(adjacent(Some(1), 3, "random"), Some(1));
}

#[test]
fn wallpaper_directories_follow_mode_and_preserve_paths_with_spaces() {
    let mut s = Settings::from_values(&toml::from_str("wallpaper.directory_light='/missing/empty'").unwrap()).unwrap();
    let bundled = settings::asset("paw2-default-bg.png");
    s.wall_dirs[0] = bundled.parent().map(Path::to_owned);
    s.appearance("wallpaper-next").unwrap();
    assert_eq!(s.wallpaper.as_ref(), Some(&bundled));
    s.light = true;
    assert!(s.appearance("wallpaper-previous").is_err());
    assert_eq!(s.wallpaper.as_ref(), Some(&bundled));
    let path = std::env::temp_dir().join(format!("paw MAX wallpaper {}.png", std::process::id()));
    std::os::unix::fs::symlink(&bundled, &path).unwrap();
    let result = s.appearance(&format!("wallpaper-set {}", path.display()));
    fs::remove_file(&path).unwrap();
    result.unwrap();
    assert_eq!(s.wallpaper, Some(path));
}
