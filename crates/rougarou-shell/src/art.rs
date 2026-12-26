//! Small pictures of what a widget is about: on the bar, at the top of its panel and in its settings.
use super::{
    draw::{Canvas, Rect, Shape, Tool},
    style::{self, alpha, mix},
};
use std::f64::consts::{PI, TAU};

pub fn disc(c: &Canvas, x: f64, y: f64, r: f64, color: u32) {
    c.fill([x - r, y - r, 2. * r, 2. * r], [r; 4], color);
}

/// A line with a pen, for the pictures that are large enough for one.
pub fn line(c: &Canvas, color: u32, points: &[(f64, f64)]) {
    c.ink(&[Shape {
        tool: Tool::Pen,
        color,
        points: points.to_vec(),
    }]);
}

/// A straight stroke of any width, from one point to another.
fn stroke(c: &Canvas, (x, y): (f64, f64), (tx, ty): (f64, f64), width: f64, color: u32) {
    let long = (tx - x).hypot(ty - y);
    c.turned(x, y, (ty - y).atan2(tx - x), || {
        c.fill(
            [x - width / 2., y - width / 2., long + width, width],
            [width / 2.; 4],
            color,
        )
    });
}

/// A battery filled as far as it is charged, in cells once it is large.
pub fn battery(c: &Canvas, [x, y, w, h]: Rect, level: f64, fill: u32, ink: u32, back: u32) {
    let level = level.clamp(0., 1.);
    let edge = (h * 0.09).clamp(1.2, 3.);
    let (nub, r) = ((h * 0.12).max(1.5), h * 0.24);
    let body = [x, y, w - nub - edge * 0.5, h];
    c.fill(
        [x + w - nub, y + h * 0.3, nub, h * 0.4],
        [0., nub, nub, 0.],
        ink,
    );
    c.fill(body, [r; 4], back);
    c.border(body, [r; 4], edge, ink);
    let gap = edge * 1.8;
    let inside = [x + gap, y + gap, body[2] - 2. * gap, h - 2. * gap];
    let r = (r - gap).max(1.);
    if h < 40. {
        // A last bit stays in sight.
        let long = (inside[2] * level).max(if level > 0. { 1.5 } else { 0. });
        return c.fill(
            [inside[0], inside[1], long, inside[3]],
            [r.min(long / 2.); 4],
            fill,
        );
    }
    const CELLS: usize = 5;
    let space = h * 0.05;
    let each = (inside[2] - space * (CELLS - 1) as f64) / CELLS as f64;
    for i in 0..CELLS {
        let at = [
            inside[0] + i as f64 * (each + space),
            inside[1],
            each,
            inside[3],
        ];
        let part = (level * CELLS as f64 - i as f64).clamp(0., 1.);
        c.fill(at, [r; 4], alpha(ink, 0.1));
        c.clip([at[0], at[1], each * part, at[3]], [0.; 4], || {
            c.fill(at, [r; 4], fill)
        });
    }
}

/// Bars that rise to the right, lit as far as `level` goes.
pub fn bars(c: &Canvas, [x, y, w, h]: Rect, count: usize, level: f64, color: u32) {
    let each = w / (count as f64 * 1.6 - 0.6);
    for i in 0..count {
        let tall = h * (0.3 + 0.7 * (i + 1) as f64 / count as f64);
        let part = (level * count as f64 - i as f64).clamp(0., 1.);
        c.fill(
            [x + i as f64 * each * 1.6, y + h - tall, each, tall],
            [each / 2.; 4],
            alpha(color, 0.25 + 0.75 * part),
        );
    }
}

/// A sun with as many rays lit as the light is strong.
pub fn sun(c: &Canvas, x: f64, y: f64, r: f64, level: f64, color: u32) {
    const RAYS: usize = 8;
    disc(c, x, y, r * (0.34 + 0.12 * level.clamp(0., 1.)), color);
    for i in 0..RAYS {
        let turn = i as f64 / RAYS as f64 * TAU - PI / 2.;
        let at = |far: f64| (x + r * far * turn.cos(), y + r * far * turn.sin());
        let part = (level * RAYS as f64 - i as f64).clamp(0., 1.);
        let width = (r * 0.13).max(1.2);
        stroke(
            c,
            at(0.7),
            at(0.92),
            width,
            alpha(color, 0.25 + 0.75 * part),
        );
    }
}

