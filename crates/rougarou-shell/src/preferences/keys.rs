//! Keyboard & Shortcuts: a map of the keyboard and the mouse, and shortcuts drawn as keycaps.
use super::super::apps::App;
use super::super::{
    bar,
    draw::{Radii, Rect, inside},
    style::{self, *},
    view::{Variant, View},
};
use super::{
    Act, Ask, Effect, Open, Page, Record,
    catalog::{Control, Row, tr},
    controls::{SMALL, TALL, act, key_label},
    page::key,
    popups::Item,
    store,
};
use std::rc::Rc;

pub const PAGE: &str = "rougarou-shortcuts";
const COMMANDS: &str = "rougarou-shortcuts|rougarou-keys-commands";
/// Their keys are set where the scratchpads are.
const PADS: &str = "scratchpads|rougarou-scratchpad";
/// What a key can be given: an action, which comes first, an app or a command.
const APP: usize = 1;
pub const COMMAND: usize = 2;
/// The choices for a key: from one row to the next, and how many rows show.
pub const PITCH: f64 = 44. + SPACE_XS;
pub const ROWS: f64 = 5.;
/// Where the page shows all of the keyboard's card.
pub const END: &str = "keyboard-end";
const CAP: f64 = 24.;
const DROP: f64 = 22.;
/// How far the front of a keycap reaches below its top.
const DEPTH: f64 = 2.;
const MODS: [&str; 4] = ["Super", "Ctrl", "Alt", "Shift"];

/// Keys that read better with an icon: their name, the icon, and what stands beside it.
const ICONS: [(&str, &str, &str); 25] = [
    ("Left", "arrow-left", ""),
    ("Right", "arrow-right", ""),
    ("Up", "arrow-up", ""),
    ("Down", "arrow-down", ""),
    ("WheelScrollUp", "arrow-up", "Scroll"),
    ("WheelScrollDown", "arrow-down", "Scroll"),
    ("WheelScrollLeft", "arrow-left", "Scroll"),
    ("WheelScrollRight", "arrow-right", "Scroll"),
    ("space", "space", "Space"),
    ("Return", "corner-down-left", "Enter"),
    ("ISO_Left_Tab", "", "Tab"),
    ("BackSpace", "backspace", ""),
    ("XF86AudioRaiseVolume", "volume", "Up"),
    ("XF86AudioLowerVolume", "volume-2", "Down"),
    ("XF86AudioMute", "volume-off", "Mute"),
    ("XF86AudioMicMute", "microphone-off", "Mute"),
    ("XF86AudioPlay", "player-play", "Play"),
    ("XF86AudioPause", "player-pause", "Pause"),
    ("XF86AudioStop", "player-stop", "Stop"),
    ("XF86AudioNext", "player-skip-forward", "Next"),
    ("XF86AudioPrev", "player-skip-back", "Previous"),
    ("XF86MonBrightnessUp", "sun", "Up"),
    ("XF86MonBrightnessDown", "sun", "Down"),
    ("XF86KbdBrightnessUp", "keyboard", "Up"),
    ("XF86KbdBrightnessDown", "keyboard", "Down"),
];

/// The keyboard: each key's name, what is written on it, and its width. A key without a name is a gap.
// shortcut: always drawn as a US keyboard, build the rows from the active layout if others need theirs
const KEYBOARD: [&[(&str, &str, f64)]; 6] = [
    &[
        ("Escape", "Esc", 1.),
        ("", "", 1.),
        ("F1", "F1", 1.),
        ("F2", "F2", 1.),
        ("F3", "F3", 1.),
        ("F4", "F4", 1.),
        ("", "", 0.5),
        ("F5", "F5", 1.),
        ("F6", "F6", 1.),
        ("F7", "F7", 1.),
        ("F8", "F8", 1.),
        ("", "", 0.5),
        ("F9", "F9", 1.),
        ("F10", "F10", 1.),
        ("F11", "F11", 1.),
        ("F12", "F12", 1.),
        ("", "", 0.25),
        ("Print", "Prt", 1.),
        ("Scroll_Lock", "Scr", 1.),
        ("Pause", "Pse", 1.),
    ],
    &[
        ("grave", "`", 1.),
        ("1", "1", 1.),
        ("2", "2", 1.),
        ("3", "3", 1.),
        ("4", "4", 1.),
        ("5", "5", 1.),
        ("6", "6", 1.),
        ("7", "7", 1.),
        ("8", "8", 1.),
        ("9", "9", 1.),
        ("0", "0", 1.),
        ("minus", "-", 1.),
        ("equal", "=", 1.),
        ("BackSpace", "", 2.),
        ("", "", 0.25),
        ("Insert", "Ins", 1.),
        ("Home", "Home", 1.),
        ("Page_Up", "PgU", 1.),
    ],
    &[
        ("Tab", "Tab", 1.5),
        ("q", "Q", 1.),
        ("w", "W", 1.),
        ("e", "E", 1.),
        ("r", "R", 1.),
        ("t", "T", 1.),
        ("y", "Y", 1.),
        ("u", "U", 1.),
        ("i", "I", 1.),
        ("o", "O", 1.),
        ("p", "P", 1.),
        ("bracketleft", "[", 1.),
        ("bracketright", "]", 1.),
        ("backslash", "\\", 1.5),
        ("", "", 0.25),
        ("Delete", "Del", 1.),
        ("End", "End", 1.),
        ("Page_Down", "PgD", 1.),
    ],
    &[
        ("Caps_Lock", "Caps", 1.75),
        ("a", "A", 1.),
        ("s", "S", 1.),
        ("d", "D", 1.),
        ("f", "F", 1.),
        ("g", "G", 1.),
        ("h", "H", 1.),
        ("j", "J", 1.),
        ("k", "K", 1.),
        ("l", "L", 1.),
        ("semicolon", ";", 1.),
        ("apostrophe", "'", 1.),
        ("Return", "", 2.25),
        ("", "", 3.25),
    ],
    &[
        ("Shift", "Shift", 2.25),
        ("z", "Z", 1.),
        ("x", "X", 1.),
        ("c", "C", 1.),
        ("v", "V", 1.),
        ("b", "B", 1.),
        ("n", "N", 1.),
        ("m", "M", 1.),
        ("comma", ",", 1.),
        ("period", ".", 1.),
        ("slash", "/", 1.),
        ("Shift", "Shift", 2.75),
        ("", "", 1.25),
        ("Up", "", 1.),
        ("", "", 1.),
    ],
    &[
        ("Ctrl", "Ctrl", 1.25),
        ("Super", "Super", 1.25),
        ("Alt", "Alt", 1.25),
        ("space", "", 6.25),
        ("Alt", "Alt", 1.25),
        ("Super", "Super", 1.25),
        ("Menu", "Menu", 1.25),
        ("Ctrl", "Ctrl", 1.25),
        ("", "", 0.25),
        ("Left", "", 1.),
        ("Down", "", 1.),
        ("Right", "", 1.),
    ],
];
const UNITS: f64 = 18.25;

