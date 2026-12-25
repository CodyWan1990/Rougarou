//! Which application opens what: read from and written to `mimeapps.list` by GIO, like every other desktop does.
//! Terminals have no file type, so theirs is in `xdg-terminals.list`.
use super::{Result, apps::App};
use std::path::PathBuf;

pub struct Kind {
    pub id: &'static str,
    pub title: &'static str,
    pub glyph: &'static str,
    pub words: &'static str,
    types: &'static [&'static str],
}

const TERMINAL: &str = "terminal";
const EDITORS: &[(&str, &str)] = &[
    ("hx", "Helix"),
    ("micro", "Micro"),
    ("nano", "Nano"),
    ("nvim", "Neovim"),
    ("vi", "Vi"),
    ("vim", "Vim"),
];

pub const KINDS: [Kind; 10] = [
    Kind {
        id: "browser",
        title: "Web browser",
        glyph: "world",
        words: "links http internet",
        types: &[
            "x-scheme-handler/https",
            "x-scheme-handler/http",
            "text/html",
            "application/xhtml+xml",
        ],
    },
    Kind {
        id: "mail",
        title: "Email",
        glyph: "mail",
        words: "mailto",
        types: &["x-scheme-handler/mailto"],
    },
    Kind {
        id: "files",
        title: "File manager",
        glyph: "folder",
        words: "folders directory",
        types: &["inode/directory"],
    },
    Kind {
        id: TERMINAL,
        title: "Terminal",
        glyph: "terminal-2",
        words: "console shell",
        types: &[],
    },
    Kind {
        id: "text",
        title: "Text editor",
        glyph: "file-text",
        words: "txt code",
        types: &["text/plain", "text/markdown", "text/x-log"],
    },
    Kind {
        id: "pdf",
        title: "PDF documents",
        glyph: "file-type-pdf",
        words: "reader",
        types: &["application/pdf"],
    },
    Kind {
        id: "photos",
        title: "Pictures",
        glyph: "photo",
        words: "images photos viewer",
        types: &[
            "image/png",
            "image/jpeg",
            "image/webp",
            "image/gif",
            "image/bmp",
            "image/tiff",
            "image/avif",
            "image/svg+xml",
        ],
    },
    Kind {
        id: "video",
        title: "Videos",
        glyph: "movie",
        words: "movies player",
        types: &[
            "video/mp4",
            "video/x-matroska",
            "video/webm",
            "video/quicktime",
            "video/x-msvideo",
            "video/mpeg",
        ],
    },
    Kind {
        id: "music",
        title: "Music",
        glyph: "music",
        words: "audio player",
        types: &[
            "audio/mpeg",
            "audio/flac",
            "audio/ogg",
            "audio/x-vorbis+ogg",
            "audio/x-opus+ogg",
            "audio/x-wav",
            "audio/mp4",
            "audio/aac",
        ],
    },
    Kind {
        id: "archives",
        title: "Archives",
        glyph: "zip",
        words: "zip tar extract",
        types: &[
            "application/zip",
            "application/x-tar",
            "application/x-compressed-tar",
            "application/x-7z-compressed",
            "application/vnd.rar",
            "application/gzip",
        ],
    },
];

impl Kind {
    pub fn find(id: &str) -> Option<&'static Self> {
        KINDS.iter().find(|k| k.id == id)
    }

    pub fn current(&self) -> Option<App> {
        if self.id == TERMINAL {
            return terminal();
        }
        App::default_for(self.types[0])
    }

    /// The applications that say they can do this, or all if none does.
    pub fn choices(&self) -> Vec<App> {
        let all = App::all().into_iter().filter(|a| !a.is_shell());
        if self.id == TERMINAL {
            return all.filter(App::is_terminal).collect();
        }
        let able: Vec<String> = self
            .types
            .iter()
            .flat_map(|kind| App::ids_for(kind))
            .collect();
        let (fit, rest): (Vec<_>, Vec<_>) = all.partition(|a| able.contains(&a.id));
        let choices = if fit.is_empty() { rest } else { fit };
        if self.id != "text" {
            return choices;
        }
        // GIO's saved terminal commands are hidden from the launcher.
        let mut hidden: Vec<_> = able
            .into_iter()
            .filter(|id| !choices.iter().any(|a| a.id == *id))
            .filter_map(|id| App::open(&id))
            .collect();
        let mut editors = vec![];
        for &(program, name) in EDITORS {
            if choices.iter().any(|a| a.runs_in_terminal(program)) {
                continue;
            }
            if let Some(i) = hidden.iter().position(|a| a.runs_in_terminal(program)) {
                editors.push(hidden.swap_remove(i));
            } else if let Some(app) = App::terminal_editor(program, name) {
                editors.push(app);
            }
        }
        editors.extend(choices);
        editors
    }

    pub fn choose(&self, id: &str) -> Result<()> {
        if id.is_empty() || id.contains(['\n', '\r', '\0', '/']) {
            return Err("Invalid application identifier.".into());
        }
        if self.id == TERMINAL {
            let file = list_file()?;
            let text = match std::fs::read_to_string(&file) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                text => text?,
            };
            return Ok(crate::config::editor::write(
                &file,
                &put_first(&text, &format!("{id}.desktop")),
            )?);
        }
        let app = if self.id == "text"
            && let Some(program) = id.strip_prefix("editor:")
        {
            EDITORS
                .iter()
                .find(|e| e.0 == program)
                .and_then(|&(exe, name)| App::terminal_editor(exe, name))
        } else {
            App::open(id)
        }
        .ok_or("This application is no longer installed.")?;
        for (i, kind) in self.types.iter().enumerate() {
            // The first type is what was asked for. The others only go to an application that knows them.
            if i > 0 && !App::ids_for(kind).iter().any(|known| known == id) {
                continue;
            }
            app.make_default(kind)?;
        }
        Ok(())
    }
}

