use super::draw::{Icon, g_free, g_object_unref};
use crate::dirs::data as data_dirs;
use std::{
    cell::RefCell,
    env,
    ffi::{CStr, c_char},
    path::{Path, PathBuf},
};

type Ptr = *mut std::ffi::c_void;

#[link(name = "gio-2.0")]
#[link(name = "gobject-2.0")]
#[link(name = "glib-2.0")]
unsafe extern "C" {
    fn g_settings_schema_source_get_default() -> Ptr;
    fn g_settings_schema_source_lookup(source: Ptr, id: *const c_char, recursive: i32) -> Ptr;
    fn g_settings_schema_has_key(schema: Ptr, name: *const c_char) -> i32;
    fn g_settings_schema_unref(schema: Ptr);
    fn g_settings_new(id: *const c_char) -> Ptr;
    fn g_settings_get_string(settings: Ptr, key: *const c_char) -> *mut c_char;
}

/// The icon theme of the desktop's own settings.
fn desktop_theme() -> Option<String> {
    let (id, key) = (c"org.gnome.desktop.interface", c"icon-theme");
    // SAFETY: a missing schema or key aborts inside GIO, so both are looked up first; the results are ours to free.
    unsafe {
        let source = g_settings_schema_source_get_default();
        if source.is_null() {
            return None;
        }
        let schema = g_settings_schema_source_lookup(source, id.as_ptr(), 1);
        if schema.is_null() {
            return None;
        }
        let known = g_settings_schema_has_key(schema, key.as_ptr()) != 0;
        g_settings_schema_unref(schema);
        if !known {
            return None;
        }
        let settings = g_settings_new(id.as_ptr());
        if settings.is_null() {
            return None;
        }
        let raw = g_settings_get_string(settings, key.as_ptr());
        let name = if raw.is_null() {
            None
        } else {
            let text = CStr::from_ptr(raw).to_string_lossy().into_owned();
            g_free(raw.cast());
            Some(text)
        };
        g_object_unref(settings);
        name
    }
}

/// `key` in `[section]` of an ini-style file.
fn value<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    raw(text, section, key).map(|v| v.trim_matches(['"', '\'']))
}

/// The same with the quotation marks around it, which matter in a command.
pub fn raw<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let mut inside = false;
    text.lines().map(str::trim).find_map(|line| {
        if let Some(name) = line.strip_prefix('[') {
            inside = name.strip_suffix(']') == Some(section);
            return None;
        }
        let (name, value) = line.split_once('=')?;
        (inside && name.trim() == key).then(|| value.trim())
    })
}

fn safe(theme: &str) -> bool {
    !matches!(theme, "" | "." | "..") && !theme.contains('/')
}

/// The theme to use: the first configured one that is installed.
fn active(bases: &[PathBuf]) -> String {
    let ini = |version: &str| {
        let text = std::fs::read_to_string(
            env::home_dir()?.join(format!(".config/gtk-{version}/settings.ini")),
        )
        .ok()?;
        value(&text, "Settings", "gtk-icon-theme-name").map(str::to_owned)
    };
    [
        // For the helper that draws icons for titlebars: the desktop's setting may still be on its way.
        env::var("ROUGAROU_TITLEBAR_ICONS").ok(),
        desktop_theme(),
        ini("3.0"),
        ini("4.0"),
        env::var("ROUGAROU_ICON_THEME").ok(),
    ]
    .into_iter()
    .flatten()
    .find(|t| safe(t) && bases.iter().any(|b| b.join(t).is_dir()))
    .unwrap_or_else(|| "hicolor".into())
}

/// The directories of one theme with their sizes, scalable and large ones first.
type Dirs = Vec<(PathBuf, u32)>;

