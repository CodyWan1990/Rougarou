//! The controls that change a setting, drawn at the right of its row or below it.
use super::super::{
    clipboard,
    draw::Rect,
    style::{self, *},
    templates,
    ui::Action,
    view::{Variant, View},
};
use super::{
    Act, Change, Field, Grab, Page, Record, Slide,
    catalog::{self, Control, Kind, Row, Time, tr},
    popups,
    store::{self, Path, number, text, trimmed},
};
use std::rc::Rc;
use toml::Value;
use xkbcommon::xkb;

/// The height of most controls, and of the smaller ones.
pub const TALL: f64 = 38.;
pub const SMALL: f64 = 32.;
const FIELD: f64 = 190.;

pub fn act(act: Act) -> Action {
    Action::Settings(act)
}
pub fn set(path: &[String], value: impl Into<Value>) -> Act {
    Act::Set(vec![(path.to_vec(), Some(value.into()))])
}

/// What choosing "unset" does: a monitor or the compositor falls back, the shell keeps an empty text.
pub fn unset(path: &[String]) -> Change {
    let falls = path[0] == "rougarou" || path[0] == "#" || store::inherited(path).is_some();
    (path.to_vec(), (!falls).then(|| "".into()))
}

impl Page {
    /// A text input. What is typed goes to `commit` when it is done.
    #[allow(clippy::too_many_arguments)]
    pub fn input(
        &self,
        v: &mut View,
        id: &str,
        [x, y, w, h]: Rect,
        value: &str,
        hint: &str,
        size: f64,
        commit: Rc<dyn Fn(&str) -> Act>,
    ) {
        let settings = v.settings;
        let focus = self.focus.as_ref().filter(|f| f.id == id);
        let round = [settings.radius(6.); 4];
        v.c.fill(
            [x, y, w, h],
            round,
            settings.role(if id == "search" {
                "surface"
            } else {
                "surface_variant"
            }),
        );
        if focus.is_some() {
            v.c.border([x, y, w, h], round, 2., settings.role("primary"));
        } else if v.over([x, y, w, h]) {
            v.c.border([x, y, w, h], round, 1., settings.role("primary"));
        } else {
            v.c.border(
                [x, y, w, h],
                round,
                1.,
                style::alpha(settings.role("outline"), 0.65),
            );
        }
        let pad = if size == FONT_BODY { 11. } else { 7. };
        let middle = y + h / 2.;
        let mut left = x + pad;
        if id == "search" {
            v.c.glyph(
                style::glyph("search"),
                FONT_TITLE,
                left + FONT_TITLE / 2.,
                middle,
                settings.role(if focus.is_some() {
                    "primary"
                } else {
                    "on_surface_variant"
                }),
            );
            left += FONT_TITLE + SPACE_SM;
        }
        let room = (x + w
            - left
            - if id == "search" && !self.query.is_empty() {
                h
            } else {
                pad
            })
        .max(0.);
        let dots = |text: &str| "•".repeat(text.chars().count());
        let secret = id.starts_with(popups::SECRET);
        let mut shown = focus.map_or(value, |f| &f.text).to_owned();
        let mut before = focus.map_or("", |f| &f.text[..f.cursor]).to_owned();
        if secret {
            (shown, before) = (dots(&shown), dots(&before));
        }
        if shown.is_empty() {
            v.text(
                hint,
                (size, 400),
                left,
                middle,
                room,
                settings.role("on_surface_variant"),
            );
            if focus.is_some() {
                v.c.fill(
                    [left, middle - 9., 1.25, 18.],
                    [0.; 4],
                    settings.role("primary"),
                );
            }
        } else {
            let ink = settings.role("on_surface");
            let line = v.c.line(v.font(size, 400), &shown, None);
            let caret = focus.map(|_| v.c.line(v.font(size, 400), &before, None).w);
            // The part around the caret stays in view.
            let from = left - caret.map_or(0., |at| (at - room + 2.).max(0.));
            v.c.clip([left, y, room, h], [0.; 4], || {
                v.c.write(&line, from, middle - line.h / 2., ink)
            });
            if let Some(at) = caret {
                v.c.fill(
                    [from + at, middle - 9., 1.25, 18.],
                    [0.; 4],
                    settings.role("primary"),
                );
            }
        }
        if focus.is_none() {
            let field = Field {
                id: id.into(),
                text: value.into(),
                cursor: value.len(),
                start: value.into(),
                commit,
            };
            v.hits
                .push(super::super::bar::hit([x, y, w, h], act(Act::Focus(field))));
        }
    }

    /// A small square button without a frame.
    pub fn icon(&self, v: &mut View, rect: Rect, glyph: &str, action: Option<Act>) {
        v.tool(
            rect,
            glyph,
            FONT_CAPTION,
            "",
            Variant::Ghost,
            action.map(act),
        );
    }

    /// The size of the control beside a row's text, or nothing for one that goes below it.
    pub fn size(&self, v: &View, row: &Row) -> Option<(f64, f64)> {
        let widest = |items: &[(Value, String)]| {
            let items: Vec<_> = items
                .iter()
                .map(|(_, label)| ("", label.as_str(), Action::Close))
                .collect();
            v.strip_width(&items, SPACE_MD)
        };
        Some(match &row.control {
            Control::Toggle => (40., TALL),
            Control::Tri => (widest(&tri()), TALL),
            Control::AutoHide => (widest(&hiding()), TALL),
            Control::Inherit => (widest(&self.inherits(&row.path)), TALL),
            Control::Pick {
                options,
                joined: true,
            } => (widest(options), TALL),
            Control::Pick { options, .. } => {
                let label = options
                    .iter()
                    .map(|(_, label)| v.c.line(v.font(FONT_BODY, 400), label, None).w)
                    .fold(0., f64::max);
                (
                    (label + 2. * SPACE_MD + FONT_BODY + SPACE_XS).max(FIELD),
                    TALL,
                )
            }
            Control::Color(_) | Control::Number { .. } => (FIELD, TALL),
            Control::Slider { suffix, .. } => (
                180. + 50.
                    + SPACE_SM
                    + if suffix.is_empty() {
                        0.
                    } else {
                        36. + SPACE_SM
                    },
                TALL,
            ),
            Control::Range { suffix, .. } => (
                180. + 2. * 50.
                    + 10.
                    + 3. * SPACE_SM
                    + if suffix.is_empty() {
                        0.
                    } else {
                        36. + SPACE_SM
                    },
                TALL,
            ),
            Control::Step {
                min, max, suffix, ..
            } => (self.stepper(v, suffix, (*min, *max)), TALL),
            Control::Maybe {
                unset, min, max, ..
            } => {
                let custom = tr("common.states.custom");
                let strip = v.strip_width(
                    &[("", unset, Action::Close), ("", custom, Action::Close)],
                    SPACE_MD,
                );
                (strip + SPACE_SM + self.stepper(v, "", (*min, *max)), TALL)
            }
            Control::Text {
                kind: Kind::Folder | Kind::File,
                ..
            } => (280. + SPACE_SM + TALL, TALL),
            Control::Text {
                kind: Kind::Glyph, ..
            } => (FIELD + SPACE_SM + TALL, TALL),
            Control::Text {
                kind: Kind::Command,
                ..
            } => (320., TALL),
            Control::Text { .. } => (FIELD, TALL),
            Control::Time(time) => (
                280.,
                if self.preset(row, *time).is_none() {
                    2. * TALL + SPACE_XS
                } else {
                    TALL
                },
            ),
            Control::Button { label, glyph, .. } => (v.wide(glyph, label), TALL),
            Control::PadReset => (
                v.wide(
                    "arrow-back-up",
                    tr("settings.schema.rougarou.scratchpads.reset.button"),
                ),
                TALL,
            ),
            Control::KeysFile => {
                let (glyph, label) = self.keys_file();
                (v.wide(glyph, label), TALL)
            }
            Control::Search { width, .. } => {
                let now = self
                    .store
                    .get(&row.path)
                    .map(|t| text(&t))
                    .unwrap_or_default();
                (
                    (v.c.line(v.font(FONT_BODY, 400), &now, None).w.ceil() + 2. * SPACE_MD)
                        .max(*width),
                    TALL,
                )
            }
            Control::Gesture => {
                let (shown, field) = self.bound(&row.path);
                (
                    self.gesture_width(v, &shown) + if field { SPACE_SM + 220. } else { 0. },
                    TALL,
                )
            }
            _ => return None,
        })
    }

    fn inherits(&self, path: &Path) -> [(Value, String); 3] {
        let bar: Path = vec![
            "bar".into(),
            catalog::bar(&self.store).into(),
            path[2].clone(),
        ];
        let on = self
            .store
            .get(&bar)
            .or_else(|| catalog::widget_default(&self.store.kind(&path[1]), &path[2]))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let word = |on: bool| {
            tr(if on {
                "common.states.on"
            } else {
                "common.states.off"
            })
        };
        [
            (
                "".into(),
                catalog::fill("common.states.inherit-value", "value", word(on)),
            ),
            (true.into(), word(true).into()),
            (false.into(), word(false).into()),
        ]
    }

