use super::{
    App, Canvas, Settings,
    draw::{Font, Rect},
    look,
    motion::Motion,
    popup::Row,
    style,
    ui::{Action, Hit},
};
use look::Edge;
use serde_json::{Value, json};

pub const CELL_PAD: f64 = 6.;

pub struct Item<'a> {
    pub app: Option<usize>,
    pub windows: Vec<&'a Value>,
}

impl Item<'_> {
    /// Whether a window of this application belongs here. Private ones have no `id` and stay apart.
    pub fn holds(&self, app: Option<usize>, id: &str) -> bool {
        if app.is_some() {
            self.app == app
        } else {
            !id.is_empty() && self.windows.first().is_some_and(|w| w["app_id"] == id)
        }
    }

    pub fn action(&self) -> Action {
        let focused = self.windows.iter().position(|w| w["focused"] == true);
        if self.windows.is_empty() {
            return Action::Launch(self.app.expect("only a pinned app has no windows"));
        }
        let target = focused.map_or(0, |i| (i + 1) % self.windows.len());
        let cmd = if focused.is_some() && self.windows.len() == 1 {
            "minimize-window"
        } else {
            "focus-window"
        };
        Action::Command(json!({"cmd":cmd,"id":self.windows[target]["id"]}))
    }
}

pub fn items<'a>(
    settings: &Settings,
    apps: &[App],
    windows: &'a [Value],
    output: &str,
) -> Vec<Item<'a>> {
    let mut items = Vec::new();
    let cfg = settings.docks.get(output);
    for pin in &cfg.pinned {
        if let Some(i) = App::find(apps, pin)
            && !items.iter().any(|entry: &Item| entry.app == Some(i))
        {
            items.push(Item {
                app: Some(i),
                windows: vec![],
            });
        }
    }
    if cfg.show_running {
        for window in windows
            .iter()
            .filter(|w| !cfg.active_monitor_only || w["output"] == output)
        {
            let id = window["app_id"].as_str().unwrap_or_default();
            let app = App::for_window(apps, id);
            if let Some(item) = items.iter_mut().find(|item| item.holds(app, id)) {
                item.windows.push(window);
            } else {
                items.push(Item {
                    app,
                    windows: vec![window],
                });
            }
        }
    }
    items
}

/// A pressed pin: a click unless the pointer moves away with it.
pub struct Drag {
    pub item: usize,
    pub start: (f64, f64),
    pub moved: bool,
}

/// How many items, all at the front, are pins.
pub fn pinned(settings: &Settings, apps: &[App], output: &str) -> usize {
    items(settings, apps, &[], output).len()
}

/// The pin whose place is under the pointer, or the nearest one.
pub fn target(cfg: &look::Dock, body: Rect, (x, y): (f64, f64), pins: usize) -> usize {
    let at = if cfg.position.vertical() {
        y - body[1]
    } else {
        x - body[0]
    };
    let slot =
        (at - cfg.main_axis_padding + cfg.item_spacing / 2.) / (cell(cfg) + cfg.item_spacing);
    let lead = f64::from(u8::from(cfg.launcher_position == "start"));
    ((slot - lead).max(0.) as usize).min(pins.saturating_sub(1))
}

/// Where item `i` stands while the one at `from` is held over `to`.
fn shifted(i: usize, from: usize, to: usize) -> usize {
    if i == from {
        to
    } else if from < i && i <= to {
        i - 1
    } else if to <= i && i < from {
        i + 1
    } else {
        i
    }
}

/// The pins with the item at `from` moved to `to`. Pins of missing applications stay in the list.
pub fn move_pin(pins: &[String], apps: &[App], from: usize, to: usize) -> Vec<String> {
    let mut pins = pins.to_vec();
    let mut seen = vec![];
    // The dock shows an application once, so later pins of it go.
    pins.retain(|pin| {
        let app = App::find(apps, pin);
        let new = app.is_none() || !seen.contains(&app);
        seen.push(app);
        new
    });
    let shown: Vec<usize> = (0..pins.len())
        .filter(|i| App::find(apps, &pins[*i]).is_some())
        .collect();
    if let (Some(&from), Some(&to)) = (shown.get(from), shown.get(to)) {
        let pin = pins.remove(from);
        pins.insert(to, pin);
    }
    pins
}

