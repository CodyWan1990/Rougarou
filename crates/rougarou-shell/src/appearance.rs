use super::{
    Value, generate,
    preferences::Change,
    settings::{self, Settings},
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Themes {
    pub presets: Vec<Preset>,
    pub applied: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Preset {
    pub id: String,
    pub title: String,
    pub colors: Colors,
    /// Dark, light or by the time of day, unless it leaves that alone.
    pub mode: Option<String>,
    pub wallpapers: Vec<PathBuf>,
    pub index: usize,
    /// Pictures of single monitors, also of those that are not plugged in.
    pub outputs: BTreeMap<String, PathBuf>,
    pub screenshot: Option<PathBuf>,
    /// The bar's settings and the widgets on it.
    pub bar: Option<Value>,
}

/// Where a look's colours come from: `builtin` and `custom` palettes by name, or the `wallpaper` with the style as the name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Colors {
    pub source: String,
    pub name: String,
    /// The monitor whose picture leads, or empty for the general one.
    pub lead: String,
}

impl Colors {
    /// The ones Rougarou starts with.
    pub fn first() -> Self {
        settings::section::<super::look::Theme>(None, "theme")
            .expect("built-in settings")
            .colors()
    }

    pub fn new(source: &str, name: &str) -> Self {
        match source {
            "wallpaper" => Self {
                source: source.into(),
                name: generate::style(name).into(),
                lead: String::new(),
            },
            "custom" => Self {
                source: source.into(),
                name: name.into(),
                lead: String::new(),
            },
            _ => Self {
                source: "builtin".into(),
                name: name.into(),
                lead: String::new(),
            },
        }
    }

    pub fn is_from_picture(&self) -> bool {
        self.source == "wallpaper"
    }

    /// What to call them.
    pub fn title(&self) -> String {
        if !self.is_from_picture() {
            return self.name.clone();
        }
        format!("From wallpaper, {}", self.name)
    }

    /// The palette, taking `picture` when it leads. `None` when there is none, or not yet.
    pub fn palette(&self, picture: Option<&Path>) -> Option<Value> {
        if self.is_from_picture() {
            return generate::of(picture?, &self.name, false);
        }
        settings::palette_from(&self.source, &self.name).ok()
    }

    pub fn changes(&self) -> Vec<Change> {
        let set = |name: &str, value: Option<&str>| {
            (
                vec!["theme".to_string(), name.into()],
                value.map(Into::into),
            )
        };
        let mut all = vec![set("source", Some(&self.source))];
        match self.source.as_str() {
            "wallpaper" => all.extend([
                set("wallpaper_scheme", Some(&self.name)),
                // Also when it is empty, as the user's own file may name one.
                set("wallpaper_monitor", Some(&self.lead)),
            ]),
            "custom" => all.push(set("custom_palette", Some(&self.name))),
            _ => all.push(set("builtin", Some(&self.name))),
        }
        all
    }
}

/// What a change of the look saves: settings, and which saved look is on.
#[derive(Debug, Default)]
pub struct Plan {
    pub changes: Vec<Change>,
    pub themes: Option<Themes>,
}

fn key(key: &str) -> Vec<String> {
    key.split('.').map(String::from).collect()
}

fn picture(path: &Path) -> Option<toml::Value> {
    Some(path.to_string_lossy().into_owned().into())
}

/// One picture for every monitor: none keeps its own.
fn everywhere(path: Option<&Path>) -> Vec<Change> {
    vec![
        (
            key("wallpaper.default.path"),
            picture(path.unwrap_or(Path::new(""))),
        ),
        (key("wallpaper.outputs"), None),
    ]
}

fn there(path: &Path) -> Result<(), String> {
    if image_file(path) {
        Ok(())
    } else {
        Err(format!(
            "The picture {} isn't there any more, so nothing was changed.",
            path.display()
        ))
    }
}

fn adjacent(current: Option<usize>, count: usize, direction: &str) -> Option<usize> {
    if count == 0 {
        return None;
    }
    Some(match direction {
        "previous" => (current.unwrap_or(0) + count - 1) % count,
        "random" => {
            use std::hash::{BuildHasher, RandomState};
            // A random offset avoids immediately repeating the current wallpaper.
            let n = RandomState::new().hash_one(current);
            (current.unwrap_or(count - 1)
                + 1
                + n as usize % (count - usize::from(current.is_some())).max(1))
                % count
        }
        _ => current.map_or(0, |i| (i + 1) % count),
    })
}

pub fn image_file(path: &Path) -> bool {
    path.is_absolute()
        && path.extension().is_some_and(|s| {
            matches!(
                s.to_string_lossy().to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "png" | "webp" | "bmp" | "gif" | "tif" | "tiff" | "jxl"
            )
        })
        && path.is_file()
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
            let id = item["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or(title);
            if id.is_empty() || themes.presets.iter().any(|p| p.id == id) {
                continue;
            }
            let mut wallpapers: Vec<PathBuf> = item["wallpapers"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .collect();
            if wallpapers.is_empty()
                && let Some(path) = item["wallpaperPath"].as_str().filter(|s| !s.is_empty())
            {
                wallpapers.push(path.into());
            }
            let index = item["wallpaperIndex"]
                .as_u64()
                .filter(|i| *i < wallpapers.len() as u64)
                .unwrap_or(0) as usize;
            let word = |key: &str| item[key].as_str().unwrap_or_default();
            let mut colors = Colors::new(
                word("source"),
                word(if word("source") == "wallpaper" {
                    "wallpaperScheme"
                } else {
                    "palette"
                }),
            );
            if colors.is_from_picture() {
                colors.lead = word("wallpaperMonitor").into();
            }
            themes.presets.push(Preset {
                id: id.into(),
                title: title.into(),
                colors,
                wallpapers,
                index,
                mode: Some(word("mode"))
                    .filter(|m| ["dark", "light", "auto"].contains(m))
                    .map(Into::into),
                outputs: item["outputs"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter_map(|(name, path)| {
                        Some((
                            name.clone(),
                            path.as_str().filter(|p| !p.is_empty())?.into(),
                        ))
                    })
                    .collect(),
                bar: item
                    .get("bar")
                    .filter(|b| b["settings"].is_object())
                    .cloned(),
                screenshot: item["screenshotPath"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from),
            });
        }
        themes
    }

    /// Puts the look Rougarou comes with first, unless a saved theme took its place.
    pub fn offer_default(&mut self, applied: bool) {
        if !self.presets.iter().any(|p| p.id == Self::DEFAULT) {
            self.presets.insert(
                0,
                Preset {
                    id: Self::DEFAULT.into(),
                    title: "Rougarou".into(),
                    colors: Colors::first(),
                    wallpapers: vec![super::wallpaper::default_asset()],
                    index: 0,
                    mode: None,
                    outputs: BTreeMap::new(),
                    bar: None,
                    screenshot: None,
                },
            );
        }
        if applied {
            self.applied = Self::DEFAULT.into();
        }
    }

    pub fn current(&self) -> Option<&Preset> {
        self.presets.iter().find(|p| p.id == self.applied)
    }

    /// Changes the file with the saved themes, and returns what it held. One that cannot be read is left alone.
    pub fn edit(change: impl FnOnce(&mut Value)) -> super::Result<Value> {
        let path = settings::root("STATE", ".local/state")?.join("themes.json");
        let mut doc: Value = match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                serde_json::json!({"version": 1, "themes": []})
            }
            Err(error) => return Err(error.into()),
        };
        let before = doc.clone();
        change(&mut doc);
        if doc != before {
            crate::config::editor::write(&path, &serde_json::to_string_pretty(&doc)?)?;
        }
        Ok(before)
    }

    /// Whether a saved entry goes by this id.
    fn is(item: &Value, id: &str) -> bool {
        item["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or(item["title"].as_str())
            == Some(id)
    }

    /// Saves a look under a name, as the one that is on. A theme of that name keeps its other pictures.
    pub fn keep(doc: &mut Value, name: &str, look: &Preset) {
        if !doc["themes"].is_array() {
            doc["themes"] = serde_json::json!([]);
        }
        let themes = doc["themes"].as_array_mut().expect("made above");
        let same = |item: &Value| {
            item["title"]
                .as_str()
                .filter(|t| !t.is_empty())
                .or(item["id"].as_str())
                .is_some_and(|t| t.to_lowercase() == name.to_lowercase())
        };
        let i = themes.iter().position(same).unwrap_or_else(|| {
            let slug = name
                .to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("-");
            let slug = if slug.is_empty() {
                "theme".into()
            } else {
                slug
            };
            let id = (1..)
                .map(|n| {
                    if n == 1 {
                        slug.clone()
                    } else {
                        format!("{slug}-{n}")
                    }
                })
                .find(|id| !themes.iter().any(|t| Self::is(t, id)))
                .expect("numbers do not run out");
            themes.push(serde_json::json!({"id": id, "title": name}));
            themes.len() - 1
        });
        let item = &mut themes[i];
        if !item.is_object() {
            *item = serde_json::json!({"id": name, "title": name});
        }
        let (picture, mut all) = (
            Value::from(
                look.wallpapers
                    .first()
                    .map(|p| p.to_string_lossy())
                    .unwrap_or_default(),
            ),
            item["wallpapers"].as_array().cloned().unwrap_or_default(),
        );
        if all.is_empty()
            && item["wallpaperPath"]
                .as_str()
                .is_some_and(|p| !p.is_empty())
        {
            all.push(item["wallpaperPath"].clone());
        }
        // An older picture of the theme no longer shows how it looks.
        for (key, value) in [
            ("source", look.colors.source.clone().into()),
            ("screenshotPath", "".into()),
            ("mode", look.mode.clone().into()),
            (
                "outputs",
                look.outputs
                    .iter()
                    .map(|(name, path)| (name.clone(), Value::from(path.to_string_lossy())))
                    .collect::<serde_json::Map<_, _>>()
                    .into(),
            ),
            (
                if look.colors.is_from_picture() {
                    "wallpaperScheme"
                } else {
                    "palette"
                },
                look.colors.name.clone().into(),
            ),
        ] {
            item[key] = value;
        }
        if let Some(fields) = item.as_object_mut() {
            for (key, value) in [
                (
                    "wallpaperMonitor",
                    Some(&look.colors.lead)
                        .filter(|l| !l.is_empty())
                        .map(|l| l.clone().into()),
                ),
                ("bar", look.bar.clone()),
            ] {
                match value {
                    Some(value) => {
                        fields.insert(key.into(), value);
                    }
                    None => {
                        fields.remove(key);
                    }
                }
            }
        }
        let at = all.iter().position(|p| *p == picture).unwrap_or_else(|| {
            all.push(picture);
            all.len() - 1
        });
        (item["wallpapers"], item["wallpaperIndex"]) = (all.into(), at.into());
        let id = item["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or(item["title"].as_str())
            .unwrap_or_default()
            .to_owned();
        doc["lastAppliedId"] = id.into();
    }

    pub fn rename(doc: &mut Value, id: &str, name: &str) {
        let Some(item) = doc["themes"]
            .as_array_mut()
            .and_then(|list| list.iter_mut().find(|t| Self::is(t, id)))
        else {
            return;
        };
        // One that was only known by its title keeps that as its id.
        (item["id"], item["title"]) = (id.into(), name.into());
    }

    /// Moves a look up or down the list.
    pub fn shift(doc: &mut Value, id: &str, by: isize) {
        let Some(list) = doc["themes"].as_array_mut() else {
            return;
        };
        let Some(i) = list.iter().position(|t| Self::is(t, id)) else {
            return;
        };
        if let Some(to) = i.checked_add_signed(by).filter(|to| *to < list.len()) {
            list.swap(i, to);
        }
    }

    pub fn remove(doc: &mut Value, id: &str) {
        if let Some(list) = doc["themes"].as_array_mut() {
            list.retain(|t| !Self::is(t, id));
        }
        if doc["lastAppliedId"] == id {
            doc["lastAppliedId"] = "".into();
        }
    }

    /// A name like this one that no theme has.
    pub fn free(&self, name: &str) -> String {
        (1..)
            .map(|n| {
                if n == 1 {
                    name.to_owned()
                } else {
                    format!("{name} {n}")
                }
            })
            .find(|name| {
                !self
                    .presets
                    .iter()
                    .any(|p| p.name().to_lowercase() == name.to_lowercase())
            })
            .expect("numbers do not run out")
    }

    /// Remembers which theme is applied and which of its wallpapers shows, keeping everything else in the file.
    pub fn record(&self, doc: &mut Value) {
        doc["lastAppliedId"] = self.applied.clone().into();
        let Some(preset) = self.current() else { return };
        for item in doc["themes"].as_array_mut().into_iter().flatten() {
            if Self::is(item, &preset.id) {
                item["wallpaperIndex"] = preset.index.into();
                return;
            }
        }
    }

    fn find(&self, query: &str) -> Option<usize> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return None;
        }
        if let Some(i) = self
            .presets
            .iter()
            .position(|p| p.id.to_lowercase() == q)
            .or_else(|| {
                self.presets
                    .iter()
                    .position(|p| p.title.to_lowercase() == q)
            })
        {
            return Some(i);
        }
        let mut matches = self.presets.iter().enumerate().filter(|(_, p)| {
            p.title.to_lowercase().contains(&q) || p.id.to_lowercase().contains(&q)
        });
        let (i, _) = matches.next()?;
        matches.next().is_none().then_some(i)
    }

    pub fn list(&self) -> String {
        if self.presets.is_empty() {
            return "(no saved themes)\n".into();
        }
        self.presets
            .iter()
            .map(|p| {
                format!(
                    "{} {}\t{}\n",
                    if p.id == self.applied { "*" } else { " " },
                    p.id,
                    p.title
                )
            })
            .collect()
    }
}

