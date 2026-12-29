//! Where a panel goes on an output, and the surface it draws its contents on.
use super::{
    Anchor, Canvas, Settings,
    bar::{self, Place},
    center,
    draw::Rect,
    look::Edge,
    style,
};

/// How a panel is placed: whether it grows out of the bar, and where it floats otherwise.
pub fn spot<'a>(panel: &str, settings: &'a Settings) -> (bool, &'a str) {
    let look = &settings.shell.panel;
    let (placement, position) = match panel {
        "launcher" => (&look.launcher_placement, &look.launcher_position),
        // It always opens at its button.
        "den" => return (look.control_center_placement == "attached", "auto"),
        "clipboard" => (&look.clipboard_placement, &look.clipboard_position),
        super::auth::PANEL => (&look.polkit_placement, &look.polkit_position),
        "session" => (&look.session_placement, &look.session_position),
        _ if center::tab(panel).is_some() => (
            &look.control_center_placement,
            &look.control_center_position,
        ),
        _ => return (false, "auto"),
    };
    (placement == "attached", position)
}

/// The bar edge a panel grows from on an output, and how opaque that bar is.
pub fn edge(settings: &Settings, output: &str, panel: &str) -> Option<(Edge, f64)> {
    let bar = settings.bars.get(output);
    (spot(panel, settings).0 && settings.bar && bar.enabled)
        .then_some((bar.position, bar.background_opacity))
}

/// Whether a click on the bar opens the panel at that place.
fn follows(settings: &Settings, panel: &str) -> bool {
    let look = &settings.shell.panel;
    match panel {
        "launcher" => look.open_near_click_launcher,
        "den" => true,
        "clipboard" => look.open_near_click_clipboard,
        "session" => look.open_near_click_session,
        _ => center::tab(panel).is_some() && look.open_near_click_control_center,
    }
}

/// Places a panel of `size` on an output of `room`. `click` is where on the output the bar was clicked.
pub fn place(
    settings: &Settings,
    output: &str,
    panel: &str,
    room: (i32, i32),
    size: (f64, f64),
    click: Option<(f64, f64)>,
) -> Place {
    let (w, h) = (f64::from(room.0), f64::from(room.1));
    let size = (
        size.0.min(w - 16.).max(1.).floor(),
        size.1.min(h - 16.).max(1.).ceil(),
    );
    let bar = settings.bars.get(output);
    let click = click.filter(|_| follows(settings, panel));
    let Some((edge, _)) = edge(settings, output, panel) else {
        let bleed = if settings.shell.panel.shadow {
            settings.shadow.bleed()
        } else {
            [0.; 4]
        };
        let (attached, position) = spot(panel, settings);
        let near = settings.bar && bar.enabled;
        // A panel that cannot attach goes to the middle.
        let position = if attached || position == "auto" && !near {
            "center"
        } else {
            position
        };
        let gap = settings.shell.panel.floating_offset;
        let middle = ((w - size.0) / 2., (h - size.1) / 2.);
        let (x, y) = if position == "auto" {
            let reach = bar.margin_edge + bar.thickness + gap;
            let inside =
                |at: f64, length: f64, room: f64| at.clamp(8., (room - length - 8.).max(8.));
            let middle = click.map_or(middle, |(x, y)| {
                (
                    inside(x - size.0 / 2., size.0, w),
                    inside(y - size.1 / 2., size.1, h),
                )
            });
            match bar.position {
                Edge::Top => (middle.0, inside(reach, size.1, h)),
                Edge::Bottom => (middle.0, inside(h - reach - size.1, size.1, h)),
                Edge::Left => (inside(reach, size.0, w), middle.1),
                Edge::Right => (inside(w - reach - size.0, size.0, w), middle.1),
            }
        } else {
            let along = |start, end, middle, room, length| {
                if position.contains(start) {
                    gap
                } else if position.contains(end) {
                    room - length - gap
                } else {
                    middle
                }
            };
            (
                along("left", "right", middle.0, w, size.0),
                along("top", "bottom", middle.1, h, size.1),
            )
        };
        return Place {
            anchor: Anchor::TOP | Anchor::LEFT,
            zone: -1,
            margin: [
                (y - bleed[1]).floor() as i32,
                0,
                0,
                (x - bleed[0]).floor() as i32,
            ],
            body: [bleed[0], bleed[1], size.0, size.1],
            size: (
                (size.0 + bleed[0] + bleed[2]) as u32,
                (size.1 + bleed[1] + bleed[3]) as u32,
            ),
        };
    };
    let shadow = settings.shadow.bleed();
    let start = (bar.margin_edge + bar.thickness - bar.panel_overlap) as i32;
    // The corners that curve out to the bar need room beside the body.
    let side = |a: f64, b: f64| a.max(b).ceil() + settings.radius(12.).ceil() + 2.;
    // The curves must not run into the bar's own round corners.
    let ends = |corner: Option<f64>| {
        let radius = corner.unwrap_or(bar.radius);
        if radius == 0. && bar.margin_ends == 0. {
            0.
        } else {
            bar.margin_ends + (radius + settings.radius(12.)).ceil()
        }
    };
    let (first, last) = match edge {
        Edge::Top => (bar.radius_bottom_left, bar.radius_bottom_right),
        Edge::Bottom => (bar.radius_top_left, bar.radius_top_right),
        Edge::Left => (bar.radius_top_right, bar.radius_bottom_right),
        Edge::Right => (bar.radius_top_left, bar.radius_bottom_left),
    };
    let along = |room: f64, length: f64, side: f64, click: Option<f64>| {
        let start = click.map_or((room - length) / 2., |at| {
            (at - length / 2.)
                .round()
                .min(room - length - ends(last))
                .max(ends(first))
        });
        (start - side).floor() as i32
    };
    let (across, down) = (side(shadow[0], shadow[2]), side(shadow[1], shadow[3]));
    let place = |anchor, margin, extra: (f64, f64), at: (f64, f64)| Place {
        anchor,
        margin,
        zone: -1,
        size: ((size.0 + extra.0) as u32, (size.1 + extra.1) as u32),
        body: [at.0, at.1, size.0, size.1],
    };
    let (x, y) = (
        along(w, size.0, across, click.map(|c| c.0)),
        along(h, size.1, down, click.map(|c| c.1)),
    );
    match edge {
        Edge::Top => place(
            Anchor::TOP | Anchor::LEFT,
            [start, 0, 0, x],
            (2. * across, shadow[3] + 2.),
            (across, 0.),
        ),
        Edge::Bottom => place(
            Anchor::BOTTOM | Anchor::LEFT,
            [0, 0, start, x],
            (2. * across, shadow[1] + 2.),
            (across, shadow[1] + 2.),
        ),
        Edge::Left => place(
            Anchor::LEFT | Anchor::TOP,
            [y, 0, 0, start],
            (shadow[2] + 2., 2. * down),
            (0., down),
        ),
        Edge::Right => place(
            Anchor::RIGHT | Anchor::TOP,
            [y, start, 0, 0],
            (shadow[0] + 2., 2. * down),
            (shadow[0] + 2., down),
        ),
    }
}