/// A dial from the left over the top to the right, with a needle at `part`.
pub fn dial(c: &Canvas, x: f64, y: f64, r: f64, part: f64, zones: &[u32], ink: u32) {
    let width = r * 0.22;
    c.clip([x - r, y - r, 2. * r, r + width * 0.1], [0.; 4], || {
        c.turned(x, y, -PI / 2., || {
            // The later ones lie below the ones before them.
            for (i, color) in zones.iter().enumerate().rev() {
                let end = (i + 1) as f64 / zones.len() as f64 / 2.;
                c.ring(x, y, r, width, end, *color);
            }
        })
    });
    let turn = PI * (1. + part.clamp(0.06, 0.94));
    let tip = (x + r * 0.62 * turn.cos(), y + r * 0.62 * turn.sin());
    let y = y - r * 0.05;
    stroke(c, (x, y), tip, (r * 0.09).max(1.3), ink);
    disc(c, x, y, (r * 0.13).max(1.6), ink);
}

/// The windows of a tiling layout, the first one in `lit`.
pub fn tiles(c: &Canvas, [x, y, w, h]: Rect, layout: &str, lit: u32, rest: u32) {
    let parts: &[[f64; 4]] = match layout {
        "scrolling" => &[
            [0., 0., 0.42, 1.],
            [0.42, 0., 0.42, 1.],
            [0.84, 0., 0.16, 1.],
        ],
        "dwindle" => &[
            [0., 0., 0.5, 1.],
            [0.5, 0., 0.5, 0.5],
            [0.5, 0.5, 0.25, 0.5],
            [0.75, 0.5, 0.25, 0.5],
        ],
        "master_stack" => &[
            [0., 0., 0.6, 1.],
            [0.6, 0., 0.4, 0.333],
            [0.6, 0.333, 0.4, 0.333],
            [0.6, 0.666, 0.4, 0.334],
        ],
        "floating" => &[[0.3, 0.32, 0.7, 0.68], [0., 0., 0.62, 0.62]],
        _ => &[[0., 0., 1., 1.]],
    };
    let gap = (h * 0.08).max(1.);
    for (i, [px, py, pw, ph]) in parts.iter().enumerate() {
        // Of floating windows the front one is drawn last.
        let first = if layout == "floating" { i == 1 } else { i == 0 };
        c.fill(
            [
                x + px * (w + gap),
                y + py * (h + gap),
                pw * (w + gap) - gap,
                ph * (h + gap) - gap,
            ],
            [h * 0.1; 4],
            if first { lit } else { rest },
        );
    }
}

/// The face of a clock at `hour` with fractions.
pub fn clock(c: &Canvas, x: f64, y: f64, r: f64, hour: f64, ink: u32, accent: u32) {
    c.ring(x, y, r, (r * 0.13).max(1.2), 1., ink);
    if r > 24. {
        for i in 0..12 {
            let turn = f64::from(i) / 12. * TAU;
            let dot = if i % 3 == 0 { 0.045 } else { 0.022 };
            disc(
                c,
                x + r * 0.8 * turn.sin(),
                y + r * 0.8 * turn.cos(),
                r * dot,
                ink,
            );
        }
    }
    let width = (r * 0.13).max(1.2);
    for (turn, far, color) in [(hour / 12., 0.42, ink), (hour.fract(), 0.64, accent)] {
        let turn = turn * TAU;
        let tip = (x + r * far * turn.sin(), y - r * far * turn.cos());
        stroke(c, (x, y), tip, width, color);
    }
}

