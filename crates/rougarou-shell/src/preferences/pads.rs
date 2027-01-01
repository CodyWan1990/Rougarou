//! Scratchpads: a monitor with the chosen one where it slides in, to be dragged about.
use super::super::{
    apps::App,
    bar,
    draw::Rect,
    pads::{self, Pad},
    style::{self, *},
    view::{Variant, View},
};
use super::{
    Act, Ask, Change, Effect, Grab, Page,
    controls::{SMALL, act},
    popups::Item,
    store,
};
use crate::config::ScratchpadEdge as Edge;
use std::rc::Rc;

pub const PAGE: &str = "scratchpads";
/// The key of a scratchpad's group of settings, without its name.
const GROUP: &str = "scratchpads|rougarou-scratchpad:";
const HANDLE: f64 = 16.;
/// The strip along each side of the monitor that picks the side it comes from.
const RIM: f64 = 18.;

/// What is dragged: the scratchpad, or one of its corners (whether it is on the left, and on top).
#[derive(Clone, Copy, PartialEq)]
pub enum Part {
    All,
    Corner(bool, bool),
}

/// Where a scratchpad was when it was grabbed, in percent of the screen, and how many pixels one percent is.
#[derive(Clone)]
pub struct Held {
    name: String,
    pub part: Part,
    at: [f64; 4],
    placed: bool,
    center: bool,
    percent: (f64, f64),
}

/// A size and a place a scratchpad is being dragged to.
pub struct Placing {
    name: String,
    size: [f64; 2],
    position: Option<[f64; 2]>,
    center: bool,
}

/// Where it goes when `part` moves by this much, all in percent. One that is centred on its side stays centred.
fn dragged(
    [x, y, w, h]: [f64; 4],
    part: Part,
    (dx, dy): (f64, f64),
    edge: &str,
    placed: bool,
    center: bool,
) -> ([f64; 2], Option<[f64; 2]>) {
    match part {
        Part::All => (
            [w, h],
            Some([
                (x + dx).clamp(0., 100. - w).round(),
                (y + dy).clamp(0., 100. - h).round(),
            ]),
        ),
        Part::Corner(left, top) => {
            let (dx, dy) = (if left { -dx } else { dx }, if top { -dy } else { dy });
            if placed {
                return (
                    [
                        (w + dx).clamp(10., (100. - x).max(10.)).round(),
                        (h + dy).clamp(10., (100. - y).max(10.)).round(),
                    ],
                    Some([x, y]),
                );
            }
            let (across, down) = if center {
                (2., 2.)
            } else if matches!(edge, "top" | "bottom") {
                (2., 1.)
            } else {
                (1., 2.)
            };
            (
                [
                    (w + dx * across).clamp(10., 100.).round(),
                    (h + dy * down).clamp(10., 100.).round(),
                ],
                None,
            )
        }
    }
}

impl Page {
    fn pad(&self, name: &str, key: &str) -> Option<toml::Value> {
        self.store.get(&[
            "rougarou".into(),
            "scratchpads".into(),
            name.into(),
            key.into(),
        ])
    }

    /// The scratchpad the page is on, or the first.
    fn chosen_pad(&self) -> Option<String> {
        let table = self.store.table("rougarou.scratchpads");
        self.tabs
            .get(PAGE)
            .and_then(|tab| tab.strip_prefix(GROUP))
            .filter(|name| table.contains_key(*name))
            .map(String::from)
            .or_else(|| table.keys().next().cloned())
    }