/// The mouse beside the keyboard: each button's name, what is written on it, and its place and size.
const MOUSE: [(&str, &str, Rect); 5] = [
    ("MouseLeft", "Left", [0.13, 0.13, 1.5, 3.1]),
    ("WheelScrollUp", "", [1.65, 0.45, 1., 0.8]),
    ("MouseMiddle", "", [1.84, 1.27, 0.62, 1.06]),
    ("WheelScrollDown", "", [1.65, 2.35, 1., 0.8]),
    ("MouseRight", "Right", [2.67, 0.13, 1.5, 3.1]),
];
/// What the wheel turns in, and the part under the hand, which reaches down to the edge.
const SLOT: Rect = [1.65, 0.45, 1., 2.7];
const PALM: f64 = 3.23;
/// How far the parts of the mouse are from its edge.
const RIM: f64 = 0.13;
const MOUSE_WIDE: f64 = 4.3;
/// Between the keyboard and the mouse.
const APART: f64 = 0.6;
/// The only action that takes a mouse button, and it takes nothing else.
const DRAG: &str = "tab-group-drag";

fn button(chord: &str) -> bool {
    matches!(split(chord).1, "MouseLeft" | "MouseMiddle" | "MouseRight")
}

/// What the colours on the keyboard stand for.
const FAMILIES: [(&str, &str); 3] = [
    ("primary", "Windows"),
    ("secondary", "Workspaces & monitors"),
    ("tertiary", "Desktop & apps"),
];

fn family(group: &str) -> usize {
    match group.rsplit('|').next().unwrap_or(group) {
        "rougarou-keys-workspaces" | "rougarou-keys-monitors" => 1,
        "rougarou-keys-commands" => 2,
        group if group.starts_with("shell-") => 2,
        _ => 0,
    }
}

/// The name a key has on the map; some keys have two.
fn place(name: &str) -> &str {
    match name {
        "Prior" => "Page_Up",
        "Next" => "Page_Down",
        "ISO_Left_Tab" => "Tab",
        name => name,
    }
}

/// Whether two chords are the same keys, however they are written.
pub fn same(a: &str, b: &str) -> bool {
    let ((a, x), (b, y)) = (split(a), split(b));
    a == b && place(x).eq_ignore_ascii_case(place(y))
}

/// The command that starts an app.
pub fn launch(id: &str) -> String {
    let exe = rougarou_config::process::own_path().unwrap_or_else(|_| "rougarou".into());
    store::join(&[exe, "msg".into(), "launch-app".into(), id.into()])
}

/// The app that a command starts, when `launch` made it.
fn launched(argv: &[String]) -> Option<&str> {
    match argv {
        [_, msg, launch, id] if msg == "msg" && launch == "launch-app" => {
            Some(id.strip_suffix(".desktop").unwrap_or(id))
        }
        _ => None,
    }
}

/// A shortcut in words.
fn spelled(chord: &str) -> String {
    let (mods, name) = split(chord);
    if mods.is_empty() {
        key_label(name)
    } else {
        format!("{mods}+{}", key_label(name))
    }
}

/// Whether a shortcut would take away a key that is needed for typing or moving about.
fn needed(mods: &str, key: &str) -> bool {
    matches!(mods, "" | "Shift")
        && !matches!(key, "Print" | "Scroll_Lock" | "Pause" | "Menu")
        && !key
            .strip_prefix('F')
            .is_some_and(|n| n.parse::<u8>().is_ok())
}

/// `mods` with one of them added or taken out.
fn toggled(mods: &str, wanted: &str) -> String {
    MODS.into_iter()
        .filter(|m| mods.split('+').any(|n| n == *m) != (*m == wanted))
        .collect::<Vec<_>>()
        .join("+")
}

/// How a key on the map looks: its colour, how much of it, and whether it is down.
struct Look {
    accent: u32,
    tint: f64,
    ink: u32,
    down: bool,
}

/// A key seen from above: a skirt, and a smaller face it slopes up to. Returns the face.
/// A part of the mouse is cut off where the shape it belongs to ends.
fn key_shape(v: &View, [x, y, w, h]: Rect, look: &Look, shell: Option<(Rect, Radii)>) -> Rect {
    let settings = v.settings;
    let (inset, lip) = ((h * 0.07).clamp(1., 4.), (h * 0.15).clamp(2., 7.));
    // A key is round whatever the corners of the theme.
    let r = settings.radius(7.).max(4.).min(h / 5.);
    let within = |by: f64, paint: &dyn Fn()| match shell {
        Some(([x, y, w, h], round)) => v.c.clip(
            [x + by, y + by, w - 2. * by, h - 2. * by],
            round.map(|r| r - by),
            paint,
        ),
        None => paint(),
    };
    within(0., &|| {
        v.c.fill([x, y, w, h], [r; 4], settings.role("surface"));
        v.c.fill(
            [x, y, w, h],
            [r; 4],
            style::alpha(look.accent, 0.2 + look.tint * 0.45),
        );
    });
    let drop = if look.down { lip * 0.6 } else { 0. };
    let face = [
        x + inset,
        y + inset / 2. + drop,
        w - 2. * inset,
        h - inset / 2. - lip,
    ];
    within(inset, &|| {
        v.c.fill(face, [r * 0.8; 4], settings.role("surface_variant"));
        v.c.fill(face, [r * 0.8; 4], style::alpha(look.accent, look.tint));
        v.c.gradient(
            face,
            [r * 0.8; 4],
            true,
            &[(0., 0x18ff_ffff), (1., 0x00ff_ffff)],
        );
    });
    face
}

