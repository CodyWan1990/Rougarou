//! The session menu: a grid of buttons that leave the session, some after a countdown.
use super::*;
use draw::Rect;
use style::{FONT_BODY, FONT_CAPTION, SPACE_MD, SPACE_SM, SPACE_XS};
use ui::Action;
use view::{Variant, View};

const CELL: (f64, f64) = (152., 112.);
const PAD: f64 = 14.;

#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Entry {
    /// `lock`, `logout`, `suspend`, `lock_and_suspend`, `reboot`, `shutdown` or `command`.
    pub action: String,
    pub enabled: Option<bool>,
    pub command: String,
    pub label: String,
    pub glyph: String,
    pub variant: Variant,
    pub shortcut: String,
    pub countdown_seconds: f64,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Power {
    pub suspend: String,
    pub reboot: String,
    pub shutdown: String,
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Config {
    pub actions: Vec<Entry>,
    pub grid: bool,
    pub grid_columns: usize,
    pub show_shortcuts: bool,
    pub power: Power,
}

impl Default for Config {
    fn default() -> Self {
        let actions = ["lock", "logout", "lock_and_suspend", "reboot", "shutdown"]
            .iter()
            .enumerate()
            .map(|(i, action)| Entry {
                action: (*action).into(),
                shortcut: (i + 1).to_string(),
                variant: if *action == "shutdown" {
                    Variant::Destructive
                } else {
                    Variant::Default
                },
                ..Entry::default()
            })
            .collect();
        Self {
            actions,
            grid: false,
            grid_columns: 3,
            show_shortcuts: true,
            power: Power::default(),
        }
    }
}

/// Label, glyph and extra search words of a built-in action.
pub fn about(action: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match action {
        "lock" => ("Lock", "lock", "lock screen session"),
        "logout" => ("Log Out", "logout", "logout log out sign out exit session"),
        "suspend" => ("Suspend", "suspend", "suspend sleep pause"),
        "lock_and_suspend" => ("Lock & Suspend", "suspend", "lock and suspend sleep pause"),
        "reboot" => ("Reboot", "reboot", "reboot restart"),
        "shutdown" => (
            "Shut Down",
            "shutdown",
            "shutdown shut down power off poweroff",
        ),
        "command" => ("Custom", "terminal", "custom command action"),
        _ => return None,
    })
}

impl Entry {
    pub fn label(&self) -> &str {
        if self.label.is_empty() {
            about(&self.action).map_or("", |a| a.0)
        } else {
            &self.label
        }
    }
    pub fn glyph(&self) -> &str {
        if self.glyph.is_empty() {
            about(&self.action).map_or("", |a| a.1)
        } else {
            &self.glyph
        }
    }
    pub fn words(&self) -> String {
        format!(
            "{} {} {} {}",
            self.label(),
            self.action,
            about(&self.action).map_or("", |a| a.2),
            self.command
        )
        .to_lowercase()
    }
}

/// The last part of a shortcut such as `Ctrl+l` as a key, and the modifiers before it.
fn chord(text: &str) -> Option<(xkb::Keysym, [bool; 4])> {
    let (mods, name) = text
        .trim()
        .rsplit_once('+')
        .filter(|(_, name)| !name.is_empty())
        .unwrap_or(("", text.trim()));
    let key = xkb::keysym_from_name(name, xkb::KEYSYM_CASE_INSENSITIVE);
    let mods: Vec<_> = mods.split('+').map(|m| m.trim().to_lowercase()).collect();
    let has = |names: &[&str]| mods.iter().any(|m| names.contains(&m.as_str()));
    (key.raw() != 0).then(|| {
        (
            key,
            [
                has(&["ctrl", "control"]),
                has(&["shift"]),
                has(&["alt", "mod1"]),
                has(&["super", "logo", "mod4"]),
            ],
        )
    })
}