    pub fn show_pads(&self, v: &mut View, area @ [x, y, w, h]: Rect) -> String {
        let (settings, c) = (v.settings, v.c);
        let Some(name) = self.chosen_pad() else {
            v.blank(area, "stack-2", "No scratchpads yet", "Add an app below. It then slides in over whatever you're doing, at the press of a key.");
            return String::new();
        };
        let [_, _, wide, high] = self.outputs.first().map_or([0, 0, 1920, 1080], |o| o.area);
        let (wide, high) = (wide.max(1) as f64, high.max(1) as f64);
        let k = ((w - 2. * RIM) / wide).min((h - 2. * RIM) / high);
        let screen = [
            (x + (w - wide * k) / 2.).round(),
            (y + (h - high * k) / 2.).round(),
            (wide * k).round(),
            (high * k).round(),
        ];
        let word = |key: &str| {
            self.pad(&name, key)
                .as_ref()
                .map(store::text)
                .unwrap_or_default()
        };
        let number = |key: &str, or| {
            self.pad(&name, key)
                .as_ref()
                .and_then(store::number)
                .unwrap_or(or)
        };
        let edge = word("edge");
        let placing = self.placing.as_ref().filter(|p| p.name == name);
        let size = placing.map_or([number("width", 75.), number("height", 60.)], |p| p.size);
        let position = placing.map_or_else(|| store::pair(&word("position")), |p| p.position);
        let center = placing.map_or_else(
            || {
                self.pad(&name, "center")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
            },
            |p| p.center,
        );
        let side = match edge.as_str() {
            "bottom" => Edge::Bottom,
            "left" => Edge::Left,
            "right" => Edge::Right,
            _ => Edge::Top,
        };
        // shortcut: the whole screen, though a bar takes some of it. Settings would have to know the bar's room.
        let real = rougarou_config::geometry::scratchpad_rectangle_from_options(
            size,
            position,
            side,
            center,
            number("margin", 24.) as i32,
            rougarou_config::geometry::Rect::from_size(wide as i32, high as i32),
        );
        let pad: Rect = [
            screen[0] + f64::from(real.x) * k,
            screen[1] + f64::from(real.y) * k,
            f64::from(real.w) * k,
            f64::from(real.h) * k,
        ];
        c.fill(
            [
                screen[0] - 4.,
                screen[1] - 4.,
                screen[2] + 8.,
                screen[3] + 8.,
            ],
            [9.; 4],
            0xff10_1116,
        );
        self.scenery(v, screen, 6.);
        c.fill(
            screen,
            [6.; 4],
            style::alpha(settings.role("surface"), 0.35),
        );
        // The sides it can come from.
        for side in ["top", "bottom", "left", "right"] {
            let [sx, sy, sw, sh] = screen;
            let (rim, glyph) = match side {
                "top" => ([sx, sy - RIM, sw, RIM], "chevron-down"),
                "bottom" => ([sx, sy + sh, sw, RIM], "chevron-up"),
                "left" => ([sx - RIM, sy, RIM, sh], "chevron-right"),
                _ => ([sx + sw, sy, RIM, sh], "chevron-left"),
            };
            let (on, hot) = (edge == side && !center && position.is_none(), v.over(rim));
            if on || hot {
                c.fill(
                    rim,
                    [6.; 4],
                    style::alpha(settings.role("primary"), if on { 0.3 } else { 0.16 }),
                );
            }
            c.glyph(
                style::glyph(glyph),
                14.,
                rim[0] + rim[2] / 2.,
                rim[1] + rim[3] / 2.,
                settings.role(if on || hot {
                    "primary"
                } else {
                    "on_surface_variant"
                }),
            );
            let path = |key: &str| {
                vec![
                    "rougarou".to_string(),
                    "scratchpads".into(),
                    name.clone(),
                    key.into(),
                ]
            };
            v.hits.push(bar::hit(
                rim,
                act(Act::Set(vec![
                    (path("edge"), Some(side.into())),
                    (path("center"), Some(false.into())),
                    (path("position"), None),
                ])),
            ));
        }
        let held = placing.is_some();
        c.shadow(
            pad,
            [6.; 4],
            if held { 18. } else { 10. },
            (0., 4.),
            style::alpha(settings.role("shadow"), 0.6),
        );
        c.fill(pad, [6.; 4], style::alpha(settings.role("surface"), 0.92));
        c.border(
            pad,
            [6.; 4],
            if held || v.over(pad) { 2.5 } else { 1.5 },
            settings.role("primary"),
        );
        let lines = [
            (name.clone(), FONT_BODY, 700, "on_surface"),
            (
                format!(
                    "{} × {} %",
                    store::trimmed(size[0]),
                    store::trimmed(size[1])
                ),
                FONT_CAPTION,
                400,
                "on_surface_variant",
            ),
        ];
        let mut top = pad[1] + pad[3] / 2. - 9.;
        c.clip(pad, [6.; 4], || {
            for (text, font, weight, ink) in lines {
                let line = c.line(
                    v.font(font, weight),
                    &text,
                    Some((pad[2] - 2. * SPACE_SM).max(1.)),
                );
                c.write(
                    &line,
                    pad[0] + (pad[2] - line.w) / 2.,
                    top - line.h / 2.,
                    settings.role(ink),
                );
                top += 19.;
            }
        });
        // The corner away from what holds it in place.
        let (left, above) = match (center || position.is_some(), edge.as_str()) {
            (false, "bottom") => (false, true),
            (false, "right") => (true, false),
            _ => (false, false),
        };
        let corner = [
            if left {
                pad[0]
            } else {
                pad[0] + pad[2] - HANDLE
            },
            if above {
                pad[1]
            } else {
                pad[1] + pad[3] - HANDLE
            },
            HANDLE,
            HANDLE,
        ];
        c.fill(
            [corner[0] + 3., corner[1] + 3., HANDLE - 6., HANDLE - 6.],
            [4.; 4],
            settings.role(if v.over(corner) {
                "on_surface"
            } else {
                "primary"
            }),
        );
        let at = [
            f64::from(real.x) / wide * 100.,
            f64::from(real.y) / high * 100.,
            size[0],
            size[1],
        ];
        let hold = |part| {
            act(Act::Grab(Grab {
                pad: Some(Held {
                    name: name.clone(),
                    part,
                    at,
                    placed: position.is_some(),
                    center,
                    percent: (screen[2] / 100., screen[3] / 100.),
                }),
                ..Grab::default()
            }))
        };
        v.hits.extend([
            bar::hit(corner, hold(Part::Corner(left, above))),
            bar::hit(pad, hold(Part::All)),
        ]);
        // Beside the monitor when there is room for it, which there is on a page wide enough.
        let wide = v.button_width("", "Remove") + SPACE_SM;
        if screen[0] + screen[2] + RIM + SPACE_SM + wide <= x + w {
            self.sure(
                v,
                [x + w - wide, y, wide, SMALL],
                "Remove",
                &vec!["pad".into(), name.clone()],
                Act::DropPad(name.clone()),
            );
        }
        "Drag it to move it, or its corner to resize it. Click a side of the screen to have it slide in from there.".into()
    }