/// A leaf of a wall calendar without what is written on it. Returns the middle of the paper.
pub fn leaf(c: &Canvas, [x, y, w, h]: Rect, paper: u32, head: u32, ring: u32) -> (f64, f64) {
    let (r, band) = (w * 0.16, h * 0.26);
    c.fill([x, y, w, h], [r; 4], paper);
    c.fill([x, y, w, band], [r, r, 0., 0.], head);
    let pin = (w * 0.09).max(1.);
    for part in [0.28, 0.72] {
        let at = [x + w * part - pin / 2., y - h * 0.08, pin, band * 0.75];
        c.fill(at, [pin / 2.; 4], ring);
    }
    (x + w / 2., y + (h + band) / 2.)
}

/// A record, with `cover` drawing the label in the middle, `angle` turned.
pub fn vinyl(c: &Canvas, x: f64, y: f64, r: f64, label: f64, angle: f64, cover: impl FnOnce(Rect)) {
    disc(c, x, y, r, 0xff12_1215);
    c.ring(x, y, r, (r * 0.03).max(0.6), 1., 0x40ff_ffff);
    let grooves = ((r - label) / 5.).floor().clamp(1., 9.) as i32;
    for i in 1..=grooves {
        let at = label + (r - label) * f64::from(i) / f64::from(grooves + 1);
        c.ring(x, y, at, (r * 0.012).max(0.6), 1., 0x2eff_ffff);
    }
    // Where the light falls on it, which shows it turning.
    if r > 24. {
        for half in [0., PI] {
            c.turned(x, y, angle + half, || {
                c.ring(x, y, r - 1.5, r - label - 3., 0.07, 0x14ff_ffff)
            });
        }
    }
    let at = [x - label, y - label, 2. * label, 2. * label];
    c.clip(at, [label; 4], || c.turned(x, y, angle, || cover(at)));
}

/// A loudspeaker 96 wide and 140 high before `scale`, its cone and waves as strong as `level`.
pub fn speaker(
    c: &Canvas,
    x: f64,
    y: f64,
    scale: f64,
    level: f64,
    [case, edge, cone, accent]: [u32; 4],
) {
    c.scaled(x, y, scale, || {
        let body = [x - 48., y - 70., 96., 140.];
        c.fill(body, [14.; 4], case);
        c.border(body, [14.; 4], 1.5, edge);
        for (down, r) in [(-38., 17.), (24., 36.)] {
            disc(c, x, y + down, r, cone);
            c.ring(x, y + down, r, 3., 1., accent);
            disc(
                c,
                x,
                y + down,
                r * (0.3 + 0.16 * level.clamp(0., 1.)),
                accent,
            );
        }
        for i in 0..3 {
            let part = (level * 3. - f64::from(i)).clamp(0., 1.);
            if part == 0. {
                continue;
            }
            let r = 58. + 18. * f64::from(i);
            let wave: Vec<_> = (-6..=6)
                .map(|n| {
                    let turn = f64::from(n) * 0.09;
                    (x + r * turn.cos() + 6., y + r * turn.sin())
                })
                .collect();
            line(c, alpha(accent, part * (0.8 - 0.2 * f64::from(i))), &wave);
        }
    });
}

/// A microphone about as large as the loudspeaker, lit from below as far as `level`.
pub fn microphone(
    c: &Canvas,
    x: f64,
    y: f64,
    scale: f64,
    level: f64,
    [case, edge, ink, accent]: [u32; 4],
) {
    c.scaled(x, y, scale, || {
        c.fill([x - 24., y - 62., 48., 84.], [24.; 4], case);
        c.border([x - 24., y - 62., 48., 84.], [24.; 4], 1.5, edge);
        for i in 0..5 {
            let at = [x - 14., y + 2. - 11. * f64::from(i), 28., 4.];
            let part = (level * 5. - f64::from(i)).clamp(0., 1.);
            c.fill(at, [2.; 4], mix(edge, accent, part));
        }
        let cup: Vec<_> = (0..=16)
            .map(|i| {
                let turn = PI * f64::from(i) / 16.;
                (x + 38. * turn.cos(), y - 4. + 38. * turn.sin())
            })
            .collect();
        line(c, ink, &cup);
        line(c, ink, &[(x, y + 34.), (x, y + 58.)]);
        line(c, ink, &[(x - 24., y + 58.), (x + 24., y + 58.)]);
    });
}