impl Preset {
    pub fn name(&self) -> &str {
        if self.title.is_empty() {
            &self.id
        } else {
            &self.title
        }
    }

    /// The picture for all monitors without one of their own.
    pub fn picture(&self) -> Option<&Path> {
        self.wallpapers.get(self.index).map(PathBuf::as_path)
    }

    pub fn picture_on(&self, output: &str) -> Option<&Path> {
        self.outputs
            .get(output)
            .map(PathBuf::as_path)
            .or(self.picture())
    }

    /// The picture its colours come from, if they do.
    pub fn leading(&self) -> Option<&Path> {
        self.picture_on(&self.colors.lead)
    }

    /// Whether it would be light right now.
    pub fn light(&self, settings: &Settings) -> bool {
        match self.mode.as_deref() {
            Some("light") => true,
            Some("dark") => false,
            Some(_) => super::light::daylight(settings),
            None => settings.light,
        }
    }

    /// Whether the settings look like this. What it does not hold makes no difference.
    pub fn worn(&self, settings: &Settings) -> bool {
        let now = settings.look(None);
        self.colors == now.colors
            && self
                .mode
                .as_ref()
                .is_none_or(|m| Some(m) == now.mode.as_ref())
            && (self.wallpapers.is_empty()
                || self.picture() == now.picture() && self.outputs == now.outputs)
    }