/// The directories of a theme and then those it inherits from; hicolor always comes last.
fn plan(theme: &str, bases: &[PathBuf]) -> Vec<Dirs> {
    fn add(theme: &str, bases: &[PathBuf], seen: &mut Vec<String>, found: &mut Vec<Dirs>) {
        if !safe(theme) || seen.iter().any(|t| t == theme) {
            return;
        }
        seen.push(theme.into());
        let roots: Vec<_> = bases
            .iter()
            .map(|b| b.join(theme))
            .filter(|r| r.is_dir())
            .collect();
        let index = roots
            .iter()
            .find_map(|r| std::fs::read_to_string(r.join("index.theme")).ok())
            .unwrap_or_default();
        let list = |key| {
            value(&index, "Icon Theme", key)
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|v| !v.is_empty())
        };
        let mut sections = std::collections::HashMap::new();
        let mut section = "";
        for line in index.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                section = name;
            } else if let Some((key, value)) = line.split_once('=') {
                sections.insert((section, key.trim()), value.trim());
            }
        }
        let number = |dir, key| {
            sections
                .get(&(dir, key))
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(0)
        };
        let mut dirs: Vec<_> = list("Directories")
            .filter(|d| !d.split('/').any(|part| part == ".."))
            .map(|d| {
                (
                    d,
                    number(d, "Size"),
                    number(d, "MaxSize"),
                    matches!(sections.get(&(d, "Type")), Some(&"Scalable" | &"Threshold")),
                )
            })
            .collect();
        dirs.sort_by_key(|&(_, size, most, scalable)| std::cmp::Reverse((scalable, most, size)));
        if dirs.is_empty() {
            dirs = [
                ("scalable/apps", 0),
                ("512x512/apps", 512),
                ("256x256/apps", 256),
                ("128x128/apps", 128),
                ("64x64/apps", 64),
                ("48x48/apps", 48),
                ("32x32/apps", 32),
                ("", 0),
            ]
            .map(|(d, size)| (d, size, 0, false))
            .into();
        }
        found.push(
            roots
                .iter()
                .flat_map(|r| dirs.iter().map(|d| (r.join(d.0), d.1)))
                .filter(|(path, _)| path.is_dir())
                .collect(),
        );
        for parent in list("Inherits") {
            add(parent, bases, seen, found);
        }
    }
    let (mut seen, mut found) = (vec![], vec![]);
    if theme != "hicolor" {
        add(theme, bases, &mut seen, &mut found);
    }
    // A parent may have named hicolor already, ahead of the others.
    add("hicolor", bases, &mut seen, &mut found);
    found
}

/// Icons are kept once for every size they are drawn at, so this favours large ones.
const WANTED: u32 = 64;

fn find(name: &str, themes: &[Dirs], pixmaps: &[PathBuf]) -> Option<PathBuf> {
    if Path::new(name).is_absolute() {
        return Some(name.into()).filter(|p: &PathBuf| p.is_file());
    }
    if name.is_empty() || name.contains('/') {
        return None;
    }
    let file =
        |dir: &Path, ext: &str| Some(dir.join(format!("{name}.{ext}"))).filter(|p| p.is_file());
    for dirs in themes {
        // Drawings win. Of the pictures, the smallest that need not be enlarged, or else the largest.
        if let Some(path) = dirs.iter().find_map(|(dir, _)| file(dir, "svg")) {
            return Some(path);
        }
        let best = dirs
            .iter()
            .filter_map(|(dir, size)| Some((*size, file(dir, "png")?)))
            .min_by_key(|(size, _)| {
                if *size >= WANTED {
                    (0, *size)
                } else {
                    (1, WANTED - size)
                }
            });
        if let Some((_, path)) = best {
            return Some(path);
        }
    }
    pixmaps
        .iter()
        .find_map(|dir| file(dir, "svg").or_else(|| file(dir, "png")))
}

fn bases() -> Vec<PathBuf> {
    let mut bases: Vec<_> = data_dirs().iter().map(|d| d.join("icons")).collect();
    if let Some(home) = env::home_dir() {
        bases.insert(1.min(bases.len()), home.join(".icons"));
    }
    bases
}