fn cell(cfg: &look::Dock) -> f64 {
    cfg.icon_size + 2. * CELL_PAD
}
fn badge(cfg: &look::Dock) -> f64 {
    (cfg.icon_size * 0.3).max(16.)
}
fn launcher(cfg: &look::Dock) -> bool {
    matches!(cfg.launcher_position.as_str(), "start" | "end")
}

fn shadow(cfg: &look::Dock, settings: &Settings) -> Option<look::Shadow> {
    cfg.shadow.then(|| look::Shadow {
        size: cfg.shadow_size.unwrap_or(settings.shadow.size),
        alpha: cfg.shadow_opacity.unwrap_or(settings.shadow.alpha),
        ..settings.shadow.clone()
    })
}

/// The dock surface for `count` items on an output `room` long.
pub fn place(settings: &Settings, output: &str, count: usize, room: f64) -> super::bar::Place {
    let cfg = settings.docks.get(output);
    let count = (count + usize::from(launcher(cfg))) as f64;
    if count == 0. {
        // Nothing to show: a single transparent pixel that reserves no space.
        return super::bar::strip(
            cfg.position,
            1.,
            Some(1.),
            (0., 0.),
            [0.; 4],
            (0., 0.),
            false,
        );
    }
    // Magnified icons grow past the panel, and their badges past them.
    let (mut ends, mut grow) = (0., 0.);
    if cfg.magnification && cfg.magnification_scale > 1. {
        let peak = (cfg.active_scale.max(cfg.inactive_scale) * cfg.magnification_scale).max(1.);
        if peak > 1. {
            let over = if cfg.show_instance_count {
                badge(cfg) * 0.45 * peak
            } else {
                0.
            };
            ends = (cfg.icon_size * (peak - 1.) / 2. + over).ceil();
            grow = (cfg.icon_size * (peak - 1.) + over + CELL_PAD).ceil();
        }
    }
    let mut bleed = shadow(cfg, settings).map_or([0.; 4], |s| s.bleed());
    if cfg.hide() != super::settings::AutoHide::Off {
        // The surface has to reach the screen edge for the pointer to bring it back.
        let side = match cfg.position {
            Edge::Left => 0,
            Edge::Top => 1,
            Edge::Right => 2,
            Edge::Bottom => 3,
        };
        bleed[side] = bleed[side].max(cfg.margin_edge);
    }
    let length = count * cell(cfg) + (count - 1.) * cfg.item_spacing + 2. * cfg.main_axis_padding;
    // shortcut: icons past the end of the output are cut off, add scrolling if a dock gets that long
    let length = if room > 0. {
        length.min(room - 2. * (cfg.margin_ends + ends + bleed[0] + bleed[2]))
    } else {
        length
    };
    super::bar::strip(
        cfg.position,
        cell(cfg) + 2. * cfg.cross_axis_padding,
        Some(length.max(1.)),
        (cfg.margin_edge, cfg.margin_ends),
        bleed,
        (ends, grow),
        cfg.reserve_space,
    )
}

/// How much an icon grows with the pointer `distance` away from its centre.
fn magnify(distance: f64, pitch: f64, peak: f64) -> f64 {
    let t = distance.abs() / (pitch * 1.5);
    if t >= 1. {
        1.
    } else {
        1. + (peak - 1.) * (t * std::f64::consts::FRAC_PI_2).cos().powi(2)
    }
}

/// Moves neighbours apart so grown icons do not overlap, without leaving `length`.
fn spread(scales: &[f64], rest: &[f64], icon: f64, bounds: (f64, f64)) -> Vec<f64> {
    let mut offsets = vec![0.; scales.len()];
    for i in 1..scales.len() {
        let extra = (icon * (scales[i - 1] + scales[i] - 2.) / 2.).max(0.);
        offsets[i - 1] -= extra / 2.;
        offsets[i] += extra / 2.;
    }
    let factor = offsets
        .iter()
        .enumerate()
        .filter(|(_, o)| o.abs() > 0.001)
        .map(|(i, offset)| {
            let half = icon * scales[i] / 2.;
            let room = if *offset > 0. {
                (bounds.1 - rest[i] - half).max(0.)
            } else {
                (bounds.0 - rest[i] + half).min(0.)
            };
            room / offset
        })
        .fold(1., f64::min);
    offsets.iter().map(|o| o * factor).collect()
}