    /// What to save for the settings to become this look. A picture that is gone stops all of it.
    fn changes(&self, settings: &Settings) -> Result<Vec<Change>, String> {
        if !self.colors.is_from_picture() && self.colors.palette(None).is_none() {
            return Err(format!(
                "The colors \"{}\" of this look aren't there any more. Pick other ones and update it.",
                self.colors.name
            ));
        }
        for path in self
            .picture()
            .into_iter()
            .chain(self.outputs.values().map(PathBuf::as_path))
        {
            there(path)?;
        }
        let mut all = self.colors.changes();
        if let Some(mode) = &self.mode {
            all.push((key("theme.mode"), Some(mode.as_str().into())));
        }
        if let Some(path) = self.picture() {
            all.extend(everywhere(Some(path)));
        }
        all.extend(self.outputs.iter().map(|(name, path)| {
            (
                ["wallpaper", "outputs", name, "path"]
                    .map(String::from)
                    .into(),
                picture(path),
            )
        }));
        if let Some(bar) = &self.bar {
            let table = |value: &Value| {
                toml::Value::try_from(value)
                    .map_err(|err| format!("The bar in this look can't be used: {err}"))
            };
            all.push((key(&settings.bar_id), Some(table(&bar["settings"])?)));
            // Widgets that are still there are as they were set up since.
            for (id, widget) in bar["widgets"]
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(id, _)| !settings.widgets.contains_key(*id))
            {
                all.push((vec!["widget".into(), id.clone()], Some(table(widget)?)));
            }
        }
        Ok(all)
    }
}

