//! The icons of applications in titlebars.
//!
//! The shell knows how to find and draw them, so a second process of this
//! program does it, on a thread that waits for it. Neither a slow disk nor a
//! broken icon reaches the compositor.
use std::{collections::HashMap, process::Command, sync::Arc};

use smithay::reexports::calloop::channel::{Event, channel};

use crate::state::Rougarou;

/// `side` rows of `side` pixels, premultiplied RGBA.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct TitleIcon {
    pub(super) side: usize,
    pub(super) pixels: Arc<[u8]>,
}

/// Which application, and how large.
type Key = (String, usize);

#[derive(Default)]
pub(crate) struct TitleIcons {
    /// `None` while one is on its way, and for an application without any.
    known: HashMap<Key, Option<TitleIcon>>,
    theme: Option<String>,
}

impl TitleIcons {
    pub(super) fn get(&self, app_id: &str, side: usize) -> Option<TitleIcon> {
        self.known.get(&(app_id.to_owned(), side))?.clone()
    }
}

impl Rougarou {
    /// Starts loading the icons that no titlebar asked for before.
    pub(super) fn load_title_icons(&mut self, wanted: Vec<Key>) {
        let theme = &self.config.theme.icon_theme;
        if self.title_icons.theme != *theme {
            self.title_icons.theme.clone_from(theme);
            self.title_icons.known.clear();
        }
        for key in wanted {
            if key.0.is_empty() || self.title_icons.known.contains_key(&key) {
                continue;
            }
            self.title_icons.known.insert(key.clone(), None);
            let (sender, receiver) = channel();
            let theme = self.title_icons.theme.clone();
            let of = (key.clone(), theme.clone());
            let added = self
                .loop_handle
                .insert_source(receiver, move |event, _, state| {
                    // One for a theme that is no longer used comes too late.
                    if let Event::Msg(icon) = event
                        && state.title_icons.theme == of.1
                    {
                        state.title_icons.known.insert(of.0.clone(), Some(icon));
                        crate::drm::redraw(state);
                    }
                });
            if let Err(error) = added {
                tracing::warn!(%error, "could not wait for a titlebar icon");
                continue;
            }
            std::thread::spawn(move || {
                if let Some(icon) = load(&key, theme.as_deref()) {
                    let _ = sender.send(icon);
                }
            });
        }
    }
}

fn load((app_id, side): &Key, theme: Option<&str>) -> Option<TitleIcon> {
    let mut command = Command::new(std::env::current_exe().ok()?);
    crate::apply_session_env(&mut command);
    if let Some(theme) = theme {
        command.env("ROUGAROU_TITLEBAR_ICONS", theme);
    }
    let output = command
        .args(["app-icon", &side.to_string(), app_id])
        .output()
        .inspect_err(|error| tracing::warn!(%error, "could not load a titlebar icon"))
        .ok()?;
    let whole = output.status.success() && output.stdout.len() == side * side * 4;
    whole.then(|| TitleIcon {
        side: *side,
        pixels: output.stdout.into(),
    })
}