/// The icon of a group of shortcuts.
pub fn emblem(group: &str) -> Option<&'static str> {
    if let Some(glyph) = match group.split(':').next().unwrap_or(group) {
        "panel-keys" => Some("keyboard"),
        "default-apps" => Some("apps"),
        "rougarou-tiling-floating" => Some("app-window"),
        "theme" => Some("palette"),
        "interface" => Some("typography"),
        "borders" => Some("border-outer"),
        "highlights" => Some("sparkles"),
        "motion" => Some("player-play"),
        "desktop-theme" => Some("brush"),
        "accessibility" => Some("accessible"),
        "built-in" | "providers" => Some("apps"),
        "windows" => Some("app-window"),
        "shadows" | "shape" => Some("shadow"),
        "blur" => Some("blur"),
        "transparency" => Some("droplet"),
        "panel-surfaces" | "layout" | "desktop" => Some("layout-dashboard"),
        "general" | "behavior" => Some("adjustments"),
        "directories" => Some("folder"),
        "monitors" | "display" | "rougarou-output" => Some("device-desktop"),
        "transition" | "effects" => Some("sparkles"),
        "automation" => Some("refresh"),
        "picker" => Some("photo"),
        "focus-styling" => Some("focus-2"),
        "pinned-apps" => Some("pin"),
        "clipboard" => Some("clipboard"),
        "navigation" => Some("compass"),
        "home" => Some("home"),
        "widgets" | "widget-list" => Some("layout-grid"),
        "screen-corners" => Some("border-radius"),
        "hot-corners" => Some("pointer"),
        "widget-defaults" => Some("capsule-horizontal"),
        "presets" => Some("bookmark"),
        "dead-zone" => Some("square-off"),
        "network" => Some("network"),
        "authentication" => Some("key"),
        "lock-screen" => Some("lock"),
        "privacy" => Some("eye-off"),
        "screenshot-capture" => Some("camera"),
        "screenshot-output" => Some("download"),
        "launcher" => Some("rocket"),
        "osd" | "toasts" => Some("message-circle"),
        "kinds" => Some("list-check"),
        "history" | "screen-time" => Some("history"),
        "filtering" => Some("filter"),
        "profile" => Some("user"),
        "formats" => Some("clock"),
        "monitor" => Some("activity"),
        "monitor-polling" => Some("refresh"),
        "monitor-thresholds" => Some("gauge"),
        "location" => Some("map-pin"),
        "weather" => Some("cloud"),
        "calendar-reminders" => Some("bell"),
        "audio" => Some("volume"),
        "media" => Some("music"),
        "session-panel" | "power" => Some("power"),
        "idle" => Some("moon"),
        "battery" => Some("battery"),
        "brightness" => Some("sun"),
        "night-light" => Some("moon"),
        "lifecycle" => Some("player-play"),
        "rougarou-tiling" => Some("layout-grid"),
        "rougarou-tiling-scrolling" => Some("arrows-horizontal"),
        "rougarou-tiling-master-stack" => Some("layout-sidebar"),
        "rougarou-tiling-dwindle" => Some("layout-dashboard"),
        "rougarou-tiling-monocle" => Some("square"),
        "rougarou-overview" => Some("grid-dots"),
        "rougarou-input" => Some("mouse"),
        "rougarou-rules" => Some("app-window"),
        "drives" => Some("device-usb"),
        "machine-time" => Some("clock"),
        "icons" => Some("folder"),
        "machine-printers" => Some("printer"),
        "machine-account" => Some("user"),
        "machine-updates" => Some("download"),
        "recording" => Some("video"),
        "window-switcher" => Some("switch-horizontal"),
        "rougarou-scratchpads" | "rougarou-scratchpad" => Some("notes"),
        _ => None,
    } {
        return Some(glyph);
    }
    Some(
        match group
            .strip_prefix("rougarou-keys-")
            .or_else(|| group.strip_prefix("shell-keys-"))?
        {
            "focus" => "arrows-move",
            "windows" => "app-window",
            "layout" => "layout-dashboard",
            "sizing" => "arrows-horizontal",
            "workspaces" => "stack-2",
            "monitors" => "device-desktop",
            "tabs" => "folders",
            "commands" => "terminal-2",
            "file" => "file-text",
            "panels" => "layout-sidebar",
            "screenshot" => "camera",
            "audio" => "volume",
            "display" => "sun",
            "themes" => "palette",
            "system" => "bell",
            "session" if group.starts_with("shell") => "power",
            "session" => "layout-grid",
            _ => return None,
        },
    )
}

/// The modifiers of a shortcut in a fixed order, and its key.
fn split(chord: &str) -> (String, &str) {
    let (mods, name) = chord.rsplit_once('+').unwrap_or(("", chord));
    let has = |wanted: &str| {
        mods.split('+').any(|m| {
            let m = match m.to_ascii_lowercase().as_str() {
                "control" => "ctrl".into(),
                "logo" | "mod4" | "win" => "super".into(),
                "mod1" => "alt".into(),
                m => m.to_string(),
            };
            m.eq_ignore_ascii_case(wanted)
        })
    };
    (
        MODS.into_iter()
            .filter(|m| has(m))
            .collect::<Vec<_>>()
            .join("+"),
        name,
    )
}

struct Cap {
    glyph: &'static str,
    label: String,
    modifier: bool,
}

fn caps(chord: &str) -> Vec<Cap> {
    let (mods, name) = split(chord);
    let icon = ICONS.iter().find(|(key, ..)| *key == name);
    mods.split('+')
        .filter(|m| !m.is_empty())
        .map(|m| Cap {
            glyph: "",
            label: m.into(),
            modifier: true,
        })
        .chain([Cap {
            glyph: icon.map_or("", |i| i.1),
            label: icon.map_or_else(|| key_label(name), |i| i.2.into()),
            modifier: false,
        }])
        .collect()
}

fn cap_width(v: &View, cap: &Cap) -> f64 {
    let text = if cap.label.is_empty() {
        0.
    } else {
        v.c.line(v.font(FONT_CAPTION, 700), &cap.label, None).w
    };
    let glyph = if cap.glyph.is_empty() {
        0.
    } else {
        FONT_BODY + if text > 0. { SPACE_XS } else { 0. }
    };
    (text + glyph + 14.).max(CAP).ceil()
}

pub fn caps_width(v: &View, chord: &str) -> f64 {
    caps(chord)
        .iter()
        .map(|cap| cap_width(v, cap) + 3.)
        .sum::<f64>()
        - 3.
}

/// The body of a key, seen slightly from the front.
fn keycap(v: &View, [x, y, w, h]: Rect, top: u32, side: u32) {
    let round = [v.settings.radius(5.); 4];
    v.c.fill([x, y + DEPTH, w, h], round, side);
    v.c.fill([x, y, w, h], round, top);
    v.c.border([x, y, w, h], round, 1., side);
}

/// Draws a shortcut as keys. Returns where it ends.
pub fn draw_caps(v: &View, chord: &str, mut x: f64, middle: f64, hot: bool) -> f64 {
    let settings = v.settings;
    let side = settings.role(if hot { "primary" } else { "outline" });
    for cap in caps(chord) {
        let wide = cap_width(v, &cap);
        keycap(
            v,
            [x, middle - (CAP + DEPTH) / 2., wide, CAP],
            settings.role(if cap.modifier {
                "surface"
            } else {
                "surface_variant"
            }),
            side,
        );
        let ink = settings.role(if cap.modifier {
            "on_surface_variant"
        } else {
            "primary"
        });
        inscribe(
            v,
            cap.glyph,
            &cap.label,
            [x, middle - (CAP + DEPTH) / 2., wide, CAP],
            (FONT_CAPTION, if cap.modifier { 400 } else { 700 }),
            ink,
        );
        x += wide + 3.;
    }
    x - 3.
}

/// What is written on a key, centred.
fn inscribe(
    v: &View,
    glyph: &str,
    label: &str,
    [x, y, w, h]: Rect,
    (size, weight): (f64, i32),
    ink: u32,
) {
    let line = (!label.is_empty()).then(|| v.c.line(v.font(size, weight), label, Some(w)));
    let icon = if glyph.is_empty() { 0. } else { size + 1. };
    let gap = if icon > 0. && line.is_some() {
        SPACE_XS
    } else {
        0.
    };
    let mut at = x + (w - icon - gap - line.as_ref().map_or(0., |l| l.w)) / 2.;
    if icon > 0. {
        v.c.glyph(style::glyph(glyph), icon, at + icon / 2., y + h / 2., ink);
        at += icon + gap;
    }
    if let Some(line) = line {
        v.c.write(&line, at, y + (h - line.h) / 2., ink);
    }
}

/// Something a key does.
struct Use {
    mods: String,
    key: String,
    chord: String,
    title: String,
    group: String,
    row: Option<usize>,
    record: Record,
}