    /// The button beside where the shortcuts are kept.
    fn keys_file(&self) -> (&'static str, &'static str) {
        if self.keys.as_ref().is_some_and(|k| k.owned()) {
            (
                "arrow-back-up",
                tr("settings.schema.rougarou.bindings.file.owned.release"),
            )
        } else {
            (
                "folder",
                tr("settings.schema.rougarou.unavailable.open-folder"),
            )
        }
    }

    /// A stepper is as wide as its longest value needs.
    pub fn stepper(&self, v: &View, suffix: &str, (min, max): (i64, i64)) -> f64 {
        let wide = [min, max].map(|n| {
            v.c.line(v.font(FONT_BODY, 400), &format!("{n}{suffix}"), None)
                .w
        });
        (wide[0].max(wide[1]) + 2. * TALL + 2. * 11.).max(100.)
    }

    fn reading(&self, row: &Row, suffix: &str) -> String {
        let value = self
            .store
            .get(&row.path)
            .map(|n| text(&n))
            .unwrap_or_default();
        if suffix.is_empty() {
            value
        } else {
            format!("{value}{suffix}")
        }
    }

    /// The format in use, if it is one of the usual ones.
    pub fn preset(&self, row: &Row, time: Time) -> Option<usize> {
        let now = self
            .store
            .get(&row.path)
            .map(|t| text(&t))
            .unwrap_or_default()
            .replace('\n', "\\n");
        if self.custom.as_ref() == Some(&row.path) {
            return None;
        }
        catalog::formats(time).iter().position(|f| *f == now)
    }