/// Rings around a point, as wide as the place they are in.
pub fn radar(
    c: &Canvas,
    rect: Rect,
    round: f64,
    (x, y): (f64, f64),
    step: f64,
    back: u32,
    ink: u32,
) {
    c.clip(rect, [round; 4], || {
        let count = (rect[2] / 2. / step).ceil() as i32;
        for i in (1..=count).rev() {
            let r = step * f64::from(i);
            disc(c, x, y, r, alpha(back, 0.14));
            c.ring(
                x,
                y,
                r,
                1.5,
                1.,
                alpha(ink, 0.45 * (1. - 0.6 * f64::from(i) / f64::from(count))),
            );
        }
    });
}

/// A round picture of something that takes part: a device, a computer, the internet.
pub fn node(c: &Canvas, (x, y): (f64, f64), r: f64, glyph: &str, fill: u32, ink: u32, edge: u32) {
    disc(c, x, y, r, fill);
    c.ring(x, y, r, 2., 1., edge);
    c.glyph(style::glyph(glyph), r * 1.05, x, y, ink);
}

/// Dashes between two points at the same height.
pub fn dashes(c: &Canvas, from: f64, to: f64, y: f64, color: u32) {
    let mut at = from;
    while at < to {
        c.fill([at, y - 1.5, 8_f64.min(to - at), 3.], [1.5; 4], color);
        at += 14.;
    }
}

/// The colour the sky's part of a weather glyph has, by WMO's code.
pub fn weather(code: i64, day: bool) -> u32 {
    match code {
        0..=2 if day => 0xffff_c24d,
        0..=2 => 0xffc6_cdf7,
        51..=67 | 80..=82 => 0xff5d_b0f2,
        71..=77 | 85 | 86 => 0xffcf_ecff,
        95..=99 => 0xffff_d84a,
        _ => 0xffa9_b8cc,
    }
}

/// The waves of a wireless network, lit as far as `level` goes.
pub fn signal(c: &Canvas, [x, y, w, h]: Rect, level: f64, color: u32) {
    let (cx, cy, r) = (x + w / 2., y + h * 0.84, h * 0.8);
    disc(c, cx, cy - r * 0.04, r * 0.12, color);
    c.turned(cx, cy, -PI / 4., || {
        for i in 1..=3 {
            let part = (level * 3. - f64::from(i - 1)).clamp(0., 1.);
            let color = alpha(color, 0.25 + 0.75 * part);
            c.ring(
                cx,
                cy,
                r * (0.1 + 0.3 * f64::from(i)),
                r * 0.15,
                0.25,
                color,
            );
        }
    });
}

/// A key of a keyboard. Returns where the letters on it go.
pub fn key(c: &Canvas, [x, y, w, h]: Rect, top: u32, side: u32, edge: u32) -> Rect {
    let (r, deep) = (h * 0.24, (h * 0.12).max(1.5));
    c.fill([x, y, w, h], [r; 4], side);
    let face = [x, y, w, h - deep];
    c.fill(face, [r; 4], top);
    c.border(face, [r; 4], 1., edge);
    face
}

