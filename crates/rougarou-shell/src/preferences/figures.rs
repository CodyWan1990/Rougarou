//! Groups that say more as a drawing than as cards.
use super::super::{
    bar,
    draw::Rect,
    light,
    style::{self, *},
    view::View,
};
use super::{
    Act, Page,
    cards::IDLE,
    catalog::{self, Control, Row, Time},
    controls::{SMALL, TALL, act, set},
    store::{self, number, text},
};

const GAP: f64 = 8.;
const PAD: f64 = 12.;

/// The last part of a row's setting.
pub fn name(row: &Row) -> &str {
    row.path.last().map_or("", String::as_str)
}

impl Page {
    /// Draws a group's settings. Returns where they end.
    pub fn figure_of(&self, v: &mut View, rows: &[&Row], at @ [x, y, w]: [f64; 3]) -> f64 {
        if matches!(rows[0].control, Control::App(_)) {
            return self.app_cards(v, rows, x, y, w);
        }
        match (rows[0].section.as_str(), rows[0].group.as_str()) {
            ("appearance", "borders") => self.tiles(v, rows, at, 104., &|v, row, area, on| {
                self.border_sample(v, name(row), area, on)
            }),
            ("osd", "kinds") => self.tiles(v, rows, at, 96., &|v, row, [x, y, w, h], on| {
                let ink = v
                    .settings
                    .role(if on { "primary" } else { "on_surface_variant" });
                v.c.glyph(
                    style::glyph(kind(name(row))),
                    26.,
                    x + w / 2.,
                    y + h / 2.,
                    style::alpha(ink, if on { 1. } else { 0.6 }),
                );
            }),
            ("bar" | "dock", "shape") => self.shape(v, rows, at),
            ("bar", "dead-zone") if w >= 640. => self.mouse(v, rows, at),
            ("rougarou-displays", "night-light") => self.night(v, rows, at),
            ("system", "formats") => self.clock(v, rows, at),
            ("launcher", "providers") => self.providers(v, rows, at),
            ("hooks", _) => self.hooks(v, rows, at),
            _ => self.board(v, rows, at),
        }
    }

    /// The board without the rows that are drawn already.
    fn rest(
        &self,
        v: &mut View,
        rows: &[&Row],
        drawn: impl Fn(&Row) -> bool,
        [x, y, w]: [f64; 3],
    ) -> f64 {
        let left: Vec<&Row> = rows.iter().copied().filter(|r| !drawn(r)).collect();
        if left.is_empty() {
            y - GAP
        } else {
            self.board(v, &left, [x, y, w])
        }
    }

    /// Switches with a picture each, the name below it. Other rows follow as cards.
    fn tiles(
        &self,
        v: &mut View,
        rows: &[&Row],
        [x, y, w]: [f64; 3],
        high: f64,
        picture: &dyn Fn(&View, &Row, Rect, bool),
    ) -> f64 {
        let across =
            (((w + GAP) / (if high > 100. { 180. } else { 164. } + GAP)) as usize).clamp(2, 6);
        let each = (w - (across - 1) as f64 * GAP) / across as f64;
        let count = rows.iter().filter(|r| r.control == Control::Toggle).count();
        for (i, row) in rows
            .iter()
            .filter(|r| r.control == Control::Toggle)
            .enumerate()
        {
            let rect = [
                x + (i % across) as f64 * (each + GAP),
                y + (i / across) as f64 * (high + GAP),
                each,
                high,
            ];
            let on = self.store.get(&row.path).and_then(|v| v.as_bool()) == Some(true);
            let idle = row.idle;
            let lit = on && !idle;
            v.slab(rect, lit, v.over(rect));
            self.tip(rect, row);
            if idle {
                let note = v.c.line(v.font(FONT_MINI, 400), IDLE, Some(each - 12.));
                v.c.write(
                    &note,
                    rect[0] + (each - note.w) / 2.,
                    rect[1] + high - note.h - 4.,
                    v.settings.role("on_surface_variant"),
                );
            }
            let label = v.height(FONT_CAPTION) + if idle { 20. } else { 10. };
            picture(
                v,
                row,
                [
                    rect[0] + PAD,
                    rect[1] + 8.,
                    each - 2. * PAD,
                    high - label - 10.,
                ],
                lit,
            );
            let line = v.c.line(
                v.font(FONT_CAPTION, 700),
                &row.title,
                Some(each - 2. * SPACE_SM),
            );
            v.c.write(
                &line,
                rect[0] + (each - line.w) / 2.,
                rect[1] + high - label,
                v.settings.role(if lit {
                    "on_surface"
                } else {
                    "on_surface_variant"
                }),
            );
            if self.changed(row) {
                v.c.fill(
                    [rect[0] + 8., rect[1] + 8., 6., 6.],
                    [3.; 4],
                    v.settings.role("primary"),
                );
            }
            self.undo(v, row, rect[0] + each - 4., rect[1] + 4., 26.);
            v.hits.push(bar::hit(rect, act(set(&row.path, !on))));
        }
        self.rest(
            v,
            rows,
            |r| r.control == Control::Toggle,
            [x, y + count.div_ceil(across) as f64 * (high + GAP), w],
        )
    }