    /// Draws a row's control into `rect`, which has the size asked for.
    pub fn control(&self, v: &mut View, row: &Row, rect @ [x, y, w, h]: Rect) {
        let (path, settings) = (&row.path, v.settings);
        let middle = y + h / 2.;
        let card = settings.role("surface_variant");
        let value = self.store.get(path);
        let same = |option: &Value, now: &Option<Value>| match now {
            Some(now) => {
                option == now || (number(option).is_some() && number(option) == number(now))
            }
            None => option.as_str() == Some(""),
        };
        let strip = |v: &mut View,
                     options: &[(Value, String)],
                     now: &Option<Value>,
                     change: &dyn Fn(&Value) -> Act| {
            let items: Vec<_> = options
                .iter()
                .map(|(value, label)| ("", label.as_str(), act(change(value))))
                .collect();
            // A wider place is shared out between them.
            let pad = (w - v.strip_width(&items, 0.)).max(0.) / (2 * items.len().max(1)) as f64;
            v.strip(
                rect,
                &items,
                options.iter().position(|(o, _)| same(o, now)),
                card,
                pad,
            );
        };
        match &row.control {
            Control::Toggle => {
                let on = value.as_ref().and_then(Value::as_bool).unwrap_or(false);
                let locked = match path.last().map(String::as_str) {
                    Some("sort_by_usage") => !self.store.on("shell.launcher.track_usage"),
                    Some("enable_ddcutil") => !catalog::on_path("ddcutil"),
                    _ => false,
                };
                v.toggle(
                    x + w,
                    middle,
                    false,
                    on,
                    (!locked).then(|| act(set(path, !on))),
                );
            }
            Control::Tri => strip(
                v,
                &tri(),
                &value.map(|b| {
                    Value::from(if b.as_bool() == Some(true) {
                        "on"
                    } else {
                        "off"
                    })
                }),
                &|v| {
                    Act::Set(vec![(
                        path.clone(),
                        match v.as_str() {
                            Some("on") => Some(true.into()),
                            Some("off") => Some(false.into()),
                            _ => None,
                        },
                    )])
                },
            ),
            Control::Inherit => strip(
                v,
                &self.inherits(path),
                &Some(self.store.own(path).unwrap_or("".into())),
                &|v| {
                    if v.is_bool() {
                        set(path, v.clone())
                    } else {
                        Act::Set(vec![unset(path)])
                    }
                },
            ),
            Control::AutoHide => {
                let mut smart = path.clone();
                if let Some(last) = smart.last_mut() {
                    *last = "smart_auto_hide".into();
                }
                let on = |p: &Path| self.store.get(p).and_then(|b| b.as_bool()).unwrap_or(false);
                let now = if !on(path) {
                    "off"
                } else if on(&smart) {
                    "smart"
                } else {
                    "on"
                };
                strip(v, &hiding(), &Some(now.into()), &|v| {
                    let v = v.as_str().unwrap_or_default();
                    Act::Set(vec![
                        (path.clone(), Some((v != "off").into())),
                        (smart.clone(), Some((v == "smart").into())),
                    ])
                });
            }
            Control::Pick {
                options,
                joined: true,
            } => strip(v, options, &value, &|v| set(path, v.clone())),
            Control::Pick { options, .. } => {
                let now = options
                    .iter()
                    .find(|(o, _)| same(o, &value))
                    .map(|(_, label)| label.clone())
                    .unwrap_or_else(|| {
                        if value.as_ref().is_none_or(|v| v.as_str() == Some("")) {
                            tr("ui.controls.select.placeholder").into()
                        } else {
                            catalog::fill(
                                "settings.controls.select.unknown-value",
                                "value",
                                &value.as_ref().map(text).unwrap_or_default(),
                            )
                        }
                    });
                let items = options
                    .iter()
                    .map(|(value, label)| popups::Item::new(&text(value), label))
                    .collect();
                let (path, options) = (path.clone(), options.clone());
                let pick: popups::Pick = Rc::new(move |chosen| {
                    let value = options
                        .iter()
                        .map(|(v, _)| v)
                        .find(|v| text(v) == chosen)
                        .cloned()
                        .unwrap_or(chosen.into());
                    if chosen.is_empty() {
                        Act::Set(vec![unset(&path)])
                    } else {
                        set(&path, value)
                    }
                });
                self.dropdown(
                    v,
                    rect,
                    &now,
                    items,
                    &value.as_ref().map(text).unwrap_or_default(),
                    pick,
                );
            }
            Control::Color(none) => self.color(v, rect, path, none.as_deref()),
            Control::Slider {
                min,
                max,
                step,
                int,
                suffix,
            } => {
                let value = value.as_ref().and_then(number).unwrap_or(*min);
                let units = if suffix.is_empty() {
                    0.
                } else {
                    36. + SPACE_SM
                };
                let track = w - 50. - SPACE_SM - units;
                let slide = Slide {
                    path: path.clone(),
                    high: None,
                    item: None,
                    left: x,
                    wide: track,
                    min: *min,
                    max: *max,
                    step: *step,
                    int: *int,
                    floor: f64::MIN,
                };
                v.slider(
                    [x, middle, track],
                    (8., 18.),
                    Some((value - min) / (max - min)),
                    act(Act::Slide(slide)),
                );
                let left = x + track + SPACE_SM;
                self.figure(
                    v,
                    [left, middle - SMALL / 2., 50., SMALL],
                    path,
                    value,
                    (*min, *max),
                    *int,
                );
                v.text(
                    suffix,
                    (FONT_CAPTION, 400),
                    left + 50. + SPACE_SM,
                    middle,
                    36.,
                    settings.role("on_surface_variant"),
                );
            }
            Control::Range {
                min,
                max,
                step,
                high,
                suffix,
            } => {
                let read = |p: &Path, other: f64| {
                    self.store.get(p).as_ref().and_then(number).unwrap_or(other)
                };
                let (low, top) = (read(path, *min), read(high, *max));
                let long = w
                    - 2. * 50.
                    - 10.
                    - 3. * SPACE_SM
                    - if suffix.is_empty() {
                        0.
                    } else {
                        36. + SPACE_SM
                    };
                let (track, room) = (x + 2., long - 4.);
                let part = |n: f64| ((n - min) / (max - min)).clamp(0., 1.) * room;
                let round = [4.; 4];
                if path[..path.len().min(2)] == ["system", "monitor"] {
                    // Calm, busy and critical.
                    v.c.clip([track, middle - 4., room, 8.], round, || {
                        for (from, to, role) in [
                            (0., part(low), "tertiary"),
                            (part(low), part(top), "primary"),
                            (part(top), room, "error"),
                        ] {
                            v.c.fill(
                                [track + from, middle - 4., (to - from).max(0.), 8.],
                                [0.; 4],
                                settings.role(role),
                            );
                        }
                    });
                } else {
                    v.c.fill(
                        [track, middle - 4., room, 8.],
                        round,
                        settings.role("outline"),
                    );
                    v.c.fill(
                        [
                            track + part(low),
                            middle - 4.,
                            (part(top) - part(low)).max(0.),
                            8.,
                        ],
                        round,
                        settings.role("primary"),
                    );
                }
                for n in [low, top] {
                    let at = [
                        (track + part(n) - 9.).clamp(track, track + room - 18.),
                        middle - 9.,
                        18.,
                        18.,
                    ];
                    v.c.fill(at, [9.; 4], settings.role("on_primary"));
                    v.c.border(at, [9.; 4], 1., settings.role("outline"));
                }
                let slide = Slide {
                    path: path.clone(),
                    high: Some(high.clone()),
                    item: None,
                    left: x,
                    wide: long,
                    min: *min,
                    max: *max,
                    step: *step,
                    int: *step >= 1.,
                    floor: f64::MIN,
                };
                v.hits.push(super::super::bar::hit(
                    [x, middle - 16., long, 32.],
                    act(Act::Slide(slide)),
                ));
                let mut left = x + long + SPACE_SM;
                self.figure(
                    v,
                    [left, middle - SMALL / 2., 50., SMALL],
                    path,
                    low,
                    (*min, top),
                    *step >= 1.,
                );
                left += 50. + SPACE_SM;
                v.text(
                    "–",
                    (FONT_BODY, 400),
                    left,
                    middle,
                    10.,
                    settings.role("on_surface_variant"),
                );
                left += 10. + SPACE_SM;
                self.figure(
                    v,
                    [left, middle - SMALL / 2., 50., SMALL],
                    high,
                    top,
                    (low, *max),
                    *step >= 1.,
                );
                v.text(
                    suffix,
                    (FONT_CAPTION, 400),
                    left + 50. + SPACE_SM,
                    middle,
                    36.,
                    settings.role("on_surface_variant"),
                );
            }
            Control::Step {
                min,
                max,
                step,
                suffix,
            } => self.step(
                v,
                rect,
                path,
                value.as_ref().and_then(Value::as_integer).unwrap_or(*min),
                &self.reading(row, suffix),
                (*min, *max, *step),
            ),
            Control::Maybe {
                min,
                max,
                fallback,
                unset,
            } => {
                let now = value.as_ref().and_then(number).filter(|n| *n >= 0.);
                let start = now
                    .or_else(|| self.store.get(fallback).as_ref().and_then(number))
                    .unwrap_or(*min as f64) as i64;
                let items = [
                    (
                        "",
                        unset.as_str(),
                        act(Act::Set(vec![(path.clone(), None)])),
                    ),
                    ("", tr("common.states.custom"), act(set(path, start))),
                ];
                let wide = v.strip_width(&items, SPACE_MD);
                v.strip(
                    [x, y, wide, h],
                    &items,
                    Some(usize::from(now.is_some())),
                    card,
                    SPACE_MD,
                );
                let left = x + wide + SPACE_SM;
                self.step(
                    v,
                    [left, y, x + w - left, h],
                    path,
                    start,
                    &start.to_string(),
                    (*min, *max, 1),
                );
            }
            Control::Text { hint, kind } => {
                let mut now = value.as_ref().map(text).unwrap_or_default();
                if now.is_empty() && path.last().is_some_and(|k| k == "avatar_path") {
                    now = std::env::home_dir()
                        .map(|home| home.join(".face"))
                        .map(|f| f.to_string_lossy().into_owned())
                        .unwrap_or_default();
                }
                let button = match kind {
                    Kind::Folder => "folder",
                    Kind::File => "file-text",
                    Kind::Glyph => "apps",
                    _ => "",
                };
                let wide = if button.is_empty() {
                    w
                } else {
                    w - TALL - SPACE_SM
                };
                let target = path.clone();
                let commit: popups::Pick = Rc::new(move |t: &str| {
                    if t.trim().is_empty() {
                        Act::Set(vec![unset(&target)])
                    } else {
                        set(&target, t.trim())
                    }
                });
                let full = hint
                    .strip_prefix("~/Pictures")
                    .filter(|rest| rest.is_empty())
                    .and_then(|_| {
                        Some(
                            std::env::home_dir()?
                                .join("Pictures")
                                .to_string_lossy()
                                .into_owned(),
                        )
                    });
                self.input(
                    v,
                    &path.join("."),
                    [x, y, wide, h],
                    &now,
                    full.as_deref().unwrap_or(hint),
                    FONT_BODY,
                    commit.clone(),
                );
                if button.is_empty() {
                    return;
                }
                // Made only when it opens: these read folders and thousands of names.
                let kind = *kind;
                let ask = Act::Open(Rc::new(move || match kind {
                    Kind::Glyph => popups::Ask::glyphs(&now, commit.clone()),
                    kind => popups::Ask::files(&now, kind == Kind::Folder, commit.clone()),
                }));
                v.tool(
                    [x + w - TALL, y, TALL, TALL],
                    button,
                    FONT_BODY,
                    "",
                    Variant::Default,
                    Some(act(ask)),
                );
            }
            Control::Number { min, max, hint } => {
                let hint = match hint.strip_prefix("@@") {
                    Some(key) => self
                        .store
                        .get(&store::path(key))
                        .map(|v| text(&v))
                        .unwrap_or_default(),
                    None => hint.clone(),
                };
                self.input(
                    v,
                    &path.join("."),
                    rect,
                    &value.as_ref().map(text).unwrap_or_default(),
                    &hint,
                    FONT_BODY,
                    typed(
                        path,
                        (*min, *max),
                        max.fract() == 0.
                            && min.fract() == 0.
                            && !value.as_ref().is_some_and(Value::is_float),
                    ),
                );
            }
            Control::Time(time) => {
                let (time, now) = (*time, value.as_ref().map(text).unwrap_or_default());
                let mut items: Vec<_> = catalog::formats(time)
                    .iter()
                    .map(|f| popups::Item::new(f, &catalog::sample(time, f, &settings.shell.time_format)))
                    .collect();
                items.push(popups::Item::new("custom", tr("common.states.custom")));
                let preset = self.preset(row, time);
                let (label, chosen) = preset
                    .map_or((tr("common.states.custom").into(), "custom"), |i| {
                        (items[i].label.clone(), catalog::formats(time)[i])
                    });
                let target = path.clone();
                let pick: popups::Pick = Rc::new(move |f| {
                    if f == "custom" {
                        Act::Custom(target.clone())
                    } else {
                        set(&target, f)
                    }
                });
                self.dropdown(v, [x, y, w, TALL], &label, items, chosen, pick);
                if preset.is_none() {
                    let target = path.clone();
                    self.input(
                        v,
                        &path.join("."),
                        [x, y + TALL + SPACE_XS, w, TALL],
                        &now,
                        "",
                        FONT_BODY,
                        Rc::new(move |t: &str| set(&target, t)),
                    );
                }
            }
            Control::Button {
                label,
                glyph,
                act: name,
            } => {
                let run = match name.as_str() {
                    "launcher-reset" => Act::ResetUsage,
                    name => match name.strip_prefix("machine:") {
                        Some(name) => Act::Machine(name.into()),
                        None => Act::Inspect,
                    },
                };
                v.wide_button(rect, glyph, label, Variant::Default, act(run));
            }
            Control::PadReset => v.wide_button(
                rect,
                "arrow-back-up",
                tr("settings.schema.rougarou.scratchpads.reset.button"),
                Variant::Default,
                act(Act::ResetPad(path[2].clone())),
            ),
            Control::KeysFile => {
                let (glyph, label) = self.keys_file();
                let run = if glyph == "folder" {
                    Act::OpenFolder
                } else {
                    Act::Confirm("keys-file".into(), Rc::new(Act::Release))
                };
                v.wide_button(
                    rect,
                    glyph,
                    label,
                    if glyph == "folder" {
                        Variant::Default
                    } else {
                        Variant::Destructive
                    },
                    act(run),
                );
            }
            Control::Search { source, .. } => {
                let now = value.as_ref().map(text).unwrap_or_default();
                let label = if now.is_empty() && path[0] == "widget" {
                    tr("settings.schema.rougarou.theme.system-default").into()
                } else {
                    now.clone()
                };
                let ask = Act::Source {
                    source: source.clone(),
                    title: row.title.clone(),
                    chosen: now,
                    path: path.clone(),
                };
                self.picker(v, rect, &label, "", ask);
            }
            Control::Gesture => self.gesture(v, rect, path, value.as_ref().map(text)),
            _ => (),
        }
    }

    /// A button that opens the search popup.
    pub fn picker(&self, v: &mut View, [x, y, w, h]: Rect, label: &str, hint: &str, ask: Act) {
        let (settings, hot) = (v.settings, v.over([x, y, w, h]));
        v.c.fill(
            [x, y, w, h],
            [settings.radius(6.); 4],
            settings.role(if hot { "hover" } else { "surface_variant" }),
        );
        let ink = settings.role(if hot { "on_hover" } else { "on_surface" });
        v.text(
            if label.is_empty() { hint } else { label },
            (FONT_BODY, 400),
            x + SPACE_MD,
            y + h / 2.,
            w - 2. * SPACE_MD,
            if label.is_empty() {
                settings.role("on_surface_variant")
            } else {
                ink
            },
        );
        v.hits.push(super::super::bar::hit([x, y, w, h], act(ask)));
    }

    pub fn dropdown(
        &self,
        v: &mut View,
        rect: Rect,
        label: &str,
        items: Vec<popups::Item>,
        chosen: &str,
        pick: popups::Pick,
    ) {
        let ask = popups::Ask::menu(rect, items, chosen, pick);
        v.select(rect, label, (FONT_BODY, SPACE_MD), 1., act(Act::Ask(ask)));
    }