/// The entries that can be shown.
pub fn entries(settings: &Settings) -> Vec<&Entry> {
    settings
        .shell
        .session
        .actions
        .iter()
        .filter(|e| {
            e.enabled != Some(false)
                && about(&e.action).is_some()
                && (e.action != "command" || !e.command.trim().is_empty())
        })
        .collect()
}

fn columns(settings: &Settings, count: usize) -> usize {
    let cfg = &settings.shell.session;
    if cfg.grid {
        cfg.grid_columns.max(1).min(count.max(1))
    } else if count <= 5 {
        count.max(1)
    } else {
        count.div_ceil(2).min(5)
    }
}

pub fn size(settings: &Settings) -> (f64, f64) {
    let count = entries(settings).len().max(1);
    let across = columns(settings, count);
    let length = |cell: f64, n: usize| cell * n as f64 + SPACE_MD * (n - 1) as f64 + 2. * PAD;
    (
        length(CELL.0, across),
        length(CELL.1, count.div_ceil(across)),
    )
}

#[derive(Default)]
pub struct Panel {
    chosen: Option<usize>,
    /// The entry counting down, and since when.
    pub armed: Option<(usize, Instant)>,
}

impl Panel {
    pub fn draw(&self, v: &mut View, [x, y, w, h]: Rect, opacity: f64) {
        let settings = v.settings;
        let list = entries(settings);
        let across = columns(settings, list.len());
        let down = list.len().div_ceil(across).max(1);
        let each = |room: f64, n: usize| (room - 2. * PAD - SPACE_MD * (n - 1) as f64) / n as f64;
        let (cw, ch) = (each(w, across), each(h, down));
        for (i, entry) in list.into_iter().enumerate() {
            let rect = [
                x + PAD + (i % across) as f64 * (cw + SPACE_MD),
                y + PAD + (i / across) as f64 * (ch + SPACE_MD),
                cw,
                ch,
            ];
            let armed = self.armed.filter(|a| a.0 == i).map(|a| a.1);
            let (hot, chosen) = (v.over(rect), self.chosen == Some(i));
            let color = settings.role(match entry.variant {
                Variant::Destructive => "error",
                Variant::Secondary => "secondary",
                _ => "primary",
            });
            let ink = settings.role("on_surface");
            v.card(rect, opacity);
            v.lit(rect, color, chosen || armed.is_some(), hot);
            const SIDE: f64 = 48.;
            let (cx, label) = (
                rect[0] + cw / 2.,
                v.c.line(
                    v.font(FONT_BODY, 700),
                    entry.label(),
                    Some(cw - 2. * SPACE_SM),
                ),
            );
            let top = rect[1] + (ch - SIDE - SPACE_SM - label.h) / 2.;
            if armed.is_none() {
                v.badge(
                    [cx - SIDE / 2., top, SIDE],
                    entry.glyph(),
                    color,
                    hot || chosen,
                );
            }
            v.c.write(&label, cx - label.w / 2., top + SIDE + SPACE_SM, ink);
            if let Some(since) = armed {
                let left = (entry.countdown_seconds - since.elapsed().as_secs_f64()).max(0.);
                let middle = top + SIDE / 2.;
                v.c.ring(
                    cx,
                    middle,
                    SIDE / 2.,
                    5.,
                    left / entry.countdown_seconds,
                    color,
                );
                let line =
                    v.c.line(v.font(22., 700), &(left.ceil().max(1.)).to_string(), None);
                v.c.write(&line, cx - line.w / 2., middle - line.h / 2., ink);
            } else if settings.shell.session.show_shortcuts
                && let Some((key, mods)) = chord(&entry.shortcut)
            {
                let name = Some(xkb::keysym_to_utf8(key))
                    .map(|s| s.trim_end_matches('\0').to_uppercase())
                    .filter(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
                    .unwrap_or_else(|| xkb::keysym_get_name(key));
                let mods: String = ["Ctrl+", "Shift+", "Alt+", "Super+"]
                    .iter()
                    .zip(mods)
                    .filter(|(_, on)| *on)
                    .map(|(m, _)| *m)
                    .collect();
                let line = v.c.line(
                    v.font(FONT_CAPTION, 500),
                    &(mods + &name),
                    Some((cw - 2. * SPACE_MD).max(0.)),
                );
                let bh = line.h + 4.;
                let bw = (line.w + 2. * SPACE_XS).max(bh);
                // Like a key: darker than the button, with a lower edge.
                let key = [rect[0] + cw - bw - 6., rect[1] + 6., bw, bh];
                v.c.fill(
                    [key[0], key[1] + 2., bw, bh],
                    [settings.radius(3.); 4],
                    style::alpha(color, 0.5),
                );
                v.c.fill(key, [settings.radius(3.); 4], settings.role("surface"));
                v.c.write(
                    &line,
                    key[0] + (bw - line.w) / 2.,
                    key[1] + 2.,
                    settings.role("on_surface_variant"),
                );
            }
            v.hits.push(bar::hit(rect, Action::Session(i)));
        }
    }
}

impl Shell {
    fn arm(&mut self, i: usize) {
        let Some(seconds) = entries(&self.settings).get(i).map(|e| e.countdown_seconds) else {
            return;
        };
        if seconds <= 0. || self.session.armed.is_some_and(|a| a.0 == i) {
            return self.run_session(i);
        }
        (self.session.armed, self.session.chosen) = (Some((i, Instant::now())), Some(i));
        self.redraw();
    }