pub struct Dock<'a> {
    pub output: &'a str,
    pub settings: &'a Settings,
    pub windows: &'a [Value],
    pub apps: &'a [App],
    pub pointer: Option<(f64, f64)>,
    /// The pin that is being dragged.
    pub drag: Option<usize>,
}

impl Dock<'_> {
    /// Hits come out in item order, with the launcher button last.
    pub fn draw(
        &self,
        c: &Canvas,
        place: &super::bar::Place,
        motion: &mut Motion,
        hits: &mut Vec<Hit>,
    ) {
        let (settings, cfg) = (self.settings, self.settings.docks.get(self.output));
        let entries = items(settings, self.apps, self.windows, self.output);
        if entries.is_empty() && !launcher(cfg) {
            return;
        }
        let body = place.body(c.w.into(), c.h.into());
        super::bar::chrome(
            c,
            settings,
            body,
            cfg.radii(),
            cfg.background_opacity,
            shadow(cfg, settings).as_ref(),
            (&cfg.border, cfg.border_width),
        );

        let (edge, vertical, icon) = (cfg.position, cfg.position.vertical(), cfg.icon_size);
        let (cell, pitch) = (cell(cfg), cell(cfg) + cfg.item_spacing);
        let (origin, length) = if vertical {
            (body[1], body[3])
        } else {
            (body[0], body[2])
        };
        let pointer = self
            .pointer
            .map(|(x, y)| if vertical { y } else { x } - origin);
        let lead = usize::from(cfg.launcher_position == "start");

        let drag = self.drag.zip(self.pointer).map(|(from, at)| {
            let pins = pinned(settings, self.apps, self.output);
            (from, target(cfg, body, at, pins))
        });

        // `None` is the launcher button.
        let mut slots: Vec<(usize, Option<&Item>)> = entries
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let place = drag.map_or(i, |(from, to)| shifted(i, from, to));
                (place + lead, Some(e))
            })
            .collect();
        if launcher(cfg) {
            slots.push((if lead == 1 { 0 } else { entries.len() }, None));
        }
        let mut order = slots.clone();
        order.sort_by_key(|(i, _)| *i);
        let active =
            |e: Option<&Item>| e.is_some_and(|e| e.windows.iter().any(|w| w["focused"] == true));
        let rest: Vec<f64> = (0..order.len())
            .map(|i| cfg.main_axis_padding + i as f64 * pitch + cell / 2.)
            .collect();
        let targets: Vec<f64> = order
            .iter()
            .zip(&rest)
            .map(|((_, e), center)| {
                let base = if active(*e) {
                    cfg.active_scale
                } else {
                    cfg.inactive_scale
                };
                base * pointer
                    .filter(|_| cfg.magnification)
                    .map_or(1., |p| magnify(p - center, pitch, cfg.magnification_scale))
            })
            .collect();
        let offsets = if cfg.magnification && pointer.is_some() {
            spread(
                &targets,
                &rest,
                icon,
                (cfg.main_axis_padding, length - cfg.main_axis_padding),
            )
        } else {
            vec![0.; order.len()]
        };

        let mut painted = vec![];
        for (i, (slot, entry)) in slots.into_iter().enumerate() {
            let key = entry.map_or("launcher".into(), |e| {
                match e.app.and_then(|i| self.apps.get(i)) {
                    Some(app) => app.id.clone(),
                    None => e.windows[0]["id"].to_string(),
                }
            });
            let (scale, offset) = if cfg.magnification {
                (
                    motion.follow(&format!("{key}/scale"), targets[slot]),
                    motion.follow(&format!("{key}/offset"), offsets[slot]),
                )
            } else {
                (
                    motion.ease(&format!("{key}/scale"), targets[slot], style::ANIM_NORMAL),
                    0.,
                )
            };
            let held = entry.is_some() && self.drag == Some(i);
            let main = match pointer {
                Some(at) if held => origin + (at - cell / 2.).min(length - cell).max(0.),
                _ => origin + rest[slot] + offset - cell / 2.,
            };
            let square: Rect = if vertical {
                [body[0] + cfg.cross_axis_padding, main, cell, cell]
            } else {
                [main, body[1] + cfg.cross_axis_padding, cell, cell]
            };
            let zone = if vertical {
                [body[0], main, body[2], cell]
            } else {
                [main, body[1], cell, body[3]]
            };
            hits.push(super::bar::hit(
                zone,
                entry.map_or(Action::Open("launcher"), Item::action),
            ));
            painted.push((held, scale, key, entry, square));
        }
        // The dragged icon goes on top, then the largest.
        painted.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        for (_, scale, key, entry, square) in painted {
            self.item(
                c,
                cfg,
                edge,
                &key,
                entry,
                square,
                scale,
                active(entry),
                motion,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn item(
        &self,
        c: &Canvas,
        cfg: &look::Dock,
        edge: Edge,
        key: &str,
        entry: Option<&Item>,
        [x, y, cell, _]: Rect,
        scale: f64,
        active: bool,
        motion: &mut Motion,
    ) {
        let (settings, icon) = (self.settings, cfg.icon_size);
        // Icons grow away from the screen edge.
        let lift = if cfg.magnification {
            icon * (scale - 1.).max(0.) / 2.
        } else {
            0.
        };
        let (dx, dy) = match edge {
            Edge::Bottom => (0., -lift),
            Edge::Top => (0., lift),
            Edge::Left => (lift, 0.),
            Edge::Right => (-lift, 0.),
        };
        let (cx, cy) = (x + cell / 2. + dx, y + cell / 2. + dy);
        let size = icon * scale;
        let ink = settings.role("on_surface");
        let hot = self
            .pointer
            .is_some_and(|(px, py)| super::draw::inside([x, y, cell, cell], px, py));
        let glow = motion.ease(&format!("{key}/hover"), f64::from(hot), style::ANIM_FAST);
        if active || glow > 0. {
            let v = super::view::View { c, settings, pointer: None, hits: &mut vec![] };
            let (rect, accent) = ([x, y, cell, cell], settings.role("primary"));
            if active || glow >= 1. {
                v.tile(rect, cell * 0.24, accent, active, hot);
            } else {
                c.clip([x - 1., y - 1., cell + 2., cell + 4.], [0.; 4], || {
                    c.transition(glow, || {
                        v.tile(rect, cell * 0.24, accent, false, true);
                    })
                });
            }
        }
        let Some(entry) = entry else {
            c.glyph(style::glyph(&cfg.launcher_icon), size * 0.8, cx, cy, ink);
            return;
        };
        let count = entry.windows.len();
        let minimized = count > 0 && entry.windows.iter().all(|w| w["minimized"] == true);
        let opacity = if active {
            cfg.active_opacity
        } else {
            cfg.inactive_opacity
        } * if minimized { 0.5 } else { 1. };
        let opacity = motion.ease(&format!("{key}/opacity"), opacity, style::ANIM_NORMAL);
        match entry.app.and_then(|i| self.apps.get(i)).and_then(App::icon) {
            Some(image) => c.picture(image, cx - size / 2., cy - size / 2., size, opacity),
            None => {
                c.glyph(
                    style::glyph("app-window"),
                    size,
                    cx,
                    cy,
                    style::alpha(ink, opacity),
                );
            }
        }

        if cfg.show_dots && count > 0 {
            let dot = (icon * 0.09).round().max(4.);
            let dots = count.min(3) as f64;
            let length = if active {
                (dot * 1.75).min((cell - 6.) / dots).max(dot)
            } else {
                dot
            };
            let start = ((cell - dots * (length + 3.) + 3.) / 2.).round();
            let far = (cell - dot - 1.).round();
            let color = settings.role(if active { "primary" } else { "secondary" });
            for i in 0..count.min(3) {
                let main = start + i as f64 * (length + 3.);
                let (px, py) = match edge {
                    Edge::Bottom => (main, far),
                    Edge::Top => (main, 1.),
                    Edge::Left => (1., main),
                    Edge::Right => (far, main),
                };
                let (w, h) = if matches!(edge, Edge::Top | Edge::Bottom) {
                    (length, dot)
                } else {
                    (dot, length)
                };
                c.fill([x + px, y + py, w, h], [dot / 2.; 4], color);
            }
        }
        if cfg.show_instance_count && count > 1 {
            let scale = if cfg.magnification { scale } else { 1. };
            let (d, half) = (badge(cfg) * scale, icon * scale / 2.);
            // On the corner facing into the screen.
            let left = if edge == Edge::Right {
                cx - half - d * 0.45
            } else {
                cx + half - d * 0.55
            };
            let top = if edge == Edge::Top {
                cy + half - d * 0.55
            } else {
                cy - half - d * 0.45
            };
            c.fill([left, top, d, d], [d / 2.; 4], settings.role("primary"));
            let text = c.line(
                Font {
                    family: &settings.font_family,
                    size: d * 0.72,
                    weight: 700,
                },
                &if count > 9 {
                    "9+".into()
                } else {
                    count.to_string()
                },
                None,
            );
            c.write(
                &text,
                left + (d - text.w) / 2.,
                top + (d - text.h) / 2.,
                settings.role("on_primary"),
            );
        }
    }
}

#[test]
fn geometry_and_magnification_match_the_original() {
    let settings = Settings::read("dock={auto_hide=false,smart_auto_hide=false,reserve_space=true}\nshell.shadow.size=12");
    // 44 px cells; peak 1.45, a 16 px badge hanging out by .45 * 1.45.
    let p = place(&settings, "DP-1", 2, 0.);
    assert_eq!(p.body, [30., 43., 88., 44.]);
    assert_eq!((p.size, p.zone, p.margin), ((150, 101), 58, [0, 0, 1, 0]));
    assert_eq!(magnify(0., 44., 1.45), 1.45);
    assert_eq!(magnify(66., 44., 1.45), 1.);
    let offsets = spread(&[1.2, 1.45, 1.2], &[22., 66., 110.], 32., (0., 132.));
    assert!(offsets[0] < 0. && offsets[1].abs() < 1e-9 && offsets[2] > 0.);
    assert!(22. + offsets[0] - 32. * 1.2 / 2. >= -1e-9);
    assert_eq!(place(&settings, "DP-1", 0, 0.).zone, 0);
}

#[test]
fn pins_merge_with_running_windows_but_private_windows_stay_separate() {
    let mut settings = Settings::from_values(
        &toml::from_str("dock.pinned=['kitty.desktop', 'Kitty', 'missing']\ndock.active_monitor_only=false").unwrap(),
    )
    .unwrap();
    let apps = [App::fixture("kitty")];
    let windows = [
        json!({"id":2,"app_id":"Kitty","output":"DP-1","focused":true}),
        json!({"id":3,"app_id":"kitty","output":"DP-2"}),
        json!({"id":4,"app_id":"","output":"DP-1"}),
        json!({"id":5,"app_id":"","output":"DP-1"}),
    ];
    let entries = items(&settings, &apps, &windows, "DP-1");
    assert_eq!(entries.len(), 3);
    assert!(matches!(entries[0].action(), Action::Command(v) if v["id"] == 3));
    settings.docks.base.active_monitor_only = true;
    let local = items(&settings, &apps, &windows, "DP-1");
    assert!(matches!(local[0].action(), Action::Command(v) if v["cmd"] == "minimize-window"));
    settings.docks.base.show_running = false;
    let pins = items(&settings, &apps, &windows, "DP-1");
    assert_eq!(pins.len(), 1);
    assert!(matches!(pins[0].action(), Action::Launch(0)));
}

/// The menu of an item: pin, windows, the application's own actions, then window controls.
/// Only the dock of an `output` has pins.
pub fn menu(
    item: &Item<'_>,
    settings: &Settings,
    apps: &[App],
    output: Option<&str>,
) -> Vec<Row> {
    let command = |cmd: &str, w: &Value| json!({"cmd":cmd,"id":w["id"]});
    let app = item.app.and_then(|i| apps.get(i).map(|app| (i, app)));
    let mut groups = vec![vec![], vec![], vec![], vec![]];
    if let Some((index, app)) = app {
        if let Some(output) = output {
            let pins = &settings.docks.get(output).pinned;
            let pinned = pins.iter().any(|pin| App::find(apps, pin) == Some(index));
            groups[0].push(Row::text(
                if pinned { "Unpin" } else { "Pin" },
                Some(Action::Pin(app.id.clone(), output.into())),
            ));
        }
        groups[2].extend(
            app.actions()
                .into_iter()
                .map(|(id, name)| Row::text(&name, Some(Action::AppAction(index, id)))),
        );
    }
    groups[1].extend(item.windows.iter().map(|w| {
        Row::text(
            &super::ui::window_name(w),
            Some(Action::Command(command("focus-window", w))),
        )
    }));
    match item.windows.as_slice() {
        [] => (),
        [window] => {
            if window["minimized"] != true {
                groups[3].push(Row::text(
                    "Minimize",
                    Some(Action::Command(command("minimize-window", window))),
                ));
            }
            groups[3].push(Row::text(
                "Close",
                Some(Action::Command(command("close-window", window))),
            ));
        }
        windows => groups[3].push(Row::text(
            "Close All",
            Some(Action::Commands(
                windows.iter().map(|w| command("close-window", w)).collect(),
            )),
        )),
    }
    groups.retain(|g| !g.is_empty());
    groups.join(&Row::rule())
}

/// The name shown for an item, or for the launcher button without one.
pub fn tooltip(item: Option<&Item<'_>>, apps: &[App]) -> String {
    let Some(item) = item else {
        return "Launcher".into();
    };
    match item.app.and_then(|i| apps.get(i)) {
        Some(app) => app.name.clone(),
        None => item
            .windows
            .first()
            .map(|w| super::ui::window_name(w))
            .unwrap_or_default(),
    }
}

pub fn toggle_pin(pins: &[String], id: &str) -> Vec<String> {
    let mut updated = pins.to_vec();
    updated.retain(|pin| !pin.trim_end_matches(".desktop").eq_ignore_ascii_case(id));
    if updated.len() == pins.len() {
        updated.push(id.to_owned());
    }
    updated
}

#[test]
fn context_actions_target_individual_windows_and_keep_unknown_pins() {
    let settings = Settings::read("dock.pinned=['unknown','Demo.desktop']\ndock.active_monitor_only=false");
    let apps = [App::fixture("demo")];
    let windows = [json!({"id":9,"app_id":"demo","minimized":true})];
    let entries = items(&settings, &apps, &windows, "DP-1");
    let rows = menu(&entries[0], &settings, &apps, Some("DP-1"));
    let labels = |rows: &[Row]| rows.iter().map(|r| r.label.clone()).collect::<Vec<_>>();
    // Nothing to minimize twice.
    assert_eq!(labels(&rows), ["Unpin", "", "demo", "", "Close"]);
    let bare = menu(&entries[0], &settings, &apps, None);
    assert_eq!(labels(&bare), ["demo", "", "Close"]);
    assert!(
        matches!(&rows[4].action,Some(Action::Command(cmd)) if cmd["cmd"]=="close-window" && cmd["id"]==9)
    );
    let windows = [
        json!({"id":1,"app_id":"other","title":"A"}),
        json!({"id":2,"app_id":"other","title":"B"}),
    ];
    let entries = items(&settings, &apps, &windows, "DP-1");
    let rows = menu(&entries[1], &settings, &apps, Some("DP-1"));
    assert_eq!(labels(&rows), ["A", "B", "", "Close All"]);
    assert!(
        matches!(&rows[3].action,Some(Action::Commands(list)) if list.len()==2 && list[1]["id"]==2)
    );
    assert_eq!(
        (
            tooltip(entries.first(), &apps).as_str(),
            tooltip(entries.get(1), &apps).as_str(),
            tooltip(None, &apps).as_str()
        ),
        ("demo", "A", "Launcher")
    );
    assert_eq!(toggle_pin(&settings.docks.base.pinned, "demo"), ["unknown"]);
    assert_eq!(toggle_pin(&[], "demo"), ["demo"]);
}

#[test]
fn a_window_named_by_its_launcher_joins_the_pin() {
    unsafe extern "C" {
        fn g_desktop_app_info_new_from_filename(
            path: *const std::ffi::c_char,
        ) -> *mut std::ffi::c_void;
    }
    let name = format!("rougarou-dock-{}", std::process::id());
    let file = std::env::temp_dir().join(format!("{name}.desktop"));
    std::fs::write(
        &file,
        "[Desktop Entry]\nType=Application\nName=Demo App\nExec=true\nStartupWMClass=com.example.Demo\n",
    )
    .unwrap();
    let path = std::ffi::CString::new(file.to_str().unwrap()).unwrap();
    // SAFETY: the path is a valid C string, and `read` takes over the new reference.
    let app = App::read(
        unsafe { g_desktop_app_info_new_from_filename(path.as_ptr()) },
        None,
    );
    std::fs::remove_file(&file).unwrap();
    let apps = [app.unwrap()];
    let settings = Settings::read(&format!(
        "dock.pinned=['{name}']\ndock.monitor.DP-2.pinned=[]"
    ));
    let pin = |output: &str| {
        let windows = [json!({"id":1,"app_id":"com.example.Demo","output":output})];
        let entries = items(&settings, &apps, &windows, output);
        assert_eq!((entries.len(), entries[0].windows.len()), (1, 1));
        let row = menu(&entries[0], &settings, &apps, Some(output)).swap_remove(0);
        assert!(matches!(row.action, Some(Action::Pin(id, on)) if *id == name && on == output));
        row.label
    };
    assert_eq!(
        (pin("DP-1").as_str(), pin("DP-2").as_str()),
        ("Unpin", "Pin")
    );
}

#[test]
fn a_dragged_pin_lands_where_it_is_dropped() {
    let apps: Vec<_> = ["a", "b", "c"].map(App::fixture).into();
    let pins = ["a", "gone", "b", "A.desktop", "c"].map(String::from);
    assert_eq!(move_pin(&pins, &apps, 0, 2), ["gone", "b", "c", "a"]);
    assert_eq!(move_pin(&pins, &apps, 2, 0), ["c", "a", "gone", "b"]);
    assert_eq!(move_pin(&pins, &apps, 0, 1), ["gone", "b", "a", "c"]);
    assert_eq!(move_pin(&pins, &apps, 3, 0), ["a", "gone", "b", "c"]);
    assert_eq!([0, 1, 2, 3].map(|i| shifted(i, 0, 2)), [2, 0, 1, 3]);
    assert_eq!([0, 1, 2, 3].map(|i| shifted(i, 2, 0)), [1, 2, 0, 3]);

    // Every place is found at its centre, on either axis and past the launcher button.
    for (edge, launcher) in [("bottom", "none"), ("left", "start")] {
        let settings = Settings::read(&format!(
            "[dock]\nposition='{edge}'\nlauncher_position='{launcher}'\npinned=['a','b','c']"
        ));
        let cfg = settings.docks.get("DP-1");
        let place = place(&settings, "DP-1", 3, 0.);
        let body = place.body(place.size.0.into(), place.size.1.into());
        let mut hits = vec![];
        let (w, h) = (place.size.0 as i32, place.size.1 as i32);
        let mut pixels = vec![0; (w * h * 4) as usize];
        Canvas::paint(&mut pixels, w, h, 1, |c| {
            Dock {
                output: "DP-1",
                settings: &settings,
                windows: &[],
                apps: &apps,
                pointer: None,
                drag: None,
            }
            .draw(c, &place, &mut Default::default(), &mut hits);
        });
        for (i, hit) in hits.iter().take(3).enumerate() {
            let at = (f64::from(hit.x + hit.w / 2), f64::from(hit.y + hit.h / 2));
            assert_eq!(target(cfg, body, at, 3), i, "{edge}");
        }
        assert_eq!(target(cfg, body, (-900., -900.), 3), 0);
        assert_eq!(target(cfg, body, (900., 900.), 3), 2);
    }
}
