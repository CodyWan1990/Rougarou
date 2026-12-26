//! Which programs listen, watch or see the screen right now.
use super::{events::KINDS, *};

/// `[shell.privacy]`: programs to leave out.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Config {
    pub mic_filter_regex: String,
    pub cam_filter_regex: String,
    pub screen_filter_regex: String,
}

/// Name, glyph and what a program does, in the order of `Status::privacy`.
pub const SENSES: [(&str, &str, &str); 3] = [
    ("Microphone", "microphone", "uses the microphone"),
    ("Camera", "camera", "uses the camera"),
    ("Screen", "screen-share", "sees your screen"),
];

/// Who records from a real source, rather than what a speaker plays.
fn listeners(list: &Value) -> Vec<String> {
    let all = |key: &str| list[key].as_array().cloned().unwrap_or_default();
    let sources = all("sources");
    all("source_outputs")
        .iter()
        .filter(|o| {
            sources.iter().any(|s| {
                s["index"] == o["source"]
                    && s["name"].as_str().is_some_and(|n| !n.ends_with(".monitor"))
            })
        })
        .map(|o| {
            let p = &o["properties"];
            ["application.name", "application.process.binary", "node.name"]
                .iter()
                .find_map(|k| p[*k].as_str())
                .unwrap_or("An application")
                .to_owned()
        })
        .collect()
}

/// Which of the user's programs have a camera open.
fn watchers() -> Vec<String> {
    use std::os::unix::fs::MetadataExt;
    let entries = |path: &std::path::Path| std::fs::read_dir(path).into_iter().flatten().flatten();
    let videos = entries(std::path::Path::new("/dev"))
        .any(|e| e.file_name().to_string_lossy().starts_with("video"));
    if !videos {
        return vec![];
    }
    // SAFETY: `geteuid` has no preconditions and always succeeds.
    let uid = unsafe { libc::geteuid() };
    entries(std::path::Path::new("/proc"))
        .filter(|e| e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()))
        .filter(|e| e.metadata().is_ok_and(|m| m.uid() == uid))
        .filter(|e| {
            entries(&e.path().join("fd")).any(|fd| {
                std::fs::read_link(fd.path())
                    .is_ok_and(|to| to.to_string_lossy().starts_with("/dev/video"))
            })
        })
        .filter_map(|e| std::fs::read_to_string(e.path().join("comm")).ok())
        .map(|name| match name.trim() {
            "pipewire" => "An application".into(),
            name => name.to_owned(),
        })
        // It only looks at what cameras there are.
        .filter(|name| name != "wireplumber")
        .collect()
}

impl Shell {
    /// Looks again, on the shell's slow clock.
    pub fn poll_privacy(&mut self) {
        let shown = bar::shows(&self.settings, &["privacy"])
            || bar::hears(&self.settings)
            || self.settings.osd_texts[KINDS.len() - 1] && self.settings.osd.enabled;
        if !shown {
            return;
        }
        // Whoever captured the screen for no longer than a picture takes is left out.
        let captures = self.snapshot["captures"].as_array().cloned().unwrap_or_default();
        let screen: Vec<String> = captures
            .iter()
            .filter_map(Value::as_str)
            .map(|name| match name {
                name if name.starts_with("xdg-desktop-por") => "An application".into(),
                name => name.to_owned(),
            })
            // The shell itself, for pictures of windows and its own recordings.
            .filter(|name| name != "rougarou")
            .collect();
        let before = std::mem::replace(&mut self.captures, screen.clone());
        let screen = screen.into_iter().filter(|n| before.contains(n)).collect();
        let mic_due = self
            .recorders
            .get_or_insert_with(listen::Listener::recorders)
            .due(true);
        let cam_due = self
            .cameras
            .get_or_insert_with(listen::Listener::cameras)
            .due(true);
        if !mic_due && !cam_due {
            self.privacy_changed([None, None, Some(screen)]);
            return;
        }
        self.work(
            move || {
                let mic = mic_due.then(|| {
                    let words = feed::args(&["pactl", "-f", "json", "list"]);
                    let text = feed::exec(&words, None, 5).unwrap_or_default();
                    listeners(&serde_json::from_str(&text).unwrap_or_default())
                });
                let camera = cam_due.then(watchers);
                (mic, camera)
            },
            move |shell, (mic, camera)| shell.privacy_changed([mic, camera, Some(screen)]),
        );
    }

    fn privacy_changed(&mut self, now: [Option<Vec<String>>; 3]) {
        let cfg = &self.settings.shell.privacy;
        let filters = [&cfg.mic_filter_regex, &cfg.cam_filter_regex, &cfg.screen_filter_regex];
        let mut news = None;
        let mut changed = false;
        for (i, list) in now.into_iter().enumerate() {
            let Some(mut list) = list else { continue };
            list.retain(|name| filters[i].is_empty() || !popups::found(filters[i], name));
            list.sort();
            list.dedup();
            if list == self.status.privacy[i] {
                continue;
            }
            if let Some(name) = list.iter().find(|n| !self.status.privacy[i].contains(n)) {
                news = Some((SENSES[i].1, format!("{name} {}", SENSES[i].2)));
            }
            self.status.privacy[i] = list;
            changed = true;
        }
        if changed {
            self.refresh_status();
        }
        if let Some((glyph, text)) = news {
            self.show_osd(Shown::Text {
                kind: KINDS.len() - 1,
                glyph,
                text,
                lit: true,
            });
        }
    }
}

#[test]
fn what_speakers_play_is_not_the_microphone() {
    let list = json!({"sources": [{"index": 1, "name": "out.monitor"}, {"index": 2, "name": "mic"}],
        "source_outputs": [{"source": 1, "properties": {"application.name": "Visualizer"}},
            {"source": 2, "properties": {"application.name": "Call"}}]});
    assert_eq!(listeners(&list), ["Call"]);
}