/// Opacity of the cards on a panel.
pub fn card(settings: &Settings, edge: Option<(Edge, f64)>) -> f64 {
    let panel = &settings.shell.panel;
    edge.map_or(panel.card(), |(_, bar)| panel.attached_card(bar))
}

/// The accent shining down a panel from its top.
pub fn glow(c: &Canvas, settings: &Settings, [x, y, w, h]: Rect, round: [f64; 4]) {
    let accent = settings.role("primary");
    let end = (160. / h).min(1.);
    c.gradient(
        [x, y, w, h],
        round,
        true,
        &[
            (0., style::alpha(accent, 0.12)),
            (end * 0.45, style::alpha(accent, 0.045)),
            (end, style::alpha(accent, 0.)),
        ],
    );
}

/// The panel behind what `draw` paints, with `opened` running from 0 to 1 as it appears. `dense` is how much of its usual opacity it has.
pub fn chrome(
    c: &Canvas,
    settings: &Settings,
    body: Rect,
    edge: Option<(Edge, f64)>,
    (opened, dense): (f64, f64),
    draw: impl FnOnce(),
) {
    let [x, y, w, h] = body;
    let round = [settings.radius(12.); 4];
    let Some((edge, opacity)) = edge else {
        let look = &settings.shell.panel;
        let opacity = look.opacity() * dense;
        return c.transition(opened, || {
            bar::chrome(
                c,
                settings,
                body,
                round,
                opacity,
                look.shadow.then_some(&settings.shadow),
                ("", 0.),
            );
            glow(c, settings, body, round);
            if look.borders {
                c.border(
                    body,
                    round,
                    look.border_width,
                    style::alpha(
                        settings
                            .spec(&look.border_color)
                            .unwrap_or(settings.role("outline")),
                        opacity,
                    ),
                );
            }
            draw();
        });
    };
    let opacity = opacity * dense;
    let hidden = 1. - opened;
    let shift = match edge {
        Edge::Top => (0., -h * hidden),
        Edge::Bottom => (0., h * hidden),
        Edge::Left => (-w * hidden, 0.),
        Edge::Right => (w * hidden, 0.),
    };
    c.shift(shift.0, shift.1, || {
        let shadow = &settings.shadow;
        if settings.shell.panel.shadow {
            // Reaches back under the bar, so it does not fade out before getting there.
            let back = 2. * shadow.size + shadow.offset().0.abs();
            let from = match edge {
                Edge::Top => [x, y - back, w, h + back],
                Edge::Bottom => [x, y, w, h + back],
                Edge::Left => [x - back, y, w + back, h],
                Edge::Right => [x, y, w + back, h],
            };
            c.shadow(
                from,
                round,
                shadow.size,
                shadow.offset(),
                style::alpha(0xff000000, shadow.alpha.clamp(0., 1.) * opacity * opened),
            );
        }
        c.attached(
            body,
            settings.radius(12.),
            edge,
            style::alpha(settings.role("surface"), opacity),
        );
        glow(
            c,
            settings,
            body,
            match edge {
                Edge::Top => [0., 0., round[0], round[0]],
                Edge::Bottom => [round[0], round[0], 0., 0.],
                _ => [0.; 4],
            },
        );
        draw();
    });
}