/// The sky as the weather has it, by WMO's code. White can be read on its right half.
pub fn sky(c: &Canvas, rect @ [x, y, w, h]: Rect, round: f64, code: i64, day: bool) {
    let wet = matches!(code, 51..=67 | 80..=82 | 95..=99);
    let snow = matches!(code, 71..=77 | 85 | 86);
    let grey = wet || snow || matches!(code, 3 | 45 | 48);
    let [top, bottom] = match (grey, day) {
        (false, true) => [0xff2b_78c2, 0xff7f_bde8],
        (true, true) => [0xff4a_6079, 0xff8b_9db0],
        (false, false) => [0xff0d_1130, 0xff3a_3468],
        (true, false) => [0xff13_1826, 0xff34_3d52],
    };
    c.gradient(rect, [round; 4], true, &[(0., top), (1., bottom)]);
    let k = h / 140.;
    let (cx, cy) = (x + w * 0.2, y + h * 0.42);
    c.clip(rect, [round; 4], || {
        if !day && !grey {
            for i in 0..28 {
                let part = |k: f64| (f64::from(i) * k).fract();
                disc(
                    c,
                    x + w * part(0.7549),
                    y + h * 0.8 * part(0.5698),
                    0.8 + part(0.71),
                    0xb0ff_ffff,
                );
            }
        }
        if !grey && day {
            for (r, color) in [(54., 0x30ff_f0a0), (41., 0x60ff_e680), (31., 0xffff_d14a)] {
                disc(c, cx, cy, r * k, color);
            }
        } else if !grey {
            disc(c, cx, cy, 31. * k, 0xffe9_ecf7);
            for (dx, dy, r) in [(-9., -7., 6.), (11., 5., 8.), (-4., 13., 4.)] {
                disc(c, cx + dx * k, cy + dy * k, r * k, 0x3060_70a0);
            }
        }
        let cloud = |x: f64, y: f64, k: f64, color: u32| {
            c.fill(
                [x - 50. * k, y + 4. * k, 118. * k, 38. * k],
                [19. * k; 4],
                color,
            );
            disc(c, x - 14. * k, y + 6. * k, 26. * k, color);
            disc(c, x + 24. * k, y + 2. * k, 32. * k, color);
        };
        let white = match (grey, day) {
            (true, false) => 0xff7c_879c,
            (true, true) => 0xffdc_e4ec,
            _ => 0xfff4_f8fc,
        };
        if code >= 1 {
            cloud(x + w * 0.86, y + h * 0.16, 0.45 * k, alpha(white, 0.5));
        }
        if code >= 2 {
            cloud(cx + 14. * k, cy + 14. * k, 0.9 * k, white);
        }
        if grey && code != 3 {
            for i in 0..9 {
                let (px, py) = (
                    cx + (f64::from(i) * 13. - 40.) * k,
                    cy + (60. + 13. * (f64::from(i) * 0.618).fract()) * k,
                );
                match () {
                    _ if snow => disc(c, px, py, 2.6 * k, 0xffff_ffff),
                    _ if wet => stroke(
                        c,
                        (px, py),
                        (px - 4. * k, py + 12. * k),
                        2.2 * k,
                        0xff9c_d4ff,
                    ),
                    _ if i < 3 => {
                        let at = [
                            cx - 60. * k,
                            cy + (58. + 9. * f64::from(i)) * k,
                            130. * k,
                            3.5 * k,
                        ];
                        c.fill(at, [2.; 4], alpha(white, 0.7))
                    }
                    _ => (),
                }
            }
        }
        if code >= 95 {
            c.glyph(
                style::glyph("bolt"),
                40. * k,
                cx + 14. * k,
                cy + 58. * k,
                0xffff_d84a,
            );
        }
    });
    let shade = 0xff08_1426;
    c.gradient(
        rect,
        [round; 4],
        false,
        &[
            (0.25, alpha(shade, 0.)),
            (0.6, alpha(shade, 0.5)),
            (1., alpha(shade, 0.55)),
        ],
    );
}

/// A monitor whose picture is as bright as `level`.
pub fn screen(c: &Canvas, [x, y, w, h]: Rect, level: Option<f64>, case: u32, stand: u32) {
    let foot = h * 0.16;
    c.fill([x + w * 0.44, y + h - foot, w * 0.12, foot], [0.; 4], stand);
    c.fill([x + w * 0.28, y + h - 4., w * 0.44, 4.], [2.; 4], stand);
    let body = [x, y, w, h - foot];
    c.fill(body, [6.; 4], case);
    c.border(body, [6.; 4], 2., stand);
    let glass = [x + 5., y + 5., w - 10., h - foot - 10.];
    let light = level.map_or(0., |n| 0.18 + 0.82 * n.clamp(0., 1.));
    let lit = |color| mix(0xff0a_0c12, color, light);
    c.gradient(
        glass,
        [3.; 4],
        true,
        &[
            (0., lit(0xff3f_8fd6)),
            (0.7, lit(0xffff_d9a0)),
            (0.71, lit(0xff3e_7a56)),
            (1., lit(0xff24_4d39)),
        ],
    );
    let r = glass[3] * 0.17;
    disc(
        c,
        glass[0] + glass[2] * 0.7,
        glass[1] + glass[3] * 0.38,
        r,
        lit(0xffff_f3c4),
    );
}

