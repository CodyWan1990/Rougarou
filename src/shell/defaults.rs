//! Which application opens what: read from and written to `mimeapps.list` by GIO, like every other desktop does.
//! Terminals have no file type, so theirs is in `xdg-terminals.list`.
use super::{Result, apps::App};
use std::path::PathBuf;

pub struct Kind { pub id: &'static str, pub title: &'static str, pub glyph: &'static str, pub words: &'static str, types: &'static [&'static str] }

const TERMINAL: &str = "terminal";

pub const KINDS: [Kind; 10] = [
    Kind { id: "browser", title: "Web browser", glyph: "world", words: "links http internet", types: &["x-scheme-handler/https", "x-scheme-handler/http", "text/html", "application/xhtml+xml"] },
    Kind { id: "mail", title: "Email", glyph: "mail", words: "mailto", types: &["x-scheme-handler/mailto"] },
    Kind { id: "files", title: "File manager", glyph: "folder", words: "folders directory", types: &["inode/directory"] },
    Kind { id: TERMINAL, title: "Terminal", glyph: "terminal-2", words: "console shell", types: &[] },
    Kind { id: "text", title: "Text editor", glyph: "file-text", words: "txt code", types: &["text/plain", "text/markdown", "text/x-log"] },
    Kind { id: "pdf", title: "PDF documents", glyph: "file-type-pdf", words: "reader", types: &["application/pdf"] },
    Kind { id: "photos", title: "Pictures", glyph: "photo", words: "images photos viewer", types: &["image/png", "image/jpeg", "image/webp", "image/gif", "image/bmp", "image/tiff", "image/avif", "image/svg+xml"] },
    Kind { id: "video", title: "Videos", glyph: "movie", words: "movies player", types: &["video/mp4", "video/x-matroska", "video/webm", "video/quicktime", "video/x-msvideo", "video/mpeg"] },
    Kind { id: "music", title: "Music", glyph: "music", words: "audio player", types: &["audio/mpeg", "audio/flac", "audio/ogg", "audio/x-vorbis+ogg", "audio/x-opus+ogg", "audio/x-wav", "audio/mp4", "audio/aac"] },
    Kind { id: "archives", title: "Archives", glyph: "zip", words: "zip tar extract", types: &["application/zip", "application/x-tar", "application/x-compressed-tar", "application/x-7z-compressed", "application/vnd.rar", "application/gzip"] },
];

impl Kind {
    pub fn find(id: &str) -> Option<&'static Self> { KINDS.iter().find(|k| k.id == id) }

    pub fn current(&self) -> Option<App> {
        if self.id == TERMINAL { return terminal(); }
        App::default_for(self.types[0])
    }

    /// The applications that say they can do this, or all if none does.
    pub fn choices(&self) -> Vec<App> {
        let all = App::all().into_iter().filter(|a| !a.is_shell());
        if self.id == TERMINAL { return all.filter(App::is_terminal).collect(); }
        let able: Vec<String> = self.types.iter().flat_map(|kind| App::ids_for(kind)).collect();
        let (fit, rest): (Vec<_>, Vec<_>) = all.partition(|a| able.contains(&a.id));
        if fit.is_empty() { rest } else { fit }
    }

    pub fn choose(&self, id: &str) -> Result<()> {
        if self.id == TERMINAL {
            let file = list_file();
            let text = match std::fs::read_to_string(&file) { Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(), text => text? };
            std::fs::create_dir_all(file.parent().unwrap_or(&file))?;
            return Ok(std::fs::write(file, put_first(&text, &format!("{id}.desktop")))?);
        }
        let app = App::open(id).ok_or("This application is no longer installed.")?;
        for (i, kind) in self.types.iter().enumerate() {
            // The first type is what was asked for. The others only go to an application that knows them.
            if i > 0 && !App::ids_for(kind).iter().any(|known| known == id) { continue; }
            app.make_default(kind)?;
        }
        Ok(())
    }
}

fn list_file() -> PathBuf { crate::dirs::base(&["XDG_CONFIG_HOME"], ".config").unwrap_or_default().join("xdg-terminals.list") }

/// The entries of a terminal list, without the actions they may name.
fn entries(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim).filter(|l| !l.starts_with(['#', '-', '/', '+'])).filter_map(|l| l.split(':').next()).filter_map(|l| l.strip_suffix(".desktop"))
}

fn put_first(text: &str, entry: &str) -> String {
    let kept: Vec<&str> = text.lines().filter(|l| l.trim().trim_start_matches(['-', '+']).split(':').next() != Some(entry)).collect();
    // Below the comments a file starts with.
    let at = kept.iter().take_while(|l| l.trim_start().starts_with('#')).count();
    let mut out = String::new();
    for line in kept[..at].iter().chain([&entry]).chain(&kept[at..]) { out += line; out.push('\n'); }
    out
}

/// The chosen terminal, or else the first one there is.
pub fn terminal() -> Option<App> {
    let text = std::fs::read_to_string(list_file()).unwrap_or_default();
    entries(&text).filter_map(App::open).find(App::is_terminal).or_else(|| App::all().into_iter().find(App::is_terminal))
}

#[test]
fn choosing_a_terminal_keeps_the_rest_of_the_list() {
    assert_eq!(put_first("", "kitty.desktop"), "kitty.desktop\n");
    let text = put_first("# mine\nfoot.desktop:new-window\n\n-xterm.desktop\nkitty.desktop\n", "kitty.desktop");
    assert_eq!(text, "# mine\nkitty.desktop\nfoot.desktop:new-window\n\n-xterm.desktop\n");
    assert_eq!(entries(&text).collect::<Vec<_>>(), ["kitty", "foot"]);
    assert_eq!(put_first(&text, "xterm.desktop"), "# mine\nxterm.desktop\nkitty.desktop\nfoot.desktop:new-window\n\n");
}