    fn border_sample(&self, v: &View, what: &str, [x, y, w, h]: Rect, on: bool) {
        let role = |name| v.settings.role(name);
        let r = v.settings.radius(6.).max(3.);
        let (wide, high) = (
            (w * 0.8).min(130.),
            match what {
                "button_borders" | "input_borders" => 28.,
                _ => h - 6.,
            },
        );
        let at = [x + (w - wide) / 2., y + (h - high) / 2., wide, high];
        v.c.fill(
            at,
            [r; 4],
            role(if what == "button_borders" {
                "surface_variant"
            } else {
                "surface"
            }),
        );
        if on {
            v.c.border(at, [r; 4], 1.5, role("primary"));
        }
        let bar = |x: f64, y: f64, w: f64, ink: u32| v.c.fill([x, y, w, 4.], [2.; 4], ink);
        match what {
            "button_borders" => bar(
                at[0] + wide * 0.3,
                at[1] + 12.,
                wide * 0.4,
                role("on_surface"),
            ),
            "input_borders" => {
                bar(
                    at[0] + 10.,
                    at[1] + 12.,
                    wide * 0.35,
                    role("on_surface_variant"),
                );
                v.c.fill(
                    [at[0] + 13. + wide * 0.35, at[1] + 7., 1.5, 14.],
                    [0.; 4],
                    role("primary"),
                );
            }
            "popup_borders" => {
                for i in 0..4 {
                    bar(
                        at[0] + 10.,
                        at[1] + 9. + f64::from(i) * (high - 14.) / 4.,
                        wide * [0.6, 0.45, 0.7, 0.5][i as usize],
                        role(if i == 1 {
                            "primary"
                        } else {
                            "on_surface_variant"
                        }),
                    );
                }
            }
            _ => {
                v.c.fill(
                    [at[0] + 10., at[1] + 10., 18., 18.],
                    [r; 4],
                    role("primary"),
                );
                bar(at[0] + 36., at[1] + 13., wide * 0.4, role("on_surface"));
                bar(
                    at[0] + 36.,
                    at[1] + 22.,
                    wide * 0.3,
                    role("on_surface_variant"),
                );
            }
        }
    }

    /// The wallpaper across a wide strip. Its outline shows where it ends when it has the theme's colour.
    fn backdrop(&self, v: &View, rect: Rect) {
        let round = v.settings.radius(10.);
        self.scenery(v, rect, round);
        v.c.border(rect, [round; 4], 1., v.settings.role("outline"));
    }