/// How loud each part of the sound is: `mirrored` has the low notes in the middle, `centered` lets the
/// bars grow both ways. On a bar at the `side` they lie down.
pub fn wave(
    c: &Canvas,
    [x, y, w, h]: Rect,
    levels: &[f64],
    count: usize,
    [mirrored, reversed, centered]: [bool; 3],
    (from, to): (u32, u32),
    side: bool,
) {
    let (long, high) = if side { (h, w) } else { (w, h) };
    // Bars thinner than a pixel and a half would run together.
    let count = count.clamp(2, 128).min((long / 1.5) as usize).max(2);
    let each = long / count as f64;
    let thick = (each * 0.66).max(1.);
    for i in 0..count {
        let part = i as f64 / (count - 1) as f64;
        let mut t = if mirrored {
            (part - 0.5).abs() * 2.
        } else {
            part
        };
        if reversed {
            t = 1. - t;
        }
        let at = t * (levels.len() - 1) as f64;
        let (low, up) = (levels[at as usize], levels[at.ceil() as usize]);
        let tall = (high * (low + (up - low) * at.fract())).clamp(thick.min(2.), high);
        let start = i as f64 * each + (each - thick) / 2.;
        let rest = (high - tall) * if centered { 0.5 } else { 1. };
        let bar = if side {
            [x + high - rest - tall, y + start, tall, thick]
        } else {
            [x + start, y + rest, thick, tall]
        };
        c.fill(bar, [thick.min(tall) / 2.; 4], mix(from, to, part));
    }
}

/// A USB stick filled as far as it is full, or only its shape while nothing is known about it.
pub fn stick(c: &Canvas, [x, y, w, h]: Rect, full: Option<f64>, fill: u32, ink: u32) {
    let (plug, edge) = (w * 0.24, (h * 0.1).max(1.2));
    let body = [x, y, w - plug, h];
    c.border(
        [x + w - plug - edge, y + h * 0.2, plug + edge, h * 0.6],
        [0., 1.5, 1.5, 0.],
        edge,
        ink,
    );
    c.border(body, [h * 0.28, h * 0.12, h * 0.12, h * 0.28], edge, ink);
    if let Some(full) = full {
        let gap = edge * 1.7;
        let long = ((body[2] - 2. * gap) * full.clamp(0., 1.)).max(1.5);
        c.fill([x + gap, y + gap, long, h - 2. * gap], [1.; 4], fill);
    }
}

/// Sheets on a pile, as many as there are up to three, with a clip that holds them.
pub fn sheets(c: &Canvas, [x, y, w, h]: Rect, count: usize, ink: u32, paper: u32, clip: u32) {
    let (sw, sh) = (w * 0.76, h * 0.8);
    for back in (0..count.clamp(1, 3)).rev() {
        let step = back as f64 * w * 0.12;
        let at = [x + step, y + h - sh - back as f64 * h * 0.09, sw, sh];
        if count == 0 {
            c.border(at, [w * 0.12; 4], 1.3, ink);
            continue;
        }
        let shade = [1., 0.5, 0.28][back];
        c.fill(at, [w * 0.12; 4], alpha(ink, shade));
        if back == 0 {
            for (i, part) in [0.6, 0.42, 0.54].into_iter().enumerate() {
                let line = [
                    x + sw * 0.18,
                    at[1] + sh * (0.36 + 0.19 * i as f64),
                    sw * part,
                    (h * 0.07).max(1.),
                ];
                c.fill(line, [0.; 4], paper);
            }
        }
    }
    let top = y + h - sh;
    c.fill(
        [x + sw * 0.26, top - h * 0.06, sw * 0.48, h * 0.16],
        [h * 0.05; 4],
        clip,
    );
}