/// The icon theme in use.
pub fn theme() -> String {
    active(&bases())
}

type IconPlan = (std::time::Instant, String, Vec<Dirs>, Vec<PathBuf>);

pub fn load(name: &str, id: &str) -> Option<Icon> {
    const THEME_TTL: std::time::Duration = std::time::Duration::from_secs(2);
    thread_local! { static PLAN: RefCell<Option<IconPlan>> = const { RefCell::new(None) }; }
    PLAN.with_borrow_mut(|kept| {
        let now = std::time::Instant::now();
        let stale = kept
            .as_ref()
            .is_none_or(|(checked, ..)| now.saturating_duration_since(*checked) >= THEME_TTL);
        if stale {
            let bases = bases();
            let theme = active(&bases);
            if kept.as_ref().is_none_or(|(_, old, ..)| *old != theme) {
                let themes = plan(&theme, &bases);
                *kept = Some((
                    now,
                    theme,
                    themes,
                    data_dirs().iter().map(|d| d.join("pixmaps")).collect(),
                ));
            } else if let Some((checked, ..)) = kept.as_mut() {
                *checked = now;
            }
        }
        let (_, _, themes, pixmaps) = kept.as_ref()?;
        let resolve = |key: &str| {
            find(key, themes, pixmaps)
                .or_else(|| {
                    find(
                        key.strip_suffix(".png")
                            .or_else(|| key.strip_suffix(".svg"))?,
                        themes,
                        pixmaps,
                    )
                })
                .and_then(|p| Icon::load(&p))
        };
        resolve(name).or_else(|| if id != name { resolve(id) } else { None })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::Canvas;

    #[test]
    fn themes_come_before_their_parents_and_drawings_before_pictures() {
        let base = crate::dirs::Tree::new("icons");
        let put = |path: &str, text: &str| {
            let path = base.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        put(
            "mine/index.theme",
            "[Icon Theme]\nInherits=other,mine\nDirectories=32/apps,96/apps,../../out\n[32/apps]\nSize=32\n[96/apps]\nSize=96\n",
        );
        put(
            "other/index.theme",
            "[Icon Theme]\nDirectories=apps\n[apps]\nSize=48\nType=Scalable\n",
        );
        for file in [
            "mine/32/apps/a.png",
            "mine/96/apps/a.png",
            "other/apps/a.svg",
            "other/apps/b.svg",
            "hicolor/48x48/apps/b.svg",
            "hicolor/48x48/apps/c.png",
        ] {
            put(file, "");
        }
        let themes = plan("mine", &[base.to_path_buf()]);
        let found = |name| {
            find(name, &themes, &[])
                .map(|p| p.strip_prefix(&base).unwrap().to_str().unwrap().to_owned())
        };
        assert_eq!(found("a").as_deref(), Some("mine/96/apps/a.png"));
        assert_eq!(found("b").as_deref(), Some("other/apps/b.svg"));
        assert_eq!(found("c").as_deref(), Some("hicolor/48x48/apps/c.png"));
        assert_eq!(found("d"), None);
    }

    #[test]
    fn absolute_svg_and_missing_icon() {
        assert!(find("../bad", &[], &[]).is_none());
        assert!(load("invalid/icon", "invalid/icon").is_none());
        let dir = crate::dirs::Tree::new("svg");
        let name = dir.join("a.svg");
        std::fs::write(&name, "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 8 8'><rect width='8' height='8'/></svg>").unwrap();
        let icon = load(name.to_str().unwrap(), "").unwrap();
        let mut pixels = vec![0; 64 * 64 * 4];
        Canvas::paint(&mut pixels, 64, 64, 1, |canvas| {
            canvas.picture(&icon, 16., 16., 32., 1.);
        });
        assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 128));
        assert!(pixels[..16 * 64 * 4].iter().all(|b| *b == 0));
    }
}