impl Page {
    fn uses(&self) -> Vec<Use> {
        let Some(editor) = &self.keys else {
            return vec![];
        };
        let mut all = vec![];
        let mut add = |chord: &str, title: &str, group: String, row, record| {
            let (mods, key) = split(chord);
            all.push(Use {
                mods,
                key: key.into(),
                chord: chord.into(),
                title: title.into(),
                group,
                row,
                record,
            });
        };
        for row in self.rows.iter().filter(|r| r.page == PAGE) {
            if let Control::Shortcut(i) = row.control
                && let Some(entry) = editor.rows.get(i)
            {
                for chord in &entry.keys {
                    add(
                        chord,
                        &row.title,
                        key(row),
                        Some(i),
                        Record::Shortcut(i, chord.clone()),
                    );
                }
            }
        }
        for (chord, argv) in &editor.commands {
            add(
                chord,
                &launched(argv).map_or_else(|| argv.join(" "), |app| format!("Open {app}")),
                COMMANDS.into(),
                None,
                Record::Command(chord.clone(), argv.clone()),
            );
        }
        for (chord, name) in &editor.scratchpads {
            add(
                chord,
                &format!("Scratchpad: {name}"),
                PADS.into(),
                None,
                Record::Pad(name.clone(), chord.clone()),
            );
        }
        all
    }