/// Hills under an evening sky, where a picture is not there yet.
pub fn hills(c: &Canvas, rect @ [x, y, w, h]: Rect, round: f64) {
    c.clip(rect, [round; 4], || {
        c.gradient(rect, [0.; 4], true, &[(0., 0xff3f_6fb0), (1., 0xffff_c89a)]);
        disc(c, x + w * 0.7, y + h * 0.42, h * 0.16, 0xffff_f3c4);
        disc(c, x + w * 0.24, y + h * 1.25, h * 0.75, 0xff2f_6650);
        disc(c, x + w * 0.8, y + h * 1.4, h * 0.8, 0xff24_4d39);
    });
}

/// How the day ends with one of the actions of the session menu. White can be read at its foot.
pub fn ending(c: &Canvas, rect @ [x, y, w, h]: Rect, round: f64, action: &str) {
    let [top, bottom] = match action {
        "lock" => [0xff1d_3b5c, 0xff3f_6d8e],
        "logout" => [0xff2c_2338, 0xff4a_3550],
        "suspend" | "lock_and_suspend" => [0xff0d_1130, 0xff3a_3468],
        "reboot" => [0xff3a_4f8a, 0xffe8_9a6c],
        "shutdown" => [0xff0b_0c10, 0xff1a_1b22],
        _ => [0xff10_1a16, 0xff1c_3328],
    };
    let (cx, k) = (x + w / 2., h / 112.);
    let at = |dx: f64, dy: f64| (cx + dx * k, y + dy * k);
    c.clip(rect, [round; 4], || {
        c.gradient(rect, [0.; 4], true, &[(0., top), (1., bottom)]);
        match action {
            "suspend" | "lock_and_suspend" => {
                for i in 0..22 {
                    let part = |k: f64| (f64::from(i) * k).fract();
                    let r = 0.7 + 0.9 * part(0.71);
                    disc(
                        c,
                        x + w * part(0.7549),
                        y + h * 0.75 * part(0.5698),
                        r,
                        0xb0ff_ffff,
                    );
                }
            }
            // The sun of the next day.
            "reboot" => {
                let (sx, sy) = at(0., 78.);
                for (r, color) in [(58., 0x28ff_e0a0), (44., 0x40ff_d890), (31., 0xffff_d14a)] {
                    disc(c, sx, sy, r * k, color);
                }
                c.fill([x, sy, w, h], [0.; 4], 0xff4b_3346);
            }
            // The light behind the door falls on the floor.
            "logout" => {
                let (dx, dy) = at(-19., 16.);
                let floor = y + 72. * k;
                c.fill([x, floor, w, h], [0.; 4], 0xff20_1a28);
                for i in 0..12 {
                    let i = f64::from(i);
                    let row = [
                        dx - i * 2.4 * k,
                        floor + i * 3.4 * k,
                        (38. + i * 4.8) * k,
                        3.6 * k,
                    ];
                    c.fill(row, [0.; 4], alpha(0xffff_d79a, 0.5 - 0.04 * i));
                }
                c.fill([dx, dy, 38. * k, 56. * k], [3., 3., 0., 0.], 0xffff_d79a);
                c.fill([dx, dy, 13. * k, 56. * k], [3., 0., 0., 0.], 0xff6b_4a3c);
                let (nx, ny) = at(-9.5, 46.);
                disc(c, nx, ny, 1.6 * k, 0xffff_d79a);
            }
            // An old screen going out.
            "shutdown" => {
                let (lx, ly) = at(0., 42.);
                for (wide, high, color) in [
                    (0.9, 26., 0x10a8_d0ff),
                    (0.8, 14., 0x26a8_d0ff),
                    (0.66, 5., 0x70c8_e4ff),
                    (0.56, 2., 0xffff_ffff),
                ] {
                    let (long, high) = (w * wide, high * k);
                    let line = [lx - long / 2., ly - high / 2., long, high];
                    c.fill(line, [high / 2.; 4], color);
                }
            }
            _ => (),
        }
        let (gx, gy) = at(0., 42.);
        match action {
            "lock" | "lock_and_suspend" => {
                let (r, wide) = (13. * k, 40. * k);
                c.ring(gx, gy - 9. * k, r, 5. * k, 1., 0xffd5_dde8);
                let body = [gx - wide / 2., gy - 7. * k, wide, 31. * k];
                c.fill(body, [5. * k; 4], 0xffff_c24d);
                disc(c, gx, gy + 5. * k, 4. * k, 0xff5a_3f10);
                c.fill(
                    [gx - 1.5 * k, gy + 5. * k, 3. * k, 10. * k],
                    [1.; 4],
                    0xff5a_3f10,
                );
            }
            "suspend" => {
                disc(c, gx, gy, 23. * k, 0xffe9_ecf7);
                for (dx, dy, r) in [(-8., -6., 5.), (9., 4., 6.), (-3., 11., 3.)] {
                    disc(c, gx + dx * k, gy + dy * k, r * k, 0x3060_70a0);
                }
            }
            "logout" | "shutdown" | "reboot" | "" => (),
            _ => _ = c.glyph(style::glyph("terminal"), 44. * k, gx, gy, 0xff7e_e2a8),
        }
    });
    let shade = 0xff06_0810;
    c.gradient(
        rect,
        [round; 4],
        true,
        &[(0.55, alpha(shade, 0.)), (1., alpha(shade, 0.72))],
    );
}

