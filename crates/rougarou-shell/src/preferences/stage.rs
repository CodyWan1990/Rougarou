//! The picture at the top of a page: what its settings do, drawn small, with places to click.
use std::rc::Rc;

use super::super::{
    bar, clipboard,
    draw::Rect,
    style::{self, *},
    view::View,
};
use super::{
    Act, Page,
    catalog::{self, Control, Output, Row, tr},
    controls::{SMALL, act, set, summary},
    popups::Item,
    store::{self, number, text},
};

const TALL: f64 = 212.;
const PLACES: [&str; 9] = [
    "top_left",
    "top_center",
    "top_right",
    "center_left",
    "center",
    "center_right",
    "bottom_left",
    "bottom_center",
    "bottom_right",
];
const EDGES: [&str; 4] = ["top", "bottom", "left", "right"];

/// The picture of a screen: where it is, and how many of its pixels one of the real ones takes.
#[derive(Clone, Copy)]
struct Screen {
    area: Rect,
    k: f64,
}

/// Where something `size` large stands in `area`.
fn put([x, y, w, h]: Rect, place: &str, [pw, ph]: [f64; 2], pad: f64) -> Rect {
    let across = if place.ends_with("left") {
        x + pad
    } else if place.ends_with("right") {
        x + w - pw - pad
    } else {
        x + (w - pw) / 2.
    };
    let down = if place.starts_with("top") {
        y + pad
    } else if place.starts_with("bottom") {
        y + h - ph - pad
    } else {
        y + (h - ph) / 2.
    };
    [across, down, pw, ph]
}

fn shrink([x, y, w, h]: Rect, by: f64) -> Rect {
    [x + by, y + by, w - 2. * by, h - 2. * by]
}

fn label(key: &str, id: &str) -> String {
    tr(&format!("settings.options.{key}.{}", id.replace('_', "-"))).into()
}