    /// A button in the menu or a launcher result.
    pub fn session_act(&mut self, i: usize) {
        if self.panel.as_deref() == Some("session") {
            self.arm(i)
        } else {
            self.run_session(i)
        }
    }

    fn run_session(&mut self, i: usize) {
        let Some(entry) = entries(&self.settings).get(i).map(|e| (*e).clone()) else {
            return;
        };
        self.close();
        if let Err(e) = self.leave(&entry) {
            self.notify(
                if entry.action.starts_with("lock") {
                    "Lock unavailable"
                } else {
                    "Session"
                }
                .into(),
                e.to_string(),
            );
        }
    }

    /// Runs a countdown that has ended.
    pub fn poll_session(&mut self) {
        let Some((i, since)) = self.session.armed else {
            return;
        };
        let seconds = entries(&self.settings)
            .get(i)
            .map_or(0., |e| e.countdown_seconds);
        if since.elapsed().as_secs_f64() >= seconds {
            self.run_session(i);
        }
    }

    /// `session <action>` from the command line.
    pub fn session_command(&mut self, name: &str) -> Result<()> {
        let action = name.replace('-', "_");
        if action == "command" || about(&action).is_none() {
            return Err("unknown session action (try: lock, suspend, lock-and-suspend, logout, reboot, shutdown)".into());
        }
        self.leave(&Entry {
            action,
            ..Entry::default()
        })
    }

    pub fn leave(&mut self, entry: &Entry) -> Result<()> {
        let custom = entry.command.trim();
        let end = match entry.action.as_str() {
            "logout" => Some("logging_out"),
            "reboot" => Some("rebooting"),
            "shutdown" => Some("shutting_down"),
            _ => None,
        };
        if let Some(end) = end.filter(|e| self.status.direct || *e == "logging_out") {
            self.last_hook(end);
        }
        if entry.action == "logout" && (custom.is_empty() || !self.status.direct) {
            if self.status.direct {
                self.control.action(json!({"cmd":"quit"}));
            } else {
                self.logout = true;
            }
            return Ok(());
        }
        if custom.is_empty() && entry.action == "lock" {
            return self.lock_session(false);
        }
        if !self.status.direct {
            return Err("Only locking and logging out work in a nested session.".into());
        }
        if custom.is_empty() && entry.action == "lock_and_suspend" {
            return self.lock_session(true);
        }
        let power = &self.settings.shell.session.power;
        let (own, verb) = match entry.action.as_str() {
            "suspend" => (&power.suspend, "suspend"),
            "reboot" => (&power.reboot, "reboot"),
            "shutdown" => (&power.shutdown, "poweroff"),
            _ => (&entry.command, ""),
        };
        let command = if custom.is_empty() {
            own.trim()
        } else {
            custom
        };
        let mut run = if command.is_empty() {
            std::process::Command::new("systemctl")
        } else {
            std::process::Command::new("/bin/sh")
        };
        if command.is_empty() {
            run.arg(verb);
        } else {
            run.args(["-lc", command]);
        }
        let child = run.spawn()?;
        crate::push_child(child);
        Ok(())
    }

