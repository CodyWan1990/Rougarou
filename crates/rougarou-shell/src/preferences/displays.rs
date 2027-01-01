//! The displays as they stand on the desk, to be dragged into place.
use super::super::{
    bar,
    draw::Rect,
    style::{self, *},
    view::{Variant, View},
};
use super::{
    Act, Grab, Page,
    catalog::{Output, tr},
    controls::{SMALL, act},
    store::{number, text as store_text, trimmed},
};

const HEIGHT: f64 = 300.;
const PAD: f64 = 28.;
/// How near an edge must come to stick, in pixels on screen.
const SNAP: f64 = 16.;

fn overlap(a: [i64; 4], b: [i64; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

/// Moves `area` so that its nearest edges meet another display's, if they are within `reach`.
pub fn snap(area: [i64; 4], others: &[[i64; 4]], reach: f64) -> [i64; 2] {
    let axis = |i: usize| {
        let (at, size) = (area[i], area[i + 2]);
        others
            .iter()
            .flat_map(|o| {
                let (from, to) = (o[i], o[i] + o[i + 2]);
                [from, to, from - size, to - size]
            })
            .min_by_key(|edge| (edge - at).abs())
            .filter(|edge| (edge - at).abs() as f64 <= reach)
            .unwrap_or(at)
    };
    [axis(0), axis(1)]
}

impl Page {
    /// The monitor the previews show: the one picked there, the one the session starts on, or the first.
    pub(super) fn previewed(&self) -> Option<&Output> {
        self.outputs
            .iter()
            .find(|o| self.preview.as_ref() == Some(&o.name))
            .or_else(|| {
                self.outputs.iter().find(|o| {
                    self.store
                        .on(&format!("rougarou.monitors.{}.focus_at_startup", o.name))
                })
            })
            .or(self.outputs.first())
    }

    /// Where a display is now, counting moves that are not applied.
    pub fn standing(&self, output: &Output) -> [i64; 4] {
        let [mut x, mut y, w, h] = output.area;
        if let Some((_, at)) = self.moved.iter().find(|(name, _)| *name == output.name) {
            [x, y] = *at;
        }
        [x, y, w, h]
    }

    pub fn arrangement(&self, v: &mut View, x: f64, y: f64, w: f64) -> f64 {
        let text =
            |key: &str| tr(&format!("settings.schema.rougarou.arrangement.{key}")).to_string();
        let settings = v.settings;
        const INSET: f64 = 14.;
        let (left, room) = (x + INSET, w - 2. * INSET);
        let areas: Vec<_> = self.outputs.iter().map(|o| self.standing(o)).collect();
        let clash = |i: usize| {
            areas
                .iter()
                .enumerate()
                .any(|(j, b)| i != j && overlap(areas[i], *b))
        };
        let any = (0..areas.len()).any(clash);
        let several = areas.len() > 1;
        let (head, foot) = (
            v.height(FONT_TITLE),
            if several {
                SMALL
            } else {
                v.height(FONT_CAPTION)
            },
        );
        let tall = 2. * INSET + head + SMALL + foot + HEIGHT + 3. * SPACE_SM;
        v.card([x, y, w, tall], 0.4);
        let chosen = self
            .chosen
            .as_ref()
            .and_then(|name| self.outputs.iter().position(|o| o.name == *name))
            .unwrap_or(0);
        v.text(
            &text("title"),
            (FONT_TITLE, 700),
            left,
            y + INSET + head / 2.,
            room / 2.,
            settings.role("on_surface"),
        );
        let canvas = [left, y + INSET + head + SPACE_SM, room, HEIGHT];
        let round = [settings.radius(9.); 4];
        v.c.fill(canvas, round, style::alpha(settings.role("surface"), 0.85));
        v.c.border(
            canvas,
            round,
            1.,
            style::alpha(settings.role("outline"), 0.35),
        );
        self.facts(
            v,
            &self.outputs[chosen],
            left,
            canvas[1] + HEIGHT + SPACE_SM,
            room,
        );
        let bottom = canvas[1] + HEIGHT + SMALL + 2. * SPACE_SM;
        let mut right = left + room;
        if several {
            let moved = !self.moved.is_empty();
            let placed = moved
                || self.outputs.iter().any(|o| {
                    self.store
                        .get(&[
                            "rougarou".into(),
                            "monitors".into(),
                            o.name.clone(),
                            "position".into(),
                        ])
                        .is_some()
                });
            let mut tools = vec![(
                "auto-arrange",
                "refresh",
                Variant::Ghost,
                placed.then_some(Act::Unplace),
            )];
            if moved {
                tools.push(("discard", "", Variant::Ghost, Some(Act::Place(None))));
            }
            tools.push((
                "apply",
                "check",
                Variant::Primary,
                (moved && !any).then_some(Act::Place(Some(()))),
            ));
            for (key, glyph, variant, run) in tools.into_iter().rev() {
                let wide = v.button_width(glyph, &text(key));
                right -= wide;
                v.tool(
                    [right, bottom, wide, SMALL],
                    glyph,
                    FONT_CAPTION,
                    &text(key),
                    variant,
                    run.map(act),
                );
                right -= SPACE_XS;
            }
        }
        let hint = v.c.block(
            v.font(FONT_CAPTION, 400),
            &text(if several { "hint" } else { "hint-single" }),
            right - left,
            2,
        );
        v.c.write(
            &hint,
            left,
            bottom + (foot - hint.h) / 2.,
            settings.role("on_surface_variant"),
        );
        // Everything fits, with some air to drag into.
        let edge = |i: usize, far: bool| {
            let all = areas.iter().map(|a| a[i] + if far { a[i + 2] } else { 0 });
            if far { all.max() } else { all.min() }.unwrap_or(0) as f64
        };
        let (wide, high) = (
            (edge(0, true) - edge(0, false)).max(640.),
            (edge(1, true) - edge(1, false)).max(640.),
        );
        let fit = ((room - 2. * PAD) / wide).min((HEIGHT - 2. * PAD) / high)
            * if areas.len() == 1 { 0.8 } else { 0.86 };
        let factor = self
            .drag
            .as_ref()
            .and_then(|d| d.grab.display.as_ref())
            .map_or(fit, |d| d.2);
        let centre = self
            .drag
            .as_ref()
            .and_then(|d| d.grab.display.as_ref())
            .map_or(
                (
                    (edge(0, true) + edge(0, false)) / 2.,
                    (edge(1, true) + edge(1, false)) / 2.,
                ),
                |d| d.3,
            );
        let mut tiles = vec![];
        for (i, (output, area)) in self.outputs.iter().zip(&areas).enumerate() {
            let px = |i: usize, length: f64| {
                canvas[i]
                    + (length / 2.
                        + (area[i] as f64 - if i == 0 { centre.0 } else { centre.1 }) * factor)
                        .round()
                    + 1.
            };
            let at = [
                px(0, room),
                px(1, HEIGHT),
                ((area[2] as f64 * factor).round() - 2.).max(36.),
                ((area[3] as f64 * factor).round() - 2.).max(28.),
            ];
            tiles.push((i, output, area, at));
        }
        v.c.clip(canvas, [0.; 4], || {
            for (i, output, area, at) in &tiles {
                let dragged = self
                    .drag
                    .as_ref()
                    .and_then(|d| d.grab.display.as_ref())
                    .is_some_and(|d| d.0 == output.name);
                let chosen = *i == chosen;
                let role = |name, alpha| style::alpha(settings.role(name), alpha);
                let (edge, wide) = match () {
                    _ if clash(*i) => (role("error", 1.), 3.),
                    _ if dragged || chosen => (role("primary", 1.), 2.5),
                    _ if v.over(*at) => (role("on_surface", 0.8), 1.5),
                    _ => (role("outline", 0.9), 1.),
                };
                // A monitor from the front, showing the wallpaper.
                v.c.shadow(
                    *at,
                    [9.; 4],
                    if dragged { 22. } else { 12. },
                    (0., if dragged { 9. } else { 4. }),
                    style::alpha(settings.role("shadow"), 0.55),
                );
                v.c.fill(*at, [9.; 4], 0xff10_1116);
                let screen = [at[0] + 6., at[1] + 6., at[2] - 12., at[3] - 12.];
                self.scenery(v, screen, 4.);
                v.c.fill(
                    screen,
                    [4.; 4],
                    if clash(*i) {
                        role("error", 0.5)
                    } else {
                        role("surface", if chosen || dragged { 0.1 } else { 0.4 })
                    },
                );
                v.c.border(*at, [9.; 4], wide, edge);
                let own = |key: &str| {
                    self.store.get(&[
                        "rougarou".into(),
                        "monitors".into(),
                        output.name.clone(),
                        key.into(),
                    ])
                };
                let ([mw, mh], hz) = output.now.unwrap_or(([area[2], area[3]], 0.));
                let mut mode = format!("{mw} × {mh}");
                if hz > 0. {
                    mode += &format!(" · {} Hz", trimmed(hz.round()));
                }
                let mut lines = vec![((FONT_TITLE, 700), output.title().to_string(), "on_surface")];
                if at[3] >= 76. && !output.model.is_empty() {
                    lines.push(((FONT_CAPTION, 700), output.name.clone(), "primary"));
                }
                if at[3] >= 96. {
                    lines.push(((FONT_CAPTION, 400), mode, "on_surface_variant"));
                }
                let lines: Vec<_> = lines
                    .into_iter()
                    .map(|((size, weight), text, ink)| {
                        (
                            v.c.line(v.font(size, weight), &text, Some(at[2] - 2. * SPACE_LG)),
                            ink,
                        )
                    })
                    .collect();
                let high =
                    lines.iter().map(|(l, _)| l.h).sum::<f64>() + 2. * (lines.len() - 1) as f64;
                let across = lines.iter().map(|(l, _)| l.w).fold(0., f64::max) + 2. * SPACE_MD;
                let mut top = at[1] + (at[3] - high) / 2.;
                // Words stay readable on any wallpaper.
                v.c.fill(
                    [
                        at[0] + (at[2] - across) / 2.,
                        top - SPACE_XS,
                        across,
                        high + 2. * SPACE_XS,
                    ],
                    [settings.radius(8.); 4],
                    role("surface", 0.94),
                );
                for (line, ink) in lines {
                    v.c.write(
                        &line,
                        at[0] + (at[2] - line.w) / 2.,
                        top,
                        settings.role(ink),
                    );
                    top += line.h + 2.;
                }
                if own("focus_at_startup")
                    .and_then(|f| f.as_bool())
                    .unwrap_or(false)
                {
                    v.c.glyph(
                        style::glyph("star"),
                        14.,
                        at[0] + 18.,
                        at[1] + 18.,
                        role("primary", 1.),
                    );
                }
            }
        });
        for (_, output, _, at) in tiles.iter().rev() {
            let to = [at[0].max(canvas[0]), at[1].max(canvas[1])];
            let end = [
                (at[0] + at[2]).min(canvas[0] + room),
                (at[1] + at[3]).min(canvas[1] + HEIGHT),
            ];
            let rect: Rect = [to[0], to[1], end[0] - to[0], end[1] - to[1]];
            let area = self.standing(output);
            if rect[2] > 0. && rect[3] > 0. {
                v.hits.push(bar::hit(
                    rect,
                    act(Act::Grab(Grab {
                        display: Some((output.name.clone(), [area[0], area[1]], factor, centre)),
                        ..Grab::default()
                    })),
                ));
            }
        }
        y + tall
    }

    /// What there is to know about a display, in a row of labels.
    fn facts(&self, v: &mut View, output: &Output, x: f64, y: f64, w: f64) {
        let settings = v.settings;
        let own = |key: &str| {
            self.store.get(&[
                "rougarou".into(),
                "monitors".into(),
                output.name.clone(),
                key.into(),
            ])
        };
        let [px, py, ..] = self.standing(output);
        let mut all = vec![
            (
                "device-desktop",
                [output.maker.as_str(), output.title()]
                    .join(" ")
                    .trim()
                    .to_string(),
            ),
            ("plug", output.name.clone()),
        ];
        if output.inches >= 1. {
            all.push(("ruler-2", format!("{}″", output.inches.round())));
        }
        if let Some(([w, h], hz)) = output.now {
            all.extend([
                ("aspect-ratio", format!("{w} × {h}")),
                ("refresh", format!("{} Hz", trimmed(hz.round()))),
            ]);
        }
        if let Some(scale) = own("scale").as_ref().and_then(number) {
            all.push((
                "zoom-in",
                format!("{}×", trimmed((scale * 100.).round() / 100.)),
            ));
        }
        if let Some(turn) = own("transform")
            .as_ref()
            .map(store_text)
            .filter(|t| t != "normal")
        {
            all.push(("rotate", turn));
        }
        all.push(("map-pin", format!("{px}, {py}")));
        let mut left = x;
        for (i, (glyph, words)) in all.into_iter().enumerate() {
            let line = v.c.line(
                v.font(FONT_CAPTION, if i == 0 { 700 } else { 400 }),
                &words,
                None,
            );
            let wide = line.w + FONT_BODY + SPACE_XS + 2. * SPACE_SM;
            if left + wide > x + w {
                break;
            }
            let accent = settings.role("primary");
            v.c.fill(
                [left, y, wide, SMALL],
                [settings.radius(SMALL / 2.); 4],
                style::alpha(
                    if i == 0 {
                        accent
                    } else {
                        settings.role("surface")
                    },
                    if i == 0 { 0.2 } else { 0.6 },
                ),
            );
            v.c.glyph(
                style::glyph(glyph),
                FONT_BODY,
                left + SPACE_SM + FONT_BODY / 2.,
                y + SMALL / 2.,
                accent,
            );
            v.c.write(
                &line,
                left + SPACE_SM + FONT_BODY + SPACE_XS,
                y + (SMALL - line.h) / 2.,
                settings.role("on_surface"),
            );
            left += wide + SPACE_XS;
        }
    }

    /// Follows the pointer with a display.
    pub fn slide_display(&mut self, (dx, dy): (f64, f64), grab: &Grab) {
        let Some((name, at, factor, _)) = &grab.display else {
            return;
        };
        let Some(output) = self.outputs.iter().find(|o| o.name == *name) else {
            return;
        };
        let area = [
            at[0] + (dx / factor).round() as i64,
            at[1] + (dy / factor).round() as i64,
            output.area[2],
            output.area[3],
        ];
        let others: Vec<_> = self
            .outputs
            .iter()
            .filter(|o| o.name != *name)
            .map(|o| self.standing(o))
            .collect();
        let to = snap(area, &others, SNAP / factor);
        self.moved.retain(|(n, _)| n != name);
        self.moved.push((name.clone(), to));
        self.chosen = Some(name.clone());
    }

    pub fn places(&self) -> Vec<super::Change> {
        self.outputs
            .iter()
            .map(|o| {
                let [x, y, ..] = self.standing(o);
                (
                    vec![
                        "rougarou".into(),
                        "monitors".into(),
                        o.name.clone(),
                        "position".into(),
                    ],
                    Some(format!("{x}, {y}").into()),
                )
            })
            .collect()
    }
}

/// The key of a display's group of settings.
pub fn group(name: &str) -> String {
    format!("rougarou-displays|rougarou-output:{name}")
}

#[test]
fn displays_stick_to_each_other_and_may_not_overlap() {
    let first = [0, 0, 1920, 1080];
    assert_eq!(snap([1900, 30, 1280, 720], &[first], 60.), [1920, 0]);
    assert_eq!(snap([-1300, 370, 1280, 720], &[first], 60.), [-1280, 360]);
    assert_eq!(snap([2100, 200, 1280, 720], &[first], 60.), [2100, 200]);
    assert!(overlap(first, [1900, 0, 100, 100]) && !overlap(first, [1920, 0, 100, 100]));
}
