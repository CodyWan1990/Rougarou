//! Where new windows go: `[window_rules]`, and the places the last session's
//! apps had when `[session] restore_apps` is on.

use serde::{Deserialize, Serialize};

use super::*;
use crate::config::WindowRule;

/// How long after a login a window still counts as one of last time's.
const RESTORING: Duration = Duration::from_secs(90);

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Place {
    app_id: String,
    output: String,
    workspace: usize,
}

#[derive(Default)]
pub struct Rules {
    /// Windows that were placed once. What happens to them later is up to the user.
    placed: HashSet<usize>,
    /// Still to come from the last session.
    waiting: Vec<Place>,
    since: Option<std::time::Instant>,
}

impl Rules {
    pub(super) fn forget(&mut self, id: usize) {
        self.placed.remove(&id);
    }

    /// The place the next window of an app had, taken off the list.
    fn take(&mut self, app_id: &str) -> Option<Place> {
        if self.since.is_none_or(|since| since.elapsed() > RESTORING) {
            self.waiting.clear();
        }
        let at = self
            .waiting
            .iter()
            .position(|place| place.app_id.eq_ignore_ascii_case(app_id))?;
        Some(self.waiting.remove(at))
    }
}

fn path() -> Option<PathBuf> {
    crate::dirs::base(&["ROUGAROU_STATE_HOME", "XDG_STATE_HOME"], ".local/state")
        .map(|root| root.join("rougarou/session.json"))
}

/// The apps to start again, once each: most bring their other windows back themselves. The ones
/// the config starts anyway are left to it.
fn apps(places: &[Place], started: &[String]) -> Vec<String> {
    let mut apps: Vec<String> = vec![];
    for Place { app_id, .. } in places {
        let known = |list: &[String]| list.iter().any(|a| a.eq_ignore_ascii_case(app_id));
        if !app_id.is_empty() && !known(&apps) && !known(started) {
            apps.push(app_id.clone());
        }
    }
    apps
}

impl Rougarou {
    /// A session in a window must not touch what the real one saved.
    fn session_file(&self) -> Option<PathBuf> {
        (self.direct.is_some() || std::env::var_os("ROUGAROU_STATE_HOME").is_some())
            .then(path)
            .flatten()
    }

    /// Remembers which apps are open. Called while they still are: when the session ends from
    /// here, and by the shell before it turns the computer off.
    pub fn save_session(&self) {
        let Some(path) = self
            .session_file()
            .filter(|_| self.config.session.restore_apps)
        else {
            return;
        };
        let places: Vec<Place> = self
            .scroller
            .ipc_state()
            .1
            .into_iter()
            .map(|window| Place {
                app_id: window.app_id,
                output: window.output,
                workspace: window.workspace,
            })
            .collect();
        let saved = serde_json::to_string(&places)
            .map_err(io::Error::other)
            .and_then(|text| {
                std::fs::create_dir_all(path.parent().unwrap_or(&path))?;
                crate::config::editor::write(&path, &text)
            });
        if let Err(error) = saved {
            tracing::warn!(%error, "could not save the open apps");
        }
    }

    /// Reads what [`Self::save_session`] left and says which apps to start. It counts once, so a
    /// session that crashes does not bring back what crashed it.
    pub fn restore_session(&mut self) -> Vec<String> {
        let Some(path) = self.session_file() else {
            return vec![];
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return vec![];
        };
        if let Err(error) = std::fs::remove_file(&path) {
            tracing::warn!(%error, "could not clear the saved session; not restoring it");
            return vec![];
        }
        if !self.config.session.restore_apps {
            return vec![];
        }
        let places: Vec<Place> = serde_json::from_str(&text).unwrap_or_default();
        let started: Vec<String> = self
            .config
            .autostart
            .iter()
            .filter_map(|command| Path::new(command.first()?).file_name()?.to_str())
            .map(str::to_owned)
            .chain(self.config.scratchpads.iter().map(|s| s.app_id.clone()))
            .collect();
        let apps = apps(&places, &started);
        self.scroller.rules.waiting = places;
        self.scroller.rules.since = Some(std::time::Instant::now());
        apps
    }

    /// Puts a new window where it belongs, as soon as it says which app it is.
    pub(crate) fn place_window(&mut self, window: &Window) {
        let (_, app_id) = crate::screencopy::window_metadata(window);
        if app_id.is_empty()
            || self.is_scratchpad_window(window)
            || !self.scroller.rules.placed.insert(window.id())
        {
            return;
        }
        let rule = self.config.window_rule(&app_id).cloned();
        let last = self.scroller.rules.take(&app_id);
        if rule.is_none() && last.is_none() {
            return;
        }
        let WindowRule {
            workspace,
            monitor,
            floating,
            fullscreen,
            maximized,
        } = rule.unwrap_or_default();
        let Some((output, index)) = self.home_of(window.id()) else {
            return;
        };
        let known = |name: &String| self.scroller.monitor(name).is_some();
        let (last_output, last_workspace) = last
            .filter(|place| known(&place.output) && place.workspace < WORKSPACE_COUNT)
            .map(|place| (place.output, place.workspace))
            .unzip();
        let output = monitor.filter(known).or(last_output).unwrap_or(output);
        let workspace = workspace.or(last_workspace).unwrap_or(index);
        self.move_window_to(window.id(), &output, workspace);
        if let Some(floating) = floating {
            self.scroller
                .manual_floating
                .entry(window.id())
                .or_default()
                .floating = Some(floating);
            self.scroller.set_floating(window, floating);
        }
        if maximized {
            self.change_maximized(window, Some(true));
        }
        if fullscreen && let Some(monitor) = self.scroller.monitor_mut(&output) {
            let screen = monitor.output.clone();
            let before = monitor.workspaces[workspace]
                .fullscreen
                .replace(window.clone());
            if let Some(before) = before.filter(|before| before != window) {
                self.set_window_fullscreen(&before, None);
            }
            self.set_window_fullscreen(window, Some(&screen));
        }
        self.relayout(true);
        self.sync_focus();
    }
}

#[test]
fn last_times_apps_start_once_and_take_their_places() {
    let place = |app_id: &str, workspace| Place {
        app_id: app_id.into(),
        output: "DP-1".into(),
        workspace,
    };
    let list = vec![
        place("firefox", 1),
        place("Firefox", 2),
        place("mako", 0),
        place("", 0),
    ];
    assert_eq!(apps(&list, &["mako".into()]), ["firefox"]);
    let mut rules = Rules {
        waiting: list,
        since: Some(std::time::Instant::now()),
        ..Default::default()
    };
    assert_eq!(rules.take("firefox").map(|p| p.workspace), Some(1));
    assert_eq!(rules.take("firefox").map(|p| p.workspace), Some(2));
    assert_eq!(rules.take("firefox"), None);
    // A window opened later on is a new one.
    rules.since = None;
    assert_eq!(rules.take("mako"), None);
}