pub struct Choice {
    pub label: String,
    pub command: String,
}

impl Settings {
    pub fn wallpaper_dir(&self) -> Option<PathBuf> {
        self.wall_dirs[if self.light { 1 } else { 2 }]
            .clone()
            .or_else(|| self.wall_dirs[0].clone())
            // The bundled wallpaper sits among the program's own files.
            .or_else(|| {
                self.wallpaper
                    .as_ref()
                    .filter(|p| **p != super::wallpaper::default_asset())?
                    .parent()
                    .map(Path::to_owned)
            })
            .or_else(|| std::env::home_dir().map(|p| p.join("Pictures")))
    }

    /// The folder with a monitor's own pictures, or the general one.
    pub fn wallpaper_dir_of(&self, output: Option<&str>) -> Option<PathBuf> {
        let own = output
            .filter(|_| self.wall.per_monitor_directories)
            .and_then(|name| self.wall.monitor.get(name))
            .and_then(|m| {
                [
                    if self.light {
                        &m.directory_light
                    } else {
                        &m.directory_dark
                    },
                    &m.directory,
                ]
                .into_iter()
                .find(|d| !d.is_empty())
            });
        own.map(|d| settings::expand(d))
            .or_else(|| self.wallpaper_dir())
    }

    fn wallpapers(&self, output: Option<&str>) -> Vec<PathBuf> {
        let mut paths = self
            .wallpaper_dir_of(output)
            .map(|d| super::wallpapers::pictures(&d, self.wall.automation.recursive))
            .unwrap_or_default();
        paths.sort();
        paths
    }

