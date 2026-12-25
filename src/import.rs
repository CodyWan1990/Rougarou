//! Brings the settings of paw2 and paw2-shell along, once. Their own files are only read.
use crate::dirs::base;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Copies each folder that has no Rougarou counterpart yet.
pub fn run() {
    let config = (
        base(&["XDG_CONFIG_HOME"], ".config"),
        "paw2",
        base(&["XDG_CONFIG_HOME"], ".config"),
        "rougarou",
    );
    let shell = (
        base(&["PAW2_SHELL_CONFIG_HOME", "XDG_CONFIG_HOME"], ".config"),
        "paw2-shell",
        base(&["ROUGAROU_CONFIG_HOME", "XDG_CONFIG_HOME"], ".config"),
        "rougarou/shell",
    );
    let state = (
        base(&["PAW2_SHELL_STATE_HOME", "XDG_STATE_HOME"], ".local/state"),
        "paw2-shell",
        base(&["ROUGAROU_STATE_HOME", "XDG_STATE_HOME"], ".local/state"),
        "rougarou",
    );
    for (from, old, to, new) in [config, shell, state] {
        let (Some(from), Some(to)) = (from, to) else {
            continue;
        };
        let (from, to) = (from.join(old), to.join(new));
        // Of the state only the settings and counts are used here, not the original's saved notifications and clipboard.
        match bring(&from, &to, old != "paw2-shell" || new != "rougarou") {
            Ok(true) => tracing::info!(?from, ?to, "imported settings"),
            Ok(false) => (),
            Err(error) => tracing::warn!(
                ?error,
                ?from,
                ?to,
                "could not import settings; delete the new folder to try again"
            ),
        }
    }
}

/// Copies through a temporary folder, so that a copy is there whole or not at all.
fn bring(from: &Path, to: &Path, all: bool) -> io::Result<bool> {
    if to.try_exists()? || !from.is_dir() {
        return Ok(false);
    }
    let mut half = to.as_os_str().to_owned();
    half.push(".importing");
    let half = PathBuf::from(half);
    if half.try_exists()? {
        fs::remove_dir_all(&half)?;
    }
    copy(from, &half, all)?;
    fs::rename(&half, to)?;
    Ok(true)
}

fn copy(from: &Path, to: &Path, all: bool) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (path, target) = (entry.path(), to.join(entry.file_name()));
        // Follows links, so that nothing here points into the original's files. Dangling ones stay behind.
        let Ok(kind) = fs::metadata(&path) else {
            continue;
        };
        let ours = path.extension().is_some_and(|e| e == "toml" || e == "json")
            && entry.file_name() != "notification_history.json";
        if kind.is_dir() && all {
            copy(&path, &target, all)?;
        } else if kind.is_file() && (all || ours) {
            // Keeps the permissions of private files.
            fs::copy(&path, &target)?;
            if ours
                && let Ok(text) = fs::read_to_string(&target)
                && renamed(&text) != text
            {
                fs::write(&target, renamed(&text))?;
            }
        }
    }
    Ok(())
}

/// Names of commands, widgets and settings pages. Folders the user chose stay where they are.
fn renamed(text: &str) -> String {
    let mut text = text.to_string();
    for (old, new) in [
        ("\"paw2-shell\"", "\"rougarou\""),
        ("'paw2-shell'", "'rougarou'"),
        ("bin/paw2-shell", "bin/rougarou"),
        ("paw2-shell msg", "rougarou msg"),
        ("\"paw-MAX\"", "\"rougarou\""),
        ("'paw-MAX'", "'rougarou'"),
        ("/paw-MAX", "/rougarou"),
        ("paw-MAX msg", "rougarou msg"),
        ("paw2_layout", "rougarou_layout"),
        ("paw2-layout", "rougarou-layout"),
        ("paw2-overview", "rougarou-overview"),
        ("paw2-displays", "rougarou-displays"),
        ("paw2-shortcuts", "rougarou-shortcuts"),
        ("\"paw2.svg\"", "\"rougarou.png\""),
        ("__paw2_numbered_", "__rougarou_numbered_"),
    ] {
        text = text.replace(old, new);
    }
    text
}

#[test]
fn settings_are_copied_once_and_the_originals_stay() {
    use std::os::unix::fs::PermissionsExt;
    let root = crate::dirs::Tree::new("import");
    let (from, to) = (root.join("paw2"), root.join("rougarou"));
    fs::create_dir_all(from.join("config.d")).unwrap();
    let old = "commands = [[\"paw2-shell\", \"--daemon\"]]\nPrint = [ 'paw2-shell', 'msg', 'screenshot-region' ]\nrun = 'paw2-shell msg paw2-layout next'\nstart = [\"paw2_layout\"]\nwallpaper = \"~/.config/paw2-shell/a.png\"";
    fs::write(from.join("config.d/keys.toml"), old).unwrap();
    fs::write(from.join("state.toml"), "a = 1").unwrap();
    fs::set_permissions(from.join("state.toml"), fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(from.join("notification_history.json"), "[]").unwrap();
    std::os::unix::fs::symlink("nowhere", from.join("dangling.toml")).unwrap();
    assert!(bring(&from, &to, true).unwrap());
    let new = fs::read_to_string(to.join("config.d/keys.toml")).unwrap();
    assert_eq!(
        new,
        "commands = [[\"rougarou\", \"--daemon\"]]\nPrint = [ 'rougarou', 'msg', 'screenshot-region' ]\nrun = 'rougarou msg rougarou-layout next'\nstart = [\"rougarou_layout\"]\nwallpaper = \"~/.config/paw2-shell/a.png\""
    );
    assert_eq!(
        fs::read_to_string(from.join("config.d/keys.toml")).unwrap(),
        old
    );
    assert_eq!(
        fs::metadata(to.join("state.toml"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    // What is there already is never replaced.
    fs::write(to.join("state.toml"), "a = 2").unwrap();
    assert!(!bring(&from, &to, true).unwrap());
    assert_eq!(fs::read_to_string(to.join("state.toml")).unwrap(), "a = 2");
    let state = root.join("state");
    assert!(bring(&from, &state, false).unwrap());
    assert!(
        state.join("state.toml").exists()
            && !state.join("config.d").exists()
            && !state.join("notification_history.json").exists()
    );
}