/// A step through `count` items laid out in rows, for the arrow keys. It stays put rather than leave the grid.
pub fn step(current: Option<usize>, by: isize, count: usize) -> Option<usize> {
    match current.filter(|i| *i < count) {
        None => count
            .checked_sub(1)
            .map(|last| if by < 0 { last } else { 0 }),
        Some(i) => i.checked_add_signed(by).filter(|i| *i < count).or(Some(i)),
    }
}

#[test]
fn panels_attach_float_and_fall_back_to_the_middle() {
    let open = |toml: &str, panel: &str, click| {
        let settings = Settings::read(toml);
        let p = place(&settings, "DP-1", panel, (1698, 1382), (920., 410.), click);
        let left = f64::from(if p.anchor.contains(Anchor::RIGHT) {
            1698 - p.size.0 as i32 - p.margin[1]
        } else {
            p.margin[3]
        });
        let top = f64::from(if p.anchor.contains(Anchor::BOTTOM) {
            1382 - p.size.1 as i32 - p.margin[2]
        } else {
            p.margin[0]
        });
        (left + p.body[0], top + p.body[1])
    };
    let at = |toml: &str, panel: &str| open(toml, panel, None);
    assert_eq!(
        (at("", "session"), at("", "launcher")),
        ((389., 28.), (389., 486.))
    );
    assert_eq!(at("bar.main.enabled=false", "session"), (389., 486.));
    assert_eq!(at("bar.main.position='bottom'", "session"), (389., 944.));
    assert_eq!(
        at(
            "shell.panel={session_placement='floating',session_position='bottom_right'}",
            "session"
        ),
        (770., 964.)
    );
    // A click moves the Control Center along the bar until its curves reach the bar's end, and others only if asked.
    let click = |toml: &str, panel: &str, x, y| open(toml, panel, Some((x, y)));
    let square = "bar.main={radius=0,margin_ends=0}\n";
    assert_eq!(
        (
            click(square, "calendar", 700., 5.),
            click(square, "calendar", 3., 5.),
            click(square, "weather", 1690., 5.)
        ),
        ((240., 28.), (0., 28.), (778., 28.))
    );
    assert_eq!(
        click(
            "bar.main={radius=9,margin_ends=20}\nshell.corner_radius_scale=1.0",
            "calendar",
            3.,
            5.
        )
        .0,
        41.
    );
    assert_eq!(
        click(
            "bar.main={position='left',radius=0,margin_ends=0}",
            "calendar",
            5.,
            600.
        )
        .1,
        395.
    );
    assert_eq!(click("", "session", 3., 5.), at("", "session"));
    assert_eq!(
        click(
            "shell.panel.open_near_click_control_center=false",
            "calendar",
            3.,
            5.
        ),
        at("", "calendar")
    );
    let float = "[shell.panel]\nopen_near_click_launcher=true\nlauncher_position=";
    assert_eq!(
        click(&format!("{float}'auto'"), "launcher", 700., 5.),
        (240., 36.)
    );
    assert_eq!(
        click(&format!("{float}'auto'"), "launcher", 3., 5.),
        (8., 36.)
    );
    assert_eq!(
        click(&format!("{float}'center'"), "launcher", 3., 5.),
        at("", "launcher")
    );
    assert_eq!(
        (
            step(None, 1, 5),
            step(None, -3, 5),
            step(Some(4), 1, 5),
            step(Some(1), 3, 5),
            step(None, 1, 0)
        ),
        (Some(0), Some(4), Some(4), Some(4), None)
    );
}