    /// Moves on to the `next`, `previous` or a `random` picture, for each of these outputs if they have folders of their own.
    pub fn turn(&mut self, how: &str, outputs: &[String]) -> Result<(), &'static str> {
        let pick = |s: &Self, output: Option<&str>, now: Option<&PathBuf>| {
            let paths = s.wallpapers(output);
            adjacent(paths.iter().position(|p| Some(p) == now), paths.len(), how)
                .map(|i| paths[i].clone())
        };
        if self.wall.per_monitor_directories {
            let next: Vec<_> = outputs
                .iter()
                .filter_map(|name| {
                    Some((
                        name.clone(),
                        pick(
                            self,
                            Some(name),
                            self.walls.get(name).or(self.wallpaper.as_ref()),
                        )?,
                    ))
                })
                .collect();
            if next.is_empty() {
                return Err("no wallpapers in these directories");
            }
            self.walls.extend(next);
        } else {
            self.wallpaper = Some(
                pick(self, None, self.wallpaper.as_ref())
                    .ok_or("no wallpapers in this directory")?,
            );
            self.walls.clear();
        }
        Ok(())
    }

    /// The pictures in the wallpaper folder, for the launcher.
    pub fn browse(&self) -> Vec<Choice> {
        self.wallpapers(None)
            .into_iter()
            .filter_map(|path| {
                Some(Choice {
                    label: path.file_name()?.to_str()?.into(),
                    command: format!("wallpaper-set {}", path.to_str()?),
                })
            })
            .collect()
    }

    /// The picture that colours are taken from.
    pub fn leading(&self) -> PathBuf {
        self.lead(&self.theme.wallpaper_monitor)
    }

    /// The same if this monitor was the one whose picture leads.
    pub fn lead(&self, lead: &str) -> PathBuf {
        // With a picture on every monitor, the general one may not show anywhere.
        let first = if self.wallpaper.is_none() {
            self.walls.values().next()
        } else {
            None
        };
        self.walls
            .get(lead)
            .or(first)
            .or(self.wallpaper.as_ref())
            .cloned()
            .unwrap_or_else(super::wallpaper::default_asset)
    }

    /// The look there is now, with the bar if a copy of it comes along.
    pub fn look(&self, bar: Option<Value>) -> Preset {
        Preset {
            id: String::new(),
            title: String::new(),
            colors: self.theme.colors(),
            index: 0,
            screenshot: None,
            outputs: self.walls.clone(),
            bar,
            mode: Some(
                if self.auto_mode {
                    "auto"
                } else if self.light {
                    "light"
                } else {
                    "dark"
                }
                .into(),
            ),
            wallpapers: vec![
                self.wallpaper
                    .clone()
                    .unwrap_or_else(super::wallpaper::default_asset),
            ],
        }
    }

    /// What a command about the look would save. Nothing is changed yet.
    pub fn plan(&self, line: &str) -> Result<Plan, String> {
        let (cmd, arg) = line
            .trim()
            .split_once(char::is_whitespace)
            .unwrap_or((line.trim(), ""));
        let arg = arg.trim();
        let mut themes = self.themes.clone();
        let current = themes.presets.iter().position(|p| p.id == themes.applied);
        let changes = match cmd {
            "color-scheme-set" => {
                let (source, name) = arg.split_once(char::is_whitespace).unwrap_or((arg, ""));
                if !["builtin", "custom", "wallpaper"].contains(&source) {
                    return Err("expected builtin, custom or wallpaper".into());
                }
                let colors = Colors {
                    lead: if source == "wallpaper" {
                        self.theme.wallpaper_monitor.clone()
                    } else {
                        String::new()
                    },
                    ..Colors::new(source, name.trim())
                };
                if !colors.is_from_picture() && colors.palette(None).is_none() {
                    return Err("unknown palette".into());
                }
                return Ok(Plan {
                    changes: colors.changes(),
                    themes: None,
                });
            }
            "theme-apply" | "theme-next" | "theme-previous" => {
                let index = if cmd == "theme-apply" {
                    themes.find(arg)
                } else {
                    adjacent(
                        current,
                        themes.presets.len(),
                        cmd.trim_start_matches("theme-"),
                    )
                }
                .ok_or("unknown or ambiguous theme")?;
                let preset = &themes.presets[index];
                themes.applied.clone_from(&preset.id);
                preset.changes(self)?
            }
            "theme-wallpaper-next"
            | "theme-wallpaper-previous"
            | "theme-wallpaper-random"
            | "theme-wallpaper-show" => {
                let preset = &mut themes.presets[current.ok_or("no applied theme")?];
                let i = if cmd == "theme-wallpaper-show" {
                    arg.parse().ok().filter(|i| *i < preset.wallpapers.len())
                } else {
                    adjacent(
                        Some(preset.index),
                        preset.wallpapers.len(),
                        cmd.trim_start_matches("theme-wallpaper-"),
                    )
                }
                .ok_or("no theme wallpapers")?;
                there(&preset.wallpapers[i])?;
                preset.index = i;
                everywhere(Some(&preset.wallpapers[i]))
            }
            "wallpaper-default" => {
                return Ok(Plan {
                    changes: everywhere(None),
                    themes: None,
                });
            }
            "wallpaper-set" => {
                if !image_file(Path::new(arg)) {
                    return Err("expected an absolute image file path".into());
                }
                return Ok(Plan {
                    changes: everywhere(Some(Path::new(arg))),
                    themes: None,
                });
            }
            _ => return Err("unsupported appearance command".into()),
        };
        Ok(Plan {
            changes,
            themes: Some(themes),
        })
    }
}