    /// The keyboard with the keys in use lit, for one set of modifiers at a time.
    pub fn keyboard(&self, v: &mut View, x: f64, y: f64, w: f64) -> f64 {
        let (settings, c) = (v.settings, v.c);
        let uses = self.uses();
        if uses.is_empty() {
            return y;
        }
        let mut layers: Vec<(&str, usize)> = vec![];
        for item in &uses {
            match layers.iter_mut().find(|l| l.0 == item.mods) {
                Some(l) => l.1 += 1,
                None => layers.push((&item.mods, 1)),
            }
        }
        layers.sort_by_key(|l| std::cmp::Reverse(l.1));
        let layer = self
            .layer
            .as_deref()
            .or(layers.first().map(|l| l.0))
            .unwrap_or_default()
            .to_string();
        let (quiet, text) = (
            settings.role("on_surface_variant"),
            settings.role("on_surface"),
        );
        v.behind(
            |v| {
                let (left, wide, mut at) = (x + SPACE_LG, w - 2. * SPACE_LG, y + SPACE_MD);
                let mut from = left;
                for (mods, count) in &layers {
                    let on = *mods == layer;
                    let label = c.line(
                        v.font(FONT_CAPTION, 700),
                        &if mods.is_empty() {
                            "No modifier".into()
                        } else {
                            mods.replace('+', " + ")
                        },
                        None,
                    );
                    let count = c.line(v.font(FONT_CAPTION, 400), &count.to_string(), None);
                    let room = label.w + count.w + SPACE_SM + 2. * SPACE_MD;
                    if from > left && from + room > left + wide {
                        (from, at) = (left, at + SMALL + SPACE_XS);
                    }
                    let rect = [from, at, room, SMALL];
                    let (ink, _) = v.tab(rect, on);
                    c.write(
                        &label,
                        from + SPACE_MD,
                        at + (SMALL - label.h) / 2.,
                        ink,
                    );
                    c.write(
                        &count,
                        from + SPACE_MD + label.w + SPACE_SM,
                        at + (SMALL - count.h) / 2.,
                        if on { ink } else { quiet },
                    );
                    v.hits.push(bar::hit(rect, act(Act::Layer((*mods).into()))));
                    from += room + SPACE_XS;
                }
                at += SMALL + SPACE_MD;

                let pad = (wide * 0.012).clamp(5., 14.);
                // In a small window the keys would get too small to read, so the mouse goes below them.
                let beside = wide >= 560.;
                let extra = if beside { APART + MOUSE_WIDE } else { 0. };
                let unit = ((wide - 2. * pad) / (UNITS + extra)).min(60.);
                let (tall, gap) = (unit * 0.94, (unit * 0.06).clamp(1.5, 4.));
                // The top row stands apart, as on the real thing.
                let (broad, high) = (unit * UNITS + 2. * pad, tall * 6.25 + 2. * pad);
                let start = left + (wide - broad - extra * unit) / 2.;
                let (mouse, level) = if beside {
                    (start + broad + APART * unit, at)
                } else {
                    (
                        left + (wide - MOUSE_WIDE * unit) / 2.,
                        at + high + SPACE_MD,
                    )
                };
                for (x, y, broad, round) in [
                    (start, at, broad, [settings.radius(14.).max(6.); 4]),
                    // A mouse is round whatever the corners of the theme.
                    (
                        mouse,
                        level,
                        MOUSE_WIDE * unit,
                        [unit * 1.8, unit * 1.8, unit * 2.15, unit * 2.15],
                    ),
                ] {
                    c.fill(
                        [x, y + 3., broad, high],
                        round,
                        style::alpha(settings.role("shadow"), 0.35),
                    );
                    c.fill([x, y, broad, high], round, settings.role("surface"));
                    c.border([x, y, broad, high], round, 1., settings.role("outline"));
                }
                let roomy = unit >= 40.;
                let mut told: Option<(String, &str)> = None;
                let editing = self.asks.last().and_then(|open| {
                    if let Ask::Key { chord, .. } = &open.ask {
                        Some((open, chord))
                    } else {
                        None
                    }
                });
                let edge = RIM * unit + gap / 2.;
                let shell = (
                    [
                        mouse + edge,
                        level + edge,
                        MOUSE_WIDE * unit - 2. * edge,
                        high - 2. * edge,
                    ],
                    [1.8, 1.8, 2.15, 2.15].map(|r| r * unit - edge),
                );
                let [_, top, broad, tall_shell] = shell.0;
                let palm = level + PALM * unit + gap / 2.;
                let [px, py, pw, ph] = key_shape(
                    v,
                    // Further than the edge, so that its face ends in the curve too.
                    [shell.0[0], palm, broad, top + tall_shell - palm + 4.],
                    &Look {
                        accent: settings.role("outline"),
                        tint: 0.,
                        ink: quiet,
                        down: false,
                    },
                    Some(shell),
                );
                c.glyph(
                    style::glyph("paw"),
                    unit * 0.9,
                    px + pw / 2.,
                    py + ph / 2.,
                    style::alpha(quiet, 0.25),
                );
                let slot = [
                    mouse + SLOT[0] * unit + gap / 2.,
                    level + SLOT[1] * unit + gap / 2.,
                    SLOT[2] * unit - gap,
                    SLOT[3] * unit - gap,
                ];
                let slot = (slot, [slot[2] / 2.; 4]);
                c.fill(slot.0, slot.1, style::alpha(settings.role("shadow"), 0.5));
                let mut spots: Vec<_> = MOUSE
                    .iter()
                    .map(|(name, label, [x, y, w, h])| {
                        let rect = [
                            mouse + x * unit + gap / 2.,
                            level + y * unit + gap / 2.,
                            w * unit - gap,
                            h * unit - gap,
                        ];
                        let shape = match *name {
                            "MouseMiddle" => None,
                            "MouseLeft" | "MouseRight" => Some(shell),
                            _ => Some(slot),
                        };
                        (rect, name, label, shape)
                    })
                    .collect();
                let mut top = at + pad;
                for (n, keys) in KEYBOARD.iter().enumerate() {
                    let mut from = start + pad;
                    for (name, label, units) in *keys {
                        let rect = [
                            from + gap / 2.,
                            top + gap / 2.,
                            unit * units - gap,
                            tall - gap,
                        ];
                        from += unit * units;
                        if !name.is_empty() {
                            spots.push((rect, name, label, None));
                        }
                    }
                    top += if n == 0 { tall * 1.25 } else { tall };
                }
                for (rect, name, label, shape) in spots {
                    let modifier = MODS.contains(name);
                    let held = modifier && layer.split('+').any(|m| m == *name);
                    let used = uses
                        .iter()
                        .find(|u| u.mods == layer && place(&u.key).eq_ignore_ascii_case(name));
                    let locked = !modifier && used.is_none() && needed(&layer, name);
                    let over = v.over(rect);
                    let hot = over && !locked;
                    let chord = used.map_or_else(
                        || {
                            if layer.is_empty() {
                                name.to_string()
                            } else {
                                format!("{layer}+{name}")
                            }
                        },
                        |u| u.chord.clone(),
                    );
                    let look = match used {
                        Some(item) => {
                            let accent = settings.role(FAMILIES[family(&item.group)].0);
                            Look {
                                accent,
                                tint: if hot { 0.5 } else { 0.26 },
                                ink: accent,
                                down: hot,
                            }
                        }
                        None if held => Look {
                            accent: text,
                            tint: 0.85,
                            ink: settings.role("surface"),
                            down: true,
                        },
                        None => Look {
                            accent: settings.role("outline"),
                            tint: if hot { 0.3 } else { 0. },
                            ink: if modifier || hot { text } else { quiet },
                            down: false,
                        },
                    };
                    let mine = editing.is_some_and(|(_, now)| same(now, &chord));
                    let look = if mine && shape.is_some() {
                        Look {
                            accent: settings.role("primary"),
                            tint: 0.85,
                            ink: settings.role("surface"),
                            down: true,
                        }
                    } else {
                        look
                    };
                    let [fx, fy, fw, fh] = key_shape(v, rect, &look, shape);
                    let glyph = if label.is_empty() {
                        ICONS.iter().find(|i| i.0 == *name).map_or("", |i| i.1)
                    } else {
                        ""
                    };
                    let long = label.chars().count() > 1;
                    let size = if long {
                        (unit * 0.24).clamp(9., 13.)
                    } else {
                        (unit * 0.32).clamp(11., 17.)
                    };
                    let room = if roomy { fw - unit * 0.1 } else { fw };
                    let label = match *label {
                        "Home" if c.line(v.font(size, 700), label, None).w > room => "Hm",
                        "Super" if c.line(v.font(size, 700), label, None).w > room => "Sup",
                        "Right" if c.line(v.font(size, 700), label, None).w > room => "Rt",
                        label => label,
                    };
                    let icon = used
                        .and_then(|u| emblem(u.group.rsplit('|').next()?))
                        .filter(|_| roomy);
                    let mark = |icon, x, y| {
                        c.glyph(
                            style::glyph(icon),
                            unit * 0.24,
                            x,
                            y,
                            style::alpha(text, if hot { 1. } else { 0.7 }),
                        );
                    };
                    if *name == "MouseMiddle" {
                        // The ridges of the wheel.
                        for i in 1..6 {
                            c.fill(
                                [
                                    fx + fw * 0.2,
                                    fy + fh * f64::from(i) / 6. - 1.,
                                    fw * 0.6,
                                    2.,
                                ],
                                [1.; 4],
                                style::alpha(look.ink, 0.6),
                            );
                        }
                    } else if shape.is_some() {
                        let middle = fy + fh / 2.;
                        let mut room = fw;
                        if let Some(icon) = icon {
                            if label.is_empty() {
                                room = fw * 0.6;
                                mark(icon, fx + fw * 0.7, middle);
                            } else {
                                mark(icon, fx + fw / 2., middle + unit * 0.45);
                            }
                        }
                        inscribe(v, glyph, label, [fx, fy, room, fh], (size, 700), look.ink);
                    } else if roomy {
                        // The legend in the corner leaves room for what the key does.
                        let edge = unit * 0.1;
                        if glyph.is_empty() {
                            let line = c.line(v.font(size, 700), label, Some(fw - edge));
                            c.write(&line, fx + edge, fy + edge * 0.5, look.ink);
                        } else {
                            c.glyph(
                                style::glyph(glyph),
                                size,
                                fx + edge + size / 2.,
                                fy + edge + size / 2.,
                                look.ink,
                            );
                        }
                        if let Some(icon) = icon {
                            let inner = edge + unit * 0.12;
                            mark(icon, fx + fw - inner, fy + fh - inner);
                        }
                    } else {
                        inscribe(v, glyph, label, [fx, fy, fw, fh], (size, 700), look.ink);
                    }
                    if modifier && used.is_none() {
                        v.hits
                            .push(bar::hit(rect, act(Act::Layer(toggled(&layer, name)))));
                        continue;
                    }
                    if over {
                        told = Some((
                            chord.clone(),
                            used.map_or(
                                if locked && MOUSE.iter().any(|m| m.0 == *name) {
                                    "Needed for clicking and scrolling. Click Super, Ctrl or Alt first."
                                } else if locked {
                                    "Needed for typing. Click Super, Ctrl or Alt first."
                                } else if *name == "MouseLeft" && layer.contains("Super") {
                                    "Moves and resizes windows. Click to use it for something else."
                                } else {
                                    "Free. Click to use it."
                                },
                                |u| &u.title,
                            ),
                        ));
                    }
                    if locked {
                        continue;
                    }
                    if mine && shape.is_none() {
                        c.border(
                            [rect[0] - 1., rect[1] - 1., rect[2] + 2., rect[3] + 2.],
                            [settings.radius(7.).max(4.); 4],
                            2.,
                            settings.role("primary"),
                        );
                    }
                    // A key that has a command opens where that was chosen.
                    let tab = match used.map(|u| &u.record) {
                        Some(Record::Command(_, argv)) => {
                            if launched(argv).is_some() {
                                APP
                            } else {
                                COMMAND
                            }
                        }
                        _ => 0,
                    };
                    v.hits.push(bar::hit(
                        rect,
                        act(if mine {
                            Act::Dismiss
                        } else {
                            Act::MapKey(chord, tab)
                        }),
                    ));
                }
                at = level + high + SPACE_MD;
                if let Some((open, chord)) = editing {
                    return self.key_editor(
                        v,
                        open,
                        uses.iter().find(|u| same(&u.chord, chord)),
                        [left, at, wide],
                    );
                }

                let middle = at + (CAP + DEPTH) / 2.;
                let mut from = left;
                let mut row = middle;
                let legend = FAMILIES.map(|(role, name)| {
                    let line = c.line(v.font(FONT_CAPTION, 500), name, None);
                    let width = 10. + SPACE_SM + line.w;
                    if from > left && from + width > left + wide {
                        from = left;
                        row += CAP;
                    }
                    let pos = (from, row);
                    from += width + SPACE_LG;
                    (pos, role, line)
                });
                let hint = c.line(
                    v.font(FONT_CAPTION, 400),
                    "Click a key or mouse button to set what it does",
                    Some(wide),
                );
                if from + hint.w > left + wide {
                    row += CAP;
                    from = left;
                } else {
                    from = left + wide - hint.w;
                }
                if self.recording.is_some() && self.moving {
                    v.text(
                        "Press the new keys, or Esc to leave it as it is",
                        (FONT_BODY, 700),
                        left,
                        middle,
                        wide,
                        settings.role("primary"),
                    );
                } else if let Some((chord, title)) = told {
                    let end = draw_caps(v, &chord, left, middle, false) + SPACE_MD;
                    v.text(
                        title,
                        (FONT_BODY, 700),
                        end,
                        middle,
                        left + wide - end,
                        text,
                    );
                } else {
                    for ((x, y), role, line) in legend {
                        c.fill([x, y - 5., 10., 10.], [3.; 4], settings.role(role));
                        c.write(&line, x + 10. + SPACE_SM, y - line.h / 2., text);
                    }
                    c.write(&hint, from, row - hint.h / 2., quiet);
                }
                row + (CAP + DEPTH) / 2. + SPACE_MD
            },
            |end| {
                c.fill(
                    [x, y, w, end - y],
                    [settings.radius(12.); 4],
                    style::alpha(settings.role("surface_variant"), 0.4),
                )
            },
        )
    }