    /// The bar or dock close up, with its corners and outline.
    fn shape(&self, v: &mut View, rows: &[&Row], [x, y, w]: [f64; 3]) -> f64 {
        const HIGH: f64 = 128.;
        const CORNERS: [&str; 4] = [
            "radius_top_left",
            "radius_top_right",
            "radius_bottom_right",
            "radius_bottom_left",
        ];
        let settings = v.settings;
        let value = |key: &str| {
            self.store.get(&store::resolve(
                &format!("~.{key}"),
                &catalog::root(&self.page),
            ))
        };
        let all = value("radius").as_ref().and_then(number).unwrap_or(0.);
        let round = CORNERS.map(|key| {
            let path = store::resolve(&format!("~.{key}"), &catalog::root(&self.page));
            value(key)
                .as_ref()
                .and_then(number)
                // A corner nobody set follows the radius, like on the bar itself.
                .filter(|n| *n > 0. || self.store.overridden(&path))
                .unwrap_or(all)
                .min(HIGH / 2.)
        });
        self.backdrop(v, [x, y, w, HIGH + 40.]);
        let at = [x + w * 0.12, y + 20., w * 0.76, HIGH];
        v.c.fill(at, round, settings.role("surface"));
        let width = value("border_width")
            .as_ref()
            .and_then(number)
            .unwrap_or(0.);
        if width > 0. {
            v.c.border(
                at,
                round,
                width,
                value("border")
                    .and_then(|b| settings.spec(&text(&b)))
                    .unwrap_or(settings.role("outline")),
            );
        }
        for (i, key) in CORNERS.into_iter().enumerate() {
            let Some(row) = rows.iter().find(|r| name(r) == key) else {
                continue;
            };
            let (right, low) = (i == 1 || i == 2, i > 1);
            let stepper = [
                if right {
                    at[0] + at[2] - 150.
                } else {
                    at[0] + 30.
                },
                if low {
                    at[1] + HIGH - 12. - SMALL
                } else {
                    at[1] + 12.
                },
                120.,
                SMALL,
            ];
            let Control::Slider { min, max, .. } = row.control else {
                continue;
            };
            let n = value(key).as_ref().and_then(number).unwrap_or(all) as i64;
            self.tip(stepper, row);
            if self.changed(row) {
                self.undo(
                    v,
                    row,
                    if right {
                        stepper[0] - 2.
                    } else {
                        stepper[0] + 150.
                    },
                    stepper[1] + 3.,
                    26.,
                );
            }
            self.step(
                v,
                stepper,
                &row.path,
                n,
                &n.to_string(),
                (min as i64, max as i64, 1),
            );
        }
        self.rest(
            v,
            rows,
            |r| CORNERS.contains(&name(r)),
            [x, y + HIGH + 40. + GAP, w],
        )
    }

    /// A mouse, with what each of its parts does on both sides.
    pub fn mouse(&self, v: &mut View, rows: &[&Row], [x, y, w]: [f64; 3]) -> f64 {
        const SIDES: [&[&str]; 2] = [
            &["left", "scroll_left", "back", "forward"],
            &[
                "right",
                "middle",
                "scroll_up",
                "scroll_down",
                "scroll_right",
            ],
        ];
        const MIDDLE: f64 = 190.;
        let settings = v.settings;
        let role = |name| settings.role(name);
        let each = (w - MIDDLE) / 2.;
        let mut parts: Vec<(&str, bool, bool, Option<super::ui::Action>)> = vec![];
        let mut end = y;
        for (side, names) in SIDES.into_iter().enumerate() {
            let left = x + side as f64 * (each + MIDDLE);
            let mut top = y;
            for part in names {
                let Some(row) = rows.iter().find(|r| name(r) == *part) else {
                    continue;
                };
                let tall = self.tall(v, row);
                let rect = [left, top, each, tall + 46.];
                let hot = v.over(rect);
                v.slab(rect, false, hot);
                self.tip(rect, row);
                self.title(v, row, [left + PAD, top + 11., each - 2. * PAD], 1);
                let before = v.hits.len();
                self.control(v, row, [left + PAD, top + 35., each - 2. * PAD, tall]);
                parts.push((
                    part,
                    hot,
                    self.store
                        .get(&row.path)
                        .is_some_and(|t| !text(&t).is_empty()),
                    v.hits.get(before).map(|h| h.action.clone()),
                ));
                top += rect[3] + GAP;
            }
            end = end.max(top - GAP);
        }
        let (mx, my, mw, mh) = (x + each + 40., y + 20., MIDDLE - 80., 190.);
        let body = [mx, my, mw, mh];
        let round = [mw / 2.; 4];
        v.c.shadow(
            body,
            round,
            14.,
            (0., 5.),
            style::alpha(role("shadow"), 0.5),
        );
        v.c.fill(body, round, role("surface_variant"));
        let (half, down, middle) = (mw / 2., mh * 0.4, mx + mw / 2.);
        let place = |part: &str| match part {
            "left" => [mx, my, half, down],
            "right" => [middle, my, half, down],
            "middle" => [middle - 9., my + 34., 18., 14.],
            "scroll_up" => [middle - 9., my + 18., 18., 16.],
            "scroll_down" => [middle - 9., my + 48., 18., 16.],
            "scroll_left" => [middle - 27., my + 34., 17., 14.],
            "scroll_right" => [middle + 10., my + 34., 17., 14.],
            "back" => [mx - 5., my + mh * 0.58, 11., 26.],
            _ => [mx - 5., my + mh * 0.42, 11., 26.],
        };
        v.c.fill(
            [middle - 11., my + 14., 22., 54.],
            [11.; 4],
            role("surface"),
        );
        parts.sort_by_key(|p| matches!(p.0, "left" | "right"));
        for (part, hot, used, run) in parts {
            let rect = place(part);
            let ink = role("primary");
            let lit = hot || v.over(rect);
            if matches!(part, "left" | "right") {
                if lit || used {
                    v.c.clip(body, round, || {
                        v.c.clip(rect, [0.; 4], || {
                            v.c.fill(
                                rect,
                                [0.; 4],
                                style::alpha(ink, if lit { 0.5 } else { 0.18 }),
                            );
                        })
                    });
                }
            } else {
                v.c.fill(
                    rect,
                    [5.; 4],
                    if lit {
                        ink
                    } else if used {
                        style::alpha(ink, 0.45)
                    } else {
                        style::alpha(role("on_surface_variant"), 0.35)
                    },
                );
            }
            if let Some(run) = run {
                v.hits.push(bar::hit(rect, run));
            }
        }
        v.c.fill([middle - 0.75, my + 1., 1.5, 13.], [0.; 4], role("surface"));
        v.c.fill(
            [middle - 0.75, my + 68., 1.5, down - 68.],
            [0.; 4],
            role("surface"),
        );
        v.c.fill([mx, my + down, mw, 1.5], [0.; 4], role("surface"));
        v.c.border(body, round, 1.5, role("outline"));
        self.rest(
            v,
            rows,
            |r| SIDES.iter().any(|s| s.contains(&name(r))),
            [x, end.max(my + mh + 20.) + GAP, w],
        )
    }