    pub fn session_key(&mut self, key: xkb::Keysym) {
        use xkb::Keysym as K;
        let list = entries(&self.settings);
        let (count, across) = (list.len(), columns(&self.settings, list.len()) as isize);
        let held = self.keys.as_ref().map_or([false; 4], |k| {
            [
                xkb::MOD_NAME_CTRL,
                xkb::MOD_NAME_SHIFT,
                xkb::MOD_NAME_ALT,
                xkb::MOD_NAME_LOGO,
            ]
            .map(|m| k.mod_name_is_active(m, xkb::STATE_MODS_EFFECTIVE))
        });
        if let Some(i) = list
            .iter()
            .position(|e| chord(&e.shortcut) == Some((key, held)))
        {
            return self.arm(i);
        }
        let by = match key {
            K::Escape if self.session.armed.is_some() => {
                self.session.armed = None;
                return self.redraw();
            }
            K::Escape => return self.close(),
            K::Return | K::KP_Enter => {
                return if let Some(i) = self.session.chosen {
                    self.arm(i)
                };
            }
            K::Left => -1,
            K::Right => 1,
            K::Up => -across,
            K::Down => across,
            _ => return,
        };
        self.session.chosen = frame::step(self.session.chosen, by, count);
        if self.session.armed.map(|a| a.0) != self.session.chosen {
            self.session.armed = None;
        }
        self.redraw();
    }
}

#[test]
fn entries_columns_and_shortcuts_match_the_original() {
    let read = |toml: &str| Settings::read(toml);
    let settings = read("");
    assert_eq!(
        entries(&settings)
            .iter()
            .map(|e| e.label())
            .collect::<Vec<_>>(),
        ["Lock", "Log Out", "Lock & Suspend", "Reboot", "Shut Down"]
    );
    assert_eq!(size(&settings), (836., 140.));
    assert_eq!(
        [1, 5, 6, 7, 12].map(|n| columns(&settings, n)),
        [1, 5, 3, 4, 5]
    );
    let custom = read(
        "[shell.session]\ngrid=true\ngrid_columns=2\nactions=[{action='logout',countdown_seconds=5,shortcut='Ctrl+l'},{action='command'},{action='nope'},{action='reboot',enabled=false},{action='command',command='true',label='Mine',variant='primary'},{action='suspend'}]",
    );
    let list = entries(&custom);
    assert_eq!(
        list.iter().map(|e| e.label()).collect::<Vec<_>>(),
        ["Log Out", "Mine", "Suspend"]
    );
    assert_eq!(
        (size(&custom), chord(&list[0].shortcut)),
        (
            (344., 264.),
            Some((xkb::Keysym::l, [true, false, false, false]))
        )
    );
    for (settings, armed) in [(&settings, None), (&custom, Some((0, Instant::now())))] {
        let (w, h) = size(settings);
        let (mut data, mut hits) = (vec![0; (w * h * 4.) as usize], vec![]);
        Canvas::paint(&mut data, w as i32, h as i32, 1, |c| {
            Panel {
                chosen: Some(1),
                armed,
            }
            .draw(
                &mut View {
                    c,
                    settings,
                    pointer: None,
                    hits: &mut hits,
                },
                [0., 0., w, h],
                1.,
            )
        });
        assert_eq!(hits.len(), entries(settings).len());
        ui::assert_separate(&hits, w as i32, h as i32);
    }
}