    /// Asks what a key on the map should do.
    pub(super) fn map_key(&mut self, chord: String, tab: usize) -> Option<Effect> {
        let now = self.uses().into_iter().find(|u| same(&u.chord, &chord));
        let editor = self.keys.as_ref()?;
        let mut chosen = String::new();
        let items = match tab {
            APP => {
                if let Some(Use {
                    record: Record::Command(_, argv),
                    ..
                }) = &now
                {
                    chosen = argv.last().cloned().unwrap_or_default();
                }
                App::all()
                    .into_iter()
                    .map(|a| {
                        let (id, name) = (a.id.clone(), a.name.clone());
                        Item {
                            icon: a.take_icon().map(Rc::new),
                            glyph: String::new(),
                            ..Item::new(&id, &name)
                        }
                    })
                    .collect()
            }
            COMMAND => {
                if let Some(Use {
                    record: Record::Command(_, argv),
                    ..
                }) = &now
                {
                    chosen = store::join(argv);
                }
                let lines: std::collections::BTreeSet<_> = editor
                    .commands
                    .iter()
                    .filter(|(_, argv)| launched(argv).is_none())
                    .map(|(_, argv)| store::join(argv))
                    .collect();
                lines
                    .iter()
                    .map(|line| Item {
                        glyph: "terminal-2".into(),
                        ..Item::new(line, line)
                    })
                    .collect()
            }
            _ => {
                chosen = now
                    .as_ref()
                    .and_then(|n| n.row)
                    .map(|i| i.to_string())
                    .unwrap_or_default();
                self.rows
                    .iter()
                    .filter(|r| r.page == PAGE)
                    .filter_map(|row| {
                        let Control::Shortcut(i) = row.control else {
                            return None;
                        };
                        let entry = editor.rows.get(i)?;
                        if (entry.id == DRAG) != button(&chord) {
                            return None;
                        }
                        let keys = entry
                            .keys
                            .iter()
                            .map(|k| spelled(k))
                            .collect::<Vec<_>>()
                            .join(", ");
                        let note = if keys.is_empty() {
                            super::catalog::group(&row.group)
                        } else {
                            keys
                        };
                        Some(Item {
                            glyph: emblem(&row.group).unwrap_or("settings").into(),
                            note,
                            ..Item::new(&i.to_string(), &row.title)
                        })
                    })
                    .collect()
            }
        };
        let key = chord.clone();
        let pick = move |value: &str| match tab {
            APP => Act::Command(Some(key.clone()), key.clone(), launch(value)),
            COMMAND => Act::Command(Some(key.clone()), key.clone(), value.into()),
            _ => value
                .parse()
                .map_or(Act::Nothing, |i| Act::MapTo(key.clone(), Some(i))),
        };
        self.ask(Ask::Key {
            chord,
            tab,
            items,
            chosen,
            pick: Rc::new(pick),
        });
        self.jump = Some(END.into());
        None
    }