    /// A colour: a role of the palette, one of its own, or none.
    /// The colours to choose from for a setting, in a menu at `rect`.
    pub fn colors(&self, v: &View, rect: Rect, path: &Path, none: Option<&str>) -> popups::Ask {
        let now = self.store.get(path).map(|c| text(&c)).unwrap_or_default();
        let custom = tr("settings.options.theme-role.custom");
        let mut items: Vec<_> = none
            .map(|label| popups::Item::new("", label))
            .into_iter()
            .collect();
        items.extend(style::ROLES.map(|role| popups::Item {
            swatches: vec![v.settings.role(role)],
            ..popups::Item::new(role, role)
        }));
        items.push(popups::Item::new("custom", custom));
        let hex = now.starts_with('#');
        let start = v.settings.spec(&now).unwrap_or(v.settings.role("primary"));
        let target = path.clone();
        let commit: popups::Pick = Rc::new(move |c| {
            if c.is_empty() {
                Act::Set(vec![unset(&target)])
            } else {
                set(&target, c)
            }
        });
        let pick = {
            let commit = commit.clone();
            Rc::new(move |c: &str| {
                if c == "custom" {
                    Act::Ask(popups::Ask::color(start, commit.clone()))
                } else {
                    commit(c)
                }
            })
        };
        popups::Ask::menu(rect, items, if hex { "custom" } else { &now }, pick)
    }

    pub fn color(&self, v: &mut View, rect @ [x, y, w, h]: Rect, path: &Path, none: Option<&str>) {
        let now = self.store.get(path).map(|c| text(&c)).unwrap_or_default();
        let label = if now.is_empty() {
            none.unwrap_or("primary")
        } else {
            &now
        };
        let ask = self.colors(v, rect, path, none);
        let swatch = v.settings.spec(if now.is_empty() && none.is_none() {
            "primary"
        } else {
            &now
        });
        v.select(rect, "", (FONT_BODY, SPACE_MD), 1., act(Act::Ask(ask)));
        let dot = swatch.is_some() || now.is_empty();
        let from = SPACE_MD + if dot { 14. + SPACE_SM } else { 0. };
        v.text(
            label,
            (FONT_BODY, 400),
            x + from,
            y + h / 2.,
            w - from - SPACE_MD - FONT_BODY - SPACE_XS,
            v.settings.role(if v.over(rect) {
                "on_hover"
            } else {
                "on_surface"
            }),
        );
        if dot {
            let at = [x + SPACE_MD, y + (h - 14.) / 2., 14., 14.];
            v.c.fill(at, [7.; 4], swatch.unwrap_or(0));
            v.c.border(at, [7.; 4], 1.5, v.settings.role("outline"));
        }
    }

    /// Shares of the screen, each a small screen with a column that wide to drag. Returns where they end.
    fn widths(&self, v: &mut View, [x, mut y, w]: [f64; 3], path: &Path) -> f64 {
        const TILE: [f64; 2] = [112., 63.];
        const EACH: f64 = TILE[1] + SPACE_XS + SMALL;
        let settings = v.settings;
        y += SPACE_XS;
        let list = self.store.list(path);
        let round = [settings.radius(6.); 4];
        let mut at = x;
        for (i, share) in list.iter().map(|n| number(n).unwrap_or(0.5)).enumerate() {
            if at > x && at + TILE[0] > x + w {
                (at, y) = (x, y + EACH + SPACE_MD);
            }
            let screen = [at, y, TILE[0], TILE[1]];
            let hot = v.over(screen);
            let accent = settings.role("primary");
            v.c.fill(screen, round, settings.role("surface"));
            let room = TILE[0] - 8.;
            let column = [at + 4., y + 4., room * share.clamp(0.1, 1.), TILE[1] - 8.];
            let inner = [settings.radius(4.); 4];
            v.c.fill(
                column,
                inner,
                style::alpha(accent, if hot { 0.5 } else { 0.3 }),
            );
            v.c.border(column, inner, 1., accent);
            v.c.border(screen, round, 1., settings.role("outline"));
            v.text(
                &(i + 1).to_string(),
                (FONT_CAPTION, 700),
                at + 10.,
                y + 15.,
                14.,
                settings.role("on_surface"),
            );
            // The slider keeps two pixels free at both ends.
            let slide = Slide {
                path: path.clone(),
                high: None,
                item: Some(i),
                left: at + 2.,
                wide: room + 4.,
                min: 0.,
                max: 1.,
                step: 0.01,
                int: false,
                floor: 0.1,
            };
            v.hits
                .push(super::super::bar::hit(screen, act(Act::Slide(slide))));
            let under = y + TILE[1] + SPACE_XS;
            let (target, others) = (path.clone(), list.clone());
            let field = if list.len() > 1 {
                TILE[0] - SMALL - SPACE_XS
            } else {
                TILE[0]
            };
            self.input(
                v,
                &format!("{}.{i}", path.join(".")),
                [at, under, field, SMALL],
                &format!("{}%", trimmed((share * 1000.).round() / 10.)),
                "50%",
                FONT_CAPTION,
                Rc::new(move |t: &str| match share_of(t) {
                    Some(n) => {
                        let mut next = others.clone();
                        next[i] = n.into();
                        set(&target, next)
                    }
                    None => Act::Fail(format!("\"{t}\" is not a width from 10% to 100%.")),
                }),
            );
            if list.len() > 1 {
                let mut next = list.clone();
                next.remove(i);
                v.tool(
                    [at + TILE[0] - SMALL, under, SMALL, SMALL],
                    "close",
                    FONT_CAPTION,
                    "",
                    Variant::Ghost,
                    Some(act(set(path, next))),
                );
            }
            at += TILE[0] + SPACE_MD;
        }
        // Two the same would keep the shortcut from getting past them, so a new one is one that is missing.
        let has = |n: f64| {
            list.iter()
                .filter_map(number)
                .any(|m| (m - n).abs() < 0.005)
        };
        if let Some(new) = [0.5, 0.33333, 0.66667, 1., 0.25, 0.75, 0.4, 0.6]
            .into_iter()
            .find(|n| !has(*n))
        {
            if at > x && at + TILE[0] > x + w {
                (at, y) = (x, y + EACH + SPACE_MD);
            }
            let mut next = list.clone();
            next.push(new.into());
            v.tool(
                [at, y, TILE[0], TILE[1]],
                "add",
                FONT_TITLE,
                "",
                Variant::Ghost,
                Some(act(set(path, next))),
            );
            v.c.border(
                [at, y, TILE[0], TILE[1]],
                round,
                1.,
                settings.role("outline"),
            );
        }
        y + EACH
    }

    fn figure(
        &self,
        v: &mut View,
        rect: Rect,
        path: &Path,
        value: f64,
        range: (f64, f64),
        int: bool,
    ) {
        self.input(
            v,
            &path.join("."),
            rect,
            &if int {
                trimmed(value.round())
            } else {
                format!("{value:.2}")
            },
            "",
            FONT_CAPTION,
            typed(path, range, int),
        );
    }

    pub fn step(
        &self,
        v: &mut View,
        [x, y, w, h]: Rect,
        path: &Path,
        value: i64,
        shown: &str,
        (min, max, by): (i64, i64, i64),
    ) {
        let settings = v.settings;
        let r = settings.radius(6.);
        v.c.fill([x, y, w, h], [r; 4], settings.role("surface_variant"));
        for (left, glyph, by, round, on) in [
            (x, "minus", -by, [r, 0., 0., r], value > min),
            (x + w - TALL, "plus", by, [0., r, r, 0.], value < max),
        ] {
            let rect = [left, y, TALL, h];
            let hot = on && v.over(rect);
            if hot {
                v.c.fill(rect, round, settings.role("hover"));
            }
            v.c.glyph(
                style::glyph(glyph),
                FONT_BODY,
                left + TALL / 2.,
                y + h / 2.,
                style::alpha(
                    settings.role(if hot { "on_hover" } else { "on_surface" }),
                    if on { 1. } else { 0.55 },
                ),
            );
            if on {
                v.hits.push(super::super::bar::hit(
                    rect,
                    act(Act::Step {
                        path: path.clone(),
                        from: value,
                        by,
                        min,
                        max,
                    }),
                ));
            }
        }
        v.rule([x + TALL, y, 1., h]);
        v.rule([x + w - TALL - 1., y, 1., h]);
        let line = v.c.line(v.font(FONT_BODY, 400), shown, None);
        v.c.write(
            &line,
            x + (w - line.w) / 2.,
            y + (h - line.h) / 2.,
            settings.role("on_surface"),
        );
    }

    /// What a gesture's button says, and whether a field for arguments follows it.
    pub fn bound(&self, path: &Path) -> (String, bool) {
        let word = |key: &str| tr(&format!("settings.widgets.actions.{key}")).to_string();
        match self.store.get(path).as_ref().map(text) {
            None if path[0] == "widget" => (word("default"), false),
            None if path.ends_with(&["dead_zone".into(), "actions".into(), "right".into()]) => (
                format!(
                    "{} ({})",
                    word("default"),
                    word("commands.panel-toggle.label")
                ),
                true,
            ),
            None => (word("unset"), false),
            Some(line) => match line.split(' ').next().unwrap_or_default() {
                "" => (word("disabled"), false),
                "exec" => (word("run-command"), true),
                name => {
                    let key = format!("settings.widgets.actions.commands.{name}.label");
                    let label = tr(&key);
                    (
                        if label == key {
                            name.into()
                        } else {
                            label.into()
                        },
                        true,
                    )
                }
            },
        }
    }