#[test]
fn pictures_stay_in_their_place_and_show_the_level() {
    let paint = |draw: &dyn Fn(&Canvas)| {
        let mut data = vec![0; 60 * 40 * 4];
        Canvas::paint(&mut data, 60, 40, 1., |c| draw(c));
        data.as_chunks::<4>()
            .0
            .iter()
            .map(|p| u32::from_le_bytes(*p))
            .collect::<Vec<_>>()
    };
    const INK: u32 = 0xffff_ffff;
    const FILL: u32 = 0xffff_0000;
    let at = [15., 12., 30., 14.];
    let filled = |level| {
        let dots = paint(&|c| battery(c, at, level, FILL, INK, 0xff00_0000));
        dots.iter().filter(|p| **p == FILL).count()
    };
    assert!(filled(0.) == 0 && 0 < filled(0.3) && filled(0.3) < filled(1.));
    type Picture<'a> = (&'a str, &'a dyn Fn(&Canvas));
    let levels = [1., 0.5, 0.2];
    let all: [Picture; 12] = [
        ("battery", &|c| battery(c, at, 1., FILL, INK, 0)),
        ("bars", &|c| bars(c, at, 4, 1., INK)),
        ("signal", &|c| signal(c, at, 1., INK)),
        ("sun", &|c| sun(c, 30., 19., 7., 1., INK)),
        ("dial", &|c| dial(c, 30., 25., 13., 1., &[FILL, INK], INK)),
        ("clock", &|c| clock(c, 30., 19., 7., 9.7, INK, FILL)),
        ("tiles", &|c| tiles(c, at, "dwindle", FILL, INK)),
        ("key", &|c| _ = key(c, at, FILL, INK, INK)),
        ("wave", &|c| {
            wave(c, at, &levels, 9, [true, false, true], (INK, FILL), false)
        }),
        ("lying wave", &|c| {
            wave(c, at, &levels, 4, [false, true, false], (INK, FILL), true)
        }),
        ("stick", &|c| stick(c, at, Some(1.), FILL, INK)),
        ("sheets", &|c| sheets(c, at, 9, INK, FILL, FILL)),
    ];
    for (name, draw) in all {
        let dots = paint(draw);
        let seen = |i: usize| dots[i] >> 24 > 0;
        assert!((0..dots.len()).any(seen), "{name} is empty");
        for i in (0..dots.len()).filter(|i| seen(*i)) {
            let (x, y) = (i % 60, i / 60);
            assert!(
                (14..46).contains(&x) && (11..27).contains(&y),
                "{name} at {x} {y}"
            );
        }
    }
}