    /// What the chosen key does and could do, below the keyboard. Returns where it ended.
    fn key_editor(&self, v: &mut View, open: &Open, now: Option<&Use>, [x, y, w]: [f64; 3]) -> f64 {
        let Ask::Key {
            chord,
            tab,
            items: all,
            chosen,
            ..
        } = &open.ask
        else {
            return y;
        };
        let settings = v.settings;
        let (text, quiet, accent) = (
            settings.role("on_surface"),
            settings.role("on_surface_variant"),
            settings.role("primary"),
        );
        v.rule([x, y, w, 1.]);
        let y = y + SPACE_MD;
        let middle = y + SMALL / 2.;
        let mut end = x + w - SMALL;
        v.button(
            [end, y, SMALL, SMALL],
            "close",
            "",
            Variant::Ghost,
            act(Act::Dismiss),
        );
        let stacked = now.is_some() && w < 720.;
        let tools = if stacked { y + SMALL + SPACE_XS } else { y };
        if let Some(now) = now {
            let list = (now.group != PADS).then(|| {
                (
                    "list-check",
                    "Show in list",
                    Act::Reveal(now.group.clone(), now.row),
                )
            });
            for (glyph, label, run) in [
                Some(("trash", "Remove", Act::MapTo(chord.clone(), None))),
                list,
                // Only keys can be recorded.
                (!button(chord))
                    .then(|| ("keyboard", "Change keys", Act::MapMove(now.record.clone()))),
            ]
            .into_iter()
            .flatten()
            {
                let label = if w < 420. { "" } else { label };
                let wide = if label.is_empty() {
                    SMALL
                } else {
                    v.button_width(glyph, label)
                };
                end -= wide + SPACE_XS;
                v.button(
                    [end, tools, wide, SMALL],
                    glyph,
                    label,
                    Variant::Default,
                    act(run),
                );
            }
        }
        if stacked {
            end = x + w - SMALL;
        }
        let from = draw_caps(v, chord, x, middle, false) + SPACE_MD;
        v.text(
            now.map_or("Not used yet", |n| &n.title),
            (FONT_BODY, 700),
            from,
            middle,
            end - SPACE_SM - from,
            if now.is_some() { text } else { quiet },
        );

        let y = tools + SMALL + SPACE_MD;
        let tabs = [
            ("keyboard", "Action"),
            ("apps", "App"),
            ("terminal-2", "Command"),
        ];
        let tabs: Vec<_> = tabs
            .iter()
            .take(if button(chord) { 1 } else { tabs.len() })
            .enumerate()
            .map(|(i, (glyph, label))| {
                (
                    *glyph,
                    *label,
                    act(if i == *tab {
                        Act::Nothing
                    } else {
                        Act::MapKey(chord.clone(), i)
                    }),
                )
            })
            .collect();
        let wide = v.strip_width(&tabs, SPACE_MD);
        v.strip(
            [x, y, wide, TALL],
            &tabs,
            Some(*tab),
            settings.role("surface"),
            SPACE_MD,
        );
        let hint = [
            "Search actions…",
            "Search apps…",
            "Type a command, then press Enter",
        ][*tab];
        let (start, y) = if w - wide - SPACE_SM < 290. {
            (x, y + TALL + SPACE_SM)
        } else {
            (x + wide + SPACE_SM, y)
        };
        self.query_box(v, [start, y, x + w - start, TALL], &open.query, hint);

        let y = y + TALL + SPACE_SM;
        let across = ((w / if *tab == 0 { 320. } else { 250. }) as usize).clamp(1, 4);
        // As tall as all the choices need, so that it stays the same while searching.
        let area = [
            x,
            y,
            w,
            (all.len().div_ceil(across) as f64).clamp(1., ROWS) * PITCH - SPACE_XS,
        ];
        self.list.set((area, across));
        let items = open.items();
        let rows = items.len().div_ceil(across) as f64;
        if items.is_empty() {
            v.text(
                if *tab == COMMAND {
                    "For example: kitty --single-instance"
                } else {
                    "Nothing found"
                },
                (FONT_BODY, 400),
                x + SPACE_SM,
                y + PITCH / 2.,
                w,
                quiet,
            );
        }
        let limit = v.scroll(
            area,
            open.scroll,
            rows * PITCH - SPACE_XS > area[3],
            |v, x, y, w| {
                let each = (w - (across - 1) as f64 * SPACE_XS) / across as f64;
                for (i, item) in items.iter().enumerate() {
                    let cell = [
                        x + (i % across) as f64 * (each + SPACE_XS),
                        y + (i / across) as f64 * PITCH,
                        each,
                        PITCH - SPACE_XS,
                    ];
                    if cell[1] + PITCH < area[1] || cell[1] > area[1] + area[3] {
                        continue;
                    }
                    let (hot, on, round) = (
                        v.over(cell),
                        item.value == *chosen,
                        [settings.radius(8.); 4],
                    );
                    v.c.fill(
                        cell,
                        round,
                        if hot || on {
                            style::alpha(accent, if hot { 0.2 } else { 0.14 })
                        } else {
                            style::alpha(settings.role("surface"), 0.6)
                        },
                    );
                    if i == open.selected {
                        v.c.border(cell, round, 1., style::alpha(accent, 0.8));
                    }
                    let middle = cell[1] + cell[3] / 2.;
                    let ink = if on || hot { accent } else { quiet };
                    match &item.icon {
                        Some(icon) => v.c.picture(icon, cell[0] + SPACE_SM, middle - 12., 24., 1.),
                        None => {
                            v.c.glyph(
                                style::glyph(if item.glyph.is_empty() {
                                    "apps"
                                } else {
                                    &item.glyph
                                }),
                                16.,
                                cell[0] + SPACE_SM + 12.,
                                middle,
                                ink,
                            );
                        }
                    }
                    let (from, room) = (cell[0] + 2. * SPACE_SM + 24., each - 3. * SPACE_SM - 24.);
                    let lift = if item.note.is_empty() { 0. } else { 8. };
                    v.text(
                        &item.label,
                        (FONT_CAPTION, 700),
                        from,
                        middle - lift,
                        room,
                        text,
                    );
                    if lift > 0. {
                        v.text(
                            &item.note,
                            (FONT_CAPTION, 400),
                            from,
                            middle + lift,
                            room,
                            quiet,
                        );
                    }
                    v.hits
                        .push(bar::hit(cell, act(Act::Pick(item.value.clone()))));
                }
                y + (rows * PITCH - SPACE_XS).max(0.)
            },
        );
        self.limits.borrow_mut()[2] = limit;
        area[1] + area[3] + SPACE_MD
    }

    /// How many of a group's actions have a key.
    pub fn bound_count(&self, rows: &[&Row]) -> Option<(usize, usize)> {
        let editor = self.keys.as_ref()?;
        let actions: Vec<_> = rows
            .iter()
            .filter_map(|r| {
                if let Control::Shortcut(i) = r.control {
                    editor.rows.get(i)
                } else {
                    None
                }
            })
            .collect();
        (!actions.is_empty()).then(|| {
            (
                actions.iter().filter(|e| !e.keys.is_empty()).count(),
                actions.len(),
            )
        })
    }

    /// An action and its shortcuts on one line. Returns where it ended.
    pub fn key_row(&self, v: &mut View, row: &Row, x: f64, y: f64, w: f64) -> f64 {
        let (settings, c, pointer) = (v.settings, v.c, v.pointer);
        let entry = match &row.control {
            Control::Shortcut(i) => self.keys.as_ref().and_then(|k| Some((*i, k.rows.get(*i)?))),
            _ => None,
        };
        let changed = self.changed(row);
        let column = (w * 0.38).clamp(120., 300.);
        let id = entry.map_or_else(|| row.path.join("."), |(_, e)| format!("bindings.{}", e.id));
        let sure = self.confirm.as_ref() == Some(&id);
        let lit = entry.is_some_and(|(i, _)| self.lit == Some(i));
        v.behind(
            |v| {
                let line = v.height(FONT_BODY);
                let title =
                    v.c.block(v.font(FONT_BODY, 700), &row.title, column - SPACE_MD, 2);
                let first = y + SPACE_XS + SMALL / 2.;
                let top = if title.h > line * 1.5 {
                    y + SPACE_XS
                } else {
                    first - title.h / 2.
                };
                if changed {
                    c.fill(
                        [x - 9., first - 2.5, 5., 5.],
                        [2.5; 4],
                        settings.role("primary"),
                    );
                }
                c.write(&title, x, top, settings.role("on_surface"));
                let mut end = top + title.h;
                // A shortcut's default matters once it is about to come back.
                let note = if sure {
                    Some(tr("settings.actions.reset").to_string() + "?  " + &row.note)
                } else {
                    (entry.is_none() && !row.note.is_empty()).then(|| row.note.clone())
                };
                if let Some(note) = note {
                    let note = c.block(v.font(FONT_CAPTION, 400), &note, column - SPACE_MD, 5);
                    c.write(
                        &note,
                        x,
                        end + 2.,
                        settings.role(if sure { "error" } else { "on_surface_variant" }),
                    );
                    end += 2. + note.h;
                }
                let room = w - column - 2. * CAP;
                let bottom = self.block(v, row, x + column, y + SPACE_XS, room);
                if changed {
                    let undo = match entry {
                        Some((i, e)) => Act::Keys(i, e.defaults.clone()),
                        None => Act::Set(vec![(row.path.clone(), None)]),
                    };
                    v.tool(
                        [x + w - CAP, first - CAP / 2., CAP, CAP],
                        "arrow-back-up",
                        FONT_BODY,
                        "",
                        if sure {
                            Variant::Destructive
                        } else {
                            Variant::Ghost
                        },
                        Some(act(Act::Confirm(id.clone(), std::rc::Rc::new(undo)))),
                    );
                }
                end.max(bottom) + SPACE_XS
            },
            |end| {
                let rect = [x - 12., y, w + 24., end - y];
                let fill = if lit {
                    style::alpha(settings.role("primary"), 0.16)
                } else if pointer.is_some_and(|(px, py)| inside(rect, px, py)) {
                    style::alpha(settings.role("on_surface"), 0.05)
                } else {
                    0
                };
                c.fill(rect, [settings.radius(6.); 4], fill);
            },
        )
    }