    /// Day and night in the light they give. Drag across either to change it.
    fn night(&self, v: &mut View, rows: &[&Row], [x, y, w]: [f64; 3]) -> f64 {
        const HIGH: f64 = 96.;
        let lamps: Vec<_> = rows
            .iter()
            .filter(|r| name(r).starts_with("temperature_"))
            .collect();
        if lamps.is_empty() {
            return self.board(v, rows, [x, y, w]);
        }
        let each = (w - GAP) / 2.;
        for (i, row) in lamps.iter().enumerate() {
            let Control::Slider { min, max, step, .. } = row.control else {
                continue;
            };
            let left = x + i as f64 * (each + GAP);
            let rect = [left, y, each, HIGH];
            let now = self
                .store
                .get(&row.path)
                .as_ref()
                .and_then(number)
                .unwrap_or(min);
            let round = [v.settings.radius(10.); 4];
            let stops: Vec<_> = (0..=8)
                .map(|n| {
                    let part = f64::from(n) / 8.;
                    (part, light::white((min + (max - min) * part) as u16))
                })
                .collect();
            v.c.gradient(rect, round, false, &stops);
            // Night is the darker half.
            if name(row).ends_with("night") {
                v.c.fill(rect, round, 0x5a10_1030);
            }
            let ink = 0xff1b_1c24;
            let at = left + 2. + ((now - min) / (max - min)).clamp(0., 1.) * (each - 4.);
            v.c.fill(
                [(at - 2.).clamp(left, left + each - 4.), y, 4., HIGH],
                [2.; 4],
                ink,
            );
            let chip = [left + 10., y + 10., 172f64.min(each - 20.), 30.];
            v.c.fill(chip, [15.; 4], 0xe0ff_ffff);
            v.c.glyph(
                style::glyph(if name(row).ends_with("night") {
                    "moon"
                } else {
                    "sun"
                }),
                FONT_TITLE,
                chip[0] + 18.,
                chip[1] + 15.,
                ink,
            );
            v.text(
                &format!(
                    "{}  {} K",
                    if name(row).ends_with("night") {
                        "Night"
                    } else {
                        "Day"
                    },
                    now.round()
                ),
                (FONT_BODY, 700),
                chip[0] + 34.,
                chip[1] + 15.,
                chip[2] - 40.,
                ink,
            );
            self.tip(rect, row);
            if self.changed(row) {
                // The strip can be any colour below it.
                let sure = self.confirm.as_ref() == Some(&row.path.join("."));
                if !sure {
                    v.c.fill(
                        [left + each - 36., y + 10., 28., 28.],
                        [14.; 4],
                        v.settings.role("surface"),
                    );
                }
                self.undo(v, row, left + each - 8., y + 10., 28.);
            }
            let slide = super::Slide {
                path: row.path.clone(),
                high: None,
                item: None,
                left,
                wide: each,
                min,
                max,
                step,
                int: true,
                floor: f64::MIN,
            };
            v.hits.push(bar::hit(rect, act(Act::Slide(slide))));
        }
        self.rest(
            v,
            rows,
            |r| name(r).starts_with("temperature_"),
            [x, y + HIGH + GAP, w],
        )
    }