fn list_file() -> std::io::Result<PathBuf> {
    crate::dirs::base(&["XDG_CONFIG_HOME"], ".config")
        .map(|base| base.join("xdg-terminals.list"))
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no home directory"))
}

/// The entries of a terminal list, without the actions they may name.
fn entries(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with(['#', '-', '/', '+']))
        .filter_map(|l| l.split(':').next())
        .filter_map(|l| l.strip_suffix(".desktop"))
}

fn put_first(text: &str, entry: &str) -> String {
    let kept: Vec<&str> = text
        .lines()
        .filter(|l| l.trim().trim_start_matches(['-', '+']).split(':').next() != Some(entry))
        .collect();
    // Below the comments a file starts with.
    let at = kept
        .iter()
        .take_while(|l| l.trim_start().starts_with('#'))
        .count();
    let mut out = String::new();
    for line in kept[..at].iter().chain([&entry]).chain(&kept[at..]) {
        out += line;
        out.push('\n');
    }
    out
}

/// The chosen terminal, or else the first one there is.
pub fn terminal() -> Option<App> {
    let text = list_file()
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
    entries(&text)
        .filter_map(App::open)
        .find(App::is_terminal)
        .or_else(|| App::all().into_iter().find(App::is_terminal))
}

#[test]
fn choosing_a_terminal_keeps_the_rest_of_the_list() {
    assert_eq!(put_first("", "kitty.desktop"), "kitty.desktop\n");
    let text = put_first(
        "# mine\nfoot.desktop:new-window\n\n-xterm.desktop\nkitty.desktop\n",
        "kitty.desktop",
    );
    assert_eq!(
        text,
        "# mine\nkitty.desktop\nfoot.desktop:new-window\n\n-xterm.desktop\n"
    );
    assert_eq!(entries(&text).collect::<Vec<_>>(), ["kitty", "foot"]);
    assert_eq!(
        put_first(&text, "xterm.desktop"),
        "# mine\nxterm.desktop\nkitty.desktop\nfoot.desktop:new-window\n\n"
    );
}

#[test]
fn terminal_editors_are_registered_only_on_selection() {
    use std::{env, fs, os::unix::fs::symlink};
    // GIO caches the XDG directories, so use a separate process with a private home.
    let Some(home) = env::var_os("ROUGAROU_TEST_EDITOR_HOME") else {
        let dir = crate::dirs::Tree::new("editors");
        let status = std::process::Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "shell::defaults::terminal_editors_are_registered_only_on_selection",
            ])
            .env_clear()
            .env("ROUGAROU_TEST_EDITOR_HOME", &*dir)
            .env("HOME", &*dir)
            .env("PATH", &*dir)
            .env("XDG_DATA_DIRS", &*dir)
            .env("XDG_CONFIG_DIRS", &*dir)
            .status()
            .unwrap();
        assert!(status.success());
        return;
    };
    let home = PathBuf::from(home);
    let apps = home.join(".local/share/applications");
    fs::create_dir_all(&apps).unwrap();
    if std::path::Path::new("/usr/bin/update-desktop-database").is_file() {
        symlink(
            "/usr/bin/update-desktop-database",
            home.join("update-desktop-database"),
        )
        .unwrap();
    }
    for program in ["vim", "nano"] {
        symlink("/bin/true", home.join(program)).unwrap();
    }
    fs::write(home.join("nvim"), "").unwrap();
    let kind = Kind::find("text").unwrap();
    let choices = kind.choices();
    assert_eq!(
        choices.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
        ["Nano", "Vim"]
    );
    assert_eq!(fs::read_dir(&apps).unwrap().count(), 0);
    assert!(kind.choose("editor:nvim").is_err());
    kind.choose(&choices[1].id).unwrap();
    let vim = kind.current().unwrap();
    assert!(vim.runs_in_terminal("vim"));
    assert!(
        fs::read_to_string(&vim.path)
            .unwrap()
            .contains("Exec=vim -- %f")
    );
    kind.choose(&choices[0].id).unwrap();
    assert!(kind.current().unwrap().runs_in_terminal("nano"));
    let choices = kind.choices();
    assert_eq!(choices.iter().filter(|a| a.name == "Vim").count(), 1);
    assert!(choices.iter().any(|a| a.id == vim.id));
    kind.choose(&vim.id).unwrap();
    assert_eq!(kind.current().unwrap().id, vim.id);
    assert!(!App::all().iter().any(|a| a.id == vim.id));
}