    fn gesture_width(&self, v: &View, shown: &str) -> f64 {
        (v.c.line(v.font(FONT_BODY, 400), shown, None).w.ceil() + 2. * SPACE_MD).max(FIELD)
    }

    /// What a mouse gesture does: a shell message, with its arguments, or a command.
    fn gesture(&self, v: &mut View, [x, y, w, h]: Rect, path: &Path, now: Option<String>) {
        let label = |name: &str| {
            let key = format!("settings.widgets.actions.commands.{name}.label");
            let text = tr(&key);
            if text == key {
                name.to_string()
            } else {
                text.into()
            }
        };
        let word = |key: &str| tr(&format!("settings.widgets.actions.{key}")).to_string();
        let default = if path[0] == "widget" {
            word("default")
        } else {
            word("unset")
        };
        let (name, rest) = match &now {
            None => ("", ""),
            Some(line) => line.split_once(' ').unwrap_or((line, "")),
        };
        let (shown, field) = self.bound(path);
        // An action by default still shows its arguments, to change them.
        let (name, rest) = if now.is_none() && field {
            ("panel-toggle", "control-center home")
        } else {
            (name, rest)
        };
        // In a taller place the arguments go below.
        let below = h > TALL;
        let wide = if below || !field {
            w
        } else {
            self.gesture_width(v, &shown)
        };
        let h = h.min(TALL);
        let target = path.clone();
        let chosen = match (&now, now.as_deref().map_or("", |_| name)) {
            (None, _) => "default",
            (_, "") => "none",
            (_, name) => name,
        }
        .to_string();
        let open = Act::Open(Rc::new(move || {
            let mut items = vec![
                popups::Item::new("default", &default),
                popups::Item::new("none", &word("disabled")),
                popups::Item::new("exec", &word("run-command")),
            ];
            items.extend(
                super::super::completions::MESSAGES
                    .split_whitespace()
                    .map(|name| {
                        let key = format!("settings.widgets.actions.commands.{name}.description");
                        popups::Item {
                            note: if tr(&key) == key {
                                String::new()
                            } else {
                                tr(&key).into()
                            },
                            ..popups::Item::new(name, &label(name))
                        }
                    }),
            );
            let target = target.clone();
            let pick: popups::Pick = Rc::new(move |name| match name {
                "default" => Act::Set(vec![(target.clone(), None)]),
                "none" => set(&target, ""),
                name => set(&target, name),
            });
            popups::Ask::search(
                tr("settings.entities.widget.settings.groups.actions"),
                items,
                &chosen,
                pick,
            )
        }));
        self.picker(v, [x, y, wide, h], &shown, "", open);
        if !field {
            return;
        }
        let (target, name) = (path.clone(), name.to_string());
        let hint = if name == "exec" {
            word("command-placeholder")
        } else {
            String::new()
        };
        self.input(
            v,
            &path.join("."),
            if below {
                [x, y + h + SPACE_XS, w, h]
            } else {
                [x + wide + SPACE_SM, y, 220., h]
            },
            rest,
            &hint,
            FONT_BODY,
            Rc::new(move |t: &str| set(&target, format!("{name} {}", t.trim()).trim())),
        );
    }