    /// A run of numbered actions, such as one for each workspace, as a grid. Returns where it ended.
    pub fn key_grid(
        &self,
        v: &mut View,
        title: &str,
        rows: &[&Row],
        x: f64,
        mut y: f64,
        w: f64,
    ) -> f64 {
        let (settings, c) = (v.settings, v.c);
        let line = v.height(FONT_BODY);
        v.text(
            title,
            (FONT_BODY, 700),
            x,
            y + SPACE_XS + line / 2.,
            w,
            settings.role("on_surface"),
        );
        y += line + SPACE_SM;
        let longest = rows
            .iter()
            .filter_map(|row| match row.control {
                Control::Shortcut(i) => self.keys.as_ref()?.rows.get(i),
                _ => None,
            })
            .flat_map(|entry| &entry.keys)
            .map(|key| caps_width(v, key))
            .fold(0., f64::max);
        let across = ((w / (longest + DROP + 18. + CAP + SPACE_SM).max(205.)) as usize).clamp(1, 3);
        let each = w / across as f64;
        for part in rows.chunks(across) {
            let mut bottom = y;
            for (i, row) in part.iter().enumerate() {
                let left = x + i as f64 * each;
                if matches!(row.control, Control::Shortcut(i) if self.lit == Some(i)) {
                    c.fill(
                        [left - SPACE_XS, y, each - SPACE_XS, SMALL],
                        [settings.radius(6.); 4],
                        style::alpha(settings.role("primary"), 0.16),
                    );
                }
                v.text(
                    numbered(&row.title).map_or("", |n| n.1),
                    (FONT_BODY, 400),
                    left,
                    y + SMALL / 2.,
                    16.,
                    settings.role("on_surface_variant"),
                );
                bottom = self
                    .block(v, row, left + 18., y, each - 18. - CAP - SPACE_SM)
                    .max(bottom);
            }
            y = bottom + 2.;
        }
        y
    }

    /// Shortcuts side by side, each with a way to remove it. To the right of them is a button to add one. Returns where they end.
    #[allow(clippy::too_many_arguments)]
    pub fn chords(
        &self,
        v: &mut View,
        [x, mut y, w]: [f64; 3],
        keys: &[String],
        max: Option<usize>,
        record: &dyn Fn(String) -> Record,
        take: &dyn Fn(&str) -> Act,
    ) -> f64 {
        let settings = v.settings;
        let mut at = x;
        if max.is_none_or(|max| keys.len() < max) {
            v.tool(
                [x + w, y + (SMALL - CAP) / 2., CAP, CAP],
                "add",
                FONT_BODY,
                "",
                Variant::Default,
                Some(act(Act::Record(record(String::new())))),
            );
        }
        let adding = self
            .recording
            .as_ref()
            .is_some_and(|(r, _)| *r == record(String::new()));
        if keys.is_empty() && !adding {
            v.text(
                "Not set",
                (FONT_CAPTION, 400),
                x,
                y + SMALL / 2.,
                w,
                settings.role("on_surface_variant"),
            );
        }
        for chord in keys.iter().map(String::as_str).chain(adding.then_some("")) {
            let target = record(chord.into());
            let recording = self.recording.as_ref().is_some_and(|(r, _)| *r == target);
            let hint = tr("settings.controls.keybind.recording-placeholder");
            let wide = match () {
                _ if recording => (v.button_width("keyboard", hint)).min(w),
                _ => caps_width(v, chord),
            };
            let full = wide + if recording { 0. } else { DROP };
            if at > x && at + full > x + w {
                (at, y) = (x, y + SMALL + 2.);
            }
            let middle = y + SMALL / 2.;
            let rect = [at, middle - (CAP + DEPTH) / 2., wide, CAP + DEPTH];
            if recording {
                let (round, ink) = ([settings.radius(5.); 4], settings.role("primary"));
                v.c.fill(rect, round, style::alpha(ink, 0.14));
                v.c.border(rect, round, 1.5, ink);
                inscribe(v, "keyboard", hint, rect, (FONT_CAPTION, 500), ink);
                v.hits.push(bar::hit(rect, act(Act::StopRecording)));
            } else {
                draw_caps(v, chord, at, middle, v.over(rect));
                v.hits.push(bar::hit(rect, act(Act::Record(target))));
                let drop = [at + wide, middle - CAP / 2., DROP, CAP];
                let ink = if v.over(drop) {
                    settings.role("error")
                } else {
                    settings.role("on_surface_variant")
                };
                v.c.glyph(
                    style::glyph("close"),
                    FONT_CAPTION,
                    drop[0] + DROP / 2.,
                    middle,
                    ink,
                );
                v.hits.push(bar::hit(drop, act(take(chord))));
            }
            at += full + SPACE_XS;
        }
        y + SMALL
    }

    /// Opens a group and marks one of its shortcuts.
    pub fn reveal(&mut self, group: String, row: Option<usize>) {
        if self.page != PAGE {
            self.jump = Some(if self.everything() || self.page == super::looks::PAGE {
                group.clone()
            } else {
                super::page::TABS.into()
            });
            self.tabs.insert(self.page.clone(), group);
            return;
        }
        let first = self.shown().first().is_some_and(|r| key(r) == group);
        if !self.opened(&group, first) {
            self.flip(&group);
        }
        self.lit = row;
        self.jump = Some(row.map_or(group, |i| format!("shortcut.{i}")));
    }
}

/// "Switch to workspace 3" is "Switch to workspace" and "3".
pub fn numbered(title: &str) -> Option<(&str, &str)> {
    title
        .rsplit_once(' ')
        .filter(|(_, n)| n.parse::<u8>().is_ok())
}

#[test]
fn keys_and_groups_have_their_icons_and_modifiers_one_order() {
    assert!(
        ICONS.iter().all(|(_, glyph, _)| glyph.is_empty()
            || style::glyph(glyph) != style::glyph("no-such-glyph"))
    );
    for row in super::catalog::rows(
        &Default::default(),
        &[],
        Some(&crate::config::shortcuts::Editor::preview()),
    )
    .iter()
    .filter(|r| !r.group.is_empty())
    {
        assert!(
            emblem(&row.group)
                .is_some_and(|glyph| style::glyph(glyph) != style::glyph("no-such-glyph")),
            "{}",
            row.group
        );
    }
    assert_eq!(
        (
            split("Shift+Super+h"),
            split("Control+Mod4+plus"),
            split("Print")
        ),
        (
            ("Super+Shift".into(), "h"),
            ("Super+Ctrl".into(), "plus"),
            (String::new(), "Print")
        )
    );
    assert!(
        KEYBOARD
            .iter()
            .all(|row| row.iter().map(|k| k.2).sum::<f64>() == UNITS)
    );
    assert!(
        same("Shift+Super+h", "Super+Shift+H")
            && same("Super+Prior", "Mod4+Page_Up")
            && !same("Super+h", "Super+Shift+h")
    );
    assert!(
        needed("", "a")
            && needed("Shift", "Left")
            && !needed("Super", "a")
            && !needed("", "F5")
            && !needed("", "Print")
            && needed("Shift", "f")
    );
    assert_eq!(
        (
            toggled("Super", "Shift"),
            toggled("Super+Shift", "Super"),
            toggled("", "Alt")
        ),
        ("Super+Shift".into(), "Shift".into(), "Alt".into())
    );
}