/// The settings after a command about the look, starting from a file with this text.
#[cfg(test)]
fn after(s: &Settings, text: &mut toml::Value, line: &str) -> Result<Settings, String> {
    let plan = s.plan(line)?;
    for (path, value) in plan.changes {
        crate::config::editor::put(text, &path, value).unwrap();
    }
    let mut next = Settings::from_values(text).unwrap();
    next.themes = plan.themes.unwrap_or_else(|| s.themes.clone());
    Ok(next)
}

#[test]
fn looks_keep_a_picture_for_each_monitor_the_mode_and_the_bar() {
    let bundled = super::wallpaper::default_asset();
    let dir = crate::dirs::Tree::new("looks");
    let link = |name: &str| {
        std::os::unix::fs::symlink(&bundled, dir.join(name)).unwrap();
        dir.join(name)
    };
    let (a, b, c) = (link("a.png"), link("b.png"), link("c.png"));
    // DP-9 is not plugged in, which nothing here knows or minds.
    let mut text: toml::Value = toml::from_str(&format!("theme={{source='wallpaper',wallpaper_scheme='vivid',wallpaper_monitor='DP-1',mode='light'}}\nwallpaper.default.path='{}'\nwallpaper.outputs.DP-1.path='{}'\nwallpaper.outputs.DP-9.path='{}'\nbar.default={{thickness=50,start=['mine']}}\nwidget.mine.type='clock'", a.display(), b.display(), c.display())).unwrap();
    let mut s = Settings::from_values(&text).unwrap();
    let mut doc = serde_json::json!({});
    let bar = serde_json::json!({"settings": {"thickness": 50, "start": ["mine"]}, "widgets": {"mine": {"type": "clock"}}});
    Themes::keep(&mut doc, "Mine", &s.look(Some(bar)));
    Themes::keep(
        &mut doc,
        "Plain",
        &Settings::read("theme.builtin='Nord'").look(None),
    );
    s.themes = Themes::read(&doc);
    let mine = s.themes.presets[0].clone();
    assert_eq!(
        (&mine.outputs, mine.mode.as_deref(), &mine.colors),
        (
            &s.walls,
            Some("light"),
            &Colors {
                source: "wallpaper".into(),
                name: "vivid".into(),
                lead: "DP-1".into()
            }
        )
    );
    assert!(mine.worn(&s) && mine.leading() == Some(&b) && s.leading() == b);

    let plain = after(&s, &mut text, "theme-apply plain").unwrap();
    assert!(
        (
            plain.walls.is_empty(),
            plain.light,
            plain.palette_name.as_str(),
            plain.bars.base.thickness
        ) == (true, false, "Nord", 50.)
            && !mine.worn(&plain)
    );
    crate::config::editor::put(&mut text, &key("widget"), None).unwrap();
    crate::config::editor::put(&mut text, &key("bar.default.thickness"), Some(20.into())).unwrap();
    let mut plain = Settings::from_values(&text).unwrap();
    plain.themes = s.themes.clone();
    let back = after(&plain, &mut text, "theme-apply mine").unwrap();
    assert!(
        mine.worn(&back) && back.bars.base.thickness == 50. && back.widgets.contains_key("mine")
    );
    assert_eq!(
        (back.themes.applied.as_str(), &back.walls),
        ("mine", &s.walls)
    );

    // One missing picture, also of an unplugged monitor, and nothing is changed.
    fs::remove_file(&c).unwrap();
    assert!(back.plan("theme-apply mine").unwrap_err().contains("c.png"));
    // Saving it again without the bar takes that out.
    Themes::keep(&mut doc, "mine", &plain.look(None));
    assert!(doc["themes"][0]["bar"].is_null() && doc["themes"][0]["wallpaperMonitor"].is_null());
    Themes::shift(&mut doc, "plain", -1);
    Themes::shift(&mut doc, "plain", -1);
    assert_eq!(doc["themes"][0]["id"], "plain");
}