    /// The time and the date as they will read.
    fn clock(&self, v: &mut View, rows: &[&Row], [x, y, w]: [f64; 3]) -> f64 {
        const HIGH: f64 = 116.;
        let rect = [x, y, w, HIGH];
        self.backdrop(v, rect);
        v.c.fill(
            rect,
            [v.settings.radius(10.); 4],
            style::alpha(v.settings.role("surface"), 0.55),
        );
        let at = style::now();
        for (time, size, middle, role) in [
            (Time::Time, 40., 44., "on_surface"),
            (Time::Date, FONT_TITLE, 86., "primary"),
        ] {
            let Some(row) = rows.iter().find(|r| r.control == Control::Time(time)) else {
                continue;
            };
            let pattern = self
                .store
                .get(&row.path)
                .map(|t| text(&t))
                .unwrap_or_default();
            let shown = if time == Time::Date {
                style::date(&pattern, at)
            } else {
                style::time_at(&pattern.replace("\\n", "\n"), at)
            };
            let line =
                v.c.line(v.font(size, 700), shown.trim(), Some(w - 2. * PAD));
            v.c.write(
                &line,
                x + (w - line.w) / 2.,
                y + middle - line.h / 2.,
                v.settings.role(role),
            );
        }
        self.board(v, rows, [x, y + HIGH + GAP, w])
    }

    /// A card for each kind of result: what to type for it, and whether it also shows without that.
    fn providers(&self, v: &mut View, rows: &[&Row], [x, y, w]: [f64; 3]) -> f64 {
        const HIGH: f64 = 92.;
        let pairs: Vec<(&Row, &Row)> = rows
            .windows(2)
            .filter(|p| name(p[0]) == "prefix" && name(p[1]) == "global")
            .map(|p| (p[0], p[1]))
            .collect();
        let across = (((w + GAP) / (250. + GAP)) as usize).clamp(1, 3);
        let each = (w - (across - 1) as f64 * GAP) / across as f64;
        let start = self
            .store
            .key("shell.launcher.provider_prefix")
            .map(|t| text(&t))
            .unwrap_or_default();
        for (i, (prefix, global)) in pairs.iter().enumerate() {
            let rect @ [left, top, ..] = [
                x + (i % across) as f64 * (each + GAP),
                y + (i / across) as f64 * (HIGH + GAP),
                each,
                HIGH,
            ];
            v.slab(rect, false, v.over(rect));
            let glyph = match prefix.path.get(3).map(String::as_str) {
                Some("calculator") => "calculator",
                Some("emoji") => "mood-smile",
                Some("panels") => "layout-sidebar",
                Some("session") => "power",
                Some("wallpaper") => "photo",
                _ => "app-window",
            };
            v.c.glyph(
                style::glyph(glyph),
                FONT_TITLE,
                left + PAD + 8.,
                top + 19.,
                v.settings.role("primary"),
            );
            self.title(
                v,
                prefix,
                [left + PAD + 24., top + 11., each - 2. * PAD - 24.],
                1,
            );
            let low = top + HIGH - 11. - TALL;
            let line = v.c.line(v.font(FONT_BODY, 700), &start, None);
            v.c.write(
                &line,
                left + PAD,
                low + (TALL - line.h) / 2.,
                v.settings.role("on_surface_variant"),
            );
            let from = left + PAD + line.w + SPACE_XS;
            let field = [from, low, (each * 0.4).max(80.), TALL];
            self.control(v, prefix, field);
            self.tip(
                [
                    field[0] + field[2],
                    low,
                    left + each - field[0] - field[2],
                    TALL + 11.,
                ],
                global,
            );
            self.tip(rect, prefix);
            let label = [field[0] + field[2] + SPACE_SM, left + each - PAD - 48.];
            v.text(
                "Always",
                (FONT_CAPTION, 400),
                label[0],
                low + TALL / 2.,
                label[1] - label[0],
                v.settings.role("on_surface_variant"),
            );
            self.undo(
                v,
                global,
                left + each - 4.,
                top + 4. + if self.changed(prefix) { 26. } else { 0. },
                24.,
            );
            self.control(v, global, [left + PAD, low, each - 2. * PAD, TALL]);
        }
        let below = y + pairs.len().div_ceil(across) as f64 * (HIGH + GAP);
        self.rest(
            v,
            rows,
            |r| {
                pairs
                    .iter()
                    .any(|(a, b)| a.path == r.path || b.path == r.path)
            },
            [x, below, w],
        )
    }