    /// A control that takes the whole width below its row's text. Returns where it ended.
    pub fn block(&self, v: &mut View, row: &Row, x: f64, y: f64, w: f64) -> f64 {
        let path = &row.path;
        match &row.control {
            Control::Multi(options) => {
                let on = self.store.strings(path);
                let all: Vec<_> = options
                    .iter()
                    .map(|(id, label)| (id.clone(), label.clone(), on.contains(id)))
                    .collect();
                self.boxes(v, x, y, w, &all, &|id| {
                    let next = options
                        .iter()
                        .map(|(v, _)| v)
                        .filter(|v| on.contains(v) != (*v == id))
                        .cloned()
                        .collect::<Vec<_>>();
                    set(path, next)
                })
            }
            Control::List { source, .. } if source == "tabs" => {
                let off = self.store.strings(path);
                let all: Vec<_> = catalog::source("tabs", v.settings, &[])
                    .into_iter()
                    .map(|(id, label, _)| {
                        let on = !off.contains(&id);
                        (id, label, on)
                    })
                    .collect();
                self.boxes(v, x, y, w, &all, &|id| {
                    let mut next = off.clone();
                    if off.iter().any(|t| t == id) {
                        next.retain(|t| t != id);
                    } else {
                        next.push(id.into());
                    }
                    set(path, next)
                })
            }
            Control::List { source, max } => {
                let options = catalog::source(source, v.settings, &self.outputs);
                self.list(
                    v,
                    x,
                    y,
                    path,
                    if source == "shortcuts" {
                        self.store
                            .entries(path)
                            .iter()
                            .filter_map(|(_, e)| e.get("type").map(text))
                            .collect()
                    } else {
                        self.store.strings(path)
                    },
                    &options,
                    source.is_empty(),
                    *max,
                )
            }
            Control::Widths => self.widths(v, [x, y, w], path),
            Control::Hook => {
                let now = self.store.get(path);
                let list = match &now {
                    Some(Value::String(one)) if one.is_empty() => vec![],
                    Some(Value::String(one)) => vec![one.clone()],
                    _ => self.store.strings(path),
                };
                self.list(v, x, y, path, list, &[], true, 0)
            }
            Control::Map { key, value } => {
                let table = self
                    .store
                    .get(path)
                    .and_then(|t| t.as_table().cloned())
                    .unwrap_or_default();
                // The layouts in use come first, named or not.
                let spaces: Vec<String> = (1..=9).map(|n| n.to_string()).collect();
                let fixed: &[String] = match path.last().map(String::as_str) {
                    Some("custom_labels") => &self.layouts,
                    Some("label_overrides") => &spaces,
                    _ => &[],
                };
                let mut rows: Vec<_> = fixed
                    .iter()
                    .map(|k| (k.clone(), table.get(k).map(text).unwrap_or_default()))
                    .collect();
                rows.extend(
                    table
                        .iter()
                        .filter(|(k, _)| !fixed.contains(k))
                        .map(|(k, v)| (k.clone(), text(v))),
                );
                let (owner, taken) = (path.clone(), path.clone());
                self.map(
                    v,
                    [x, y, w],
                    &path.join("."),
                    &rows,
                    (key, value),
                    Rc::new(move |key, value| {
                        let mut at = owner.clone();
                        at.push(key.into());
                        set(&at, value)
                    }),
                    Rc::new(move |key| Act::Table(taken.clone(), key.into())),
                )
            }
            Control::Keys => self.chords(
                v,
                [x, y, w],
                &self.store.strings(path),
                Some(4),
                &|old| Record::Setting(path.clone(), old),
                &{
                    let list = self.store.strings(path);
                    let path = path.clone();
                    move |key: &str| {
                        set(
                            &path,
                            list.iter()
                                .filter(|k| *k != key)
                                .cloned()
                                .collect::<Vec<_>>(),
                        )
                    }
                },
            ),
            Control::Shortcut(index) => {
                let keys = self
                    .keys
                    .as_ref()
                    .map(|k| k.rows[*index].keys.clone())
                    .unwrap_or_default();
                let list = keys.clone();
                self.chords(
                    v,
                    [x, y, w],
                    &keys,
                    None,
                    &|old| Record::Shortcut(*index, old),
                    &|key| Act::Keys(*index, list.iter().filter(|k| *k != key).cloned().collect()),
                )
            }
            Control::PadKeys => {
                let name = &path[2];
                let keys: Vec<_> = self
                    .keys
                    .iter()
                    .flat_map(|k| &k.scratchpads)
                    .filter(|(_, pad)| pad == name)
                    .map(|(key, _)| key.clone())
                    .collect();
                let list = keys.clone();
                self.chords(
                    v,
                    [x, y, w],
                    &keys,
                    None,
                    &|old| Record::Pad(name.clone(), old),
                    &|key| {
                        Act::PadKeys(
                            name.clone(),
                            list.iter().filter(|k| *k != key).cloned().collect(),
                        )
                    },
                )
            }
            Control::Commands => {
                let mut y = y;
                // Two equal fields, an arrow between them and two buttons after.
                let end = x + w - 2. * (TALL + SPACE_SM);
                let arrow = v.c.line(v.font(FONT_BODY, 400), "->", None).w;
                let wide = (end - x - arrow - 2. * SPACE_SM) / 2.;
                let left = end - wide;
                let keys = self
                    .keys
                    .iter()
                    .flat_map(|k| &k.commands)
                    .map(|(key, argv)| (Some(key), argv.clone()))
                    .chain([(None, vec![])]);
                for (key, argv) in keys {
                    let old = key.cloned().unwrap_or_default();
                    // The keys of a new one wait here until it has a command.
                    let given = key.or_else(|| {
                        self.pending
                            .as_ref()
                            .filter(|(id, _)| id == "command")
                            .map(|(_, chord)| chord)
                    });
                    let recording =
                        matches!(&self.recording, Some((Record::Command(k, _), _)) if *k == old);
                    self.recorder(
                        v,
                        [x, y, wide, TALL],
                        given.map(String::as_str),
                        tr("settings.controls.keybind.add"),
                        recording,
                        Record::Command(old, argv.clone()),
                    );
                    v.text(
                        "->",
                        (FONT_BODY, 400),
                        x + wide + SPACE_SM,
                        y + TALL / 2.,
                        arrow + 1.,
                        v.settings.role("on_surface_variant"),
                    );
                    let (from, chord) = (key.cloned(), given.cloned());
                    self.input(
                        v,
                        &format!("command.{}", key.map_or("", String::as_str)),
                        [left, y, wide, TALL],
                        &store::join(&argv),
                        if wide < 224. {
                            "Command"
                        } else {
                            "kitty --single-instance"
                        },
                        FONT_BODY,
                        Rc::new(move |t: &str| match &chord {
                            Some(chord) if !t.trim().is_empty() => {
                                Act::Command(from.clone(), chord.clone(), t.into())
                            }
                            _ => Act::Nothing,
                        }),
                    );
                    let apps = given.map(|chord| act(Act::Apps(key.cloned(), chord.clone())));
                    v.tool(
                        [end + SPACE_SM, y, TALL, TALL],
                        "apps",
                        FONT_BODY,
                        "",
                        Variant::Ghost,
                        apps,
                    );
                    let (glyph, run) = match key {
                        Some(key) => ("close", Act::Unbind(key.clone())),
                        None => ("add", Act::Commit),
                    };
                    v.tool(
                        [end + 2. * SPACE_SM + TALL, y, TALL, TALL],
                        glyph,
                        FONT_CAPTION,
                        "",
                        Variant::Ghost,
                        Some(act(run)),
                    );
                    y += TALL + SPACE_XS;
                }
                y - SPACE_XS
            }
            Control::Pads => {
                let y = self.add_pad(v, [x, y, w]) + SPACE_MD;
                let table = self.store.table("rougarou.scratchpads");
                let rows: Vec<_> = table
                    .keys()
                    .map(|name| {
                        (
                            name.clone(),
                            self.store
                                .get(&[
                                    path[0].clone(),
                                    path[1].clone(),
                                    name.clone(),
                                    "command".into(),
                                ])
                                .map(|c| text(&c))
                                .unwrap_or_default(),
                        )
                    })
                    .collect();
                self.map(
                    v,
                    [x, y, w],
                    "scratchpads",
                    &rows,
                    (
                        tr("settings.schema.rougarou.scratchpads.list.name-placeholder"),
                        if w < 650. {
                            "Command"
                        } else {
                            "kitty --class rougarou-terminal"
                        },
                    ),
                    Rc::new(|name, command| {
                        if name.contains('.') {
                            Act::Fail("A scratchpad's name cannot hold a dot.".into())
                        } else {
                            Act::Set(vec![(
                                vec![
                                    "rougarou".into(),
                                    "scratchpads".into(),
                                    name.into(),
                                    "command".into(),
                                ],
                                Some(command.into()),
                            )])
                        }
                    }),
                    Rc::new(|name| Act::DropPad(name.into())),
                )
            }
            Control::Templates => {
                let on = self.store.strings(path);
                let across = (((w + SPACE_SM) / (152. + SPACE_SM)) as usize).clamp(1, 5);
                let each = (w - (across - 1) as f64 * SPACE_SM) / across as f64;
                let tall = v.height(FONT_BODY) + v.height(FONT_CAPTION) + 2. * SPACE_SM;
                for (i, (id, name, category)) in catalog::templates().iter().enumerate() {
                    let rect = [
                        x + (i % across) as f64 * (each + SPACE_SM),
                        y + SPACE_SM + (i / across) as f64 * (tall + SPACE_SM),
                        each,
                        tall,
                    ];
                    let checked = on.contains(id);
                    let settings = v.settings;
                    let round = [settings.radius(6.); 4];
                    v.c.fill(
                        rect,
                        round,
                        if checked {
                            settings.role("primary")
                        } else if v.over(rect) {
                            settings.role("hover")
                        } else {
                            style::alpha(settings.role("surface_variant"), 0.45)
                        },
                    );
                    if !checked {
                        v.c.border(rect, round, 1., style::alpha(settings.role("outline"), 0.5));
                    }
                    let state = &self.looks;
                    let told = state.told.get(id).filter(|_| checked);
                    let sure = format!("linked-{id}");
                    let (line, more) = match told {
                        _ if checked && (told.is_none() || state.working) => ("Updating…", ""),
                        Some(Err(error)) => ("Didn't work", error.as_str()),
                        Some(Ok(note)) if !note.is_empty() => ("One step left", note.as_str()),
                        Some(_) => ("Has the colors", ""),
                        None if self.confirm.as_ref() == Some(&sure) => ("Click again to change", "Click again to go ahead."),
                        None => (category.as_str(), "Click to give it Rougarou's colors."),
                    };
                    let link = state.links.get(id).map(|to| {
                        format!(
                            "Its settings are a link, so turning it on changes {}.",
                            to.display()
                        )
                    });
                    let shared = if templates::shared(id) {
                        "Other desktops show these colors too."
                    } else {
                        "Your own config stays as it is for other desktops."
                    };
                    let words: Vec<&str> = [more, shared, link.as_deref().unwrap_or_default()]
                        .into_iter()
                        .filter(|t| !t.is_empty())
                        .collect();
                    // Before what the whole card says.
                    self.tips.borrow_mut().insert(
                        0,
                        super::cards::Tip {
                            at: rect,
                            title: name.clone(),
                            text: words.join("  ·  "),
                        },
                    );
                    let ink = settings.role(if checked {
                        "on_primary"
                    } else if v.over(rect) {
                        "on_hover"
                    } else {
                        "on_surface"
                    });
                    self.tick(v, rect[0] + SPACE_SM, rect[1] + tall / 2., checked);
                    let (left, room) = (
                        rect[0] + SPACE_SM + 20. + SPACE_SM,
                        each - 20. - 3. * SPACE_SM,
                    );
                    v.text(
                        name,
                        (FONT_BODY, 500),
                        left,
                        rect[1] + SPACE_SM + v.height(FONT_BODY) / 2.,
                        room,
                        ink,
                    );
                    if link.is_some() {
                        v.c.glyph(
                            style::glyph("link"),
                            FONT_CAPTION,
                            rect[0] + each - SPACE_MD,
                            rect[1] + tall / 2.,
                            style::alpha(ink, 0.75),
                        );
                    }
                    v.text(
                        line,
                        (FONT_CAPTION, 400),
                        left,
                        rect[1] + tall - SPACE_SM - v.height(FONT_CAPTION) / 2.,
                        room,
                        style::alpha(ink, 0.75),
                    );
                    let next: Vec<_> = if checked {
                        on.iter().filter(|t| *t != id).cloned().collect()
                    } else {
                        on.iter().chain([id]).cloned().collect()
                    };
                    let mut next = set(path, next);
                    // It may be a file of their dotfiles, which goes on to other computers.
                    if link.is_some() && !checked {
                        next = Act::Confirm(sure, Rc::new(next));
                    }
                    v.hits.push(super::super::bar::hit(rect, act(next)));
                }
                y + SPACE_SM
                    + catalog::templates().len().div_ceil(across) as f64 * (tall + SPACE_SM)
                    - SPACE_SM
            }
            Control::Session | Control::Idle | Control::Filters => self.entries(v, row, x, y, w),
            Control::Lanes => self.lanes(v, path, x, y, w),
            Control::BarPresets => self.bar_presets(v, [x, y, w]),
            Control::Styles => self.bar_styles(v, path, [x, y, w]),
            _ => y,
        }
    }

    /// The box of a checkbox, on `middle`.
    pub fn tick(&self, v: &mut View, x: f64, middle: f64, on: bool) {
        let settings = v.settings;
        let (rect, round) = ([x, middle - 10., 20., 20.], [settings.radius(3.); 4]);
        v.c.fill(
            rect,
            round,
            settings.role(if on { "primary" } else { "surface" }),
        );
        v.c.border(
            rect,
            round,
            1.,
            settings.role(if on { "on_primary" } else { "outline" }),
        );
        if on {
            v.c.glyph(
                style::glyph("check"),
                14.,
                x + 10.,
                middle,
                settings.role("on_primary"),
            );
        }
    }

    /// Checkboxes with labels, wrapped to the width.
    pub fn boxes(
        &self,
        v: &mut View,
        x: f64,
        y: f64,
        w: f64,
        all: &[(String, String, bool)],
        flip: &dyn Fn(&str) -> Act,
    ) -> f64 {
        let (mut left, mut top) = (x, y + SPACE_XS);
        for (id, label, on) in all {
            let line = v.c.line(v.font(FONT_BODY, 400), label, None);
            let wide = SMALL + SPACE_XS + line.w;
            if left > x && left + wide > x + w {
                (left, top) = (x, top + SMALL + SPACE_XS);
            }
            self.tick(v, left + 6., top + SMALL / 2., *on);
            v.c.write(
                &line,
                left + SMALL + SPACE_XS,
                top + (SMALL - line.h) / 2.,
                v.settings.role("on_surface"),
            );
            v.hits.push(super::super::bar::hit(
                [left, top, wide, SMALL],
                act(flip(id)),
            ));
            left += wide + SPACE_MD;
        }
        top + SMALL + SPACE_XS
    }