#[test]
fn a_palette_chosen_before_stays_and_a_new_user_gets_the_wallpapers() {
    let both = |text: &str| {
        let colors = Settings::read(text).theme.colors();
        // The Settings window reads them by another way.
        let all = settings::all(toml::from_str(text).unwrap());
        let theme: super::look::Theme = all["theme"].clone().try_into().unwrap();
        assert_eq!(theme.colors(), colors);
        colors
    };
    assert_eq!(both(""), Colors::first());
    assert_eq!(Colors::first(), Colors::new("wallpaper", "vivid"));
    assert_eq!(both("theme.mode='light'"), Colors::first());
    assert_eq!(both("theme.builtin='Nord'"), Colors::new("builtin", "Nord"));
    assert_eq!(
        both("theme={builtin='Nord',source='wallpaper',wallpaper_scheme='muted'}"),
        Colors::new("wallpaper", "muted")
    );
}

#[test]
fn the_default_look_is_always_a_theme() {
    let mut s = Settings::read("theme.builtin='Nord'");
    s.themes = Themes::read(
        &serde_json::json!({"lastAppliedId":"mine","themes":[{"id":"mine","palette":"One"}]}),
    );
    s.themes.offer_default(false);
    s.themes.offer_default(false);
    assert_eq!(
        (s.themes.presets.len(), s.themes.applied.as_str()),
        (2, "mine")
    );
    let s = after(
        &s,
        &mut toml::Value::Table(Default::default()),
        "theme-apply rougarou",
    )
    .unwrap();
    assert_eq!(
        (s.theme.colors(), s.wallpaper.clone()),
        (
            Colors::first(),
            Some(super::wallpaper::default_asset())
        )
    );
    assert_ne!(
        s.wallpaper_dir().as_deref(),
        super::wallpaper::default_asset().parent()
    );
    let mut new = Themes::default();
    new.offer_default(true);
    assert_eq!(new.current().unwrap().name(), "Rougarou");
}

#[test]
fn looks_are_saved_updated_renamed_and_removed() {
    let mut doc = serde_json::json!({"version": 1, "extra": 1, "themes": [{"title": "Old One", "palette": "x", "source": "wallpaper", "wallpaperPath": "/a.png", "own": 2}]});
    let look = |palette: &str, path: &str| {
        Settings::read(&format!(
            "theme.builtin='{palette}'\nwallpaper.default.path='{path}'"
        ))
        .look(None)
    };
    Themes::keep(&mut doc, "Night Owl!", &look("Nord", "/n.png"));
    Themes::keep(&mut doc, "night-owl", &look("One", "/n.png"));
    let themes = Themes::read(&doc);
    assert_eq!(
        themes
            .presets
            .iter()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>(),
        ["Old One", "night-owl", "night-owl-2"]
    );
    assert_eq!(
        (
            themes.applied.as_str(),
            themes.free("night owl!"),
            themes.free("New")
        ),
        ("night-owl-2", "night owl! 2".into(), "New".into())
    );
    // Saving over one keeps its pictures and what else is in the file.
    Themes::keep(&mut doc, "old one", &look("Nord", "/b.png"));
    let old = Themes::read(&doc).current().unwrap().clone();
    assert_eq!(
        (old.colors.name.as_str(), old.index, old.wallpapers.len()),
        ("Nord", 1, 2)
    );
    assert_eq!(
        (&doc["themes"][0]["own"], &doc["extra"]),
        (&2.into(), &1.into())
    );
    Themes::rename(&mut doc, "Old One", "New One");
    assert_eq!(Themes::read(&doc).current().unwrap().name(), "New One");
    Themes::remove(&mut doc, "Old One");
    let left = Themes::read(&doc);
    assert_eq!((left.presets.len(), left.applied.as_str()), (2, ""));
}

