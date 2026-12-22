use super::draw::Icon;
use std::{
    env,
    path::{Path, PathBuf},
};

fn data_dirs() -> Vec<PathBuf> {
    let home = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::home_dir().map(|p| p.join(".local/share")));
    let dirs = env::var_os("XDG_DATA_DIRS")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    home.into_iter().chain(env::split_paths(&dirs).filter(|p| p.is_absolute())).collect()
}

fn candidates(name: &str, theme: &str, roots: &[PathBuf]) -> Vec<PathBuf> {
    if Path::new(name).is_absolute() {
        return vec![name.into()];
    }
    if name.is_empty() || name.contains('/') {
        return vec![];
    }
    let stem = name.strip_suffix(".png").or_else(|| name.strip_suffix(".svg")).unwrap_or(name);
    let mut found = Vec::new();
    let mut themes = vec!["hicolor"];
    if !matches!(theme, "" | "." | ".." | "hicolor") && !theme.contains('/') {
        themes.insert(0, theme);
    }
    for theme in themes {
        for root in roots {
            let dir = root.join("icons").join(theme);
            if !dir.is_dir() {
                continue;
            }
            for size in ["scalable", "64x64", "48x48", "96x96", "128x128", "32x32", "256x256", "512x512", "24x24", "16x16"] {
                // Tray items name status icons as often as application ones.
                for (group, ext) in ["apps", "status", "actions", "devices"].iter().flat_map(|g| [(g, "svg"), (g, "png")]) {
                    let path = dir.join(format!("{size}/{group}/{stem}.{ext}"));
                    if path.is_file() {
                        found.push(path);
                    }
                }
                if !found.is_empty() {
                    return found;
                }
            }
        }
    }
    for root in roots {
        for ext in ["png", "svg"] {
            let path = root.join(format!("pixmaps/{stem}.{ext}"));
            if path.is_file() {
                found.push(path);
            }
        }
    }
    found
}

pub fn load(name: &str, id: &str) -> Option<Icon> {
    let theme = env::var("PAW2_ICON_THEME").unwrap_or_default();
    let roots = data_dirs();
    let resolve = |key: &str| candidates(key, &theme, &roots).iter().find_map(|p| Icon::load(p));
    resolve(name).or_else(|| if id != name { resolve(id) } else { None })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::{draw::Canvas, settings};

    #[test]
    fn absolute_svg_and_missing_icon() {
        assert!(candidates("../bad", "hicolor", &[]).is_empty());
        assert!(load("invalid/icon", "invalid/icon").is_none());
        let name = settings::asset("paw2.svg");
        let icon = load(name.to_str().unwrap(), "").unwrap();
        let mut pixels = vec![0; 64 * 64 * 4];
        Canvas::paint(&mut pixels, 64, 64, 1, |canvas| {
            canvas.icon(&icon, 16, 16, 32, 1.0);
        });
        assert!(pixels.chunks_exact(4).any(|p| p[3] > 128));
        assert!(pixels[..16 * 64 * 4].iter().all(|b| *b == 0));
    }
}