    /// When something happens, run these.
    fn hooks(&self, v: &mut View, rows: &[&Row], [x, mut y, w]: [f64; 3]) -> f64 {
        let (c, settings, pointer) = (v.c, v.settings, v.pointer);
        for row in rows {
            let end = v.behind(
                |v| {
                    let stacked = w < 560.;
                    let part = if stacked {
                        w
                    } else {
                        (w * 0.34).clamp(204., 260.)
                    };
                    let middle = y + PAD + TALL / 2.;
                    v.c.glyph(
                        style::glyph("bolt"),
                        FONT_TITLE,
                        x + PAD + 8.,
                        middle,
                        v.settings.role("primary"),
                    );
                    self.title(
                        v,
                        row,
                        [
                            x + PAD + 26.,
                            middle - v.height(FONT_CAPTION) / 2.,
                            part - PAD - 30.,
                        ],
                        2,
                    );
                    let (left, top) = if stacked {
                        (PAD, y + PAD + TALL)
                    } else {
                        v.c.glyph(
                            style::glyph("arrow-right"),
                            FONT_TITLE,
                            x + part + 12.,
                            middle,
                            v.settings.role("on_surface_variant"),
                        );
                        (part + 34., y + PAD)
                    };
                    self.block(v, row, x + left, top, w - left - PAD)
                        .max(top + TALL)
                        + PAD
                },
                |end| {
                    let rect = [x, y, w, end - y];
                    let back = View {
                        c,
                        settings,
                        pointer,
                        hits: &mut vec![],
                    };
                    back.slab(rect, false, back.over(rect));
                },
            );
            self.tip([x, y, w, end - y], row);
            y = end + GAP;
        }
        y - GAP
    }
}

fn kind(name: &str) -> &'static str {
    match name {
        "volume" => "volume",
        "volume_output" => "device-speaker",
        "volume_input" => "microphone",
        "brightness" => "sun",
        "wifi" => "wifi",
        "bluetooth" => "bluetooth",
        "power_profile" => "gauge",
        "caffeine" => "coffee",
        "nightlight" => "moon",
        "dnd" => "bell-off",
        "lock_keys" => "lock-square",
        "keyboard_layout" => "language",
        "media" => "music",
        "privacy" => "eye",
        _ => "keyboard",
    }
}

#[test]
fn drawings_have_their_icons() {
    for name in [
        "volume",
        "volume_output",
        "volume_input",
        "brightness",
        "wifi",
        "bluetooth",
        "power_profile",
        "caffeine",
        "nightlight",
        "dnd",
        "lock_keys",
        "keyboard_layout",
        "media",
        "privacy",
        "keyboard_backlight",
    ]
    .map(kind)
    .into_iter()
    .chain([
        "info-circle",
        "calculator",
        "mood-smile",
        "layout-sidebar",
        "photo",
        "app-window",
        "bolt",
        "arrow-right",
    ]) {
        assert_ne!(style::glyph(name), style::glyph("no-such-glyph"), "{name}");
    }
}