    /// An ordered list of texts, with a way to add to it above.
    #[allow(clippy::too_many_arguments)]
    fn list(
        &self,
        v: &mut View,
        x: f64,
        mut y: f64,
        path: &Path,
        list: Vec<String>,
        options: &[(String, String, Vec<u32>)],
        free: bool,
        max: usize,
    ) -> f64 {
        let full = max > 0 && list.len() >= max;
        let (target, now) = (path.clone(), list.clone());
        let add: popups::Pick = Rc::new(move |entry: &str| {
            if entry.trim().is_empty() || now.iter().any(|e| e == entry.trim()) {
                return Act::Nothing;
            }
            listed(
                &target,
                now.iter()
                    .cloned()
                    .chain([entry.trim().to_string()])
                    .collect(),
            )
        });
        let hint = tr("settings.controls.list.add-entry-placeholder");
        let id = path.join(".");
        let mut end = x;
        if free {
            self.input(
                v,
                &id,
                [x, y, FIELD, TALL],
                "",
                hint,
                FONT_BODY,
                add.clone(),
            );
            v.tool(
                [x + FIELD + SPACE_SM, y, TALL, TALL],
                "add",
                FONT_BODY,
                "",
                Variant::Ghost,
                Some(act(Act::Commit)),
            );
            y += TALL + 2.;
        } else {
            let left: Vec<_> = options
                .iter()
                .filter(|(id, ..)| !list.contains(id))
                .map(|(id, label, _)| popups::Item::new(id, label))
                .collect();
            let rect = [x, y, 200., 30.];
            let more = !left.is_empty();
            if more {
                let (first, name) = (add(&left[0].value), left[0].label.clone());
                let ask = popups::Ask::menu(rect, left, "", add);
                let run = (!full).then(|| act(Act::Ask(ask)));
                v.select(
                    rect,
                    "",
                    (FONT_CAPTION, SPACE_SM),
                    1.,
                    run.unwrap_or_else(|| act(Act::Nothing)),
                );
                v.tool(
                    [x + 200. + SPACE_SM, y, 30., 30.],
                    "add",
                    FONT_CAPTION,
                    "",
                    Variant::Ghost,
                    (!full).then(|| act(first)),
                );
                v.text(
                    &name,
                    (FONT_CAPTION, 400),
                    x + SPACE_SM,
                    y + 15.,
                    160.,
                    v.settings.role("on_surface"),
                );
                end += 200. + 30. + 2. * SPACE_SM;
            }
            if max > 0 {
                v.text(
                    &format!("{}/{max}", list.len()),
                    (FONT_CAPTION, 400),
                    end,
                    y + 15.,
                    60.,
                    v.settings.role("on_surface_variant"),
                );
            }
            y += if more {
                32.
            } else if max > 0 {
                v.height(FONT_CAPTION) + 2.
            } else {
                0.
            };
        }
        for (i, entry) in list.iter().enumerate() {
            let label = options
                .iter()
                .find(|(id, ..)| id == entry)
                .map_or(entry, |(_, label, _)| label);
            v.text(
                label,
                (FONT_CAPTION, 400),
                x,
                y + 13.,
                200.,
                v.settings.role("on_surface"),
            );
            let moved = |to: usize| {
                let mut next = list.clone();
                next.swap(i, to);
                listed(path, next)
            };
            let mut left = x + 200. + SPACE_XS;
            let mut next = list.clone();
            next.remove(i);
            for (glyph, action) in [
                ("close", Some(listed(path, next))),
                ("chevron-up", (i > 0).then(|| moved(i - 1))),
                ("chevron-down", (i + 1 < list.len()).then(|| moved(i + 1))),
            ] {
                let Some(action) = action else { continue };
                self.icon(v, [left, y, 26., 26.], glyph, Some(action));
                left += 26. + SPACE_XS;
            }
            y += 28.;
        }
        y - 2.
    }

    /// Named texts, with an empty line at the end for another.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn map(
        &self,
        v: &mut View,
        [x, mut y, w]: [f64; 3],
        id: &str,
        rows: &[(String, String)],
        (key, value): (&str, &str),
        put: Rc<dyn Fn(&str, &str) -> Act>,
        take: Rc<dyn Fn(&str) -> Act>,
    ) -> f64 {
        let end = x + w - TALL - SPACE_SM;
        let half = (end - x - 24. - 2. * SPACE_SM) / 2.;
        for (name, now) in rows {
            v.text(
                name,
                (FONT_BODY, 400),
                x,
                y + TALL / 2.,
                half,
                v.settings.role("on_surface"),
            );
            v.text(
                "->",
                (FONT_BODY, 400),
                x + half + SPACE_SM,
                y + TALL / 2.,
                24.,
                v.settings.role("on_surface_variant"),
            );
            let (put, owner) = (put.clone(), name.clone());
            self.input(
                v,
                &format!("{id}.{name}"),
                [end - half, y, half, TALL],
                now,
                value,
                FONT_BODY,
                Rc::new(move |t: &str| put(&owner, t)),
            );
            if !now.is_empty() {
                v.tool(
                    [x + w - TALL, y, TALL, TALL],
                    "close",
                    FONT_BODY,
                    "",
                    Variant::Ghost,
                    Some(act(take(name))),
                );
            }
            y += TALL + SPACE_XS;
        }
        // The name waits here until its value is given too.
        let pending = self
            .pending
            .as_ref()
            .filter(|(p, _)| p == id)
            .map(|(_, name)| name.clone())
            .unwrap_or_default();
        let owner = id.to_string();
        self.input(
            v,
            &format!("{id}+name"),
            [x, y, half, TALL],
            &pending,
            key,
            FONT_BODY,
            Rc::new(move |t: &str| Act::Pending(owner.clone(), t.trim().into())),
        );
        v.text(
            "->",
            (FONT_BODY, 400),
            x + half + SPACE_SM,
            y + TALL / 2.,
            24.,
            v.settings.role("on_surface_variant"),
        );
        self.input(
            v,
            &format!("{id}+value"),
            [end - half, y, half, TALL],
            "",
            value,
            FONT_BODY,
            Rc::new(move |t: &str| {
                if pending.is_empty() || t.trim().is_empty() {
                    Act::Nothing
                } else {
                    put(&pending, t.trim())
                }
            }),
        );
        v.tool(
            [x + w - TALL, y, TALL, TALL],
            "add",
            FONT_CAPTION,
            "",
            Variant::Ghost,
            Some(act(Act::Commit)),
        );
        y + TALL
    }

    pub fn recorder(
        &self,
        v: &mut View,
        rect @ [x, y, w, h]: Rect,
        key: Option<&str>,
        empty: &str,
        recording: bool,
        record: Record,
    ) {
        let settings = v.settings;
        let round = [settings.radius(6.); 4];
        v.c.fill(
            rect,
            round,
            if recording {
                style::alpha(settings.role("primary"), 0.12)
            } else {
                settings.role("surface_variant")
            },
        );
        v.c.border(
            rect,
            round,
            1.,
            settings.role(if recording { "primary" } else { "outline" }),
        );
        let label = if recording {
            tr("settings.controls.keybind.recording-placeholder")
        } else {
            empty
        };
        let ink = |plain| settings.role(if recording { "primary" } else { plain });
        match key {
            Some(key) if !recording => v.c.clip(rect, round, || {
                super::keys::draw_caps(v, key, x + SPACE_SM, y + h / 2., false);
            }),
            _ => {
                v.text(
                    label,
                    (FONT_CAPTION, 400),
                    x + SPACE_SM,
                    y + h / 2.,
                    w - 2. * SPACE_SM - FONT_CAPTION - SPACE_XS,
                    ink(if key.is_some() {
                        "on_surface"
                    } else {
                        "on_surface_variant"
                    }),
                );
            }
        }
        if key.is_none() || recording {
            v.c.glyph(
                style::glyph("keyboard"),
                FONT_CAPTION,
                x + w - SPACE_SM - FONT_CAPTION / 2.,
                y + h / 2.,
                ink("on_surface_variant"),
            );
        }
        v.hits.push(super::super::bar::hit(
            rect,
            act(if recording {
                Act::StopRecording
            } else {
                Act::Record(record)
            }),
        ));
    }

    /// Entries with settings of their own: session buttons, idle steps and notification filters.
    fn entries(&self, v: &mut View, row: &Row, x: f64, mut y: f64, w: f64) -> f64 {
        let entries = self.store.entries(&row.path);
        let sorted = row.control != Control::Filters;
        for (i, (_, entry)) in entries.iter().enumerate() {
            let middle = y + TALL / 2.;
            let on = entry
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let mut right = x + w;
            right -= v.toggle(
                right,
                middle,
                false,
                on,
                Some(act(Act::Entry(
                    row.path.clone(),
                    i,
                    "enabled".into(),
                    (!on).into(),
                ))),
            ) + SPACE_SM;
            self.icon(
                v,
                [right - SMALL, middle - SMALL / 2., SMALL, SMALL],
                "settings",
                Some(Act::Edit(row.path.clone(), Some(i))),
            );
            right -= SMALL + SPACE_SM;
            if sorted {
                for (glyph, to) in [
                    ("chevron-down", (i + 1 < entries.len()).then_some(i + 1)),
                    ("chevron-up", i.checked_sub(1)),
                ] {
                    self.icon(
                        v,
                        [right - SMALL, y, SMALL, TALL],
                        glyph,
                        to.map(|to| Act::Swap(row.path.clone(), i, to)),
                    );
                    right -= SMALL + SPACE_SM;
                }
            }
            v.text(
                &summary(&row.control, &entries[i]),
                (FONT_BODY, 400),
                x,
                middle,
                right - x,
                v.settings.role("on_surface"),
            );
            y += TALL + SPACE_XS;
        }
        let label = tr(match row.control {
            Control::Session => "settings.session-actions.add",
            Control::Idle => "settings.idle.behavior.add",
            _ => "settings.notifications.filter.add",
        });
        // A new button works as it is; the others are set up first.
        let add = if row.control == Control::Session {
            Act::Set(
                self.store
                    .entry(&row.path, None, Some(popups::blank(&row.control))),
            )
        } else {
            Act::Edit(row.path.clone(), None)
        };
        v.wide_button([x, y, w, TALL], "add", label, Variant::Default, act(add));
        y + TALL
    }

    /// A way to copy a colour's code.
    pub fn inspect(&self, settings: &super::Settings) -> popups::Ask {
        let items = style::ROLES.map(|role| {
            let color = settings.role(role);
            let code = style::hex(color);
            popups::Item {
                swatches: vec![color],
                note: code.clone(),
                ..popups::Item::new(&code, role)
            }
        });
        popups::Ask::search(
            tr("settings.palette-inspector.title"),
            items.into(),
            "",
            Rc::new(|hex| Act::Copy(hex.into())),
        )
    }
}