/// A length of time in words.
fn span(seconds: f64) -> String {
    let all = seconds.round() as u64;
    let parts = [(all / 3600, "h"), (all / 60 % 60, "min"), (all % 60, "s")];
    parts
        .iter()
        .filter(|p| p.0 > 0)
        .map(|(n, unit)| format!("{n} {unit}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn times_read_naturally() {
    assert_eq!(
        [600., 5400., 45., 90.].map(span),
        ["10 min", "1 h 30 min", "45 s", "1 min 30 s"]
    );
}

fn clock_now() -> String {
    let now = style::local(style::now());
    format!("{:02}:{:02}", now.tm_hour, now.tm_min)
}

impl Page {
    fn word(&self, key: &str) -> String {
        self.store.key(key).map(|v| text(&v)).unwrap_or_default()
    }
    fn num(&self, key: &str, or: f64) -> f64 {
        self.store.key(key).as_ref().and_then(number).unwrap_or(or)
    }

    /// The wallpaper, or the theme's colours until there is one.
    pub fn scenery(&self, v: &View, rect: Rect, round: f64) {
        let role = |name| v.settings.role(name);
        v.c.fill(rect, [round; 4], role("surface"));
        v.c.gradient(
            rect,
            [round; 4],
            true,
            &[
                (0., style::alpha(role("primary"), 0.55)),
                (1., style::alpha(role("tertiary"), 0.2)),
            ],
        );
        if let Some(image) = &self.wallpaper
            && self.store.on("wallpaper.enabled")
        {
            let [x, y, w, h] = [
                rect[0].floor(),
                rect[1].floor(),
                rect[2].ceil() + 1.,
                rect[3].ceil() + 1.,
            ]
            .map(|n| n as i32);
            use super::super::{look::Fill, wallpaper::fitted};
            // This small picture says nothing about the size the others keep.
            let fill = if matches!(v.settings.wall.fill_mode, Fill::Fit | Fill::Stretch) {
                v.settings.wall.fill_mode
            } else {
                Fill::Crop
            };
            v.c.clip(rect, [round; 4], || {
                if fill == Fill::Fit {
                    v.c.fill(
                        [x, y, w, h].map(f64::from),
                        [0.; 4],
                        v.settings
                            .spec(&v.settings.wall.fill_color)
                            .unwrap_or(0xff000000),
                    );
                }
                let [sx, sy, dx, dy] = fitted(
                    fill,
                    (image.w.into(), image.h.into()),
                    (w.into(), h.into()),
                    None,
                );
                v.c.paint_image(
                    image,
                    [sx, sy, dx + f64::from(x), dy + f64::from(y)],
                    if fill == Fill::Fit {
                        super::super::draw::Beyond::Nothing
                    } else {
                        super::super::draw::Beyond::Edge
                    },
                    1.,
                );
            });
        }
    }

    /// A monitor on its stand, as large as fits. Its screen shows the wallpaper.
    fn monitor(&self, v: &View, [x, y, w, h]: Rect, output: Option<&Output>) -> Screen {
        const RIM: f64 = 6.;
        const STAND: f64 = 16.;
        let [_, _, real, high] = output
            .map_or([0, 0, 1920, 1080], |o| o.area)
            .map(|n| n as f64);
        let k = ((w - 2. * RIM) / real.max(1.)).min((h - STAND - 2. * RIM) / high.max(1.));
        let (sw, sh) = (real * k, high * k);
        let area = [x + (w - sw) / 2., y + (h - STAND - sh) / 2., sw, sh];
        let role = |name| v.settings.role(name);
        let (foot, middle) = (area[1] + sh + RIM, area[0] + sw / 2.);
        v.c.fill(
            [middle - 13., foot, 26., STAND - 5.],
            [0.; 4],
            style::alpha(role("outline"), 0.8),
        );
        v.c.fill(
            [middle - 44., foot + STAND - 6., 88., 5.],
            [2.5; 4],
            role("outline"),
        );
        let case = shrink(area, -RIM);
        v.c.shadow(
            case,
            [9.; 4],
            14.,
            (0., 5.),
            style::alpha(role("shadow"), 0.5),
        );
        v.c.fill(case, [9.; 4], 0xff10_1116);
        v.c.border(case, [9.; 4], 1., style::alpha(role("outline"), 0.9));
        self.scenery(v, area, 4.);
        Screen { area, k }
    }

    /// The bar or dock whose settings are at `root`, drawn at `edge`. Returns what is left of the screen.
    fn strip(
        &self,
        v: &View,
        screen: Screen,
        root: &str,
        edge: &str,
        area: Rect,
        strong: bool,
    ) -> Rect {
        let [x, y, w, h] = area;
        let get = |key: &str, or: f64| {
            self.store
                .get(&store::resolve(&format!("~.{key}"), &catalog::root(root)))
                .as_ref()
                .and_then(number)
                .unwrap_or(or)
        };
        let role = |name| v.settings.role(name);
        let dock = root.starts_with("dock");
        let upright = matches!(edge, "left" | "right");
        let thick = (if dock {
            get("icon_size", 48.) + 2. * get("cross_axis_padding", 8.)
        } else {
            get("thickness", 34.)
        } * screen.k)
            .max(if dock { 13. } else { 9. });
        let away = get("margin_edge", 0.) * screen.k;
        let apps = self
            .store
            .get(&store::resolve("~.pinned", &catalog::root(root)))
            .and_then(|p| p.as_array().map(Vec::len))
            .unwrap_or(4)
            .clamp(1, 12) as f64;
        let long = if dock {
            (thick * 0.95 * apps + 8.).min((if upright { h } else { w }) - 8.)
        } else {
            (if upright { h } else { w }) - 2. * get("margin_ends", 0.) * screen.k
        };
        let rect = match edge {
            "bottom" => [x + (w - long) / 2., y + h - thick - away, long, thick],
            "left" => [x + away, y + (h - long) / 2., thick, long],
            "right" => [x + w - thick - away, y + (h - long) / 2., thick, long],
            _ => [x + (w - long) / 2., y + away, long, thick],
        };
        let round = [(get("radius", 0.) * screen.k).min(thick / 2.); 4];
        v.c.fill(
            rect,
            round,
            style::alpha(role("surface"), get("background_opacity", 1.).max(0.45)),
        );
        if strong {
            v.c.border(rect, round, 1.5, role("primary"));
        }
        // Along the strip: from, length and colour of what is on it.
        let mark = |from: f64, length: f64, ink: u32| {
            let deep = thick * if dock { 0.7 } else { 0.42 };
            let at = if upright {
                [rect[0] + (thick - deep) / 2., rect[1] + from, deep, length]
            } else {
                [rect[0] + from, rect[1] + (thick - deep) / 2., length, deep]
            };
            v.c.fill(at, [if dock { deep * 0.25 } else { deep / 2. }; 4], ink);
        };
        if dock {
            let step = (long - 8.) / apps;
            for i in 0..apps as usize {
                mark(
                    4. + i as f64 * step + step * 0.14,
                    step * 0.72,
                    style::alpha(role(["primary", "secondary", "tertiary"][i % 3]), 0.9),
                );
            }
        } else {
            let unit = thick * 0.6;
            mark(unit, unit * 2.4, role("primary"));
            for i in 0..3 {
                mark(
                    unit * (4. + 1.6 * f64::from(i)),
                    unit,
                    style::alpha(role("on_surface_variant"), 0.7),
                );
            }
            mark(long / 2. - unit * 2.5, unit * 5., role("on_surface"));
            for i in 0..4 {
                mark(
                    long - unit * (2. + 1.6 * f64::from(i)),
                    unit,
                    style::alpha(role("on_surface_variant"), 0.7),
                );
            }
        }
        let taken = thick + away;
        match edge {
            "bottom" => [x, y, w, h - taken],
            "left" => [x + taken, y, w - taken, h],
            "right" => [x, y, w - taken, h],
            _ => [x, y + taken, w, h - taken],
        }
    }

    fn bar_root(&self) -> String {
        format!("bar:{}", catalog::bar(&self.store))
    }

    fn edge(&self, root: &str) -> String {
        self.store
            .get(&store::resolve("~.position", &catalog::root(root)))
            .map(|v| text(&v))
            .filter(|e| EDGES.contains(&e.as_str()))
            .unwrap_or(
                if root.starts_with("dock") {
                    "bottom"
                } else {
                    "top"
                }
                .into(),
            )
    }

    /// Whether the dock whose settings are at `root` has moved into the bar.
    fn docked(&self, root: &str) -> bool {
        root.starts_with("dock")
            && self
                .store
                .holds("~.enabled&~.in_bar", &catalog::root(root))
    }

    /// The bar and the dock where they are. Returns what is left for windows.
    fn furnish(&self, v: &View, screen: Screen) -> Rect {
        let mut area = screen.area;
        for root in [self.bar_root(), "dock".into()] {
            if self
                .store
                .get(&store::resolve("~.enabled", &catalog::root(&root)))
                .and_then(|v| v.as_bool())
                == Some(false)
                || self.docked(&root)
            {
                continue;
            }
            let rest = self.strip(v, screen, &root, &self.edge(&root), area, false);
            if root != "dock" {
                area = rest;
            }
        }
        area
    }

    /// A window with a few lines in it.
    fn window(&self, v: &View, rect: Rect, front: bool, opacity: f64) {
        let [x, y, w, h] = rect;
        if w < 6. || h < 6. {
            return;
        }
        let role = |name| v.settings.role(name);
        let round = [v.settings.radius(5.); 4];
        v.c.fill(rect, round, style::alpha(role("surface"), opacity));
        v.c.fill(
            [x, y, w, 9_f64.min(h)],
            [round[0], round[1], 0., 0.],
            style::alpha(role("surface_variant"), opacity),
        );
        v.c.border(
            rect,
            round,
            1.,
            role(if front { "primary" } else { "outline" }),
        );
        let mut at = y + 16.;
        for (i, part) in [0.55, 0.8, 0.35, 0.65, 0.5].into_iter().enumerate() {
            if at + 8. > y + h {
                break;
            }
            v.c.fill(
                [x + 7., at, (w - 14.) * part, 3.],
                [1.5; 4],
                style::alpha(
                    role(if i == 0 && front {
                        "primary"
                    } else {
                        "on_surface_variant"
                    }),
                    0.65,
                ),
            );
            at += 9.;
        }
    }

    /// Places to click on a screen, the one in use marked. Returns the one under the pointer.
    fn spots(
        &self,
        v: &mut View,
        area: Rect,
        all: &[&'static str],
        now: &str,
        choose: impl Fn(&str) -> Act,
    ) -> Option<&'static str> {
        let mut told = None;
        for (i, place) in PLACES
            .into_iter()
            .enumerate()
            .filter(|(_, p)| all.contains(p))
        {
            let (w, h) = (area[2] / 3., area[3] / 3.);
            let cell = shrink(
                [
                    area[0] + (i % 3) as f64 * w,
                    area[1] + (i / 3) as f64 * h,
                    w,
                    h,
                ],
                3.,
            );
            let ink = v.settings.role("primary");
            if v.over(cell) {
                told = Some(place);
                v.c.fill(cell, [5.; 4], style::alpha(ink, 0.28));
                v.c.border(cell, [5.; 4], 1.5, ink);
            } else if place != now {
                let at = [
                    cell[0] + cell[2] / 2. - 4.,
                    cell[1] + cell[3] / 2. - 4.,
                    8.,
                    8.,
                ];
                v.c.fill(at, [4.; 4], style::alpha(v.settings.role("surface"), 0.65));
                v.c.border(at, [4.; 4], 1.5, style::alpha(ink, 0.9));
            }
            v.hits.push(bar::hit(cell, act(choose(place))));
        }
        told
    }

    /// Whether a page's picture gains from being large, so that it goes beside the cards in a wide window.
    pub fn pictured(&self) -> bool {
        [
            "effects",
            "bar",
            "dock",
            "launcher",
            "panels",
            "notifications",
            "security",
            "calendar",
            "rougarou-displays",
            "scratchpads",
        ]
        .contains(&self.page.split([':', '/']).next().unwrap_or_default())
    }

    /// The picture at the top of a page, or `beside` its cards, with `most` height to spare. Returns where it ends and a hint about it.
    pub fn stage(
        &self,
        v: &mut View,
        [x, y, w]: [f64; 3],
        most: f64,
        beside: bool,
        tab: &str,
    ) -> (f64, String) {
        let page = self
            .page
            .split([':', '/'])
            .next()
            .unwrap_or_default()
            .to_string();
        let tall = match page.as_str() {
            "power" if tab == "power|battery" => return (y, String::new()),
            "power" => 180.,
            "screenshot" if w - 2. * SPACE_LG < 740. => 160.,
            "rougarou" | "screenshot" => TALL,
            "effects" | "bar" | "dock" | "launcher" | "panels" | "notifications" | "security"
            | "calendar" | "scratchpads" => TALL + 28.,
            _ => return (y, String::new()),
        };
        // The pictures of a screen grow with the window. Notifications have two: next to each other, or stacked beside the cards.
        let two = page == "notifications";
        let tall = if beside {
            (w * if two { 1.16 } else { 0.62 }).min(most)
        } else if self.pictured() {
            (w * if two { 0.30 } else { 0.38 })
                .min(most * 0.36)
                .clamp(160., 300.)
        } else {
            tall
        };
        let mut area = [x + SPACE_LG, y + SPACE_LG, w - 2. * SPACE_LG, tall];
        v.card([x, y, w, tall + 2. * SPACE_LG], 0.68);
        // A page for one monitor shows that one, and a page without scratchpads shows none.
        let screens = match page.as_str() {
            "bar" | "dock" => !self.page.contains('/'),
            "launcher" | "panels" | "notifications" | "security" => true,
            "scratchpads" => !self.store.table("rougarou.scratchpads").is_empty(),
            _ => false,
        };
        if screens
            && self.outputs.len() > 1
            && let Some(now) = self.previewed()
        {
            let label = |o: &Output| match o.title() {
                title if title == o.name => o.name.clone(),
                title => format!("{title} · {}", o.name),
            };
            let items = self
                .outputs
                .iter()
                .map(|o| Item::new(&o.name, &label(o)))
                .collect();
            let rect = [area[0], area[1], area[2].min(240.), SMALL];
            self.dropdown(
                v,
                rect,
                &label(now),
                items,
                &now.name,
                Rc::new(|name| Act::Preview(name.into())),
            );
            self.say(
                rect,
                "Monitor in the picture",
                "Only changes what the picture shows, not the settings.",
            );
            area[1] += SMALL + SPACE_SM;
            area[3] -= SMALL + SPACE_SM;
        }
        let said = match page.as_str() {
            "effects" => self.show_effects(v, area),
            "bar" | "dock" => self.show_edges(v, area),
            "launcher" => self.show_panel(v, area, "launcher"),
            "panels" if tab == "panels|clipboard" => self.show_panel(v, area, "clipboard"),
            "panels" => self.show_panel(v, area, "control_center"),
            "notifications" => self.show_popups(v, area),
            "security" => self.show_lock(v, area),
            "calendar" => self.show_sun(v, area),
            "scratchpads" => self.show_pads(v, area),
            "rougarou" => self.show_layouts(v, area),
            "screenshot" => self.show_shot(v, area),
            "power" if tab == "power|idle" => self.show_away(v, area),
            _ => self.show_session(v, area),
        };
        (y + tall + 2. * SPACE_LG + SPACE_MD, said)
    }

    /// Two windows close up, at half their size.
    fn show_effects(&self, v: &mut View, area: Rect) -> String {
        const K: f64 = 0.5;
        let (c, settings) = (v.c, v.settings);
        let of = |key: &str, or| self.num(&format!("rougarou.appearance.{key}"), or);
        let on = |key: &str| self.store.on(&format!("rougarou.appearance.{key}"));
        self.scenery(v, area, 8.);
        let gap = of("gaps", 0.) * K;
        let inner = shrink(area, gap);
        let half = (inner[2] - gap) / 2.;
        c.clip(area, [8.; 4], || {
            for front in [false, true] {
                let rect = [
                    inner[0] + if front { 0. } else { half + gap },
                    inner[1],
                    half,
                    inner[3],
                ];
                if on("shadow") {
                    c.shadow(
                        rect,
                        [0.; 4],
                        of("shadow_radius", 12.) * K,
                        (of("shadow_offset_x", 0.) * K, of("shadow_offset_y", 0.) * K),
                        style::alpha(0xff00_0000, of("shadow_opacity", 0.5)),
                    );
                }
                let clear = if on("transparency") {
                    of("opacity", 0.9)
                } else {
                    1.
                };
                c.fill(rect, [0.; 4], style::alpha(settings.role("surface"), clear));
                let mut top = rect[1] + 14.;
                if on("titlebars") {
                    let high = (of("titlebar_height", 28.) * K).max(10.);
                    c.fill(
                        [rect[0], rect[1], half, high],
                        [0.; 4],
                        style::alpha(settings.role("surface_variant"), clear),
                    );
                    for i in 0..2 {
                        c.fill(
                            [
                                rect[0] + half - 12. - 11. * f64::from(i),
                                rect[1] + high / 2. - 3.,
                                6.,
                                6.,
                            ],
                            [3.; 4],
                            settings.role("on_surface_variant"),
                        );
                    }
                    top += high;
                }
                for (i, part) in [0.4, 0.75, 0.6, 0.3, 0.68, 0.5].into_iter().enumerate() {
                    c.fill(
                        [rect[0] + 16., top + i as f64 * 18., (half - 32.) * part, 5.],
                        [2.5; 4],
                        style::alpha(
                            settings.role(if i == 0 && front {
                                "primary"
                            } else {
                                "on_surface_variant"
                            }),
                            0.7,
                        ),
                    );
                }
                // The ring sits in the gap.
                let ring = of("focus_ring_width", 0.) * K;
                if ring > 0. && (front || on("unfocused_borders")) {
                    let color = if front {
                        settings
                            .spec(&settings.theme.focus_ring_color)
                            .unwrap_or(settings.role("primary"))
                    } else {
                        settings.role("outline")
                    };
                    c.border(shrink(rect, -ring), [0.; 4], ring, color);
                }
            }
        });
        "Two windows at half size, with your gaps, focus ring, shadow and see-through settings."
            .into()
    }

    /// A bar or dock: click an edge to move it there.
    fn show_edges(&self, v: &mut View, area: Rect) -> String {
        let dock = self.page.starts_with("dock");
        // A page for one monitor shows that monitor.
        let output = self
            .page
            .split_once('/')
            .and_then(|(_, name)| self.outputs.iter().find(|o| o.name == name))
            .or(self.previewed());
        let screen = self.monitor(v, area, output);
        let now = self.edge(&self.page);
        let docked = self.docked(&self.page);
        let mut rest = screen.area;
        if dock {
            let root = self.bar_root();
            rest = self.strip(v, screen, &root, &self.edge(&root), rest, docked);
        }
        if !docked {
            rest = self.strip(v, screen, &self.page, &now, rest, true);
        }
        let left = shrink(rest, 7.);
        let half = (left[2] - 7.) / 2.;
        self.window(v, [left[0], left[1], half, left[3]], false, 0.85);
        self.window(
            v,
            [left[0] + half + 7., left[1], half, left[3]],
            false,
            0.85,
        );
        if docked {
            return "The dock is in the bar. Drag the Dock widget on the Bar page to choose its place."
                .into();
        }
        let what = if dock { "dock" } else { "bar" };
        let mut said = format!("Click an edge of the screen to move the {what} there.");
        let [x, y, w, h] = screen.area;
        let reach = (h * 0.2).min(w * 0.14);
        for edge in EDGES {
            let zone = match edge {
                "top" => [x, y, w, reach],
                "bottom" => [x, y + h - reach, w, reach],
                "left" => [x, y + reach, reach, h - 2. * reach],
                _ => [x + w - reach, y + reach, reach, h - 2. * reach],
            };
            if v.over(zone) && edge != now {
                v.c.fill(zone, [4.; 4], style::alpha(v.settings.role("primary"), 0.4));
                v.c.border(zone, [4.; 4], 1.5, v.settings.role("primary"));
                said = format!("Move the {what} here: {}", label("edge", edge));
            }
            v.hits.push(bar::hit(
                zone,
                act(set(
                    &store::resolve("~.position", &catalog::root(&self.page)),
                    edge,
                )),
            ));
        }
        said
    }

    /// Click where the panel should open.
    fn show_panel(&self, v: &mut View, area: Rect, name: &str) -> String {
        let (settings, launcher) = (v.settings, name == "launcher");
        let screen = self.monitor(v, area, self.previewed());
        let rest = self.furnish(v, screen);
        let floats = self.word(&format!("shell.panel.{name}_placement")) == "floating";
        let place = self.word(&format!("shell.panel.{name}_position"));
        let place = if !floats || !PLACES.contains(&place.as_str()) {
            if launcher { "top_left" } else { "top_center" }.to_string()
        } else {
            place
        };
        let wide = match name {
            "clipboard" => clipboard::SIZE.0,
            "launcher" => self.num("shell.launcher.width", 760.),
            _ => self.num("control_center.width", 760.),
        } * screen.k;
        let max_wide = (rest[2] * 0.8).max(0.);
        let panel = put(
            rest,
            &place,
            [wide.clamp(60.0_f64.min(max_wide), max_wide), rest[3] * 0.62],
            if floats { 6. } else { 0. },
        );
        let [x, y, w, _] = panel;
        let role = |name| settings.role(name);
        let round = [settings.radius(6.); 4];
        v.c.shadow(
            panel,
            round,
            10.,
            (0., 3.),
            style::alpha(role("shadow"), 0.5),
        );
        v.c.fill(panel, round, role("surface"));
        v.c.border(panel, round, 1.5, role("primary"));
        v.c.clip(shrink(panel, 5.), [0.; 4], || {
            if name != "control_center" {
                v.c.fill(
                    [x + 6., y + 6., w - 12., 10.],
                    [3.; 4],
                    role("surface_variant"),
                );
                v.c.glyph(
                    style::glyph("search"),
                    7.,
                    x + 13.,
                    y + 11.,
                    role("primary"),
                );
                let (grid, cell) = (launcher && self.store.on("shell.launcher.app_grid"), 17.);
                for i in 0..24 {
                    let (col, line) = if grid {
                        (
                            i % ((w - 12.) / cell).max(1.) as usize,
                            i / ((w - 12.) / cell).max(1.) as usize,
                        )
                    } else {
                        (0, i)
                    };
                    let at = [
                        x + 8. + col as f64 * cell,
                        y + 21. + line as f64 * if grid { cell } else { 12. },
                    ];
                    v.c.fill(
                        [at[0], at[1], 9., 9.],
                        [3.; 4],
                        role(["primary", "secondary", "tertiary"][i % 3]),
                    );
                    if !grid {
                        v.c.fill(
                            [at[0] + 14., at[1] + 3., w * 0.4, 3.],
                            [1.5; 4],
                            style::alpha(role("on_surface_variant"), 0.7),
                        );
                    }
                }
            } else {
                let (cols, gap) = (4., 5.);
                let side = (w - 12. - (cols - 1.) * gap) / cols;
                for i in 0..8 {
                    let at = [
                        x + 6. + f64::from(i % 4) * (side + gap),
                        y + 6. + f64::from(i / 4) * 17.,
                        side,
                        12.,
                    ];
                    v.c.fill(
                        at,
                        [3.; 4],
                        if i % 3 == 0 {
                            role("primary")
                        } else {
                            role("surface_variant")
                        },
                    );
                }
                for i in 0..2 {
                    v.c.fill(
                        [
                            x + 6.,
                            y + 44. + 11. * f64::from(i),
                            (w - 12.) * (0.8 - 0.3 * f64::from(i)),
                            5.,
                        ],
                        [2.5; 4],
                        role("tertiary"),
                    );
                }
            }
        });
        let at = |key: &str| store::path(&format!("shell.panel.{name}_{key}"));
        let hot = self.spots(v, screen.area, &PLACES, &place, |to| {
            Act::Set(vec![
                (at("placement"), Some("floating".into())),
                (at("position"), Some(to.into())),
            ])
        });
        let what = if name == "control_center" { "control center" } else { name };
        match hot {
            Some(to) => format!("Open the {what} here: {}", label("screen-position", to)),
            None if floats => format!("Click a spot to open the {what} there."),
            None => format!("The {what} hangs from the bar. Click a spot to let it float there."),
        }
    }

    /// Where notifications and the volume popup appear, each on a screen of its own.
    fn show_popups(&self, v: &mut View, [x, y, w, h]: Rect) -> String {
        let stacked = h > w * 0.75;
        let (half, high) = if stacked {
            (w, (h - SPACE_LG) / 2.)
        } else {
            ((w - SPACE_LG) / 2., h)
        };
        let around: Vec<_> = PLACES.into_iter().filter(|p| *p != "center").collect();
        let line = v.height(FONT_CAPTION);
        let mut said = "Click a spot on either screen to move what appears there.".to_string();
        let upright = self.word("osd.orientation") == "vertical";
        for (i, (title, glyph, path)) in [
            ("Notifications", "bell", "notification.position"),
            (
                "Volume and other popups",
                "volume",
                if upright {
                    "osd.position_vertical"
                } else {
                    "osd.position"
                },
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let settings = v.settings;
            let role = |name| settings.role(name);
            let (left, y) = if stacked {
                (x, y + i as f64 * (high + SPACE_LG))
            } else {
                (x + i as f64 * (half + SPACE_LG), y)
            };
            v.c.glyph(
                style::glyph(glyph),
                FONT_CAPTION,
                left + 8.,
                y + line / 2.,
                role("primary"),
            );
            v.text(
                title,
                (FONT_CAPTION, 700),
                left + 22.,
                y + line / 2.,
                half - 22.,
                role("on_surface"),
            );
            let screen = self.monitor(
                v,
                [left, y + line + SPACE_SM, half, high - line - SPACE_SM],
                self.previewed(),
            );
            let rest = self.furnish(v, screen);
            let now = self.word(path);
            let size = if i == 0 {
                [
                    (self.num("notification.width", 360.) * screen.k).max(52.),
                    20.,
                ]
            } else if upright {
                [11., 46.]
            } else {
                [64., 12.]
            };
            let step = if now.starts_with("bottom") { -1. } else { 1. };
            for n in 0..if i == 0 { 2 } else { 1 } {
                let mut card = put(rest, &now, size, 6.);
                card[1] += step * f64::from(n) * 24.;
                v.c.fill(card, [4.; 4], role("surface"));
                v.c.border(card, [4.; 4], 1.5, role("primary"));
                if i == 0 {
                    v.c.fill(
                        [card[0] + 5., card[1] + 5., 10., 10.],
                        [5.; 4],
                        role("secondary"),
                    );
                    for (n, part) in [0.45, 0.7].into_iter().enumerate() {
                        v.c.fill(
                            [
                                card[0] + 19.,
                                card[1] + 5.5 + 6. * n as f64,
                                (card[2] - 25.) * part,
                                3.,
                            ],
                            [1.5; 4],
                            role("on_surface_variant"),
                        );
                    }
                } else {
                    let bar = if upright {
                        [card[0] + 4., card[1] + 18., 3., 24.]
                    } else {
                        [card[0] + 5., card[1] + 4.5, 34., 3.]
                    };
                    v.c.fill(bar, [1.5; 4], role("primary"));
                }
            }
            if let Some(to) = self.spots(v, screen.area, &around, &now, |to| {
                set(&store::path(path), to)
            }) {
                said = format!("{title}: {}", label("screen-position", to));
            }
        }
        said
    }

    fn show_lock(&self, v: &mut View, area: Rect) -> String {
        let screen = self.monitor(v, area, self.previewed());
        let role = |name| v.settings.role(name);
        let [x, y, w, h] = screen.area;
        v.c.fill(
            screen.area,
            [4.; 4],
            style::alpha(
                role("surface"),
                0.12 + 0.5 * self.num("lockscreen.tint_intensity", 0.3),
            ),
        );
        let clock = style::time(&v.settings.shell.time_format);
        let clock = v.c.line(v.font((h * 0.2).max(14.), 700), &clock, None);
        v.c.write(
            &clock,
            x + (w - clock.w) / 2.,
            y + h * 0.14,
            role("on_surface"),
        );
        let high = (h * 0.24).max(30.);
        let size = [(w * 0.42).min(210.).max(high + 68.).min(w), high];
        let card = put(screen.area, "bottom_center", size, h * 0.12);
        v.c.fill(
            card,
            [v.settings.radius(8.); 4],
            style::alpha(role("surface_variant"), 0.9),
        );
        v.c.fill(
            [card[0] + 8., card[1] + 7., size[1] - 14., size[1] - 14.],
            [size[1]; 4],
            role("primary"),
        );
        let field = [
            card[0] + size[1] + 2.,
            card[1] + size[1] / 2. - 7.,
            (size[0] - size[1] - 12.).max(0.),
            14.,
        ];
        v.c.fill(field, [v.settings.radius(5.); 4], role("surface"));
        for i in 0..5 {
            if 20. + 9. * f64::from(i) > field[2] {
                break;
            }
            v.c.fill(
                [field[0] + 8. + 9. * f64::from(i), field[1] + 5., 4., 4.],
                [2.; 4],
                role("on_surface"),
            );
        }
        "Your lock screen, with its tint.".into()
    }

    /// The day as an arc, from sunrise to sunset.
    fn show_sun(&self, v: &mut View, [x, y, w, h]: Rect) -> String {
        let (settings, c) = (v.settings, v.c);
        let known = super::super::light::times(settings);
        let (now, rise, set) = known.unwrap_or_else(|| {
            (
                super::super::light::minute(&clock_now()).unwrap_or(720),
                450,
                1230,
            )
        });
        // A schedule that ends after midnight, or a day without a sunset, is drawn as far as the day goes.
        let (now, rise, set) = (
            f64::from(now),
            f64::from(rise),
            f64::from(if set <= rise { 1439 } else { set }),
        );
        let day = (rise..=set).contains(&now);
        let sky = [x, y, w, h];
        let round = [settings.radius(12.).max(6.); 4];
        let ground = y + h * 0.72;
        c.fill(sky, round, settings.role("surface"));
        c.gradient(
            sky,
            round,
            true,
            &if day {
                [(0., 0x6638_8bd8), (1., 0x55f5_b461)]
            } else {
                [(0., 0x6614_1a40), (1., 0x554a_3f8f)]
            },
        );
        c.fill(
            [x + 1., ground, w - 2., 1.5],
            [0.; 4],
            style::alpha(settings.role("on_surface"), 0.35),
        );
        // The sun stands above the ground between its two times, and below it otherwise.
        let point = |minute: f64| {
            let night = (1440. - (set - rise)).max(1.);
            let angle = if (rise..=set).contains(&minute) {
                (minute - rise) / (set - rise).max(1.)
            } else {
                1. + (minute - set).rem_euclid(1440.) / night
            };
            let turn = angle * std::f64::consts::PI;
            (
                x + w / 2. - turn.cos() * w * 0.36,
                ground - turn.sin() * h * if angle <= 1. { 0.55 } else { 0.17 },
            )
        };
        for i in 0..96 {
            let minute = f64::from(i) * 15.;
            let (px, py) = point(minute);
            let up = (rise..=set).contains(&minute);
            c.fill(
                [px - 1.5, py - 1.5, 3., 3.],
                [1.5; 4],
                if up {
                    0xccff_c857
                } else {
                    style::alpha(settings.role("on_surface_variant"), 0.35)
                },
            );
        }
        let (px, py) = point(now);
        let ink = if day { 0xffff_c857 } else { 0xffd8_dcff };
        c.fill(
            [px - 17., py - 17., 34., 34.],
            [17.; 4],
            style::alpha(ink, 0.25),
        );
        c.fill([px - 9., py - 9., 18., 18.], [9.; 4], ink);
        for (glyph, minute, edge) in [("sunrise", rise, 0.14), ("sunset", set, 0.86)] {
            let words = if known.is_some() {
                style::of_day(&settings.shell.time_format, minute as i32)
            } else {
                "–".into()
            };
            let line = c.line(v.font(FONT_TITLE, 700), &words, None);
            let left = x + w * edge - (line.w + 22.) / 2.;
            let middle = y + h * 0.88;
            c.glyph(
                style::glyph(glyph),
                FONT_TITLE,
                left + 8.,
                middle,
                0xffff_c857,
            );
            c.write(
                &line,
                left + 22.,
                middle - line.h / 2.,
                settings.role("on_surface"),
            );
            v.hits.push(bar::hit(
                [left - 6., middle - 14., line.w + 34., 28.],
                act(Act::Reveal("location|location".into(), None)),
            ));
        }
        if known.is_some() { "Sunrise and sunset, and where the sun is now. Night light follows these." }
        else { "Open Location and turn on Custom Schedule to set sunrise and sunset for Night Light." }.into()
    }

    /// The layouts, each with its windows. Click one to start in it.
    fn show_layouts(&self, v: &mut View, [x, y, w, h]: Rect) -> String {
        const ALL: [&str; 5] = [
            "scrolling",
            "dwindle",
            "master_stack",
            "monocle",
            "floating",
        ];
        let (settings, c) = (v.settings, v.c);
        let paths = ["rougarou.layout.enabled_layouts", "rougarou.layout.default"].map(store::path);
        let cycle = self.store.strings(&paths[0]);
        let first = Some(self.word("rougarou.layout.default"))
            .filter(|d| !d.is_empty())
            .or(cycle.first().cloned())
            .unwrap_or_default();
        let each = (w - 4. * SPACE_MD) / 5.;
        for (i, name) in ALL.into_iter().enumerate() {
            let card = [x + i as f64 * (each + SPACE_MD), y, each, h];
            let (hot, on) = (v.over(card), name == first);
            let accent = settings.role("primary");
            let round = [settings.radius(10.); 4];
            c.fill(
                card,
                round,
                style::alpha(
                    if on { accent } else { settings.role("surface") },
                    if on { 0.16 } else { 0.7 },
                ),
            );
            c.border(
                card,
                round,
                if on { 2. } else { 1. },
                if on || hot {
                    accent
                } else {
                    style::alpha(settings.role("outline"), 0.6)
                },
            );
            let screen = [card[0] + 10., y + 10., each - 20., h - 80.];
            self.scenery(v, screen, 5.);
            let [sx, sy, sw, sh] = shrink(screen, 6.);
            let gap = 5.;
            let mut windows: Vec<Rect> = vec![];
            match name {
                "scrolling" => {
                    let wide = self.num("rougarou.layout.scrolling.column_width", 0.6) * sw;
                    let mut at = sx;
                    while at < sx + sw {
                        windows.push([at, sy, wide, sh]);
                        at += wide + gap;
                    }
                }
                "dwindle" => {
                    let ratio = self.num("rougarou.layout.dwindle.split_ratio", 0.5);
                    let mut left = [sx, sy, sw, sh];
                    for i in 0..3 {
                        let side = usize::from(i % 2 == 1);
                        let part = (left[side + 2] - gap) * ratio;
                        let mut one = left;
                        one[side + 2] = part;
                        windows.push(one);
                        left[side] += part + gap;
                        left[side + 2] -= part + gap;
                    }
                    windows.push(left);
                }
                "master_stack" => {
                    let side = self.word("rougarou.layout.master_stack.position");
                    let axis = usize::from(matches!(side.as_str(), "top" | "bottom"));
                    let all = [sx, sy, sw, sh];
                    let part = (all[axis + 2] - gap)
                        * self.num("rougarou.layout.master_stack.master_ratio", 0.6);
                    let (mut master, mut stack) = (all, all);
                    master[axis + 2] = part;
                    stack[axis + 2] = all[axis + 2] - part - gap;
                    if matches!(side.as_str(), "right" | "bottom") {
                        master[axis] += stack[axis + 2] + gap;
                    } else {
                        stack[axis] += part + gap;
                    }
                    windows.push(master);
                    let cross = 1 - axis;
                    let one = (stack[cross + 2] - 2. * gap) / 3.;
                    for i in 0..3 {
                        let mut rect = stack;
                        rect[cross + 2] = one;
                        rect[cross] += f64::from(i) * (one + gap);
                        windows.push(rect);
                    }
                }
                // One snapped to a half, one loose in front of it.
                "floating" => windows.extend([
                    [sx + sw * 0.34, sy + sh * 0.24, sw * 0.5, sh * 0.56],
                    [sx, sy, (sw - gap) / 2., sh],
                ]),
                _ => windows.push([sx, sy, sw, sh]),
            }
            // Columns run on past the screen's edge.
            c.clip(screen, [5.; 4], || {
                for (n, rect) in windows.iter().enumerate().rev() {
                    self.window(v, *rect, n == 0, 0.92);
                }
            });
            let middle = y + h - 15.;
            let badge = match cycle.iter().position(|l| l == name) {
                _ if on => "Start".to_string(),
                Some(n) => format!("{}", n + 1),
                None => tr("common.states.off").into(),
            };
            let line = c.line(v.font(FONT_MINI, 700), &badge, None);
            c.write(
                &line,
                card[0] + (each - line.w) / 2.,
                middle - line.h / 2.,
                if on {
                    accent
                } else {
                    settings.role("on_surface_variant")
                },
            );
            let key = format!(
                "settings.schema.rougarou.layout.names.{}",
                name.replace('_', "-")
            );
            let title = c.block(v.font(FONT_CAPTION, 700), tr(&key), each - SPACE_SM, 2);
            c.centred(
                &title,
                card[0] + SPACE_XS,
                middle - 30. - title.h / 2.,
                each - SPACE_SM,
                settings.role("on_surface"),
            );
            let mut changes = vec![(paths[1].clone(), Some(name.into()))];
            // The first layout has to be one of those in use.
            if !cycle.iter().any(|l| l == name) {
                changes.insert(
                    0,
                    (
                        paths[0].clone(),
                        Some(
                            cycle
                                .iter()
                                .cloned()
                                .chain([name.to_string()])
                                .collect::<Vec<_>>()
                                .into(),
                        ),
                    ),
                );
            }
            v.hits.push(bar::hit(card, act(Act::Set(changes))));
        }
        "Click the layout new workspaces should start in. The numbers are the order the shortcut cycles through.".into()
    }

    /// What happens to a screenshot, step by step.
    fn show_shot(&self, v: &mut View, [x, y, w, h]: Rect) -> String {
        let settings = v.settings;
        let on = |key: &str| self.store.on(&format!("shell.screenshot.{key}"));
        let steps = [
            ("crop", "Choose", "A window, a screen or an area", ""),
            ("pencil", "Draw on it", "Only if you want to", ""),
            ("copy", "Copy", "Press Enter", ""),
            ("device-floppy", "Save", "Press Ctrl+S", ""),
            ("cursor-text", "Ask for a name", "Before saving", "ask_name"),
        ];
        let compact = h < TALL;
        let gap = if compact { 18. } else { 34. };
        let each = (w - gap * 4.) / 5.;
        for (i, (glyph, title, note, key)) in steps.into_iter().enumerate() {
            let card = [x + i as f64 * (each + gap), y + 6., each, h - 12.];
            let lit = key.is_empty() || on(key);
            let hot = !key.is_empty() && v.over(card);
            let ink = settings.role("primary");
            let round = [settings.radius(12.); 4];
            v.c.fill(
                card,
                round,
                style::alpha(
                    if lit { ink } else { settings.role("surface") },
                    if lit { 0.16 } else { 0.6 },
                ),
            );
            v.c.border(
                card,
                round,
                if hot { 2. } else { 1. },
                if lit || hot {
                    style::alpha(ink, 0.8)
                } else {
                    style::alpha(settings.role("outline"), 0.6)
                },
            );
            let centre = card[0] + each / 2.;
            let (size, top) = if compact { (36., y + 18.) } else { (56., y + 30.) };
            v.c.fill(
                [centre - size / 2., top, size, size],
                [size / 2.; 4],
                if lit {
                    ink
                } else {
                    settings.role("surface_variant")
                },
            );
            v.c.glyph(
                style::glyph(glyph),
                size / 2.,
                centre,
                top + size / 2.,
                settings.role(if lit {
                    "on_primary"
                } else {
                    "on_surface_variant"
                }),
            );
            let state = if key.is_empty() {
                ""
            } else {
                tr(if lit {
                    "common.states.on"
                } else {
                    "common.states.off"
                })
            };
            for (words, size, weight, down, role) in [
                (title, FONT_CAPTION, 700, if compact { 80. } else { 108. }, "on_surface"),
                (note, FONT_MINI, 400, if compact { 114. } else { 134. }, "on_surface_variant"),
                (state, FONT_CAPTION, 700, h - 32., if lit { "primary" } else { "on_surface_variant" }),
            ] {
                // In a narrow window the note gives way to a longer title.
                if size == FONT_MINI && (each < 100. || compact && !key.is_empty()) {
                    continue;
                }
                let line = v.c.block(v.font(size, weight), words, each - 12., 2);
                v.c.centred(
                    &line,
                    card[0] + 6.,
                    y + down - line.h / 2.,
                    each - 12.,
                    settings.role(role),
                );
            }
            if i > 0 {
                v.c.glyph(
                    style::glyph(if i == 3 { "plus" } else { "arrow-right" }),
                    16.,
                    card[0] - gap / 2.,
                    y + h / 2.,
                    settings.role("on_surface_variant"),
                );
            }
            if !key.is_empty() {
                v.hits.push(bar::hit(
                    card,
                    act(set(&store::path(&format!("shell.screenshot.{key}")), !lit)),
                ));
            }
        }
        "What happens when you take a screenshot. Click the last step to be asked for a name before saving.".into()
    }

    /// The applications that open each kind of file, to be changed.
    pub fn app_cards(&self, v: &mut View, rows: &[&Row], x: f64, y: f64, w: f64) -> f64 {
        const HIGH: f64 = 76.;
        let settings = v.settings;
        let across = ((w / 270.) as usize).clamp(1, 3);
        let each = (w - (across - 1) as f64 * SPACE_MD) / across as f64;
        for (n, row) in rows.iter().enumerate() {
            let Control::App(i) = row.control else {
                continue;
            };
            let card = [
                x + (n % across) as f64 * (each + SPACE_MD),
                y + (n / across) as f64 * (HIGH + SPACE_MD),
                each,
                HIGH,
            ];
            let (hot, accent, round) = (
                v.over(card),
                settings.role("primary"),
                [settings.radius(12.); 4],
            );
            v.c.fill(
                card,
                round,
                style::alpha(
                    if hot {
                        accent
                    } else {
                        settings.role("surface")
                    },
                    if hot { 0.16 } else { 0.7 },
                ),
            );
            v.c.border(
                card,
                round,
                1.,
                style::alpha(
                    if hot {
                        accent
                    } else {
                        settings.role("outline")
                    },
                    0.6,
                ),
            );
            let app = self.apps.get(i).and_then(Option::as_ref);
            let middle = card[1] + HIGH / 2.;
            let spot = [card[0] + SPACE_MD, middle - 22., 44., 44.];
            match app.and_then(|a| a.icon()) {
                Some(icon) => v.c.picture(icon, spot[0], spot[1], 44., 1.),
                None => {
                    let glyph = super::super::defaults::KINDS[i].glyph;
                    v.badge([spot[0], spot[1], 44.], glyph, accent, hot);
                }
            }
            let (from, room) = (spot[0] + 44. + SPACE_MD, each - 44. - 3. * SPACE_MD - 20.);
            v.text(
                &row.title,
                (FONT_CAPTION, 400),
                from,
                middle - 11.,
                room,
                settings.role("on_surface_variant"),
            );
            v.text(
                app.map_or("Choose an app", |a| &a.name),
                (FONT_BODY, 700),
                from,
                middle + 10.,
                room,
                settings.role(if app.is_some() {
                    "on_surface"
                } else {
                    "on_surface_variant"
                }),
            );
            v.c.glyph(
                style::glyph("chevron-right"),
                FONT_BODY,
                card[0] + each - SPACE_MD - 4.,
                middle,
                settings.role("on_surface_variant"),
            );
            v.hits.push(bar::hit(card, act(Act::DefaultApp(i, None))));
        }
        y + rows.len().div_ceil(across) as f64 * (HIGH + SPACE_MD) - SPACE_MD
    }

    /// What happens while nobody is there, soonest first. Click to switch, or on the time to change it.
    fn show_away(&self, v: &mut View, [x, y, w, h]: Rect) -> String {
        let settings = v.settings;
        let path = store::path("idle.behavior");
        let read = |entry: &(String, toml::Table), key: &str| {
            entry.1.get(key).and_then(number).unwrap_or(0.)
        };
        let mut entries: Vec<_> = self.store.entries(&path).into_iter().enumerate().collect();
        entries.sort_by(|a, b| read(&a.1, "timeout").total_cmp(&read(&b.1, "timeout")));
        let head = v.height(FONT_BODY);
        v.text(
            "When you're away",
            (FONT_BODY, 700),
            x,
            y + SPACE_SM + head / 2.,
            w,
            settings.role("on_surface"),
        );
        let count = entries.len().max(1) as f64;
        let each = ((w - (count - 1.) * SPACE_MD) / count).min(260.);
        let from = x + (w - each * count - SPACE_MD * (count - 1.)) / 2.;
        let (top, high) = (y + head + 2. * SPACE_SM, h - head - 2. * SPACE_SM - 6.);
        let mut any = false;
        for (n, (i, entry)) in entries.iter().enumerate() {
            let on = entry.1.get("enabled").and_then(|v| v.as_bool()) == Some(true)
                && read(entry, "timeout") > 0.;
            any |= on;
            let card = [from + n as f64 * (each + SPACE_MD), top, each, high];
            let (hot, ink) = (v.over(card), settings.role("primary"));
            let round = [settings.radius(14.); 4];
            v.c.fill(
                card,
                round,
                style::alpha(
                    if on { ink } else { settings.role("surface") },
                    if on {
                        if hot { 0.28 } else { 0.16 }
                    } else {
                        0.6
                    },
                ),
            );
            v.c.border(
                card,
                round,
                if hot { 2. } else { 1. },
                if on || hot {
                    style::alpha(ink, 0.8)
                } else {
                    style::alpha(settings.role("outline"), 0.6)
                },
            );
            let middle = card[0] + each / 2.;
            let glyph = match entry.1.get("action").map(text).as_deref() {
                Some("lock") => "lock",
                Some("screen_off") => "device-desktop-off",
                Some("command") => "terminal-2",
                _ => "moon",
            };
            let shade = settings.role(if on {
                "on_surface"
            } else {
                "on_surface_variant"
            });
            v.c.glyph(
                style::glyph(glyph),
                36.,
                middle,
                top + high * 0.27,
                if on {
                    ink
                } else {
                    settings.role("on_surface_variant")
                },
            );
            let title = v.c.line(
                v.font(FONT_BODY, 700),
                summary(&Control::Idle, entry)
                    .split(" · ")
                    .next()
                    .unwrap_or_default(),
                Some(each - 12.),
            );
            v.c.write(
                &title,
                middle - title.w / 2.,
                top + high * 0.54 - title.h / 2.,
                shade,
            );
            let time = v.c.line(
                v.font(FONT_CAPTION, 700),
                &if on {
                    format!("after {}", span(read(entry, "timeout")))
                } else {
                    tr("common.states.off").into()
                },
                Some(each - 40.),
            );
            let pill = [
                middle - time.w / 2. - 22.,
                top + high * 0.8 - 14.,
                time.w + 44.,
                28.,
            ];
            let over = v.over(pill);
            v.c.fill(
                pill,
                [14.; 4],
                style::alpha(
                    if over { ink } else { settings.role("outline") },
                    if over { 0.4 } else { 0.25 },
                ),
            );
            v.c.write(
                &time,
                middle - time.w / 2. - 8.,
                pill[1] + (28. - time.h) / 2.,
                shade,
            );
            v.c.glyph(
                style::glyph("pencil"),
                13.,
                pill[0] + pill[2] - 16.,
                pill[1] + 14.,
                shade,
            );
            // The first hit under the pointer counts.
            v.hits
                .push(bar::hit(pill, act(Act::Edit(path.clone(), Some(*i)))));
            v.hits.push(bar::hit(
                card,
                act(Act::Entry(path.clone(), *i, "enabled".into(), (!on).into())),
            ));
        }
        if any { "Click a card to switch it, or its time to change it. Video and Caffeine keep the session awake." } else { "Nothing happens while you're away. Click a card to switch it on." }.into()
    }

    /// The buttons of the session panel, to be switched on and off.
    fn show_session(&self, v: &mut View, [x, y, w, h]: Rect) -> String {
        let settings = v.settings;
        let path = store::path("shell.session.actions");
        let entries = self.store.entries(&path);
        let count = entries.len().max(1) as f64;
        let each = ((w - (count - 1.) * SPACE_MD) / count).min(190.);
        let from = x + (w - each * count - SPACE_MD * (count - 1.)) / 2.;
        let mut said = "Choose which buttons appear on the session panel.".to_string();
        for (i, entry) in entries.iter().enumerate() {
            let word = |key: &str| entry.1.get(key).map(text).unwrap_or_default();
            let on = entry
                .1
                .get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let card = [from + i as f64 * (each + SPACE_MD), y + 6., each, h - 12.];
            let hot = v.over(card);
            let ink = settings.role("primary");
            let round = [settings.radius(14.); 4];
            v.c.fill(
                card,
                round,
                style::alpha(
                    if on { ink } else { settings.role("surface") },
                    if on {
                        if hot { 0.28 } else { 0.16 }
                    } else {
                        0.6
                    },
                ),
            );
            v.c.border(
                card,
                round,
                if hot { 2. } else { 1. },
                if on || hot {
                    style::alpha(ink, 0.8)
                } else {
                    style::alpha(settings.role("outline"), 0.6)
                },
            );
            let glyph = Some(word("glyph"))
                .filter(|g| !g.is_empty())
                .unwrap_or_else(|| {
                    super::super::session::about(&word("action"))
                        .map_or("terminal-2", |a| a.1)
                        .into()
                });
            v.c.glyph(
                style::glyph(&glyph),
                32.,
                card[0] + each / 2.,
                card[1] + card[3] * 0.21,
                if on {
                    ink
                } else {
                    settings.role("on_surface_variant")
                },
            );
            let title = summary(&Control::Session, entry);
            let line = v.c.block(v.font(FONT_CAPTION, 700), &title, each - 12., 3);
            v.c.centred(
                &line,
                card[0] + 6.,
                card[1] + card[3] * 0.52 - line.h / 2.,
                each - 12.,
                settings.role(if on {
                    "on_surface"
                } else {
                    "on_surface_variant"
                }),
            );
            if hot {
                said = format!("{} {title} on the session panel.", if on { "Hide" } else { "Show" });
            }
            let toggle = act(Act::Entry(path.clone(), i, "enabled".into(), (!on).into()));
            v.toggle(card[0] + each / 2. + 16., card[1] + card[3] * 0.82, true, on, Some(toggle));
            if let Some(hit) = v.hits.last_mut() {
                *hit = bar::hit(card, hit.action.clone());
            }
        }
        said
    }
}

#[test]
fn pictures_stand_where_their_setting_says() {
    let area = [10., 20., 300., 200.];
    assert_eq!(put(area, "top_left", [50., 40.], 5.), [15., 25., 50., 40.]);
    assert_eq!(put(area, "center", [50., 40.], 5.), [135., 100., 50., 40.]);
    assert_eq!(
        put(area, "bottom_right", [50., 40.], 5.),
        [255., 175., 50., 40.]
    );
    assert_eq!(
        put(area, "center_right", [50., 40.], 5.),
        [255., 100., 50., 40.]
    );
}