#[test]
fn saved_looks_are_found_and_applied_whole() {
    let mut text: toml::Value =
        toml::from_str("theme.builtin='One'\nwallpaper.outputs.DP-1.path='/x.png'").unwrap();
    let mut s = Settings::from_values(&text).unwrap();
    let path = super::wallpaper::default_asset();
    s.themes = Themes::read(&serde_json::json!({"themes":[
        {"id":"ocean","title":"Blue Ocean","palette":"Nord","wallpaperPath":path},
        {"id":"sky","title":"Blue Sky","palette":"One","wallpapers":["/missing.png"]}
    ]}));
    assert!(s.plan("theme-apply blue").is_err());
    let s = after(&s, &mut text, "theme-apply OCE").unwrap();
    assert!(s.themes.list().starts_with("* ocean"));
    // Monitors with a picture of their own get the look's one.
    assert_eq!(
        (s.wallpaper.as_ref(), s.walls.len(), s.palette_name.as_str()),
        (Some(&path), 0, "Nord")
    );
    s.plan("theme-wallpaper-next").unwrap();
    s.plan("theme-wallpaper-show 0").unwrap();
    assert!(s.plan("theme-wallpaper-show 1").is_err());
    let mut doc = serde_json::json!({"lastAppliedId":"sky","extra":1,"themes":[{"id":"sky","wallpaperIndex":3},{"id":"ocean","wallpaperIndex":3}]});
    s.themes.record(&mut doc);
    assert_eq!(
        doc,
        serde_json::json!({"lastAppliedId":"ocean","extra":1,"themes":[{"id":"sky","wallpaperIndex":3},{"id":"ocean","wallpaperIndex":0}]})
    );
    assert!(s.plan("theme-next").is_err());
    assert!(
        s.plan("color-scheme-set builtin Missing").is_err()
            && s.plan("color-scheme-set One").is_err()
    );
    assert_eq!(
        after(&s, &mut text, "color-scheme-set builtin One")
            .unwrap()
            .palette_name,
        "One"
    );
    assert_eq!(
        after(&s, &mut text, "color-scheme-set wallpaper vibrant")
            .unwrap()
            .theme
            .colors(),
        Colors::new("wallpaper", "vivid")
    );
    assert_eq!(adjacent(None, 0, "next"), None);
    assert_eq!(adjacent(Some(0), 3, "previous"), Some(2));
    assert_eq!(adjacent(Some(2), 3, "next"), Some(0));
    assert_ne!(adjacent(Some(1), 3, "random"), Some(1));
}

#[test]
fn monitors_with_folders_of_their_own_turn_on_their_own() {
    let dir = crate::dirs::Tree::new("own walls");
    let bundled = super::wallpaper::default_asset();
    for name in ["all/1.png", "all/deep/2.png", "own/3.png", "own/4.png"] {
        fs::create_dir_all(dir.join(name).parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&bundled, dir.join(name)).unwrap();
    }
    let mut s = Settings::read(&format!(
        "[wallpaper]\ndirectory='{0}/all'\nautomation.recursive=true\nmonitor.B.directory='{0}/own'",
        dir.display()
    ));
    let names = ["A".to_owned(), "B".to_owned()];
    s.turn("next", &names).unwrap();
    s.turn("next", &names).unwrap();
    assert_eq!(
        (s.wallpaper.clone(), s.walls.len()),
        (Some(dir.join("all/deep/2.png")), 0)
    );
    s.wall.per_monitor_directories = true;
    s.turn("next", &names).unwrap();
    assert_eq!(
        (&s.walls["A"], &s.walls["B"]),
        (&dir.join("all/1.png"), &dir.join("own/3.png"))
    );
    s.turn("next", &names).unwrap();
    assert_eq!(
        (&s.walls["A"], &s.walls["B"]),
        (&dir.join("all/deep/2.png"), &dir.join("own/4.png"))
    );
}

#[test]
fn wallpaper_directories_follow_mode_and_preserve_paths_with_spaces() {
    let mut s = Settings::read("wallpaper.directory_light='/missing/empty'");
    let bundled = super::wallpaper::default_asset();
    s.wall_dirs[0] = bundled.parent().map(Path::to_owned);
    s.turn("next", &[]).unwrap();
    assert_eq!(s.wallpaper.as_ref(), Some(&bundled));
    s.light = true;
    assert!(s.turn("previous", &[]).is_err());
    assert_eq!(s.wallpaper.as_ref(), Some(&bundled));
    let dir = crate::dirs::Tree::new("a wallpaper");
    let path = dir.join("a b.png");
    std::os::unix::fs::symlink(&bundled, &path).unwrap();
    let s = after(
        &s,
        &mut toml::Value::Table(Default::default()),
        &format!("wallpaper-set {}", path.display()),
    )
    .unwrap();
    assert_eq!(s.wallpaper, Some(path));
}