/// A shortcut as it is read: "Super+h" is "Super + H".
pub fn key_label(chord: &str) -> String {
    let (mods, name) = chord
        .rsplit_once('+')
        .map_or(("", chord), |(mods, name)| (mods, name));
    let key = xkb::keysym_from_name(name, xkb::KEYSYM_CASE_INSENSITIVE);
    let shown = key
        .key_char()
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .map(|c| c.to_uppercase().to_string());
    let name = match name {
        "WheelScrollUp" => "Scroll Up".into(),
        "WheelScrollDown" => "Scroll Down".into(),
        "MouseLeft" => "Left Click".into(),
        "MouseMiddle" => "Middle Click".into(),
        "MouseRight" => "Right Click".into(),
        "Return" => "Enter".into(),
        "KP_Enter" => "Numpad Enter".into(),
        "space" => "Space".into(),
        "Prior" | "Page_Up" => "Page Up".into(),
        "Next" | "Page_Down" => "Page Down".into(),
        _ => shown.unwrap_or_else(|| name.into()),
    };
    mods.split('+')
        .filter(|m| !m.is_empty())
        .chain([name.as_str()])
        .collect::<Vec<_>>()
        .join(" + ")
}

#[test]
fn shortcuts_read_like_the_keys_on_the_keyboard() {
    let read = [
        "Super+h",
        "Super+Shift+Left",
        "Super+comma",
        "Super+Return",
        "Print",
        "Super+WheelScrollUp",
        "Super+MouseLeft",
    ]
    .map(key_label);
    assert_eq!(
        read,
        [
            "Super + H",
            "Super + Shift + Left",
            "Super + ,",
            "Super + Enter",
            "Print",
            "Super + Scroll Up",
            "Super + Left Click"
        ]
    );
}

/// A changed list. The Control Center keeps its shortcuts as tables.
fn listed(path: &Path, list: Vec<String>) -> Act {
    if *path != store::path("control_center.shortcuts") {
        return set(path, list);
    }
    set(
        path,
        list.into_iter()
            .map(|kind| Value::Table(toml::Table::from_iter([("type".into(), kind.into())])))
            .collect::<Vec<_>>(),
    )
}

/// "50", "50%", "0.5" and "1/2" are all half of the screen.
fn share_of(text: &str) -> Option<f64> {
    let text = text.trim().trim_end_matches('%').trim().replace(',', ".");
    let n = match text.split_once('/') {
        Some((a, b)) => a.trim().parse::<f64>().ok()? / b.trim().parse::<f64>().ok()?,
        None => {
            let n = text.parse::<f64>().ok()?;
            if n > 1. { n / 100. } else { n }
        }
    };
    (0.1..=1.).contains(&n).then(|| (n * 1e5).round() / 1e5)
}

#[test]
fn a_width_is_a_percentage_or_a_fraction() {
    assert_eq!(
        ["50", "50%", "0.5", "1/2", "1/3", "100%", "1"].map(share_of),
        [
            Some(0.5),
            Some(0.5),
            Some(0.5),
            Some(0.5),
            Some(0.33333),
            Some(1.),
            Some(1.)
        ]
    );
    assert_eq!(
        ["5", "120", "1/0", "0/0", "wide", ""].map(share_of),
        [None; 6]
    );
}

/// Typed numbers, kept in range.
fn typed(path: &Path, (min, max): (f64, f64), int: bool) -> popups::Pick {
    let path = path.clone();
    Rc::new(move |t: &str| {
        if t.trim().is_empty() {
            return Act::Set(vec![(path.clone(), None)]);
        }
        match t.trim().replace(',', ".").parse::<f64>() {
            Ok(n) if n.is_finite() => {
                let n = n.clamp(min, max.max(min));
                if int {
                    set(&path, n.round() as i64)
                } else {
                    set(&path, n)
                }
            }
            _ => Act::Fail(format!("\"{t}\" is not a number.")),
        }
    })
}

fn tri() -> Vec<(Value, String)> {
    [("", "inherit"), ("on", "on"), ("off", "off")]
        .map(|(id, key)| (id.into(), tr(&format!("common.states.{key}")).into()))
        .into()
}
fn hiding() -> Vec<(Value, String)> {
    ["off", "on", "smart"]
        .map(|id| {
            (
                id.into(),
                tr(&format!("settings.options.bar.auto-hide.{id}")).into(),
            )
        })
        .into()
}

/// One line about an entry.
pub fn summary(control: &Control, (name, entry): &(String, toml::Table)) -> String {
    let word = |key: &str| entry.get(key).map(text).unwrap_or_default();
    match control {
        Control::Session => {
            let (action, label) = (word("action"), word("label"));
            if !label.is_empty() {
                return label;
            }
            let key = format!("session.actions.{}", action.replace('_', "-"));
            if action == "command" {
                tr("settings.session-actions.command-label").into()
            } else if tr(&key) == key {
                action.replace('_', " ")
            } else {
                tr(&key).into()
            }
        }
        Control::Idle => {
            let kind = word("action").replace('_', "-");
            let kind = if kind == "command" {
                name.clone()
            } else {
                tr(&format!("settings.idle.behavior.kind.{kind}")).into()
            };
            let seconds = entry.get("timeout").and_then(number).unwrap_or(0.);
            let form = if seconds > 0. {
                "settings.idle.behavior.summary"
            } else {
                "settings.idle.behavior.summary-disabled-timeout"
            };
            tr(form)
                .replace("{name}", &kind)
                .replace("{seconds}", &trimmed(seconds))
        }
        _ => {
            let who = [
                word("match"),
                word("match_content"),
                tr("settings.notifications.filter.unnamed").into(),
            ]
            .into_iter()
            .find(|w| !w.is_empty())
            .unwrap_or_default();
            let on = |key: &str, or: bool| entry.get(key).and_then(Value::as_bool).unwrap_or(or);
            let flags: Vec<_> = [
                ("show_toast", "toast", true),
                ("save_history", "history", true),
                ("play_sound", "sound", true),
                ("bypass_dnd", "dnd-bypass", false),
            ]
            .into_iter()
            .filter(|(key, _, or)| on(key, *or))
            .map(|(_, id, _)| tr(&format!("settings.notifications.filter.flag.{id}")).to_string())
            .collect();
            let form = if !on("enabled", true) {
                "summary-disabled"
            } else if flags.is_empty() {
                "summary-blocked"
            } else {
                "summary"
            };
            tr(&format!("settings.notifications.filter.{form}"))
                .replace("{match}", &who)
                .replace("{flags}", &flags.join(", "))
        }
    }
}

/// Used by `Act::Copy`.
pub fn copy(shell: &super::Shell, text: &str) -> bool {
    clipboard::text(shell, text)
}

impl Grab {
    pub fn moved(&self, (x, y): (f64, f64)) -> bool {
        (x - self.from.0).hypot(y - self.from.1) > 6.
    }
}