    /// Follows the pointer with a scratchpad or its corner.
    pub fn slide_pad(&mut self, (dx, dy): (f64, f64), held: &Held) {
        let edge = self
            .pad(&held.name, "edge")
            .as_ref()
            .map(store::text)
            .unwrap_or_default();
        let (size, position) = dragged(
            held.at,
            held.part,
            (dx / held.percent.0, dy / held.percent.1),
            &edge,
            held.placed,
            held.center,
        );
        self.placing = Some(Placing {
            name: held.name.clone(),
            size,
            position,
            center: held.center && position.is_none(),
        });
    }

    /// What was dragged is saved.
    pub(super) fn drop_pad(&mut self, part: Part) -> Option<Effect> {
        let Placing {
            name,
            size,
            position,
            ..
        } = self.placing.take()?;
        let at = |key: &str| {
            vec![
                "rougarou".to_string(),
                "scratchpads".into(),
                name.clone(),
                key.into(),
            ]
        };
        let change: Change = match (part, position) {
            (Part::All, Some([x, y])) => (at("position"), Some(format!("{x}, {y}").into())),
            _ => (at("size"), Some(size.to_vec().into())),
        };
        self.save(vec![change])
    }

    /// Below the list: applications to choose a new one from.
    pub fn add_pad(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        v.wide_button(
            [x, y, w.min(220.), SMALL],
            "plus",
            "Add an app",
            Variant::Primary,
            act(Act::Open(Rc::new(|| {
                let items = App::all()
                    .into_iter()
                    .filter(|a| !a.is_shell())
                    .map(|a| {
                        let (id, name) = (a.id.clone(), a.name.clone());
                        Item {
                            icon: a.take_icon().map(Rc::new),
                            ..Item::new(&id, &name)
                        }
                    })
                    .collect();
                Ask::search(
                    "Which app should be a scratchpad?",
                    items,
                    "",
                    Rc::new(|id| Act::NewPad(id.into())),
                )
            }))),
        );
        y + SMALL
    }

    pub(super) fn new_pad(&mut self, id: &str) -> Option<Effect> {
        let taken: Vec<_> = self
            .store
            .table("rougarou.scratchpads")
            .into_iter()
            .collect();
        let names: Vec<String> = taken.iter().map(|(name, _)| name.clone()).collect();
        let apps = App::all();
        let made = App::find(&apps, id)
            .ok_or_else(|| "That app is gone.".into())
            .and_then(|i| Pad::new(&apps[i], None, &names));
        let pad = match made {
            Ok(pad) => pad,
            Err(error) => {
                self.notice = Some((false, error.to_string()));
                return None;
            }
        };
        if let Some(owner) = pads::owner(&taken, &pad.name, &pad.app_id) {
            self.notice = Some((false, pads::taken_by(owner)));
            return None;
        }
        let at = |key: &str| {
            vec![
                "rougarou".to_string(),
                "scratchpads".into(),
                pad.name.clone(),
                key.into(),
            ]
        };
        let effect = self.save(vec![
            (at("command"), Some(store::join(&pad.command).into())),
            (at("app_id"), Some(pad.app_id.into())),
        ]);
        self.tabs
            .insert(PAGE.into(), format!("{GROUP}{}", pad.name));
        effect
    }
}

/// The page and group of a scratchpad, for `open_preferences`.
pub fn context(name: &str) -> String {
    format!("{PAGE} rougarou-scratchpad:{name}")
}

#[test]
fn dragging_a_scratchpad_keeps_it_on_the_screen() {
    let at = [20., 5., 60., 50.];
    assert_eq!(
        dragged(at, Part::All, (10., 4.), "top", false, false),
        ([60., 50.], Some([30., 9.]))
    );
    assert_eq!(
        dragged(at, Part::All, (90., -90.), "top", false, false),
        ([60., 50.], Some([40., 0.]))
    );
    // It is centred on its side, so both ends move.
    assert_eq!(
        dragged(at, Part::Corner(false, false), (5., 5.), "top", false, false),
        ([70., 55.], None)
    );
    assert_eq!(
        dragged(at, Part::Corner(true, false), (-5., 5.), "right", false, false),
        ([65., 60.], None)
    );
    // Centred on both axes: both width and height grow from the middle.
    assert_eq!(
        dragged(at, Part::Corner(false, false), (5., 5.), "top", false, true),
        ([70., 60.], None)
    );
    assert_eq!(
        dragged(at, Part::Corner(false, false), (90., -90.), "top", true, false),
        ([80., 10.], Some([20., 5.]))
    );
}
