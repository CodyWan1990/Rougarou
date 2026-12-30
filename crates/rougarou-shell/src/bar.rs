use super::*;
use draw::{Font, Line, Rect};
use generate::readable;
use look::Edge;
use motion::Motion;
use popup::Tip;
use style::{FONT_BODY, FONT_MINI, GLYPH, SPACE_XS};
use ui::{Action, Hit};

/// Where a bar or dock surface goes, and where its body sits inside it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub anchor: Anchor,
    pub size: (u32, u32),
    /// Top, right, bottom, left.
    pub margin: [i32; 4],
    pub zone: i32,
    pub body: Rect,
}

fn anchor(edge: Edge) -> Anchor {
    match edge {
        Edge::Top => Anchor::TOP,
        Edge::Bottom => Anchor::BOTTOM,
        Edge::Left => Anchor::LEFT,
        Edge::Right => Anchor::RIGHT,
    }
}

/// Lays out an edge strip. `length` is `None` to span the output; `grow` is spare room on the
/// inward side, which grows icons on the dock, and `ends` the same at both ends.
pub fn strip(
    edge: Edge,
    thickness: f64,
    length: Option<f64>,
    margin: (f64, f64),
    bleed: [f64; 4],
    (ends, grow): (f64, f64),
    reserve: bool,
) -> Place {
    let (margin_edge, margin_ends) = margin;
    // Bleed towards the screen edge, inwards, and before/after along the strip.
    let (outer, inner, before, after) = match edge {
        Edge::Top => (bleed[1], bleed[3], bleed[0], bleed[2]),
        Edge::Bottom => (bleed[3], bleed[1], bleed[0], bleed[2]),
        Edge::Left => (bleed[0], bleed[2], bleed[1], bleed[3]),
        Edge::Right => (bleed[2], bleed[0], bleed[1], bleed[3]),
    };
    let gap = margin_edge.min(outer);
    let cross = gap + thickness + inner + grow;
    let main = length.map(|l| l + before + after + 2. * ends);
    let start = if length.is_some() {
        before + ends
    } else {
        margin_ends.min(before)
    };
    let along = if length.is_some() {
        (margin_ends, margin_ends)
    } else {
        (
            (margin_ends - before).max(0.),
            (margin_ends - after).max(0.),
        )
    };
    let body_cross = if matches!(edge, Edge::Top | Edge::Left) {
        gap
    } else {
        inner + grow
    };
    // A spanning body's length is only known once the surface is configured; see `Place::body`.
    let span = length.unwrap_or(-(margin_ends.min(before) + margin_ends.min(after)));
    let away = (margin_edge - outer).max(0.) as i32;
    let side = |e: Edge| {
        if e == edge {
            away
        } else if e.vertical() == edge.vertical() {
            0
        } else if matches!(e, Edge::Top | Edge::Left) {
            along.0 as i32
        } else {
            along.1 as i32
        }
    };
    let main_size = main.map_or(0, |m| m as u32);
    let mut anchor = anchor(edge);
    if length.is_none() {
        anchor |= if edge.vertical() {
            Anchor::TOP | Anchor::BOTTOM
        } else {
            Anchor::LEFT | Anchor::RIGHT
        };
    }
    Place {
        anchor,
        zone: if reserve { (gap + thickness) as i32 } else { 0 },
        size: if edge.vertical() {
            (cross as u32, main_size)
        } else {
            (main_size, cross as u32)
        },
        margin: [
            side(Edge::Top),
            side(Edge::Right),
            side(Edge::Bottom),
            side(Edge::Left),
        ],
        body: if edge.vertical() {
            [body_cross, start, thickness, span]
        } else {
            [start, body_cross, span, thickness]
        },
    }
}

impl Place {
    /// The body in a surface of the configured size.
    pub fn body(&self, w: f64, h: f64) -> Rect {
        let [x, y, bw, bh] = self.body;
        [
            x,
            y,
            if bw <= 0. { w + bw } else { bw },
            if bh <= 0. { h + bh } else { bh },
        ]
    }
}

pub fn place(cfg: &look::Bar, shadow: &look::Shadow, reserve: bool, hides: bool) -> Place {
    let mut bleed = if cfg.shadow { shadow.bleed() } else { [0.; 4] };
    if hides {
        // The surface has to reach the screen edge for the pointer to bring it back.
        let side = match cfg.position {
            Edge::Left => 0,
            Edge::Top => 1,
            Edge::Right => 2,
            Edge::Bottom => 3,
        };
        bleed[side] = bleed[side].max(cfg.margin_edge);
    }
    let mut place = strip(
        cfg.position,
        cfg.thickness,
        None,
        (cfg.margin_edge, cfg.margin_ends),
        bleed,
        (0., 0.),
        reserve,
    );
    if reserve {
        place.zone += cfg.margin_opposite_edge as i32;
    }
    place
}

/// The background and shadow every edge strip shares.
pub fn chrome(
    c: &Canvas,
    settings: &Settings,
    body: Rect,
    radii: [f64; 4],
    opacity: f64,
    shadow: Option<&look::Shadow>,
    border: (&str, f64),
) {
    if let Some(shadow) = shadow {
        c.shadow(
            body,
            radii,
            shadow.size,
            shadow.offset(),
            style::alpha(
                0xff000000,
                shadow.alpha.clamp(0., 1.) * opacity.clamp(0., 1.),
            ),
        );
    }
    c.fill(body, radii, style::alpha(settings.role("surface"), opacity));
    if border.1 > 0. {
        c.border(body, radii, border.1, settings.spec(border.0).unwrap_or(0));
    }
}

#[cfg(test)]
thread_local! {
    /// The options that were asked for, so that a test can tell which ones nothing uses.
    pub static READ: std::cell::RefCell<std::collections::BTreeSet<String>> = const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

pub struct Options<'a>(pub Option<&'a toml::Table>);

impl<'a> Options<'a> {
    pub fn get(&self, key: &str) -> Option<&'a toml::Value> {
        #[cfg(test)]
        READ.with_borrow_mut(|read| read.insert(key.into()));
        self.0?.get(key)
    }
    pub fn str(&self, key: &str) -> &'a str {
        self.get(key).and_then(toml::Value::as_str).unwrap_or("")
    }
    pub fn on(&self, key: &str, default: bool) -> bool {
        self.get(key)
            .and_then(toml::Value::as_bool)
            .unwrap_or(default)
    }
    fn num(&self, key: &str) -> Option<f64> {
        self.get(key)
            .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|n| n as f64)))
            .filter(|n| n.is_finite())
    }
}

pub fn options<'a>(settings: &'a Settings, id: &'a str) -> (Options<'a>, &'a str) {
    let o = Options(settings.widgets.get(id).and_then(toml::Value::as_table));
    let kind = o.str("type");
    (o, if kind.is_empty() { id } else { kind })
}

/// Whether a widget is a plain icon instead of drawn. Without a look of its own it follows the bar.
fn plain(settings: &Settings, bar: &look::Bar, id: &str) -> bool {
    match options(settings, id).0.str("look") {
        "" => bar.widget_look == "icon",
        own => own == "icon",
    }
}

/// What a widget is: its `type`, or its own name.
pub fn kind<'a>(settings: &'a Settings, id: &'a str) -> &'a str {
    options(settings, id).1
}

/// The styles a widget can have.
pub const STYLES: [&str; 8] = [
    "none",
    "capsule",
    "tint",
    "box",
    "underline",
    "raised",
    "glass",
    "solid",
];

/// How a style looks, on a widget or on a highlight elsewhere.
#[derive(Default)]
pub struct Capsule {
    /// Its colour at the top and at the bottom.
    pub fill: [u32; 2],
    pub border: Option<(u32, f64)>,
    radius: Option<f64>,
    pub underline: Option<(u32, f64)>,
    /// The edge it stands on.
    lip: Option<u32>,
    /// The colour of icons without one of their own.
    icon: Option<u32>,
    /// What is written on it has to stand out from this.
    pub under: Option<u32>,
}

impl Capsule {
    /// Draws it, with its underline towards the edge the bar is on.
    pub fn paint(&self, c: &Canvas, shell: Rect, round: draw::Radii, scale: f64, edge: Edge) {
        let [x, y, w, h] = shell;
        if let Some(lip) = self.lip {
            c.fill([x, y + (2. * scale).round(), w, h], round, lip);
        }
        match self.fill {
            [top, bottom] if top == bottom => c.fill(shell, round, top),
            [top, bottom] => c.gradient(shell, round, true, &[(0., top), (1., bottom)]),
        }
        if let Some((color, width)) = self.border {
            c.border(shell, round, width * scale, color);
        }
        if let Some((color, width)) = self.underline {
            let vertical = matches!(edge, Edge::Left | Edge::Right);
            let t = (width * scale).min(if vertical { w } else { h });
            // As short as the straight part between the corners.
            let r = round[0].max(round[2]);
            c.fill(
                match edge {
                    Edge::Left => [x + w - t, y + r, t, h - 2. * r],
                    Edge::Right => [x, y + r, t, h - 2. * r],
                    _ => [x + r, y + h - t, w - 2. * r, t],
                },
                [t / 2.; 4],
                color,
            );
        }
    }
}

/// One of `STYLES` as the bar draws it. Corners are those for a bar that has none set.
pub fn preset(settings: &Settings, bar: &look::Bar, style: &str, accent: u32) -> Capsule {
    let base = settings
        .spec(&bar.capsule_fill)
        .unwrap_or(settings.role("surface_variant"));
    let light = settings.role("on_surface");
    let a = style::alpha;
    let (fill, border, radius) = match style {
        "capsule" => (
            [a(settings.spec(&bar.capsule_fill).unwrap_or(0), bar.capsule_opacity); 2],
            settings.spec(&bar.capsule_border),
            None,
        ),
        "tint" => ([a(accent, 0.2), a(accent, 0.12)], None, Some(8.)),
        "box" => ([a(accent, 0.07); 2], Some(a(accent, 0.65)), Some(8.)),
        "underline" => ([a(accent, 0.), a(accent, 0.2)], None, Some(5.)),
        "raised" => (
            [style::mix(base, light, 0.13), style::mix(base, light, 0.03)],
            Some(a(light, 0.1)),
            Some(7.),
        ),
        "glass" => (
            [a(light, 0.2), a(light, 0.05)],
            Some(a(light, 0.22)),
            Some(9.),
        ),
        "solid" => ([accent, style::mix(accent, 0xff00_0000, 0.1)], None, Some(8.)),
        _ => ([0; 2], None, None),
    };
    Capsule {
        fill,
        border: border.map(|color| (color, bar.capsule_border_width)),
        radius,
        underline: (style == "underline").then_some((accent, 2.)),
        lip: (style == "raised").then(|| style::mix(base, 0xff00_0000, 0.45)),
        icon: matches!(style, "tint" | "box").then_some(accent),
        under: (style == "solid").then_some(accent),
    }
}

/// What the buttons of a dock or taskbar widget are drawn on: an open window, and the one in use.
fn tiles(settings: &Settings, bar: &look::Bar, o: &Options, kind: &str) -> [Capsule; 2] {
    let accent = settings
        .spec(o.str("color"))
        .unwrap_or(settings.role("primary"));
    let light = settings.role("on_surface");
    let bare = || Capsule {
        fill: [style::alpha(light, 0.1); 2],
        ..Default::default()
    };
    let mut used = capsule(settings, bar, o, kind, accent).unwrap_or_else(bare);
    // Only the window in use has the accent, whatever the style.
    let quiet = match used.under {
        Some(_) => style::mix(settings.role("surface_variant"), light, 0.12),
        None => settings.role("on_surface_variant"),
    };
    let open = capsule(settings, bar, o, kind, quiet).unwrap_or_else(bare);
    if used.under.is_none() {
        used.fill = used.fill.map(|color| style::over(style::alpha(accent, 0.26), color));
        used.border = used.border.map(|(_, width)| (accent, width));
    }
    [open, used]
}

fn capsule(
    settings: &Settings,
    bar: &look::Bar,
    o: &Options,
    kind: &str,
    accent: u32,
) -> Option<Capsule> {
    let explicit = o.get("capsule").and_then(toml::Value::as_bool);
    // Workspaces draw `style` per pill, so there it is not a whole-widget preset.
    let own = if kind == "workspaces" {
        ""
    } else {
        o.str("style")
    };
    let style = match (own, bar.style()) {
        ("pill", _) => "capsule",
        // Pills are lost on the accent, and have a line of their own.
        ("", "solid") if kind == "workspaces" => "tint",
        ("", "underline") if kind == "workspaces" => "none",
        ("", style) => style,
        (style, _) => style,
    };
    let style = match (style, explicit) {
        ("none", Some(true)) => "capsule",
        _ => style,
    };
    let look = preset(settings, bar, style, accent);
    let line = match o.get("underline") {
        Some(_) => settings.spec(o.str("underline")),
        None => look.underline.map(|(color, _)| color),
    };
    let enabled = explicit.unwrap_or(style != "none");
    if !enabled && (line.is_none() || explicit.is_some()) {
        return None;
    }
    let a = style::alpha;
    let fill = settings
        .spec(o.str("capsule_fill"))
        .map_or(look.fill, |own| {
            // The opacity of the bar's own capsules is not lost with another colour.
            let part = if style == "capsule" { bar.capsule_opacity } else { 1. };
            [a(own, part); 2]
        });
    let fill = match o.num("capsule_opacity") {
        Some(part) => fill.map(|color| match style {
            "capsule" => a(color | 0xff00_0000, if color == 0 { 0. } else { part }),
            _ => a(color, part),
        }),
        None => fill,
    };
    let border = match o.get("capsule_border") {
        Some(_) => settings.spec(o.str("capsule_border")),
        None => look.border.map(|(color, _)| color),
    };
    Some(Capsule {
        fill,
        border: border.map(|color| {
            let width = o.num("capsule_border_width");
            (color, width.unwrap_or(bar.capsule_border_width))
        }),
        radius: o
            .num("capsule_radius")
            .or(bar.capsule_radius)
            .or(look.radius)
            .map(|r| r.clamp(0., 80.)),
        underline: line
            .map(|color| (color, o.num("underline_width").unwrap_or(2.).clamp(0., 8.))),
        under: look.under.filter(|_| o.str("capsule_fill").is_empty()),
        ..look
    })
}

/// The longest a network or a device is named.
const NAME: f64 = 140.;
/// Seconds between two steps of what moves all the time.
const STEP: f64 = 1. / 30.;
/// Seconds a long title stands still before it moves.
const REST: f64 = 2.;
/// Seconds album art takes to turn once.
const TURN: f64 = 12.;

/// Draws a picture of its own into the place it gets.
type Sketch<'a> = Box<dyn Fn(&Canvas, Rect) + 'a>;

enum Art<'a> {
    Glyph(char, u32),
    Text(Line, u32),
    /// A title that is too long: as it is cut off, whole, and whether it waits for the pointer.
    Roll {
        cut: Line,
        whole: Line,
        text: String,
        color: u32,
        hover: bool,
    },
    /// A file, and the color to draw its shape in instead of its own.
    Picture(std::path::PathBuf, Option<u32>),
    App(&'a App),
    /// A button of the dock or the taskbar.
    Button {
        app: Option<&'a App>,
        /// Shown instead of an application.
        glyph: Option<char>,
        size: f64,
        opacity: f64,
        state: Open,
        /// The line below the icon.
        line: Option<u32>,
        title: Option<Line>,
        /// How many windows it stands for.
        count: usize,
    },
    /// A workspace: a filled pill, or with no fill a bare label with an optional underline.
    Pill {
        text: Line,
        fill: u32,
        ink: u32,
        /// How thick the underline is, and its color.
        line: (f64, u32),
        /// Whether the pointer changes its colors.
        lively: bool,
        key: String,
    },
    Gauge(f64, u32),
    /// A little picture of its own.
    Own(Sketch<'a>),
    Tray(&'a str),
}

/// What is there of what a button stands for.
#[derive(Clone, Copy, PartialEq)]
enum Open {
    /// Nothing: it is only pinned.
    No,
    Minimized,
    Yes,
    Focused,
}

impl Open {
    fn of(windows: &[&Value]) -> Self {
        match windows {
            [] => Self::No,
            all if all.iter().any(|w| w["focused"] == true) => Self::Focused,
            all if all.iter().all(|w| w["minimized"] == true) => Self::Minimized,
            _ => Self::Yes,
        }
    }
}

/// The room around the icon and the title of a button.
const BUTTON: f64 = 5.;

struct Piece<'a> {
    art: Art<'a>,
    w: f64,
    h: f64,
    action: Option<Action>,
}

struct Widget<'a> {
    id: &'a str,
    kind: &'a str,
    pieces: Vec<Piece<'a>>,
    gap: f64,
    scale: f64,
    pad: f64,
    main: f64,
    cross: f64,
    capsule: Option<Capsule>,
    /// What its buttons are drawn on, which it has instead of a capsule.
    tiles: Option<[Capsule; 2]>,
    ink: u32,
    dot: bool,
    /// How much of its background is filled, and the seconds until all of it is while that goes on.
    progress: Option<(f64, Option<f64>)>,
    /// How far its picture is turned, and whether it keeps turning.
    spin: Option<(f64, bool)>,
    /// The capsule it shares with others.
    group: Option<&'a look::Group>,
}

/// How long a widget is along the bar.
fn extent(w: &Widget) -> f64 {
    w.main + if w.capsule.is_some() { 2. * w.pad } else { 0. }
}

/// Swaps axes for bars on the left and right edges.
fn turn(vertical: bool, body: Rect, main: f64, cross: f64, length: f64, depth: f64) -> Rect {
    if vertical {
        [body[0] + cross, main, depth, length]
    } else {
        [main, body[1] + cross, length, depth]
    }
}

fn within([x, y, w, h]: Rect, pointer: Option<(f64, f64)>) -> bool {
    pointer.is_some_and(|(px, py)| px >= x && px < x + w && py >= y && py < y + h)
}

/// Whatever is outside of `clip` cannot be clicked.
fn trim(hits: Vec<Hit>, clip: Rect) -> impl Iterator<Item = Hit> {
    hits.into_iter().filter_map(move |h| {
        let (x, y) = (
            h.x.max(clip[0].ceil() as i32),
            h.y.max(clip[1].ceil() as i32),
        );
        let (r, b) = (
            (h.x + h.w).min((clip[0] + clip[2]) as i32),
            (h.y + h.h).min((clip[1] + clip[3]) as i32),
        );
        (r > x && b > y).then_some(Hit {
            x,
            y,
            w: r - x,
            h: b - y,
            action: h.action,
        })
    })
}

pub struct Bar<'a> {
    pub output: &'a str,
    pub settings: &'a Settings,
    pub state: &'a Value,
    pub apps: &'a [App],
    pub status: &'a Status,
    pub tray: &'a super::tray::Tray,
    pub weather: Option<&'a super::feed::Weather>,
    /// Small pictures of files, for the wallpaper.
    pub pictures: Option<&'a super::pictures::Pictures>,
    pub pointer: Option<(f64, f64)>,
}

/// Follows the original's `audioVolumeGlyph`.
fn volume_glyph(level: Level, input: bool) -> &'static str {
    match (input, level.muted || level.percent == 0) {
        (true, true) => "microphone-mute",
        (true, false) => "microphone",
        (false, true) => "volume-mute",
        _ if level.percent < 40 => "volume-low",
        _ => "volume-high",
    }
}

pub fn rate(n: f64) -> String {
    match n {
        n if n >= 1e9 => format!("{:.1} GB/s", n / 1e9),
        n if n >= 1e6 => format!("{:.1} MB/s", n / 1e6),
        n if n >= 1e3 => format!("{:.1} kB/s", n / 1e3),
        n => format!("{n:.0} B/s"),
    }
}

/// The name of a keyboard layout in a few letters: "English (US)" is "US".
fn brief(name: &str) -> String {
    const COUNTRIES: [(&str, &str); 24] = [
        ("Croatian", "HR"),
        ("Czech", "CZ"),
        ("Danish", "DK"),
        ("Dutch", "NL"),
        ("Estonian", "EE"),
        ("German", "DE"),
        ("Greek", "GR"),
        ("Irish", "IE"),
        ("Japanese", "JP"),
        ("Korean", "KR"),
        ("Latvian", "LV"),
        ("Lithuanian", "LT"),
        ("Persian", "IR"),
        ("Polish", "PL"),
        ("Portuguese", "PT"),
        ("Serbian", "RS"),
        ("Slovak", "SK"),
        ("Slovenian", "SI"),
        ("Spanish", "ES"),
        ("Swedish", "SE"),
        ("Swiss", "CH"),
        ("Turkish", "TR"),
        ("Ukrainian", "UA"),
        ("Vietnamese", "VN"),
    ];
    let country = name
        .split_once('(')
        .map(|(_, rest)| rest.split([')', ',']).next().unwrap_or_default().trim());
    if let Some(code) = country.filter(|c| (1..=3).contains(&c.chars().count())) {
        return code.to_uppercase();
    }
    let word = name.split([' ', '(']).next().unwrap_or_default();
    COUNTRIES
        .iter()
        .find(|(long, _)| *long == word)
        .map_or_else(
            || word.chars().take(2).collect::<String>().to_uppercase(),
            |(_, code)| (*code).into(),
        )
}

/// The disk a sysmon widget watches.
fn disk<'a>(o: &Options<'a>) -> &'a str {
    Some(o.str("path")).filter(|p| !p.is_empty()).unwrap_or("/")
}

/// What the bars show that is not read all the time.
pub fn wanted(settings: &Settings) -> status::Wanted {
    let mut out = status::Wanted::default();
    for id in settings.bars.all().flat_map(look::Bar::lanes).flatten() {
        let (o, kind) = options(settings, id);
        if !settings.bar {
            continue;
        }
        out.flow |= kind == "battery" && matches!(o.str("label_content"), "time" | "rate");
        if kind != "sysmon" {
            continue;
        }
        match o.str("stat") {
            "cpu_freq" => out.clock = true,
            stat if stat.starts_with("gpu_") => out.gpu = true,
            stat if stat.starts_with("disk_") => {
                out.disks.insert(disk(&o).into());
            }
            _ => (),
        }
    }
    out
}

/// How far a stat is from where it starts to matter (0) to where it is critical (1).
fn strain(settings: &Settings, status: &Status, stat: &str, o: &Options) -> f64 {
    let vram = || status.gpu.vram.map(|(used, all)| used as f64 * 100. / all.max(1) as f64);
    // For free space the thresholds are about how full the disk is, too.
    let full = || status.disks.get(disk(o)).map(|(all, free)| (all - free) * 100. / all);
    let traffic = |n: fn((f64, f64)) -> f64| {
        let speeds = match o.str("interface") {
            "" => status.network,
            name => status.interfaces.get(name).copied(),
        };
        speeds.map(|s| n(s) / 1e6)
    };
    let (key, now) = match stat {
        "cpu_temp" => (stat, status.cpu_temp),
        "cpu_freq" => (stat, status.cpu_clock.map(|c| c.0 / 1000.)),
        "gpu_temp" => (stat, status.gpu.temp),
        "gpu_usage" => (stat, status.gpu.busy),
        "gpu_vram" | "gpu_vram_used" => ("gpu_vram", vram()),
        "ram_pct" | "ram_used" => ("ram_pct", status.memory.map(|n| n as f64)),
        "swap_pct" => (stat, status.swap.map(|n| n as f64)),
        "net_rx" => (stat, traffic(|s| s.0)),
        "net_tx" => (stat, traffic(|s| s.1)),
        _ if stat.starts_with("disk_") => (stat, full()),
        _ => ("cpu_usage", status.cpu.map(|n| n as f64)),
    };
    match (now, settings.limits.get(key)) {
        (Some(now), Some(&(from, to))) if now >= to => f64::from(u8::from(to > 0. || from > 0.)),
        (Some(now), Some(&(from, to))) => ((now - from) / (to - from).max(1e-9)).clamp(0., 1.),
        _ => 0.,
    }
}

/// A speed as a sysmon widget's options want it.
fn speed(o: &Options, n: f64) -> String {
    let text = match o.str("network_speed_unit") {
        "kb" => format!("{:.0} kB/s", n / 1e3),
        "mb" => format!("{:.1} MB/s", n / 1e6),
        _ => rate(n),
    };
    if !o.on("network_speed_compact", false) {
        return text;
    }
    // "1.2 MB/s" becomes "1.2M".
    text.trim_end_matches("B/s").replace(' ', "").to_uppercase()
}

/// What a sysmon widget with the options `o` shows about a stat: glyph, text and how full its gauge is.
/// What a stat has been lately, for those that are remembered.
fn past(status: &Status, stat: &str) -> Vec<f64> {
    const LONG: usize = 34;
    let of = |f: &dyn Fn(&status::Sample) -> f64| -> Vec<f64> {
        let skip = status.samples.len().saturating_sub(LONG);
        status.samples.iter().skip(skip).map(f).collect()
    };
    let percent = |n: f64| (n / 100.).clamp(0., 1.);
    let heat = |n: Option<f64>| ((n.unwrap_or(30.) - 30.) / 70.).clamp(0., 1.);
    // Traffic has no most, so the busiest moment is the top.
    let peak = |mut all: Vec<f64>| {
        let top = all.iter().copied().fold(10000., f64::max);
        all.iter_mut().for_each(|n| *n /= top);
        all
    };
    match stat {
        "cpu_usage" => of(&|s| percent(s.cpu)),
        "cpu_temp" => of(&|s| heat(s.temp)),
        "ram_used" | "ram_pct" => of(&|s| percent(s.memory)),
        "gpu_usage" => of(&|s| percent(s.gpu.unwrap_or(0.))),
        "gpu_temp" => of(&|s| heat(s.gpu_temp)),
        "gpu_vram" | "gpu_vram_used" => of(&|s| percent(s.vram.unwrap_or(0.))),
        "net_rx" => peak(of(&|s| s.down)),
        "net_tx" => peak(of(&|s| s.up)),
        _ => vec![],
    }
}

/// Whether a format shows the time of day, not only the date.
fn tells_time(format: &str) -> bool {
    format.split('%').skip(1).any(|part| {
        let rest = part.trim_start_matches(['-', '_', '0', 'E', 'O']);
        rest.starts_with(['H', 'I', 'M', 'S', 'R', 'T', 'X', 'c', 'r', 'k', 'l'])
    })
}

fn reading(status: &Status, stat: &str, o: &Options) -> (&'static str, String, f64) {
    let percent =
        |n: Option<u64>| n.map_or(("--".into(), 0.), |n| (format!("{n}%"), n as f64 / 100.));
    let traffic = || match o.str("interface") {
        "" => status.network,
        name => status.interfaces.get(name).copied(),
    };
    let rate = |n: Option<f64>| n.map_or("--".into(), |n| speed(o, n));
    let memory = |mib: u64| {
        if mib >= 1024 {
            format!("{:.1} GiB", mib as f64 / 1024.)
        } else {
            format!("{mib} MiB")
        }
    };
    let heat = |c: Option<f64>| {
        c.map_or(("--".into(), 0.), |c| {
            (format!("{c:.0}°C"), (c - 30.) / 70.)
        })
    };
    let vram = status
        .gpu
        .vram
        .map(|(used, all)| (used, used as f64 / all.max(1) as f64));
    // Bytes used or free, and which part of the disk that is.
    let space = status.disks.get(disk(o)).map(|&(all, free)| {
        let n = if stat.starts_with("disk_free") {
            free
        } else {
            all - free
        };
        (n, n / all)
    });
    let ((text, level), glyph) = match stat {
        "ram_used" => (
            (
                status.memory_used.map_or("--".into(), memory),
                status.memory.unwrap_or(0) as f64 / 100.,
            ),
            "memory",
        ),
        "ram_pct" => (percent(status.memory), "memory"),
        "swap_pct" => (percent(status.swap), "memory"),
        "cpu_temp" => (heat(status.cpu_temp), "cpu-temperature"),
        "cpu_freq" => (
            status.cpu_clock.map_or(("--".into(), 0.), |(now, most)| {
                (format!("{:.1} GHz", now / 1000.), now / most.max(1.))
            }),
            "cpu-usage",
        ),
        "gpu_temp" => (heat(status.gpu.temp), "cpu-temperature"),
        "gpu_usage" => (percent(status.gpu.busy.map(|n| n as u64)), "gpu-usage"),
        "gpu_vram" => (
            percent(vram.map(|(_, part)| (part * 100.).round() as u64)),
            "gpu-usage",
        ),
        "gpu_vram_used" => (
            vram.map_or(("--".into(), 0.), |(used, part)| {
                (memory(used / (1024 * 1024)), part)
            }),
            "gpu-usage",
        ),
        "disk_used_pct" | "disk_free_pct" => (
            percent(space.map(|(_, part)| (part * 100.).round() as u64)),
            "storage",
        ),
        "disk_used" | "disk_free" => (
            space.map_or(("--".into(), 0.), |(n, part)| {
                let text = if n >= 1e12 {
                    format!("{:.1} TB", n / 1e12)
                } else {
                    format!("{:.0} GB", n / 1e9)
                };
                (text, part)
            }),
            "storage",
        ),
        "net_rx" => ((rate(traffic().map(|n| n.0)), 0.), "download"),
        "net_tx" => ((rate(traffic().map(|n| n.1)), 0.), "upload"),
        "cpu_usage" => (percent(status.cpu), "cpu-usage"),
        _ => (("--".into(), 0.), "cpu-usage"),
    };
    (glyph, text, level.clamp(0., 1.))
}

/// What a stat's gauge shows: its glyph, the text and how full it is.
pub fn gauge(status: &Status, stat: &str) -> (&'static str, String, f64) {
    reading(status, stat, &Options(None))
}

impl<'a> Bar<'a> {
    fn cfg(&self) -> &'a look::Bar {
        self.settings.bars.get(self.output)
    }

    fn monitors(&self) -> impl Iterator<Item = &'a Value> + use<'a> {
        self.state["outputs"].as_array().into_iter().flatten()
    }

    fn widget(
        &self,
        c: &Canvas,
        id: &'a str,
        group: Option<&'a look::Group>,
        title_limit: f64,
    ) -> Option<Widget<'a>> {
        let (settings, status, cfg) = (self.settings, self.status, self.cfg());
        let (o, kind) = options(settings, id);
        if !o.on("enabled", true) {
            return None;
        }
        let vertical = cfg.position.vertical();
        let scale = cfg.scale * o.num("scale").unwrap_or(1.).clamp(0.2, 2.5);
        let text_scale = scale * cfg.font_scale * o.num("font_scale").unwrap_or(1.).clamp(0.2, 2.5);
        // In a shared capsule it has none of its own.
        let tiles = matches!(kind, "dock" | "taskbar").then(|| tiles(settings, cfg, &o, kind));
        let accent = settings
            .spec(o.str("color"))
            .unwrap_or(settings.role("primary"));
        let capsule = capsule(settings, cfg, &o, kind, accent)
            .filter(|_| group.is_none() && tiles.is_none());
        let shared = group.and_then(|g| settings.spec(&g.foreground));
        let foreground = settings
            .spec(o.str("color"))
            .or_else(|| {
                settings
                    .spec(o.str("capsule_foreground"))
                    .or(settings.spec(&cfg.capsule_foreground))
                    .filter(|_| capsule.is_some() || tiles.is_some())
            })
            .or(shared)
            .or(settings.spec(&cfg.color));
        let under = capsule.as_ref().and_then(|s| s.under);
        let clear = |color: u32| under.map_or(color, |under| readable(color, under, 4.5));
        // On a filled one the widget's colour is what it is filled with.
        let foreground = foreground.filter(|_| under.is_none());
        let on = under.map_or("on_surface", |_| "on_primary");
        let ink = clear(foreground.unwrap_or(settings.role(on)));
        let icon_ink = settings
            .spec(o.str("icon_color"))
            .or(shared.and(foreground))
            .or(settings.spec(&cfg.icon_color))
            .or(foreground)
            .or(capsule.as_ref().and_then(|s| s.icon))
            .or(under.map(|_| ink))
            .unwrap_or_else(|| {
                settings.role(match kind {
                    "control-center" => "primary",
                    "session" => "secondary",
                    _ => "on_surface",
                })
            });
        let icon_ink = clear(icon_ink);
        let muted = match under {
            Some(under) => style::mix(ink, under, 0.25),
            None => settings.role("on_surface_variant"),
        };
        let family = [o.str("font_family"), &cfg.font_family]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or(&settings.font_family);
        let weight = o
            .num("font_weight")
            .map_or(cfg.font_weight, |w| w as i32);
        let font = |size: f64| Font {
            family,
            size: size * text_scale,
            weight,
        };
        let body = if vertical { 13. } else { FONT_BODY };

        let glyph = |name: &str, color: u32| {
            let size = (GLYPH * scale).round();
            Piece {
                art: Art::Glyph(style::glyph(name), color),
                w: size,
                h: size,
                action: None,
            }
        };
        // Drawn for the widget, unless it should be a plain icon.
        let drawn = !plain(settings, cfg, id);
        let sketch = |w: f64, h: f64, draw: Sketch<'a>| Piece {
            art: Art::Own(draw),
            w: (w * scale).round(),
            h: (h * scale).round(),
            action: None,
        };
        let faint = style::alpha(ink, 0.35);
        let label = |text: &str, color: u32, max: Option<f64>| {
            let max = if vertical { Some(cfg.thickness) } else { max };
            let line = c.line(font(body), text, max);
            Piece {
                w: max.map_or(line.w, |m| line.w.min(m.ceil())),
                h: line.h,
                art: Art::Text(line, color),
                action: None,
            }
        };
        // A title in the room there is, moving through it if that is not enough.
        let title = |text: &str, color: u32, room: f64| {
            let mut piece = label(text, color, Some(room));
            let mode = o.str("title_scroll");
            let whole = c.line(font(body), text, None);
            if matches!(mode, "always" | "on_hover") && whole.w > room.ceil() {
                piece.art = Art::Roll {
                    cut: c.line(font(body), text, Some(room)),
                    whole,
                    text: text.into(),
                    color,
                    hover: mode == "on_hover",
                };
            }
            piece
        };
        // A glyph button, or the configured image in its place.
        let icon = |fallback: &str, own: &str, color: u32| {
            let path = o.str("custom_image");
            if !path.is_empty() {
                let path = if path.contains('/') {
                    settings::expand(path)
                } else {
                    settings::asset(path)
                };
                if draw::with_image(&path, |_| ()).is_some() {
                    let tint = o.on("custom_image_colorize", false).then_some(color);
                    return Piece {
                        art: Art::Picture(path, tint),
                        w: GLYPH * scale,
                        h: GLYPH * scale,
                        action: None,
                    };
                }
            }
            glyph(if own.is_empty() { fallback } else { own }, color)
        };
        // Whether it is drawn and no other icon was chosen for it.
        let own = |name: &str| {
            drawn && ["", name].contains(&o.str("glyph")) && o.str("custom_image").is_empty()
        };
        let button = |fallback: &str| icon(fallback, o.str("glyph"), icon_ink);

        // A key of a keyboard with letters on it, lit or not.
        let key = |text: &str, lit: bool| {
            let size = FONT_MINI * text_scale;
            let line = c.line(Font { family, size, weight: 700 }, text, None);
            let (base, accent) = (settings.role("surface_variant"), settings.role("primary"));
            let light = settings.role("on_surface");
            let (top, side, letters) = if let Some(under) = under.filter(|_| lit) {
                (ink, style::mix(ink, under, 0.5), readable(under, ink, 4.5))
            } else if lit {
                (accent, style::mix(accent, 0xff00_0000, 0.35), settings.role("on_primary"))
            } else {
                (style::mix(base, light, 0.1), style::mix(base, 0xff00_0000, 0.45), light)
            };
            let (w, h) = ((line.w + 9. * scale).max(17. * scale).round(), (18. * scale).round());
            let edge = style::alpha(light, 0.14);
            let letters = if lit { letters } else { style::alpha(letters, 0.75) };
            Piece {
                art: Art::Own(Box::new(move |c, rect| {
                    let [x, y, w, h] = art::key(c, rect, top, side, edge);
                    c.write(&line, x + (w - line.w) / 2., y + (h - line.h) / 2., letters);
                })),
                w,
                h,
                action: None,
            }
        };

        let monitor = self.monitors().find(|m| m["name"] == self.output);
        let windows = ui::windows(self.state);
        let app = |w: &Value| {
            App::for_window(self.apps, w["app_id"].as_str()?).and_then(|i| self.apps.get(i))
        };
        let done = |mut pieces: Vec<Piece<'a>>, gap: f64, limits: (f64, f64), dot: bool| {
            for piece in &mut pieces {
                match &mut piece.art {
                    Art::Glyph(_, color) | Art::Text(_, color) | Art::Roll { color, .. } => {
                        *color = clear(*color)
                    }
                    _ => (),
                }
            }
            if pieces.is_empty() && kind != "spacer" {
                return None;
            }
            let along = |p: &Piece| if vertical { p.h } else { p.w };
            let main =
                pieces.iter().map(along).sum::<f64>() + gap * pieces.len().saturating_sub(1) as f64;
            let cross = pieces
                .iter()
                .map(|p| if vertical { p.w } else { p.h })
                .fold(0., f64::max);
            let pad = if kind == "spacer" {
                0.
            } else {
                o.num("capsule_padding")
                    .unwrap_or(cfg.capsule_padding)
                    .clamp(0., 48.)
                    * scale
            };
            Some(Widget {
                id,
                kind,
                pieces,
                gap,
                scale,
                pad,
                main: main.clamp(limits.0, limits.1),
                cross,
                capsule,
                tiles,
                ink,
                dot,
                progress: None,
                spin: None,
                group,
            })
        };
        // How large the icons of applications are, from the bar's height or a size of their own.
        let fit = |follow: bool, own: f64| {
            let size = if follow {
                // Leaves room for the line below it.
                cfg.thickness * 0.6 * scale / cfg.scale
            } else {
                own * scale
            };
            size.min(cfg.thickness).round()
        };
        let (mut progress, mut spin) = (None, None);
        let (mut pieces, mut gap, mut limits, mut dot) = (vec![], SPACE_XS, (0., f64::MAX), false);
        match kind {
            "workspaces" => {
                gap = 4. * scale;
                let height =
                    (16. * scale * o.num("pill_scale").unwrap_or(1.).clamp(0.2, 2.)).round();
                // What a state is painted in, and what is written on that.
                let state = |key: &str, role: &str| {
                    let own = o.str(key).trim().replace('-', "_").to_ascii_lowercase();
                    match settings.spec(&own) {
                        Some(color) if style::ROLES.contains(&format!("on_{own}").as_str()) => {
                            (color, settings.role(&format!("on_{own}")))
                        }
                        Some(color) => {
                            let ink = settings.role("on_surface");
                            (color, super::generate::readable(ink, color, 4.5))
                        }
                        None => (settings.role(role), settings.role(&format!("on_{role}"))),
                    }
                };
                let colors = [
                    state("focused_color", "primary"),
                    state("occupied_color", "secondary"),
                    state("urgent_color", "error"),
                    state("empty_color", "on_surface_variant"),
                ];
                let lively = o.on("change_color_on_hover", true);
                let names = o.get("label_overrides").and_then(toml::Value::as_table);
                let all = o.on("show_all_outputs", false);
                // `minimal` and `underline` draw bare labels, sized like the bar's other text.
                // shortcut: focus_hint draws as regular pills, add its dots and app icon if someone uses it
                let style = o.str("style");
                let bare = matches!(style, "minimal" | "underline");
                let line = if style == "underline" {
                    o.num("underline_width").unwrap_or(2.) * scale
                } else {
                    0.
                };
                let spaces = self
                    .monitors()
                    .filter(|m| all || m["name"] == self.output)
                    .flat_map(|m| {
                        let list = m["occupied"].as_array().into_iter().flatten();
                        list.enumerate().map(move |(i, busy)| (m, i, busy))
                    });
                for (monitor, i, busy) in spaces {
                    let focused = monitor["focused"] == true || !o.on("focused_output_only", false);
                    let active = monitor["active"] == i;
                    let busy = *busy == true;
                    if o.on("hide_when_empty", false) && !busy && !active {
                        continue;
                    }
                    let (color, opacity) = match () {
                        _ if active => (colors[usize::from(!focused)], 1.),
                        _ if status.alerts.contains(&i) => (colors[2], 1.),
                        _ if busy => (colors[1], if bare { 1. } else { 0.24 }),
                        _ => (colors[3], if bare { 0.8 } else { 0.12 }),
                    };
                    let shown = o.on("show_labels", true)
                        && (busy || active || !o.on("labels_only_when_occupied", false));
                    let mut font = font(if bare { FONT_BODY } else { FONT_MINI });
                    if bare && active {
                        font.weight = font.weight.max(800);
                    }
                    let text = c.line(
                        font,
                        &if shown {
                            let number = (i + 1).to_string();
                            names
                                .and_then(|n| n.get(&number)?.as_str())
                                .map_or(number, Into::into)
                        } else {
                            String::new()
                        },
                        None,
                    );
                    let least = height
                        * if active {
                            o.num("active_pill_size").unwrap_or(2.2)
                        } else {
                            o.num("inactive_pill_size").unwrap_or(1.)
                        };
                    let w = match (bare, shown) {
                        (true, true) => height.max(text.w + 2. * SPACE_XS * scale),
                        (true, false) => height,
                        (false, true) => least.max(text.w + height * 0.6),
                        (false, false) => least,
                    };
                    let height = if bare {
                        (text.h.max(FONT_BODY * text_scale) + SPACE_XS * scale).round()
                    } else {
                        height
                    };
                    let fill = style::alpha(color.0, opacity);
                    pieces.push(Piece {
                        w: if vertical { height } else { w },
                        h: if vertical { w } else { height },
                        art: Art::Pill {
                            text,
                            fill: if bare { 0 } else { fill },
                            ink: if bare {
                                fill
                            } else if opacity < 1. {
                                color.0
                            } else {
                                color.1
                            },
                            line: (if active { line } else { 0. }, colors[0].0),
                            lively,
                            key: format!("{id}/{}/{i}", monitor["name"]),
                        },
                        action: Some(Action::Command(
                            json!({"cmd":"focus-workspace","index":i,"output":monitor["name"]}),
                        )),
                    });
                }
            }
            "taskbar" => {
                gap = o.num("item_spacing").unwrap_or(4.).clamp(0., 48.) * scale;
                let own = GLYPH * o.num("icon_scale").unwrap_or(1.).clamp(0.1, 2.);
                let size = fit(o.on("follow_bar_height", false), own);
                let dot = o.on("show_active_indicator", true).then(|| {
                    settings
                        .spec(o.str("active_indicator_color"))
                        .unwrap_or(settings.role("primary"))
                });
                let number = |key: &str, or: f64| o.num(key).unwrap_or(or);
                let (minimizes, lists) = (
                    o.on("click_minimizes", true),
                    o.str("group_click") != "cycle",
                );
                let middle = match o.str("middle_click") {
                    "none" => "",
                    set => set,
                };
                let items = taskbar::items(&o, self.apps, self.state, self.output);
                // Titles share what the icons leave, and go when that is too little for them.
                let pad = BUTTON * scale;
                let count = items.len() as f64;
                let icons = count * (size + gap + 3. * pad) - gap;
                let left = number("taskbar_max_width", 8192.) * scale - icons;
                let widest = number("window_title_max_width", 100.).clamp(10., 400.) * scale;
                let room = widest.min(left / count.max(1.)).floor();
                let same = o.on("same_width", false);
                let titled = o.on("show_window_title", false) && !vertical && room >= 24. * scale;
                for item in items {
                    let state = Open::of(&item.windows);
                    let app = item.app.and_then(|i| self.apps.get(i));
                    let text = match (item.windows.as_slice(), app) {
                        _ if !titled => None,
                        ([_, _, ..], Some(app)) => Some(app.name.clone()),
                        (all, _) => all.first().map(|w| ui::window_name(w)),
                    };
                    let title = text.map(|text| c.line(font(body), &text, Some(room)));
                    let opacity = match state {
                        Open::Focused => number("active_opacity", 1.),
                        _ => number("inactive_opacity", 1.),
                    };
                    let long = size
                        + title.as_ref().map_or(2. * pad, |line| {
                            3. * pad + if same { room } else { line.w.min(room).ceil() }
                        });
                    pieces.push(Piece {
                        w: if vertical { size } else { long },
                        h: if vertical { long } else { size },
                        art: Art::Button {
                            app,
                            glyph: None,
                            size,
                            opacity: opacity.clamp(0., 1.),
                            state,
                            line: dot.filter(|_| state == Open::Focused),
                            title,
                            count: item.windows.len(),
                        },
                        action: Some(Action::Task(taskbar::Task {
                            widget: id.into(),
                            app: item.app,
                            windows: item.windows.iter().filter_map(|w| w["id"].as_u64()).collect(),
                            minimizes,
                            lists,
                            middle: middle.into(),
                        })),
                    });
                }
            }
            "dock" => {
                gap = o.num("item_spacing").unwrap_or(4.).clamp(0., 48.) * scale;
                let own = o.num("icon_size").unwrap_or(GLYPH).clamp(8., 64.);
                let size = fit(o.on("follow_bar_height", true), own);
                let dock = settings.docks.get(self.output);
                let items = dock::items(settings, self.apps, windows, self.output);
                let long = size + 2. * BUTTON * scale;
                let (w, h) = if vertical { (size, long) } else { (long, size) };
                pieces.extend(items.iter().enumerate().map(|(i, item)| {
                    let state = Open::of(&item.windows);
                    let (opacity, role) = match state {
                        Open::Focused => (dock.active_opacity, "primary"),
                        _ => (dock.inactive_opacity, "secondary"),
                    };
                    Piece {
                        art: Art::Button {
                            app: item.app.and_then(|i| self.apps.get(i)),
                            glyph: None,
                            size,
                            opacity,
                            state,
                            line: (dock.show_dots && state != Open::No).then(|| settings.role(role)),
                            title: None,
                            count: 0,
                        },
                        w,
                        h,
                        action: Some(Action::Dock(i)),
                    }
                }));
                let launcher = || Piece {
                    art: Art::Button {
                        app: None,
                        glyph: Some(style::glyph(&dock.launcher_icon)),
                        size,
                        opacity: 1.,
                        state: Open::No,
                        line: None,
                        title: None,
                        count: 0,
                    },
                    w,
                    h,
                    action: Some(Action::Open("launcher")),
                };
                match dock.launcher_position.as_str() {
                    "start" => pieces.insert(0, launcher()),
                    "end" => pieces.push(launcher()),
                    _ => (),
                }
            }
            "active_window" => {
                let Some(w) = windows.iter().find(|w| w["focused"] == true) else {
                    if !o.on("show_empty_label", false) || vertical {
                        return None;
                    }
                    pieces.push(label("No window", muted, None));
                    return done(pieces, gap, limits, dot);
                };
                let size = o.num("icon_size").unwrap_or(FONT_BODY) * scale;
                let (min, max) = (
                    o.num("min_length").unwrap_or(80.) * scale,
                    (o.num("max_length").unwrap_or(260.) * scale).min(title_limit),
                );
                let display = o.str("display");
                if display != "text_only" || vertical {
                    pieces.push(match app(w).filter(|a| a.icon().is_some()) {
                        Some(a) => Piece {
                            art: Art::App(a),
                            w: size,
                            h: size,
                            action: None,
                        },
                        None => glyph("app-window", icon_ink),
                    });
                }
                if display != "icon_only" && !vertical {
                    let room = max - pieces.first().map_or(0., |p| p.w + SPACE_XS);
                    pieces.push(title(&ui::window_name(w), ink, room));
                }
                if !vertical {
                    limits = (min.min(max), max);
                }
            }
            "clock" => {
                let format = if vertical {
                    [o.str("vertical_format"), "{:%H}\n{:%M}"]
                } else {
                    [o.str("format"), "{:%H:%M}"]
                };
                let format = format.into_iter().find(|f| !f.is_empty()).unwrap();
                let text = style::time_in(format, o.str("timezone"));
                if vertical {
                    gap = 0.;
                    pieces.extend(text.lines().map(|line| label(line, ink, None)));
                } else {
                    if drawn {
                        let now = |f: &str| {
                            style::time_in(f, o.str("timezone")).parse::<f64>().unwrap_or(0.)
                        };
                        pieces.push(if tells_time(format) {
                            let hour = now("{:%H}") + now("{:%M}") / 60.;
                            let accent = clear(settings.role("primary"));
                            sketch(17., 17., Box::new(move |c, [x, y, w, h]| {
                                art::clock(c, x + w / 2., y + h / 2., w / 2., hour, icon_ink, accent)
                            }))
                        } else {
                            let day = c.line(
                                Font { family, size: 9.5 * scale, weight: 800 },
                                &style::time_in("{:%-d}", o.str("timezone")),
                                None,
                            );
                            let paper = settings.role("surface");
                            let head = settings.role("primary");
                            sketch(16., 17., Box::new(move |c, rect| {
                                let (x, y) = art::leaf(c, rect, icon_ink, head, icon_ink);
                                let ink = readable(paper, icon_ink, 4.5);
                                c.write(&day, x - day.w / 2., y - day.h / 2., ink);
                            }))
                        });
                    }
                    pieces.push(label(&text.replace('\n', " "), ink, None));
                }
            }
            "control-center" => pieces.push(button("paw")),
            "launcher" => pieces.push(button("search")),
            "den" => {
                let display = o.str("display");
                let words = o.str("label").trim();
                let words = if words.is_empty() { "Menu" } else { words };
                // There is no room for a title at the side.
                let text = !vertical && ["text", "both"].contains(&display);
                if display != "text" || !text {
                    let mut icon = button("wolf");
                    let own = o.num("icon_size").unwrap_or(16.).clamp(8., 64.);
                    let size = fit(o.on("follow_bar_height", true), own);
                    (icon.w, icon.h) = (size, size);
                    if let Art::Glyph(ch, color) = icon.art {
                        icon.art = Art::Own(Box::new(move |c, [x, y, w, h]| {
                            c.glyph(ch, w, x + w / 2., y + h / 2., color);
                        }));
                    }
                    pieces.push(icon);
                }
                if text {
                    pieces.push(label(words, ink, None));
                }
            }
            "session" => pieces.push(button("shutdown")),
            "settings" => pieces.push(button("settings")),
            "themes" if own("palette") =>
            {
                let colors = ["tertiary", "secondary", "primary"].map(|r| settings.role(r));
                let edge = under.map_or(settings.role("surface"), |_| ink);
                pieces.push(sketch(24., 14., Box::new(move |c, [x, y, w, h]| {
                    let r = h / 2.;
                    for (i, color) in colors.into_iter().enumerate() {
                        let x = x + w - r - (w - h) / 2. * i as f64;
                        art::disc(c, x, y + r, r, edge);
                        art::disc(c, x, y + r, r - 1.2, color);
                    }
                })));
            }
            "themes" => pieces.push(button("palette")),
            "wallpaper" if own("wallpaper-selector") => {
                let path = super::wallpapers::on_screen(settings, Some(&self.output.to_owned()));
                let (pictures, edge) = (self.pictures, style::alpha(icon_ink, 0.7));
                pieces.push(sketch(26., 17., Box::new(move |c, rect| {
                    let round = settings.radius(4.);
                    let there = pictures.and_then(|p| p.draw(c, &path, rect, [round; 4]));
                    if there != Some(true) {
                        art::hills(c, rect, round);
                    }
                    c.border(rect, [round; 4], 1.2, edge);
                })));
            }
            "wallpaper" => pieces.push(button("wallpaper-selector")),
            "clipboard" if own("clipboard") => {
                let (count, color) = status.clips;
                let paper = under.unwrap_or(settings.role("surface"));
                let clip = clear(settings.role("primary"));
                pieces.push(sketch(18., 19., Box::new(move |c, rect| {
                    art::sheets(c, rect, count, color.unwrap_or(icon_ink), paper, clip)
                })));
            }
            "clipboard" => pieces.push(button("clipboard")),
            "screenshot" => pieces.push(button("screenshot")),
            "custom_button" => {
                pieces.push(button("circuit-pushbutton"));
                if !o.str("label").is_empty() && !vertical {
                    pieces.push(label(o.str("label"), ink, None));
                }
            }
            "theme_mode" if o.str("symbol") == "contrast" => pieces.push(glyph(
                "theme-mode",
                if settings.light {
                    settings.role("primary")
                } else {
                    icon_ink
                },
            )),
            "theme_mode" => {
                let back = under.unwrap_or(settings.role("surface"));
                pieces.push(if settings.light {
                    let warm = readable(0xffe8_9a1c, back, 2.);
                    sketch(20., 20., Box::new(move |c, [x, y, w, h]| {
                        art::sun(c, x + w / 2., y + h / 2., w / 2., 1., warm)
                    }))
                } else {
                    glyph("moon-stars", readable(0xffc6_cdf7, back, 2.))
                });
            }
            "nightlight" | "caffeine" => {
                let (name, on) = match (kind, settings.night, status.caffeine) {
                    ("caffeine", _, true) => ("caffeine-on", true),
                    ("caffeine", ..) => ("caffeine-off", false),
                    (_, [_, true], _) => ("nightlight-forced", true),
                    (_, [true, _], _) => ("nightlight-on", true),
                    _ => ("nightlight-off", false),
                };
                if o.on("hide_when_off", false) && !on {
                    return None;
                }
                // Coffee and lamplight are warm.
                let warm = drawn.then_some(0xfff0_b060);
                let back = settings.role("surface");
                let warm = warm.map(|color| readable(color, back, 2.));
                let shine = settings.spec(o.str("active_color")).or(warm).filter(|_| on);
                pieces.push(glyph(name, shine.unwrap_or(icon_ink)));
            }
            "privacy" => {
                gap = o.num("icon_spacing").unwrap_or(SPACE_XS) * scale;
                let active = settings
                    .spec(o.str("active_color"))
                    .unwrap_or(settings.role("primary"));
                let idle = settings
                    .spec(o.str("inactive_color"))
                    .unwrap_or(settings.role("outline"));
                if let Some(r) = &status.recording {
                    let mut dot = glyph("player-record-filled", settings.role("error"));
                    dot.action = Some(Action::Message("record-stop"));
                    pieces.push(dot);
                    if !vertical {
                        let n = r.since.elapsed().as_secs();
                        pieces.push(label(&format!("{}:{:02}", n / 60, n % 60), ink, None));
                    }
                }
                for (users, (_, name, _)) in status.privacy.iter().zip(super::privacy::SENSES) {
                    if !users.is_empty() && drawn {
                        let (glyph, active) = (style::glyph(name), clear(active));
                        let size = GLYPH * scale * 0.82;
                        pieces.push(sketch(22., 22., Box::new(move |c, [x, y, w, h]| {
                            let (x, y) = (x + w / 2., y + h / 2.);
                            art::disc(c, x, y, w / 2., style::alpha(active, 0.22));
                            c.glyph(glyph, size, x, y, active);
                        })));
                    } else if !users.is_empty() || !o.on("hide_inactive", false) {
                        pieces.push(glyph(name, if users.is_empty() { idle } else { active }));
                    }
                }
            }
            "drives" => {
                if status.drives.is_empty() {
                    return None;
                }
                if own("device-usb") {
                    // One for each, as full as it is.
                    for drive in status.drives.iter().take(3) {
                        let space = drive.mount.as_ref().and_then(|m| status.disks.get(m));
                        let full = space.map(|(all, free)| (all - free) / all);
                        let tight = full.is_some_and(|n| n > 0.9);
                        let fill = clear(settings.role(if tight { "error" } else { "primary" }));
                        pieces.push(sketch(27., 13., Box::new(move |c, rect| {
                            art::stick(c, rect, full, fill, icon_ink)
                        })));
                    }
                } else {
                    pieces.push(button("device-usb"));
                }
                if o.on("show_count", false) {
                    pieces.push(label(&status.drives.len().to_string(), ink, None));
                }
            }
            "power_profile" => {
                let (name, title, role) =
                    match status.devices[devices::Panel::Power as usize].as_str() {
                        "performance" => ("performance", "Performance", "error"),
                        "power-saver" => ("powersaver", "Power Saver", "tertiary"),
                        _ => ("balanced", "Balanced", "primary"),
                    };
                let tint = o.on("tint", false).then(|| settings.role(role));
                if drawn {
                    let part = match name {
                        "performance" => 0.88,
                        "powersaver" => 0.12,
                        _ => 0.5,
                    };
                    let color = clear(settings.role(role));
                    let zones = [0, 1, 2].map(|i| {
                        let here = (part * 3.) as usize == i;
                        if here { color } else { faint }
                    });
                    pieces.push(sketch(24., 13., Box::new(move |c, [x, y, w, h]| {
                        art::dial(c, x + w / 2., y + h, w / 2., part, &zones, icon_ink)
                    })));
                } else {
                    pieces.push(glyph(name, tint.unwrap_or(icon_ink)));
                }
                if o.on("show_label", false) && !vertical {
                    pieces.push(label(title, tint.unwrap_or(ink), None));
                }
            }
            "network" => {
                let mode = o.str("vpn_status");
                let named = o.on("show_label", true) && !vertical;
                let vpn_named = o.on("show_vpn_label", false) && named;
                let net = status.online.as_ref().filter(|n| n.ok);
                let vpn = net
                    .and_then(|n| n.vpns.iter().find(|v| v.2))
                    .filter(|_| mode != "hidden");
                let name = |text: &str| label(text, ink, Some(NAME * text_scale));
                if vpn.is_none() || mode == "both" {
                    let art = match status.radios[0] {
                        _ if net.is_some_and(feed::Network::wired) => "network",
                        Some(false) => "wifi-off",
                        _ => "wifi",
                    };
                    let near = net.and_then(|n| n.aps.iter().find(|a| a.active));
                    pieces.push(match near.filter(|_| drawn && art == "wifi") {
                        Some(ap) => {
                            let level = (ap.signal as f64 / 75.).clamp(0.2, 1.);
                            sketch(18., 16., Box::new(move |c, rect| {
                                art::signal(c, rect, level, icon_ink)
                            }))
                        }
                        None => glyph(art, icon_ink),
                    });
                    pieces.extend(net.filter(|_| named).map(|n| name(n.label())));
                }
                if let Some((title, ..)) = vpn {
                    pieces.push(glyph("shield-check", icon_ink));
                    if vpn_named {
                        pieces.push(name(title));
                    } else if mode != "both" {
                        pieces.extend(net.filter(|_| named).map(|n| name(n.label())));
                    }
                }
            }
            "bluetooth" => {
                let off = status.radios[1] == Some(false);
                let on = |d: &&feed::Device| d.connected;
                let device = status
                    .paired
                    .as_ref()
                    .and_then(|b| b.devices.iter().find(on));
                let (alone, pictured, named) = (
                    o.on("hide_when_no_connected_device", false),
                    o.on("show_glyph", true),
                    o.on("show_label", false),
                );
                let text = device.filter(|_| named && !vertical);
                if off && o.on("hide_when_adapter_off", false) || alone && device.is_none() {
                    return None;
                }
                let own = device.filter(|_| drawn && !off);
                if let Some(d) = own.filter(|_| pictured || text.is_none()) {
                    // The device itself, in a ring as full as its battery.
                    let glyph = style::glyph(super::pages::kind(&d.icon, &d.name));
                    let (level, size) = (d.battery, GLYPH * scale);
                    let accent = clear(settings.role(match level {
                        Some(0..=20) => "error",
                        _ => "primary",
                    }));
                    let wide = if level.is_some() { 18. } else { GLYPH };
                    pieces.push(sketch(wide, wide, Box::new(move |c, [x, y, w, h]| {
                        let (x, y) = (x + w / 2., y + h / 2.);
                        let Some(level) = level else {
                            c.glyph(glyph, size, x, y, icon_ink);
                            return;
                        };
                        let thick = (w * 0.09).max(1.5);
                        c.ring(x, y, w / 2., thick, 1., faint);
                        c.ring(x, y, w / 2., thick, level as f64 / 100., accent);
                        c.glyph(glyph, size * 0.6, x, y, icon_ink);
                    })));
                } else if pictured || text.is_none() {
                    pieces.push(glyph(
                        match device {
                            _ if off => "bluetooth-off",
                            Some(_) => "bluetooth-connected",
                            None => "bluetooth",
                        },
                        icon_ink,
                    ));
                }
                pieces.extend(text.map(|d| label(&d.name, ink, Some(NAME * text_scale))));
            }
            "notifications" => {
                if status.unread == 0 && o.on("hide_when_no_unread", false) {
                    return None;
                }
                let waiting = status.unread > 0 && !status.dnd;
                let badge = o.str("badge");
                let text = match status.unread {
                    n if n > 99 => "99+".into(),
                    n => n.to_string(),
                };
                let name = match () {
                    _ if status.dnd => "bell-off",
                    _ if waiting && drawn && badge != "none" => "bell-ringing",
                    _ => "bell",
                };
                if drawn && waiting && !matches!(badge, "none" | "dot") {
                    // The number hangs on the bell.
                    let size = 9.5 * scale;
                    let line = c.line(Font { family, size, weight: 800 }, &text, None);
                    let (fill, on) = match under {
                        Some(under) => (ink, readable(under, ink, 4.5)),
                        None => (settings.role("error"), settings.role("on_error")),
                    };
                    let (bell, big) = (style::glyph(name), GLYPH * scale);
                    let high = 13. * scale;
                    let long = (line.w + 6. * scale).max(high);
                    let mut piece = sketch(0., 21., Box::new(move |c, [x, y, w, h]| {
                        c.glyph(bell, big, x + big / 2., y + h - big / 2., icon_ink);
                        c.fill([x + w - long, y, long, high], [high / 2.; 4], fill);
                        c.write(&line, x + w - (long + line.w) / 2., y + (high - line.h) / 2., on);
                    }));
                    piece.w = (big * 0.55 + long).round();
                    pieces.push(piece);
                    return done(pieces, gap, limits, false);
                }
                pieces.push(glyph(name, icon_ink));
                match badge {
                    "none" => (),
                    "" | "count" if waiting => {
                        pieces.push(label(&text, settings.role("primary"), None));
                    }
                    _ => dot = waiting,
                }
            }
            "rougarou_layout" => {
                let name = monitor.and_then(|m| m["layout"].as_str())?;
                let text = o.on("show_label", true) && !vertical;
                if drawn && (o.on("show_glyph", true) || !text) {
                    pieces.push(sketch(22., 14., Box::new(move |c, rect| {
                        art::tiles(c, rect, name, icon_ink, faint)
                    })));
                } else if o.on("show_glyph", true) || !text {
                    pieces.push(glyph(
                        match name {
                            "scrolling" => "layout-columns",
                            "dwindle" => "layout-dashboard",
                            "master_stack" => "layout-sidebar",
                            "monocle" => "square",
                            "floating" => "app-window",
                            _ => "layout",
                        },
                        icon_ink,
                    ));
                }
                if text {
                    pieces.push(label(name, ink, None));
                }
            }
            "volume" => {
                let input = o.str("device") == "input";
                if input && o.on("hide_when_inactive", false) && status.privacy[0].is_empty() {
                    return None;
                }
                let level = status.levels[usize::from(input)];
                let shown = level.unwrap_or(Level {
                    percent: 0,
                    muted: true,
                });
                let warning = level.filter(|l| l.muted).map(|_| {
                    settings
                        .spec(o.str("mute_color"))
                        .unwrap_or(settings.role("error"))
                });
                if o.on("show_glyph", true) {
                    let own = if shown.muted || shown.percent == 0 {
                        "mute_glyph"
                    } else {
                        "glyph"
                    };
                    pieces.push(icon(
                        volume_glyph(shown, input),
                        o.str(own),
                        warning.unwrap_or(icon_ink),
                    ));
                }
                if drawn && !vertical {
                    let part = if shown.muted { 0. } else { f64::from(shown.percent) / 100. };
                    let color = clear(warning.unwrap_or(settings.role("primary")));
                    pieces.push(sketch(14., 11., Box::new(move |c, rect| {
                        art::bars(c, rect, 4, part, color)
                    })));
                }
                if o.on("show_label", true) {
                    pieces.push(label(
                        &format!("{}%", shown.percent),
                        warning.unwrap_or(ink),
                        None,
                    ));
                }
            }
            "brightness" => {
                let level = status.levels[2];
                if level.is_none() && !o.on("show_when_unavailable", false) {
                    return None;
                }
                if o.on("show_glyph", true) {
                    pieces.push(match level.filter(|_| drawn) {
                        Some(level) => {
                            let part = f64::from(level.percent) / 100.;
                            sketch(20., 20., Box::new(move |c, [x, y, w, h]| {
                                art::sun(c, x + w / 2., y + h / 2., w / 2., part, icon_ink)
                            }))
                        }
                        None => glyph("brightness-high", icon_ink),
                    });
                }
                if o.on("show_label", true) {
                    let text = level.map_or("--".into(), |l| format!("{}%", l.percent));
                    pieces.push(label(&text, ink, None));
                }
            }
            "battery" => {
                let n = status.battery?;
                let warning = (n <= settings.battery_low && settings.battery_low > 0).then(|| {
                    settings
                        .spec(o.str("warning_color"))
                        .unwrap_or(settings.role("error"))
                });
                let plugged = !matches!(status.charge.as_str(), "" | "Discharging" | "Unknown");
                let full = status.charge == "Full" || plugged && n == 100;
                if plugged && o.on("hide_when_plugged", false)
                    || full && o.on("hide_when_full", false)
                {
                    return None;
                }
                let icon = glyph(
                    match n {
                        0..=12 => "battery-0",
                        13..=37 => "battery-1",
                        38..=62 => "battery-2",
                        63..=87 => "battery-3",
                        _ => "battery-4",
                    },
                    warning.unwrap_or(icon_ink),
                );
                if o.str("display_mode") != "none" && drawn {
                    let part = f64::from(n as u32) / 100.;
                    let good = settings.role(if plugged { "tertiary" } else { "primary" });
                    let (fill, edge) = (clear(warning.unwrap_or(good)), warning.unwrap_or(icon_ink));
                    let bolt = plugged.then(|| style::glyph("bolt"));
                    pieces.push(sketch(25., 13., Box::new(move |c, rect| {
                        let edge = style::alpha(edge, 0.8);
                        art::battery(c, rect, part, fill, edge, 0);
                        if let Some(bolt) = bolt {
                            let [x, y, w, h] = rect;
                            c.glyph(bolt, h * 0.9, x + w * 0.45, y + h / 2., icon_ink);
                        }
                    })));
                } else if o.str("display_mode") != "none" {
                    pieces.push(icon);
                }
                if o.on("show_label", true) {
                    let flow = status.flow.as_ref();
                    let text = match o.str("label_content") {
                        "time" => flow.and_then(|f| f.minutes).map(|m| {
                            format!("{}:{:02}", m / 60, m % 60)
                        }),
                        "rate" => flow.map(|f| format!("{:.1} W", f.watts)),
                        _ => None,
                    };
                    // Until it is known, and while the battery rests, there is always the charge.
                    let text = text.unwrap_or_else(|| format!("{n}%"));
                    pieces.push(label(&text, warning.unwrap_or(ink), None));
                }
            }
            "media" => {
                let track = status.media.as_ref();
                if track.is_none() && o.on("hide_when_no_media", false)
                    || !track.is_some_and(|t| t.playing) && o.on("hide_when_idle", false)
                {
                    return None;
                }
                let color = if track.is_some_and(|t| t.playing) {
                    ink
                } else {
                    muted
                };
                let art = track
                    .and_then(|t| t.art.as_deref())
                    .filter(|p| draw::with_image(p, |_| ()).is_some());
                let only = vertical || o.on("album_art_only", false);
                if !o.on("hide_album_art", false) || vertical {
                    pieces.push(match art {
                        Some(path) => {
                            // A record is a little larger than the cover in its middle.
                            let size =
                                o.num("art_size").unwrap_or(16.) * scale * if drawn { 1.25 } else { 1. };
                            Piece {
                                art: Art::Picture(path.into(), None),
                                w: size,
                                h: size,
                                action: None,
                            }
                        }
                        None => glyph(if track.is_some() { "disc" } else { "music-off" }, muted),
                    });
                }
                if !only {
                    let text = track.map_or("Nothing Playing".into(), |t| {
                        t.label(o.on("hide_artist", false), o.on("artist_first", false))
                    });
                    let (min, max) = (
                        o.num("min_length").unwrap_or(80.) * scale,
                        (o.num("max_length").unwrap_or(220.) * scale).min(title_limit),
                    );
                    let room = max - pieces.first().map_or(0., |p| p.w + SPACE_XS);
                    pieces.push(title(&text, color, room));
                    limits = (min.min(max), max);
                }
                if o.on("rotate_album_art", false) && art.is_some() {
                    // From where the song is, so it stays put while paused.
                    spin = track.map(|t| (t.elapsed() % TURN / TURN, t.playing));
                }
                if o.on("show_progress", false) && !o.on("album_art_only", false) {
                    progress = track.filter(|t| t.length > 0.).map(|t| {
                        let left = t.length - t.elapsed();
                        (t.elapsed() / t.length, t.playing.then_some(left))
                    });
                }
            }
            "sysmon" => {
                gap = SPACE_XS * scale;
                let stat = Some(o.str("stat")).filter(|s| !s.is_empty()).unwrap_or("cpu_usage");
                let (name, text, level) = reading(
                    status,
                    stat,
                    &o,
                );
                let alarm = settings
                    .spec(o.str("highlight_color"))
                    .unwrap_or(settings.role("error"));
                let ink = style::mix(ink, alarm, strain(settings, status, stat, &o));
                let mut head = vec![];
                if o.on("show_glyph", true) {
                    head.push(button(name));
                }
                if !o.str("custom_label").is_empty() && !vertical {
                    head.push(label(o.str("custom_label"), ink, None));
                }
                let seen = if o.str("visualization") == "graph" && !vertical {
                    past(status, stat)
                } else {
                    vec![]
                };
                if seen.len() > 1 {
                    pieces.push(sketch(34., 15., Box::new(move |c, [x, y, w, h]| {
                        let step = w / (seen.len() - 1) as f64;
                        let points: Vec<_> = seen
                            .iter()
                            .enumerate()
                            .map(|(i, n)| (x + step * i as f64, y + (h - 2.) * (1. - n) + 1.))
                            .collect();
                        c.fill([x, y + h - 1., w, 1.], [0.; 4], faint);
                        c.plot(&points, y + h, 1.5, ink);
                    })));
                } else if o.str("visualization") == "ring" && !vertical {
                    pieces.push(sketch(16., 16., Box::new(move |c, [x, y, w, h]| {
                        let (x, y) = (x + w / 2., y + h / 2.);
                        c.ring(x, y, w / 2., w * 0.2, 1., style::alpha(ink, 0.25));
                        c.ring(x, y, w / 2., w * 0.2, level, ink);
                    })));
                } else if o.str("visualization") != "none" && !vertical {
                    let base = FONT_BODY * scale;
                    let stem = (base * if head.is_empty() { 1.2 } else { 0.85 }).round();
                    pieces.push(Piece {
                        art: Art::Gauge(level, ink),
                        w: (base * 0.3).round().max(3.),
                        h: stem,
                        action: None,
                    });
                }
                if o.on("show_value", true) {
                    let text = if o.on("label_show_units", true) || text == "--" {
                        &text
                    } else {
                        text.trim_end_matches(|c: char| !c.is_ascii_digit())
                    };
                    let mut value = label(text, ink, None);
                    if !vertical {
                        let least = o.num("label_min_width").unwrap_or(0.) * scale;
                        value.w = value.w.max(least);
                    }
                    pieces.push(value);
                }
                if o.str("glyph_position") == "after" {
                    pieces.reverse();
                    pieces.extend(head);
                } else {
                    pieces.splice(..0, head);
                }
            }
            "weather" => {
                let now = self.weather.filter(|_| settings.weather.enabled).map(|w| {
                    (
                        w.now(settings),
                        w.doc["current"]["weather_code"].as_i64().unwrap_or(-1),
                    )
                });
                let day = self.weather.is_none_or(|w| w.doc["current"]["is_day"] != 0);
                let sky = now.as_ref().filter(|n| drawn && n.1 >= 0);
                let sky = sky.map(|n| {
                    // As pale as it may be on a light bar.
                    let back = under.unwrap_or(settings.role("surface"));
                    readable(art::weather(n.1, day), back, 2.)
                });
                pieces.push(glyph(
                    now.as_ref().map_or("weather-cloud", |n| n.0.0),
                    sky.unwrap_or(icon_ink),
                ));
                let (warm, sky) = (
                    o.on("show_temperature", true),
                    o.on("show_condition", true),
                );
                let text = match now {
                    _ if !settings.weather.enabled => "Weather off".into(),
                    _ if !super::feed::located(settings) => "No location".into(),
                    Some(((_, degrees), code)) if sky => {
                        let sky = super::feed::Weather::describe(code, true);
                        if warm {
                            format!("{degrees} {sky}")
                        } else {
                            sky.to_string()
                        }
                    }
                    Some(((_, degrees), _)) if warm => degrees,
                    Some(_) => String::new(),
                    None => "--".into(),
                };
                if !vertical && !text.is_empty() {
                    let max = o.num("max_length").unwrap_or(160.) * scale;
                    let room = max - pieces[0].w - SPACE_XS;
                    pieces.push(label(&text, ink, Some(room.max(1.))));
                }
            }
            "keyboard_layout" => {
                let keyboard = &self.state["keyboard"];
                let several = keyboard["layouts"].as_array().is_none_or(|l| l.len() > 1);
                if !several && o.on("hide_when_single_layout", false) {
                    return None;
                }
                let name = keyboard["layout"].as_str()?;
                let short = o.str("display") == "short";
                let plain = matches!(o.str("glyph"), "" | "keyboard") && o.str("custom_image").is_empty();
                let cap = drawn && plain && o.on("show_glyph", true);
                if cap {
                    pieces.push(key(&brief(name), false));
                } else if o.on("show_glyph", true) {
                    pieces.push(button("keyboard"));
                }
                // A key already has the short name on it.
                if o.on("show_label", true) && !(cap && short) {
                    pieces.push(label(&if short { brief(name) } else { name.into() }, ink, None));
                }
            }
            "lock_keys" => {
                if !drawn {
                    pieces.push(glyph("lock", icon_ink));
                }
                let full = o.str("display") == "full" && !vertical;
                let hide = o.on("hide_when_off", false);
                for (name, short, long, default) in [
                    ("caps_lock", "C", "Caps", true),
                    ("num_lock", "N", "Num", true),
                    ("scroll_lock", "S", "Scroll", false),
                ] {
                    let on = self.state["keyboard"][name] == true;
                    if o.on(&format!("show_{name}"), default) && (on || !hide) {
                        if drawn {
                            pieces.push(key(if full { long } else { short }, on));
                            continue;
                        }
                        pieces.push(label(
                            if full { long } else { short },
                            if on {
                                settings.role("primary")
                            } else {
                                muted
                            },
                            None,
                        ));
                    }
                }
                if hide && pieces.len() == usize::from(!drawn) {
                    return None;
                }
            }
            "tray" => {
                gap = SPACE_XS * scale;
                let hidden: Vec<&str> = o
                    .get("hidden")
                    .and_then(toml::Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(toml::Value::as_str)
                    .collect();
                let size = GLYPH * scale;
                pieces.extend(self.tray.shown(&hidden, !o.on("hide_passive", true)).map(
                    |(item, _)| Piece {
                        art: Art::Tray(&item.id),
                        w: size,
                        h: size,
                        action: Some(Action::Tray(item.id.clone())),
                    },
                ));
            }
            "audio_visualizer" => {
                if status.sound.is_none() && !o.on("show_when_idle", false) {
                    return None;
                }
                let levels = status.sound.unwrap_or_default();
                let flags = [("mirrored", true), ("reversed", false), ("centered", true)]
                    .map(|(name, default)| o.on(name, default));
                let bands = o.num("bands").unwrap_or(16.) as usize;
                let color = |name: &str| {
                    let role = under.map_or(settings.role("primary"), |_| ink);
                    let own = settings.spec(o.str(name)).filter(|_| under.is_none());
                    clear(own.unwrap_or(role))
                };
                let colors = (color("color_1"), color("color_2"));
                let long = o.num("width").unwrap_or(56.).clamp(8., 2048.);
                let (w, h) = if vertical { (20., long) } else { (long, 20.) };
                pieces.push(sketch(w, h, Box::new(move |c, rect| {
                    art::wave(c, rect, &levels, bands, flags, colors, vertical)
                })));
            }
            "text" => pieces.push(label(
                o.get("text")
                    .and_then(toml::Value::as_str)
                    .filter(|t| !t.is_empty())?,
                ink,
                None,
            )),
            "spacer" => limits.0 = o.num("length").unwrap_or(20.) * scale,
            _ => return None,
        }
        done(pieces, gap, limits, dot).map(|w| Widget {
            progress,
            spin,
            ..w
        })
    }

    pub fn draw(&self, c: &Canvas, place: &Place, motion: &mut Motion, hits: &mut Vec<Hit>) {
        let (settings, cfg) = (self.settings, self.cfg());
        let body = place.body(c.w.into(), c.h.into());
        chrome(
            c,
            settings,
            body,
            cfg.radii(),
            cfg.background_opacity,
            cfg.shadow.then_some(&settings.shadow),
            (&cfg.border, cfg.border_width),
        );

        let vertical = cfg.position.vertical();
        let mut lanes = cfg.capsules().map(|ids| {
            ids.filter_map(|(id, group)| self.widget(c, id, group, f64::MAX))
                .collect::<Vec<_>>()
        });
        // A dock that moved here without a widget for it goes before the title, whose length changes.
        let placed = || cfg.lanes().into_iter().flatten().any(|id| kind(settings, id) == "dock");
        if settings.dock && settings.dock_in_bar(self.output) && !placed() {
            let title = |w: &Widget| w.kind == "active_window" && w.group.is_none();
            let at = lanes[0].iter().position(title).unwrap_or(lanes[0].len());
            lanes[0].splice(at..at, self.widget(c, "dock", None, f64::MAX));
        }
        let same = |a: &Widget, b: &Widget| match (a.group, b.group) {
            (Some(a), Some(b)) => std::ptr::eq(a, b),
            _ => false,
        };
        // Whether the first widget is the last one along the bar.
        let backwards = |g: &look::Group| g.accordion && g.accordion_direction == "start";
        for run in lanes.iter_mut().flat_map(|lane| lane.chunk_by_mut(same)) {
            if run[0].group.is_some_and(backwards) {
                run.rotate_left(1);
            }
        }
        let gap = |a: &Widget, b: &Widget| match a.group.filter(|_| same(a, b)) {
            // Spacers are the gap: nothing is added around them.
            _ if a.kind == "spacer" || b.kind == "spacer" => 0.,
            Some(g) => g.widget_spacing.unwrap_or(cfg.widget_spacing) * cfg.scale,
            None => cfg.widget_spacing * cfg.scale,
        };
        let natural = |run: &[Widget]| {
            run.iter().map(extent).sum::<f64>()
                + run.windows(2).map(|w| gap(&w[0], &w[1])).sum::<f64>()
        };
        let padding = |run: &[Widget]| run[0].group.map_or(0., |g| g.padding * cfg.scale);
        // How long the widgets of a capsule are, as far as it is `open`.
        let shown = |run: &[Widget], open: f64| {
            let lone = match run[0].group {
                Some(g) if backwards(g) => extent(&run[run.len() - 1]),
                _ => extent(&run[0]),
            };
            lone + (natural(run) - lone) * open
        };
        // Where every capsule or widget goes, from the start of its lane, and how long the lane is.
        let arrange = |lane: &[Widget], open: &dyn Fn(&look::Group) -> f64| {
            let (mut at, mut spots, mut last) = (0., vec![], None::<&Widget>);
            for run in lane.chunk_by(same) {
                at += last.map_or(0., |w| gap(w, &run[0]));
                let length = shown(run, run[0].group.map_or(1., open)) + 2. * padding(run);
                spots.push((at, length));
                at += length;
                last = run.last();
            }
            (spots, at)
        };
        let (from, total) = if vertical {
            (body[1], body[3])
        } else {
            (body[0], body[2])
        };
        let first = from + cfg.padding;
        let starts = |[_, center, end]: [f64; 3]| {
            [
                first,
                from + ((total - center) / 2.).round(),
                from + total - cfg.padding - end,
            ]
        };
        let key = |g: &look::Group| format!("group/{}/open", g.id);
        let now = |motion: &Motion, g: &look::Group| match g.accordion {
            true => motion.at(&key(g)).unwrap_or(0.),
            false => 1.,
        };
        // Capsules open under the pointer, which is where they were until now.
        let mut placed = lanes
            .each_ref()
            .map(|lane| arrange(lane, &|g| now(motion, g)));
        // Give up optional titles before the clock cuts into a neighbouring widget.
        if !vertical && placed[1].1 > 0. {
            let middle = starts(placed.each_ref().map(|p| p.1))[1];
            let spacing = cfg.widget_spacing * cfg.scale;
            for (i, room) in [
                (0, middle - first),
                (2, from + total - cfg.padding - middle - placed[1].1),
            ] {
                let mut excess = placed[i].1 + spacing - room;
                if excess <= 0. {
                    continue;
                }
                for widget in &mut lanes[i] {
                    if !matches!(widget.kind, "active_window" | "media") || widget.group.is_some() {
                        continue;
                    }
                    let old = widget.main;
                    let limit = (old - excess).floor();
                    let readable = 4. * FONT_BODY * widget.scale;
                    if widget.pieces.len() == 2 && limit < widget.pieces[0].w + readable {
                        widget.pieces.truncate(1);
                        widget.main = widget.pieces[0].w;
                    } else if limit >= readable
                        && let Some(short) = self.widget(c, widget.id, None, limit)
                    {
                        *widget = short;
                    }
                    excess -= old - widget.main;
                    if excess <= 0. {
                        break;
                    }
                }
                // Tighten workspace spacing without cutting into the numbers.
                for w in lanes[i].iter_mut().filter(|w| w.kind == "workspaces" && w.group.is_none()) {
                    if excess <= 0. {
                        break;
                    }
                    let count = w.pieces.len() as f64;
                    let gap = (excess / (count - 1.).max(1.)).min(w.gap / 2.);
                    w.gap -= gap;
                    w.main -= gap * (count - 1.);
                    excess -= gap * (count - 1.);
                    let trim = (excess / count).ceil();
                    for p in &mut w.pieces {
                        if let Art::Pill { text, .. } = &p.art {
                            let min = (text.w + 4. * w.scale).max(FONT_MINI * w.scale);
                            let cut = trim.min((p.w - min).max(0.));
                            p.w -= cut;
                            w.main -= cut;
                            excess -= cut;
                        }
                    }
                }
                placed[i] = arrange(&lanes[i], &|g| now(motion, g));
            }
        }
        let origins = starts(placed.each_ref().map(|p| p.1));
        for ((lane, (spots, _)), origin) in lanes.iter().zip(&placed).zip(origins) {
            for (run, (at, length)) in lane.chunk_by(same).zip(spots) {
                if let Some(g) = run[0].group.filter(|g| g.accordion) {
                    let area = turn(vertical, body, origin + at, 0., *length, cfg.thickness);
                    let on = within(area, self.pointer);
                    motion.ease(&key(g), f64::from(u8::from(on)), style::ANIM_NORMAL);
                }
            }
        }
        let placed = lanes
            .each_ref()
            .map(|lane| arrange(lane, &|g| now(motion, g)));
        let lengths = placed.each_ref().map(|p| p.1);
        let origins = starts(lengths);
        let ([_, middle, last], center) = (origins, lengths[1]);
        let (low, high) = if cfg.margin_ends == 0. {
            (from, from + total)
        } else {
            (first, from + total - cfg.padding)
        };
        let bounds = if center > 0. {
            // The outer lanes give way right at the centre one.
            [(low, middle), (from, from + total), (middle + center, high)]
        } else {
            let split = last.clamp(low, high.max(low));
            [(low, split), (from, from), (split, high)]
        };
        for (i, lane) in lanes.iter().enumerate() {
            let (lo, hi) = bounds[i];
            if lane.is_empty() || hi <= lo {
                continue;
            }
            let clip = if vertical {
                [body[0], lo, body[2], hi - lo]
            } else {
                [lo, body[1], hi - lo, body[3]]
            };
            let mut targets = vec![];
            c.clip(clip, [0.; 4], || {
                let count = placed[i].0.len();
                for (n, (run, (at, length))) in lane.chunk_by(same).zip(&placed[i].0).enumerate() {
                    let (at, pad) = (origins[i] + at, padding(run));
                    if center > 0.
                        && ((i == 0 && at + length > hi) || (i == 2 && at < lo))
                        && run[0].group.is_none()
                        && run[0].pieces.iter().all(|p| p.action.is_none())
                    {
                        continue;
                    }
                    let ends = (i == 0 && n == 0, i == 2 && n + 1 == count);
                    let Some(group) = run[0].group else {
                        self.item(c, &run[0], at, body, motion, &mut targets, ends, (i, n, 0));
                        continue;
                    };
                    self.shell(c, group, at, *length, body);
                    let (room, all) = (length - 2. * pad, natural(run));
                    let folded = all - room > 0.5;
                    let closed = folded && now(motion, group) == 0.;
                    let mut inner = vec![];
                    let mut row = |run: &[Widget], mut at: f64, base: usize| {
                        for (sub, w) in run.iter().enumerate() {
                            let ends = (ends.0 && sub == 0, ends.1 && sub + 1 == run.len());
                            self.item(c, w, at, body, motion, &mut inner, ends, (i, n, base + sub));
                            at += extent(w) + run.get(sub + 1).map_or(0., |next| gap(w, next));
                        }
                    };
                    let back = backwards(group);
                    if closed {
                        let lone = if back { run.len() - 1 } else { 0 };
                        row(&run[lone..=lone], at + pad, lone);
                    } else if folded {
                        // The others come out from behind the first one.
                        let area = turn(vertical, body, at + pad, 0., room, cfg.thickness);
                        let from = if back { at + pad + room - all } else { at + pad };
                        c.clip(area, [0.; 4], || row(run, from, 0));
                        inner = trim(inner, area).collect();
                    } else {
                        row(run, at + pad, 0);
                    }
                    targets.append(&mut inner);
                }
            });
            // Whatever the neighbouring lane covers cannot be clicked.
            hits.extend(trim(targets, clip));
        }
    }

    /// How long a widget is along the bar, if it shows at all.
    pub fn length(&self, c: &Canvas, id: &'a str) -> Option<f64> {
        self.widget(c, id, None, f64::MAX).as_ref().map(extent)
    }

    /// Draws one widget in the middle of a place, for the settings.
    pub fn sample(&self, c: &Canvas, id: &'a str, [x, y, w, h]: Rect) {
        let Some(widget) = self.widget(c, id, None, f64::MAX) else {
            return;
        };
        let (thick, long) = (self.cfg().thickness, extent(&widget));
        let vertical = self.cfg().position.vertical();
        let (body, at) = if vertical {
            ([x + (w - thick) / 2., y, thick, h], y + (h - long) / 2.)
        } else {
            ([x, y + (h - thick) / 2., w, thick], x + ((w - long) / 2.).max(0.))
        };
        c.clip([x, y, w, h], [0.; 4], || {
            let (mut motion, mut hits) = (Motion::default(), vec![]);
            self.item(c, &widget, at, body, &mut motion, &mut hits, (false, false), (0, 0, 0));
        });
    }

    /// Draws the capsule some widgets share.
    fn shell(&self, c: &Canvas, group: &look::Group, at: f64, length: f64, body: Rect) {
        let (settings, cfg) = (self.settings, self.cfg());
        let depth = (cfg.thickness * cfg.capsule_thickness).round().max(1.);
        let inset = ((cfg.thickness - depth) / 2.).floor();
        let rect = turn(cfg.position.vertical(), body, at, inset, length, depth);
        let half = rect[2].min(rect[3]) / 2.;
        let radius = group
            .radius
            .or(cfg.capsule_radius)
            .map_or(half, |r| (r * cfg.scale).clamp(0., half));
        let fill = settings.spec(&group.fill).unwrap_or(0);
        c.fill(rect, [radius; 4], style::alpha(fill, group.opacity));
        if let Some(color) = settings.spec(&group.border) {
            c.border(rect, [radius; 4], group.border_width * cfg.scale, color);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn item(
        &self,
        c: &Canvas,
        w: &Widget,
        at: f64,
        body: Rect,
        motion: &mut Motion,
        hits: &mut Vec<Hit>,
        (leading, trailing): (bool, bool),
        slot: (usize, usize, usize),
    ) {
        let (settings, cfg) = (self.settings, self.cfg());
        let vertical = cfg.position.vertical();
        let rect = |main, cross, length, depth| turn(vertical, body, main, cross, length, depth);
        if w.kind == "spacer" {
            let o = options(settings, w.id).0;
            let size = match o.str("mark") {
                "line" => Some([1.5, cfg.thickness * 0.4]),
                "dot" => Some([4. * w.scale; 2]),
                _ => None,
            };
            if let Some([length, depth]) = size {
                let mark = rect(
                    at + (w.main - length) / 2.,
                    (cfg.thickness - depth) / 2.,
                    length,
                    depth,
                );
                c.fill(mark, [length / 2.; 4], style::alpha(w.ink, 0.45));
            }
            if o.on("interactive", false) {
                hits.push(hit(rect(at, 0., w.main, cfg.thickness), Action::Widget(w.id.into())));
            }
            return;
        }
        let depth = (cfg.thickness * cfg.capsule_thickness).round().max(1.);
        let inset = ((cfg.thickness - depth) / 2.).floor();
        let content = if w.capsule.is_some() { at + w.pad } else { at };
        let shell = rect(content - w.pad, inset, w.main + 2. * w.pad, depth);
        let radius = |r: Rect| {
            let half = r[2].min(r[3]) / 2.;
            w.capsule
                .as_ref()
                .and_then(|s| s.radius)
                .or(cfg.capsule_radius)
                .map_or(half, |v| (v * w.scale).min(half))
        };
        // Outer widgets stay clickable out to the end of the screen.
        let (mut from, mut to) = (content - w.pad, content + w.main + w.pad);
        if cfg.margin_ends == 0. {
            let (lo, len) = if vertical {
                (body[1], body[3])
            } else {
                (body[0], body[2])
            };
            if leading {
                from = lo;
            }
            if trailing {
                to = lo + len;
            }
        }
        let zone = rect(from, 0., to - from, cfg.thickness);
        let inside = |r: Rect| within(r, self.pointer);

        if let Some(style) = &w.capsule {
            style.paint(c, shell, [radius(shell); 4], w.scale, cfg.position);
        }
        if let Some((part, left)) = w.progress {
            let long = w.main + 2. * w.pad;
            let done = rect(content - w.pad, 0., long * part.clamp(0., 1.), cfg.thickness);
            let color = style::alpha(settings.role("primary"), 0.25);
            c.clip(done, [0.; 4], || c.fill(shell, [radius(shell); 4], color));
            if let Some(left) = left.filter(|l| *l > 0.) {
                // Until it has grown by a pixel.
                let pixel = left / (long * (1. - part)).max(1.);
                motion.again(Duration::from_secs_f64(pixel.clamp(0.1, 60.)));
            }
        }
        if cfg.hover_highlight && !matches!(w.kind, "workspaces" | "tray") && w.tiles.is_none() {
            let glow = motion.ease(
                &format!("{}/hover/{}/{}/{}", w.id, slot.0, slot.1, slot.2),
                f64::from(u8::from(inside(zone))),
                style::ANIM_FAST,
            );
            if glow > 0. {
                let accent = settings.role("primary");
                c.gradient(
                    shell,
                    [radius(shell); 4],
                    !vertical,
                    &[
                        (0., style::alpha(accent, 0.26 * glow)),
                        (1., style::alpha(accent, 0.10 * glow)),
                    ],
                );
            }
        }

        let mut main = content;
        for (n, piece) in w.pieces.iter().enumerate() {
            let (length, across) = if vertical {
                (piece.h, piece.w)
            } else {
                (piece.w, piece.h)
            };
            // Pieces are centred in the content row, and the row in the bar.
            let top = (cfg.thickness - w.cross) / 2. + ((w.cross - across) / 2.).round();
            let mut r = rect(main, top, length, across);
            // Buttons are next to each other, so that no click falls between them.
            let start = if n == 0 { from } else { main - w.gap / 2. };
            let end = if n + 1 == w.pieces.len() { to } else { main + length + w.gap / 2. };
            let reach = rect(start, 0., end - start, cfg.thickness);
            match &piece.art {
                Art::Glyph(ch, color) => {
                    c.glyph(
                        *ch,
                        GLYPH * w.scale,
                        r[0] + r[2] / 2.,
                        r[1] + r[3] / 2.,
                        *color,
                    );
                }
                Art::Text(line, color) => c.write(line, r[0], r[1], *color),
                Art::Roll {
                    cut,
                    whole,
                    text,
                    color,
                    hover,
                } => {
                    let on = motion.pace > 0. && (!hover || inside(zone));
                    let key = format!("{}/title", w.id);
                    let time = motion.since(&key, on.then_some(text));
                    let (speed, gap) = (30. * w.scale, 40. * w.scale);
                    let round = whole.w + gap;
                    // It rests before every round.
                    let going = time % (REST + round / speed) - REST;
                    if going <= 0. {
                        c.write(cut, r[0], r[1], *color);
                    } else {
                        c.clip(r, [0.; 4], || {
                            let x = r[0] - going * speed;
                            c.write(whole, x, r[1], *color);
                            c.write(whole, x + round, r[1], *color);
                        });
                    }
                    if on {
                        motion.again(Duration::from_secs_f64((-going).max(STEP)));
                    }
                }
                Art::Picture(path, tint) => {
                    let record = w.kind == "media";
                    let round = if record { r[2] / 2. } else { 0. };
                    let plain = plain(settings, cfg, w.id);
                    let (part, turning) = w.spin.unwrap_or_default();
                    let turning = turning && motion.pace > 0.;
                    let angle = part * std::f64::consts::TAU;
                    draw::with_image(path, |icon| {
                        if record && !plain {
                            let (x, y) = (r[0] + r[2] / 2., r[1] + r[3] / 2.);
                            let label = round * 0.72;
                            art::vinyl(c, x, y, round, label, angle, |[x, y, size, _]| {
                                c.picture(icon, x, y, size, 1.)
                            });
                            return;
                        }
                        c.clip(r, [round; 4], || match tint {
                            Some(color) => c.tinted(icon, r[0], r[1], r[2], *color),
                            None => c.turned(r[0] + r[2] / 2., r[1] + r[3] / 2., angle, || {
                                c.picture(icon, r[0], r[1], r[2], 1.)
                            }),
                        })
                    });
                    if turning {
                        motion.again(Duration::from_secs_f64(STEP));
                    }
                }
                Art::App(app) => {
                    if let Some(icon) = app.icon() {
                        c.picture(icon, r[0], r[1], r[2], 1.);
                    }
                }
                Art::Button { app, glyph, size, opacity, state, line, title, count } => {
                    let size = *size;
                    let high = depth.min(cfg.thickness - 4.).max(1.);
                    let tile = rect(main, (cfg.thickness - high) / 2., length, high);
                    let look = w.tiles.as_ref().and_then(|[open, used]| match state {
                        Open::Focused => Some(used),
                        Open::Yes => Some(open),
                        _ => None,
                    });
                    let radius = w
                        .tiles
                        .as_ref()
                        .and_then(|t| t[0].radius)
                        .or(cfg.capsule_radius)
                        .unwrap_or(8.)
                        * w.scale;
                    let round = [radius.min(tile[2].min(tile[3]) / 2.); 4];
                    if let Some(look) = look {
                        look.paint(c, tile, round, w.scale, cfg.position);
                    }
                    let under = look.and_then(|l| l.under);
                    if cfg.hover_highlight {
                        let on = f64::from(u8::from(inside(reach)));
                        let key = format!("{}/button/{n}", w.id);
                        let glow = motion.ease(&key, on, style::ANIM_FAST);
                        let role = under.map_or("primary", |_| "on_primary");
                        c.fill(tile, round, style::alpha(settings.role(role), 0.2 * glow));
                    }
                    let ink = under.map_or(w.ink, |under| readable(w.ink, under, 4.5));
                    // What is minimized is a shadow of itself.
                    let faint = if *state == Open::Minimized { 0.5 } else { 1. };
                    let ink = style::alpha(ink, faint);
                    let x = match title {
                        Some(_) => r[0] + BUTTON * w.scale,
                        None => r[0] + (r[2] - size) / 2.,
                    };
                    let y = r[1] + (r[3] - size) / 2.;
                    match (glyph, app.and_then(App::icon)) {
                        (None, Some(icon)) => c.picture(icon, x, y, size, opacity * faint),
                        _ => {
                            let glyph = glyph.unwrap_or(style::glyph("app-window"));
                            let ink = style::alpha(ink, *opacity);
                            c.glyph(glyph, size, x + size / 2., y + size / 2., ink);
                        }
                    }
                    if let Some(text) = title {
                        let left = x + size + BUTTON * w.scale;
                        c.write(text, left, r[1] + (r[3] - text.h) / 2., ink);
                    }
                    // An underlined tile has its line already, and on a filled one it would not show.
                    let marked = look.is_some_and(|l| l.underline.is_some() || l.under.is_some());
                    if let Some(color) = line.filter(|_| !marked) {
                        let (long, thick) = (size * 0.55, 3. * w.scale);
                        let at = (y + size + 1.).min(tile[1] + tile[3] - thick);
                        let line = [x + (size - long) / 2., at, long, thick];
                        c.fill(line, [thick / 2.; 4], style::alpha(color, faint));
                    }
                    if *count > 1 {
                        let d = (size * 0.55).max(10. * w.scale).round();
                        let font = Font { family: &settings.font_family, size: d * 0.75, weight: 700 };
                        let text = if *count > 9 { "9+".into() } else { count.to_string() };
                        let text = c.line(font, &text, None);
                        let (x, y) = (x + size - d * 0.6, y - d * 0.2);
                        // On a tile of the same color it needs the other one.
                        let (fill, ink) = match under {
                            Some(_) => (ink, readable(settings.role("primary"), ink, 4.5)),
                            None => (settings.role("primary"), settings.role("on_primary")),
                        };
                        c.fill([x, y, d, d], [d / 2.; 4], fill);
                        c.write(&text, x + (d - text.w) / 2., y + (d - text.h) / 2., ink);
                    }
                }
                Art::Tray(id) => self.tray.draw(c, settings, id, r, w.ink),
                Art::Own(draw) => draw(c, r),
                Art::Gauge(level, color) => {
                    c.fill(r, [r[2] / 2.; 4], style::alpha(*color, 0.25));
                    let filled = r[3] * level;
                    c.fill(
                        [r[0], r[1] + r[3] - filled, r[2], filled],
                        [r[2] / 2.; 4],
                        *color,
                    );
                }
                Art::Pill {
                    text,
                    fill,
                    ink,
                    line: (line, accent),
                    lively,
                    key,
                } => {
                    let grown = motion.ease(key, length, style::ANIM_NORMAL);
                    r = rect(main, top, grown, across);
                    main += grown - length;
                    let hot = cfg.hover_highlight && *lively && inside(r);
                    let bare = *fill == 0;
                    let (fill, ink) = match hot {
                        false => (*fill, *ink),
                        true if bare => (0, settings.role("hover")),
                        true => (settings.role("hover"), settings.role("on_hover")),
                    };
                    c.fill(r, [radius(r); 4], fill);
                    let strip = if vertical {
                        [r[0] + r[2] - line, r[1], *line, r[3]]
                    } else {
                        // Right below the number, and hardly wider.
                        let long = (text.w + 6. * w.scale).min(r[2]);
                        let foot = r[1] + (r[3] + text.h) / 2. - line - w.scale;
                        [r[0] + (r[2] - long) / 2., foot, long, *line]
                    };
                    c.fill(strip, [line / 2.; 4], *accent);
                    c.write(
                        text,
                        r[0] + (r[2] - text.w) / 2.,
                        r[1] + (r[3] - text.h) / 2.,
                        ink,
                    );
                    if bare {
                        let glow = motion.ease(
                            &format!("{key}/hover"),
                            f64::from(u8::from(hot)),
                            style::ANIM_FAST,
                        );
                        c.fill(
                            r,
                            [radius(r); 4],
                            style::alpha(settings.role("primary"), 0.16 * glow),
                        );
                    }
                }
            }
            if let Some(action) = &piece.action {
                let (a, b) = if vertical { (r[1], r[3]) } else { (r[0], r[2]) };
                let own = rect(a, 0., b, cfg.thickness);
                let zone = if w.tiles.is_some() { reach } else { own };
                hits.push(hit(zone, action.clone()));
            }
            main += length + w.gap;
        }
        if w.dot {
            let size = 6. * w.scale;
            let [x, y, sw, _] = rect(content, (cfg.thickness - w.cross) / 2., w.main, w.cross);
            c.fill(
                [x + sw - size, y, size, size],
                [size / 2.; 4],
                match w.capsule.as_ref().and_then(|s| s.under) {
                    Some(_) => w.ink,
                    None => settings.role("primary"),
                },
            );
        }
        hits.push(hit(zone, Action::Widget(w.id.into())));
    }
}

pub fn hit([x, y, w, h]: Rect, action: Action) -> Hit {
    let (left, top) = (x.round() as i32, y.round() as i32);
    Hit {
        x: left,
        y: top,
        w: (x + w).round() as i32 - left,
        h: (y + h).round() as i32 - top,
        action,
    }
}

/// The command a mouse gesture runs where the bar has no widget.
pub fn dead_zone(settings: &Settings, output: &str, gesture: &str) -> Option<String> {
    let own = settings
        .bars
        .get(output)
        .dead_zone
        .get("actions")
        .and_then(|a| a.get(gesture)?.as_str());
    own.or((gesture == "right").then_some("panel-toggle control-center home"))
        .filter(|c| !c.is_empty())
        .map(String::from)
}

/// The command a mouse gesture runs on a widget: its own `actions`, the bar's, then the defaults.
pub fn gesture(settings: &Settings, output: &str, id: &str, gesture: &str) -> Option<String> {
    let (o, kind) = options(settings, id);
    if !o.on("interactive", kind != "spacer") {
        return None;
    }
    let own = Options(o.get("actions").and_then(toml::Value::as_table));
    let shared = Options(Some(&settings.bars.get(output).actions));
    if let Some(command) = own
        .get(gesture)
        .or(shared.get(gesture))
        .and_then(toml::Value::as_str)
    {
        return (!command.is_empty()).then(|| command.into());
    }
    if (kind, gesture) == ("den", "left") {
        return Some(format!("panel-toggle den {id}"));
    }
    let mic = kind == "volume" && o.str("device") == "input";
    Some(
        match (kind, gesture) {
            ("tray", "left" | "right") | ("workspaces" | "taskbar" | "dock", "left") => return None,
            ("battery", "left") => "panel-toggle control-center power",
            ("bluetooth", "left") => "panel-toggle control-center bluetooth",
            ("bluetooth", "right") => "bluetooth-toggle",
            ("brightness", "left") => "panel-toggle control-center monitor",
            ("brightness", "scroll_up") => "brightness-up",
            ("brightness", "scroll_down") => "brightness-down",
            ("clipboard", "left") => "panel-toggle clipboard",
            ("clock", "left") => "panel-toggle control-center calendar",
            ("control-center", "left") => "panel-toggle control-center home",
            ("launcher", "left") => "panel-toggle launcher",
            ("network", "left") => "panel-toggle control-center network",
            ("network", "right") => "wifi-toggle",
            ("drives", "left") => "drive-show",
            ("privacy", "left") => "panel-toggle control-center audio",
            ("caffeine", "left") => "caffeine-toggle",
            ("keyboard_layout", "left") => "keyboard-layout-cycle",
            ("rougarou_layout", "left") => "rougarou-layout select",
            ("rougarou_layout", "scroll_down") => "rougarou-layout next",
            ("rougarou_layout", "right" | "scroll_up") => "rougarou-layout prev",
            ("audio_visualizer", "left") => "panel-toggle control-center media",
            ("audio_visualizer", "right") => "media toggle",
            ("media", "left") => "panel-toggle control-center media",
            ("media", "right") => "media toggle",
            ("media", "back" | "scroll_down") => "media previous",
            ("media", "forward" | "scroll_up") => "media next",
            ("nightlight", "left") => "nightlight-toggle",
            ("nightlight", "right") => "nightlight-force-toggle",
            ("notifications", "left") => "panel-toggle control-center notifications",
            ("notifications", "right") => "notification-dnd-toggle",
            ("power_profile", "left" | "scroll_up") => "power-cycle next",
            ("power_profile", "right" | "scroll_down") => "power-cycle prev",
            ("screenshot", "left") => "screenshot-region",
            ("session", "left") => "panel-toggle session",
            ("taskbar", "scroll_up") => "taskbar-cycle prev",
            ("taskbar", "scroll_down") => "taskbar-cycle next",
            ("workspaces", "scroll_up") => "workspace-switch prev",
            ("workspaces", "scroll_down") => "workspace-switch next",
            ("settings", "left") => "settings-open",
            ("sysmon", "left") => "panel-toggle control-center system",
            ("wallpaper", "left") => "panel-toggle wallpaper",
            ("theme_mode", "left") => "theme-mode-toggle",
            ("themes", "left") => "look-switcher",
            ("themes", "right") => "panel-toggle themes wallpapers",
            ("themes", "scroll_up") => "theme-wallpaper-previous",
            ("themes", "scroll_down") => "theme-wallpaper-next",
            ("volume", "left") => "panel-toggle control-center audio",
            ("volume", "right") => {
                if mic {
                    "mic-mute"
                } else {
                    "volume-mute"
                }
            }
            ("volume", "scroll_up") => {
                if mic {
                    "mic-volume-up"
                } else {
                    "volume-up"
                }
            }
            ("volume", "scroll_down") => {
                if mic {
                    "mic-volume-down"
                } else {
                    "volume-down"
                }
            }
            ("weather", "left") => "panel-toggle control-center weather",
            // Nothing to do yet: that is chosen in its settings.
            ("custom_button", "left") | (_, "middle") => return Some(format!("settings-open-widget {id}")),
            _ => return None,
        }
        .into(),
    )
}

/// What resting the pointer on a widget shows.
pub fn tooltip(
    settings: &Settings,
    status: &Status,
    state: &Value,
    output: &str,
    id: &str,
) -> Option<Tip> {
    let (o, kind) = options(settings, id);
    if !o.on("show_tooltip", settings.bars.get(output).show_tooltip) {
        return None;
    }
    let custom = o.str("tooltip");
    if !custom.is_empty() {
        return Some(Tip::Text(custom.into()));
    }
    Some(match kind {
        "clock" => Tip::Text(style::time_in(
            Some(o.str("tooltip_format")).filter(|f| !f.is_empty())?,
            o.str("timezone"),
        )),
        "volume" => {
            let input = o.str("device") == "input";
            let level = status.levels[usize::from(input)]?;
            // shortcut: no device name, add it when the Audio tab brings a device list
            Tip::Table(vec![(
                if input { "Mic" } else { "Volume" },
                format!("{}%", level.percent),
            )])
        }
        "privacy" => {
            let rows: Vec<_> = super::privacy::SENSES
                .iter()
                .zip(&status.privacy)
                .filter(|(_, users)| !users.is_empty())
                .map(|(sense, users)| (sense.0, users.join(", ")))
                .collect();
            match () {
                _ if status.recording.is_some() => Tip::Text("Recording. Click the dot to stop".into()),
                _ if rows.is_empty() => Tip::Text("Nothing listens or watches".into()),
                _ => Tip::Table(rows),
            }
        }
        "drives" => Tip::Text(
            status
                .drives
                .iter()
                .map(|d| format!("{}  {}", d.name, super::drives::size(d.size)))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        "brightness" => Tip::Table(vec![(
            "Brightness",
            format!("{}%", status.levels[2]?.percent),
        )]),
        "sysmon" => {
            let own = if o.str("stat").is_empty() {
                "cpu_usage"
            } else {
                o.str("stat")
            };
            let mut stats = vec![
                ("cpu_usage", "CPU"),
                ("cpu_temp", "CPU Temp"),
                ("ram_used", "RAM"),
                ("swap_pct", "Swap"),
                ("net_rx", "Download"),
                ("net_tx", "Upload"),
            ];
            // These only show on the widgets that are about them.
            stats.extend(
                [
                    ("cpu_freq", "CPU Freq"),
                    ("gpu_temp", "GPU Temp"),
                    ("gpu_usage", "GPU"),
                    ("gpu_vram", "GPU VRAM"),
                    ("gpu_vram_used", "GPU VRAM"),
                    ("disk_used_pct", "Disk Used"),
                    ("disk_used", "Disk Used"),
                    ("disk_free_pct", "Disk Free"),
                    ("disk_free", "Disk Free"),
                ]
                .into_iter()
                .filter(|(stat, _)| *stat == own),
            );
            let own = if own == "ram_pct" { "ram_used" } else { own };
            // The widget's own reading comes first.
            let (first, rest): (Vec<_>, Vec<_>) =
                stats.into_iter().partition(|(stat, _)| *stat == own);
            Tip::Table(
                first
                    .into_iter()
                    .chain(rest)
                    .map(|(stat, name)| (name, reading(status, stat, &o).1))
                    .filter(|(_, value)| value != "--")
                    .collect(),
            )
        }
        "active_window" => Tip::Text(ui::window_name(
            state["windows"]
                .as_array()?
                .iter()
                .find(|w| w["focused"] == true)?,
        )),
        "media" | "audio_visualizer" => Tip::Text(status.media.as_ref()?.label(false, false)),
        "rougarou_layout" => Tip::Text(
            state["outputs"]
                .as_array()?
                .iter()
                .find(|m| m["name"] == output)?["layout"]
                .as_str()?
                .into(),
        ),
        "network" => Tip::Text(status.online.as_ref().filter(|n| n.ok)?.label().into()),
        "bluetooth" => {
            let devices = &status.paired.as_ref()?.devices;
            let names: Vec<_> = devices
                .iter()
                .filter(|d| d.connected)
                .map(|d| d.name.as_str())
                .collect();
            Tip::Text(Some(names.join("\n")).filter(|n| !n.is_empty())?)
        }
        "keyboard_layout" if !o.on("show_label", true) => {
            Tip::Text(state["keyboard"]["layout"].as_str()?.into())
        }
        _ => return None,
    })
}

/// Every clock on any bar, so bars repaint exactly when one of them changes.
pub fn clocks(settings: &Settings) -> String {
    settings
        .widgets
        .iter()
        .filter(|(id, _)| options(settings, id).1 == "clock")
        .map(|(id, _)| {
            let o = options(settings, id).0;
            let format = o.str("format");
            let format = if format.is_empty() {
                "{:%H:%M}"
            } else {
                format
            };
            style::time_in(format, o.str("timezone")) + "\n"
        })
        .collect()
}

/// Whether a widget on the bar needs to know who listens.
pub fn hears(settings: &Settings) -> bool {
    settings.bars.all().flat_map(look::Bar::lanes).flatten().any(|id| {
        let (o, kind) = options(settings, id);
        kind == "volume" && o.str("device") == "input" && o.on("hide_when_inactive", false)
    })
}

/// Whether any bar shows a widget of this kind.
pub fn shows(settings: &Settings, kinds: &[&str]) -> bool {
    settings
        .bars
        .all()
        .flat_map(look::Bar::lanes)
        .flatten()
        .any(|id| kinds.contains(&options(settings, id).1))
}

#[cfg(test)]
pub(super) fn paint(toml: &str, state: &Value, status: &Status, width: i32) -> (Vec<Hit>, Vec<u8>) {
    paint_at(toml, state, status, width, None, &mut Motion::default())
}

#[cfg(test)]
fn paint_at(
    toml: &str,
    state: &Value,
    status: &Status,
    width: i32,
    pointer: Option<(f64, f64)>,
    motion: &mut Motion,
) -> (Vec<Hit>, Vec<u8>) {
    let settings = Settings::read(toml);
    let place = place(settings.bars.get("DP-1"), &settings.shadow, true, false);
    // `width` is how long the bar is, also on the sides.
    let (width, height) = match place.size {
        (thick, 0) => (thick as i32, width),
        (_, thick) => (width, thick as i32),
    };
    let (mut hits, mut data) = (vec![], vec![0; (width * height * 4) as usize]);
    Canvas::paint(&mut data, width, height, 1, |c| {
        Bar {
            output: "DP-1",
            settings: &settings,
            state,
            apps: &[],
            status,
            tray: &super::tray::Tray::idle(),
            weather: None,
            pictures: None,
            pointer,
        }
        .draw(c, &place, motion, &mut hits);
    });
    (hits, data)
}

#[test]
fn a_shared_capsule_holds_its_widgets_and_folds() {
    let show = |look: &str, edge: &str, pointer| {
        let text = |id: &str| format!("[widget.{id}]\ntype='text'\ntext='{id}{id}{id}'\n");
        let toml = format!(
            "[bar.main]\nposition='{edge}'\nstart=['a','group:g']\ncenter=[]\nend=['d']\nwidget_spacing=6\n[[bar.main.capsule_group]]\nid='g'\nmembers=['b','c']\n{look}\n{}{}{}{}",
            text("a"), text("b"), text("c"), text("d")
        );
        let (hits, data) = paint_at(&toml, &json!({}), &Status::default(), 600, pointer, &mut Motion::default());
        let ids: Vec<_> = hits
            .iter()
            .filter_map(|h| match &h.action {
                Action::Widget(id) => Some((id.clone(), h.x, h.y)),
                _ => None,
            })
            .collect();
        (ids, data)
    };
    let names = |look: &str, pointer| -> String {
        show(look, "top", pointer).0.iter().map(|h| h.0.as_str()).collect()
    };
    let at = |look: &str, id: &str| show(look, "top", None).0.iter().find(|h| h.0 == id).unwrap().1;
    let plain = show("", "top", None).1;
    for look in [
        "fill='primary'", "foreground='primary'", "border='primary'", "radius=1", "opacity=0.3",
        "padding=20", "widget_spacing=30", "accordion=true", "enabled=false",
    ] {
        assert_ne!(show(look, "top", None).1, plain, "{look}");
    }
    let border = |more: &str| show(&format!("border='primary'\n{more}"), "top", None).1;
    assert_ne!(border("border_width=4"), border(""));
    // The room inside moves the widgets.
    assert_eq!(at("padding=20", "b") - at("padding=0", "b"), 20);
    assert_eq!(at("widget_spacing=30", "c") - at("widget_spacing=0", "c"), 30);
    // Folded, only the first one is there; the pointer on it brings the other.
    let over = Some((f64::from(at("", "b")) + 12., 10.));
    assert_eq!((names("", None), names("accordion=true", None)), ("abcd".into(), "abd".into()));
    assert_eq!(names("accordion=true", over), "abcd");
    let start = "accordion=true\naccordion_direction='start'";
    assert_eq!((names(start, None), names(start, over)), ("abd".into(), "acbd".into()));
    // On the side of the screen they are below each other.
    let side = show("", "left", None).0;
    assert!(side.windows(2).all(|w| w[0].2 < w[1].2));
}

#[test]
fn long_titles_move_and_media_shows_how_far_it_is() {
    let mut status = Status::default();
    let show = |status: &Status, options: &str, pointer, motion: &mut Motion| {
        let text = format!("[bar.main]\nstart=['probe']\ncenter=[]\nend=[]\n[widget.probe]\ntype='media'\n{options}");
        motion.begin(motion.pace);
        paint_at(&text, &json!({}), status, 600, pointer, motion).1
    };
    let moving = || {
        let mut motion = Motion::default();
        motion.begin(1.);
        motion
    };
    // Whether it changed ten seconds later, and whether it asks to be drawn again.
    let runs = |status: &Status, options: &str, pointer, mut motion: Motion| {
        let before = show(status, options, pointer, &mut motion);
        motion.age(10);
        let after = show(status, options, pointer, &mut motion);
        (before != after, motion.next.is_some())
    };
    status.media = Some(status::Track {
        title: "Quite a long name for a song that nobody could ever fit on a bar".into(),
        length: 100.,
        position: 40.,
        ..Default::default()
    });
    let over = Some((60., 10.));
    let (always, hover) = ("title_scroll='always'", "title_scroll='on_hover'");
    assert_eq!(runs(&status, always, None, moving()), (true, true));
    assert_eq!(runs(&status, hover, None, moving()), (false, false));
    assert_eq!(runs(&status, hover, over, moving()), (true, true));
    // It stays as it is without animations, and when there is room for all of it.
    assert_eq!(runs(&status, always, None, Motion::default()), (false, false));
    let still = "title_scroll='always'\nmax_length=580";
    assert_eq!(runs(&status, still, None, moving()), (false, false));

    let look = |status: &Status, options: &str| {
        let mut motion = moving();
        (show(status, options, None, &mut motion), motion.next.is_some())
    };
    // Only what is playing goes on by itself.
    for option in ["show_progress=true", "rotate_album_art=true"] {
        let track = |playing, position| {
            let mut status = Status::default();
            status.media = Some(status::Track {
                art: Some(settings::asset("rougarou-default-bg.png")),
                length: 100.,
                playing,
                position,
                ..Default::default()
            });
            status
        };
        assert_ne!(look(&track(false, 40.), option).0, look(&track(false, 43.), option).0);
        assert_eq!(look(&track(false, 40.), "").0, look(&track(false, 43.), "").0);
        assert!(look(&track(true, 40.), option).1 && !look(&track(false, 40.), option).1);
    }
}

#[test]
fn network_and_bluetooth_say_what_they_are_connected_to() {
    let mut status = Status::default();
    let width = |status: &Status, kind: &str, options: &str| {
        let text = format!("[bar.main]\nstart=['probe']\ncenter=[]\nend=[]\n[widget.probe]\ntype='{kind}'\n{options}");
        paint(&text, &json!({}), status, 600).0.first().map_or(0, |h| h.w)
    };
    let bare = width(&status, "network", "");
    status.online = Some(feed::Network {
        ok: true,
        title: "Home".into(),
        ..Default::default()
    });
    let named = width(&status, "network", "");
    assert!(named > bare);
    assert_eq!(width(&status, "network", "show_label=false"), bare);
    // A VPN takes the place of the icon, stands beside it or stays out of sight.
    let vpn = ("A very long company name".to_string(), "id".to_string(), true);
    status.online.as_mut().unwrap().vpns.push(vpn);
    let net = |options: &str| width(&status, "network", options);
    assert_eq!((net(""), net("vpn_status='hidden'")), (named, named));
    assert!(net("vpn_status='both'") > named);
    assert!(net("show_vpn_label=true") > named);
    assert!(net("vpn_status='both'\nshow_vpn_label=true") > net("show_vpn_label=true"));

    let alone = "hide_when_no_connected_device=true";
    let bare = width(&status, "bluetooth", "show_label=true");
    assert_eq!(width(&status, "bluetooth", alone), 0);
    status.paired = Some(feed::Bluetooth {
        devices: vec![feed::Device { name: "Buds".into(), connected: true, ..Default::default() }],
        ..Default::default()
    });
    let blue = |options: &str| width(&status, "bluetooth", options);
    assert_eq!((blue(""), blue(alone)), (bare, bare));
    assert!(blue("show_label=true") > blue("show_label=true\nshow_glyph=false"));
    let tip = |id: &str| tooltip(&Settings::read(&format!("[widget.{id}]\ntype='{id}'")), &status, &json!({}), "DP-1", id);
    assert_eq!((tip("network"), tip("bluetooth")), (Some(Tip::Text("Home".into())), Some(Tip::Text("Buds".into()))));
}

#[test]
fn configured_lanes_keep_monitor_actions_and_hide_empty_notifications() {
    let state = json!({"outputs":[{"name":"DP-1","active":1,"occupied":[false,true,false]}]});
    let (hits, _) = paint(
        "[bar.main]\nmargin_ends=0\nwidget_style='none'\nstart=['launcher','workspaces']\ncenter=['clock']\nend=['notifications','caffeine','volume','settings']\n[widget.notifications]\nhide_when_no_unread=true\n[widget.workspaces]\nstyle='regular'",
        &state,
        &Status::default(),
        1024,
    );
    let widget = |id: &str| {
        hits.iter()
            .find(|h| matches!(&h.action, Action::Widget(w) if w == id))
    };
    assert!(widget("caffeine").is_some());
    assert!(widget("notifications").is_none());
    // The first and last widgets reach the screen's ends.
    assert_eq!(widget("launcher").unwrap().x, 0);
    let last = widget("settings").unwrap();
    assert_eq!(last.x + last.w, 1024);
    let pills: Vec<_> = hits
        .iter()
        .filter(|h| matches!(&h.action, Action::Command(cmd) if cmd["output"] == "DP-1"))
        .collect();
    assert_eq!(pills.len(), 3);
    // 16 px * 1.2 rounds to 19: active 2.2x, the rest at least square.
    assert_eq!(pills[1].w, 42);
    assert!(pills[0].w >= 19 && pills[0].w < 30);
}

#[test]
fn surfaces_reserve_only_the_bar_itself() {
    let settings = Settings::read("");
    let place = place(&settings.bars.base, &settings.shadow, true, false);
    assert_eq!(
        (place.size, place.zone, place.margin),
        ((0, 50), 28, [0; 4])
    );
    assert_eq!(place.body(800., 50.), [5., 0., 790., 28.]);
    let floating = strip(
        Edge::Left,
        30.,
        None,
        (20., 6.),
        [12., 12., 14., 14.],
        (0., 0.),
        true,
    );
    assert_eq!(
        (floating.size, floating.zone, floating.margin),
        ((56, 0), 42, [0, 0, 0, 8])
    );
    assert_eq!(floating.body(56., 500.), [12., 6., 30., 488.]);
}

#[test]
fn gestures_prefer_the_users_bindings() {
    let settings = Settings::read(
        "[widget.clock.actions]\nleft='panel-toggle launcher'\nright=''\n[bar.main.actions]\nmiddle='settings-open'",
    );
    let run = |id, name| gesture(&settings, "DP-1", id, name);
    assert_eq!(
        run("clock", "left").as_deref(),
        Some("panel-toggle launcher")
    );
    assert_eq!(run("clock", "right"), None);
    assert_eq!(run("clock", "middle").as_deref(), Some("settings-open"));
    assert_eq!(
        run("input_volume", "scroll_up").as_deref(),
        Some("mic-volume-up")
    );
    assert_eq!(run("spacer", "middle"), None);
    assert_eq!(
        ["left", "scroll_down", "scroll_up"].map(|g| run("rougarou_layout", g).unwrap()),
        ["select", "next", "prev"].map(|to| format!("rougarou-layout {to}"))
    );
    assert_eq!(
        dead_zone(&settings, "DP-1", "right").as_deref(),
        Some("panel-toggle control-center home")
    );
    let own =
        Settings::read("[bar.default.dead_zone.actions]\nleft='panel-toggle launcher'\nright=''");
    assert_eq!(
        (
            dead_zone(&own, "DP-1", "left").as_deref(),
            dead_zone(&own, "DP-1", "right")
        ),
        (Some("panel-toggle launcher"), None)
    );
}

#[test]
fn tooltips_say_what_the_widget_leaves_out() {
    let settings =
        Settings::read("[widget.clock]\ntooltip_format='at {:%%}'\n[widget.cpu]\nstat='cpu_usage'");
    let mut status = Status::default();
    let state = json!({"outputs":[{"name":"DP-1","layout":"dwindle"}],"windows":[{"title":"Notes","focused":true}]});
    let tip = |status: &Status, id| tooltip(&settings, status, &state, "DP-1", id);
    assert_eq!(
        (tip(&status, "clock"), tip(&status, "date")),
        (Some(Tip::Text("at %".into())), None)
    );
    assert_eq!(
        (
            tip(&status, "active_window"),
            tip(&status, "rougarou_layout")
        ),
        (
            Some(Tip::Text("Notes".into())),
            Some(Tip::Text("dwindle".into()))
        )
    );
    assert_eq!(tip(&status, "output_volume"), None);
    status.levels[0] = Some(Level {
        percent: 30,
        muted: false,
    });
    (status.cpu, status.swap) = (Some(4), Some(0));
    assert_eq!(
        tip(&status, "output_volume"),
        Some(Tip::Table(vec![("Volume", "30%".into())]))
    );
    assert_eq!(
        tip(&status, "cpu"),
        Some(Tip::Table(vec![
            ("CPU", "4%".into()),
            ("Swap", "0%".into())
        ]))
    );
}

#[test]
fn every_stat_shows_its_own_reading() {
    let settings = Settings::read(
        "[bar.default]\nstart=['a','b']\n[bar.default.monitor.DP-2]\nend=['c']\n[widget.a]\ntype='sysmon'\nstat='gpu_temp'\n\
        [widget.b]\ntype='sysmon'\nstat='disk_free'\n[widget.c]\ntype='sysmon'\nstat='disk_used'\npath='/home'",
    );
    let wants = wanted(&settings);
    assert!(wants.gpu && !wants.clock);
    assert!(wants.disks.iter().eq(["/", "/home"]));
    let gib = 1 << 30;
    let mut status = Status::default();
    status.cpu = Some(4);
    status.cpu_clock = Some((2500., 5000.));
    status.gpu = status::Gpu {
        busy: Some(7.),
        temp: Some(65.),
        vram: Some((2 * gib, 8 * gib)),
    };
    status.disks = [("/".into(), (2e12, 1.5e12))].into();
    for (stat, text, level) in [
        ("cpu_usage", "4%", 0.04),
        ("cpu_freq", "2.5 GHz", 0.5),
        ("gpu_temp", "65°C", 0.5),
        ("gpu_usage", "7%", 0.07),
        ("gpu_vram", "25%", 0.25),
        ("gpu_vram_used", "2.0 GiB", 0.25),
        ("disk_used_pct", "25%", 0.25),
        ("disk_used", "500 GB", 0.25),
        ("disk_free_pct", "75%", 0.75),
        ("disk_free", "1.5 TB", 0.75),
        ("no_such_stat", "--", 0.),
    ] {
        let (_, shown, full) = reading(&status, stat, &Options(None));
        assert_eq!((shown.as_str(), full), (text, level), "{stat}");
    }
    let show = |stat, options: &str| {
        let table: toml::Table = toml::from_str(options).unwrap();
        let mut status = Status::default();
        status.network = Some((2_500_000., 0.));
        status.interfaces = [("eth0".into(), (1_200_000., 0.))].into();
        reading(&status, stat, &Options(Some(&table))).1
    };
    let strained = |cpu, limits: &str| {
        let mut status = Status::default();
        status.cpu = Some(cpu);
        strain(&Settings::read(limits), &status, "cpu_usage", &Options(None))
    };
    assert_eq!([40, 70, 90, 100].map(|n| strained(n, "")), [0., 0.5, 1., 1.]);
    // Both on the same number switch right there, and at 0 they are off.
    let set = |n| format!("[system.monitor]\ncpu_usage_activity_threshold={n}\ncpu_usage_critical_threshold={n}");
    assert_eq!([59, 60].map(|n| strained(n, &set(60))), [0., 1.]);
    assert_eq!(strained(100, &set(0)), 0.);
    assert_eq!(show("disk_used", "path='/home'"), "--");
    assert_eq!(show("net_rx", ""), "2.5 MB/s");
    assert_eq!(show("net_rx", "interface='eth0'"), "1.2 MB/s");
    assert_eq!(show("net_rx", "interface='gone'"), "--");
    assert_eq!(show("net_rx", "network_speed_unit='kb'"), "2500 kB/s");
    assert_eq!(show("net_rx", "network_speed_compact=true"), "2.5M");
    // Every stat Settings offers is one the bar knows.
    let offered = include_str!("../../../assets/shell/widgets.txt")
        .lines()
        .find(|l| l.starts_with("~.stat "))
        .unwrap();
    (status.memory, status.memory_used, status.swap) = (Some(1), Some(1), Some(1));
    (status.cpu_temp, status.network) = (Some(40.), Some((1., 1.)));
    for (stat, _) in offered
        .split(' ')
        .filter_map(|w| w.split_once("=settings."))
        .filter(|(stat, _)| !stat.is_empty() && !stat.contains('.'))
    {
        assert_ne!(reading(&status, stat, &Options(None)).1, "--", "{stat}");
    }
}

#[test]
fn a_custom_button_shows_its_icon_or_image_and_label() {
    let show = |options: &str| {
        // Alone on the bar: the default clock would leave it less room on some dates.
        let text = format!(
            "[bar.main]\nstart=['mine']\ncenter=[]\nend=[]\n[widget.mine]\ntype='custom_button'\n{options}"
        );
        let (hits, data) = paint(&text, &json!({}), &Status::default(), 400);
        let hit = hits
            .into_iter()
            .find(|h| matches!(&h.action, Action::Widget(w) if w == "mine"));
        (hit.expect("a button").w, data)
    };
    let plain = show("");
    assert!(show("label='Backup'").0 > plain.0);
    assert_ne!(show("glyph='paw'").1, plain.1);
    // A picture that is gone leaves the icon.
    assert_eq!(show("custom_image='/no/such.png'").1, plain.1);
    let image = "custom_image='rougarou-default-bg.png'\ncustom_image_colorize=";
    let own = show(&format!("{image}false")).1;
    assert!(own != plain.1 && own != show(&format!("{image}true")).1);

    let run = |options: &str| {
        let settings = Settings::read(&format!("[widget.mine]\ntype='custom_button'\n{options}"));
        gesture(&settings, "DP-1", "mine", "left")
    };
    assert_eq!(run("").as_deref(), Some("settings-open-widget mine"));
    assert_eq!(
        run("actions.left='exec kitty'").as_deref(),
        Some("exec kitty")
    );
}

#[test]
fn widgets_hide_and_change_as_their_options_say() {
    let state = json!({"outputs":[
        {"name":"DP-1","active":0,"focused":true,"occupied":[true,false,true]},
        {"name":"DP-2","active":1,"occupied":[false,true]}],
        "windows":[{"id":1,"output":"DP-1","workspace":0},{"id":2,"output":"DP-1","workspace":2},{"id":3,"output":"DP-2","workspace":1}],
        "keyboard":{"layout":"German","layouts":["German"]}});
    let mut status = Status::default();
    (status.battery, status.charge) = (Some(100), "Full".into());
    status.radios = [Some(true), Some(false)];
    status.levels = [Some(Level { percent: 40, muted: true }), Some(Level { percent: 9, muted: false }), None];
    status.cpu = Some(4);
    // How wide the widget is, how many targets are in it, and what it looks like.
    let show = |kind: &str, options: &str| {
        let text = format!("[bar.main]\nstart=['probe']\ncenter=[]\nend=[]\n[widget.probe]\ntype='{kind}'\n{options}");
        let (hits, data) = paint(&text, &state, &status, 600);
        let width = hits.iter().find(|h| matches!(&h.action, Action::Widget(_))).map(|h| h.w);
        (width, hits.len().saturating_sub(1), data)
    };
    for (kind, option) in [
        ("battery", "hide_when_plugged=true"),
        ("battery", "hide_when_full=true"),
        ("battery", "display_mode='none'\nshow_label=false"),
        ("bluetooth", "hide_when_adapter_off=true"),
        ("keyboard_layout", "hide_when_single_layout=true"),
        ("lock_keys", "hide_when_off=true"),
        ("volume", "device='input'\nhide_when_inactive=true"),
    ] {
        let device = option.lines().next().filter(|l| l.starts_with("device")).unwrap_or_default();
        assert!(show(kind, device).0.is_some(), "{kind}");
        assert_eq!(show(kind, option).0, None, "{kind} {option}");
    }
    // These two are only there when asked for.
    for (kind, option) in [("brightness", "show_when_unavailable=true"), ("active_window", "show_empty_label=true")] {
        assert_eq!(show(kind, "").0, None);
        assert!(show(kind, option).0.is_some(), "{kind}");
    }
    let wider = |kind: &str, options: &str| show(kind, options).0 > show(kind, "").0;
    assert!(wider("lock_keys", "display='full'"));
    assert!(wider("sysmon", "custom_label='CPU'") && wider("sysmon", "label_min_width=90"));
    assert!(show("sysmon", "label_show_units=false").0 < show("sysmon", "").0);
    assert!(show("volume", "show_glyph=false").0 < show("volume", "").0);
    for (kind, option) in [
        ("volume", "mute_color='primary'"),
        ("volume", "mute_glyph='paw'"),
        ("workspaces", "focused_color='#00ff00'"),
        ("workspaces", "occupied_color='#00ff00'"),
        ("workspaces", "empty_color='#00ff00'"),
        ("workspaces", "label_overrides={1='web'}"),
        ("taskbar", "inactive_opacity=0.3"),
    ] {
        assert_ne!(show(kind, option).2, show(kind, "").2, "{kind} {option}");
    }
    let count = |kind, options| show(kind, options).1;
    assert_eq!((count("workspaces", ""), count("workspaces", "show_all_outputs=true")), (3, 5));
    assert_eq!(count("taskbar", ""), 2);
    assert_eq!(count("taskbar", "show_all_outputs=true"), 3);
    assert_eq!(count("taskbar", "only_active_workspace=true"), 1);
    assert_eq!(count("taskbar", "hidden_workspaces=['3']"), 1);
    let titled = "show_window_title=true\n";
    assert!(wider("taskbar", titled));
    let width = |options: &str| show("taskbar", &format!("{titled}{options}")).0;
    assert!(width("same_width=true") > width(""));
    assert!(width("window_title_max_width=30") < width(""));
    // Too little room leaves the icons.
    assert_eq!(width("taskbar_max_width=60"), show("taskbar", "").0);
    assert!(wider("taskbar", "follow_bar_height=true"));
}

#[test]
fn the_dock_shows_in_the_bar_once() {
    let state = json!({"windows":[{"id":1,"output":"DP-1","focused":true},{"id":2,"output":"DP-1"}]});
    let count = |lane: &str, dock: &str| {
        let text = format!(
            "[bar.main]\nstart=[{lane}]\ncenter=[]\nend=[]\n[widget.mine]\ntype='dock'\n[dock]\n{dock}"
        );
        let (hits, _) = paint(&text, &state, &Status::default(), 600);
        hits.iter().filter(|h| matches!(h.action, Action::Dock(_))).count()
    };
    assert_eq!(count("", ""), 0);
    assert_eq!(count("", "in_bar=true"), 2);
    assert_eq!(count("'mine'", "in_bar=true"), 2);
    // Beside the dock itself, and also while that is off.
    assert_eq!(count("'mine'", ""), 2);
    assert_eq!(count("'mine'", "enabled=false"), 2);
    assert_eq!(count("", "enabled=false\nin_bar=true"), 0);

    // With the room around it.
    let icon = |bar: u32, options: &str| {
        let text = format!(
            "[bar.main]\nthickness={bar}\nstart=['mine']\ncenter=[]\nend=[]\n[widget.mine]\ntype='dock'\n{options}"
        );
        let (hits, _) = paint(&text, &state, &Status::default(), 600);
        hits.iter().find(|h| matches!(h.action, Action::Dock(0))).unwrap().w
    };
    assert_eq!((icon(30, ""), icon(50, "")), (30, 42));
    let own = "follow_bar_height=false\nicon_size=24";
    assert_eq!((icon(30, own), icon(50, own)), (36, 36));
    // Never larger than the bar.
    assert_eq!(icon(20, own), 32);
}

#[test]
fn every_click_on_the_taskbar_lands_on_a_window_and_each_state_looks_its_own() {
    let state = |what: &str| {
        json!({"windows":[
            {"id":1,"output":"DP-1","focused":what=="focused","minimized":what=="minimized"},
            {"id":2,"output":"DP-1"},{"id":3,"output":"DP-1"}]})
    };
    for style in STYLES {
        let text = format!(
            "[bar.main]\nwidget_style='{style}'\nstart=['taskbar']\ncenter=[]\nend=[]\n[widget.taskbar]\nshow_active_indicator=false\nitem_spacing=9"
        );
        let show = |what: &str| paint(&text, &state(what), &Status::default(), 400);
        let (hits, open) = show("");
        let whole = hits.iter().find(|h| matches!(h.action, Action::Widget(_))).unwrap();
        for x in whole.x..whole.x + whole.w {
            let hit = hits.iter().find(|h| h.contains(x, whole.y + 9)).unwrap();
            assert!(matches!(hit.action, Action::Task(_)), "{style}: {x}");
        }
        let (used, gone) = (show("focused").1, show("minimized").1);
        assert!(open != used && open != gone && used != gone, "{style}");
    }
}

#[test]
fn crowded_bar_keeps_the_title_icons_whole() {
    let config = "[bar.main]\nstart=['active_window']\ncenter=['clock']\nend=['media']\n[widget.clock]\nformat='12:34'";
    let state = json!({"windows":[{"focused":true,"output":"DP-1","title":"Rougarou Settings"}]});
    let widths = |width| {
        let (hits, _) = paint(config, &state, &Status::default(), width);
        ["active_window", "media"].map(|id| {
            hits.iter().find(|h| matches!(&h.action, Action::Widget(w) if w == id)).unwrap().w
        })
    };
    let small = widths(200);
    assert_eq!(small, widths(240));
    assert!(small.into_iter().zip(widths(900)).all(|(icon, full)| icon > 12 && icon < full));

    let state = json!({"outputs":[{"name":"DP-1","active":0,"occupied":vec![true;9]}]});
    let (hits, _) = paint(
        "[widget.clock]\nformat='Wednesday, December 30 2026, 5:33 PM'",
        &state,
        &Status::default(),
        800,
    );
    let spaces = hits.iter().filter(|h| matches!(&h.action,
        Action::Command(cmd) if cmd["cmd"] == "focus-workspace"));
    assert_eq!(spaces.filter(|h| h.w >= 11).count(), 9);
}

#[test]
fn outer_lanes_stop_at_the_centre_and_the_end_lane_goes_first() {
    let clip = |center: &str| {
        paint(&format!("[bar.main]\nstart=['a','a','a']\ncenter=[{center}]\nend=['b','b']\n[widget.a]\ntype='text'\ntext='a long label on the left'\n[widget.b]\ntype='text'\ntext='right'\n[widget.c]\ntype='text'\ntext='mid'"),
        &json!({}), &Status::default(), 420).0
    };
    let edges = |hits: &[Hit], id: &str| {
        let of: Vec<_> = hits
            .iter()
            .filter(|h| matches!(&h.action, Action::Widget(w) if w == id))
            .collect();
        (
            of.iter().map(|h| h.x).min().unwrap(),
            of.iter().map(|h| h.x + h.w).max().unwrap(),
        )
    };
    let crowded = clip("");
    // The start lane is cut where the end lane begins.
    assert!(edges(&crowded, "a").1 <= edges(&crowded, "b").0 + 1);
    // One that has the room is not cut at all.
    let (hits, _) = paint(
        "[bar.main]\nmargin_ends=0\nstart=[]\ncenter=[]\nend=['b']\npadding=20\n[widget.b]\ntype='text'\ntext='right'",
        &json!({}),
        &Status::default(),
        420,
    );
    let (from, to) = edges(&hits, "b");
    assert!(from <= 400 - (to - 420).abs() - 20 && to == 420, "{from} {to}");
    let split = clip("'c'");
    assert!(edges(&split, "a").1 <= edges(&split, "c").0 + 8);
}

#[test]
fn live_widgets_show_what_goes_on() {
    let toml = "[bar.main]\nstart=['a']\ncenter=[]\nend=[]\n[widget.a]\ntype='KIND'\nMORE";
    let show = |kind: &str, more: &str, status: &Status| {
        let toml = toml.replace("KIND", kind).replace("MORE", more);
        let (hits, data) = paint(&toml, &json!({}), status, 300);
        (hits.iter().any(|h| matches!(&h.action, Action::Widget(id) if id == "a")), data)
    };
    let quiet = Status::default();
    let mut busy = Status::default();
    busy.sound = Some(std::array::from_fn(|i| 1. - i as f64 / 32.));
    assert!(!show("audio_visualizer", "", &quiet).0 && show("audio_visualizer", "", &busy).0);
    assert!(show("audio_visualizer", "show_when_idle=true", &quiet).0);
    let turned = show("audio_visualizer", "mirrored=false\nreversed=true", &busy);
    assert_ne!(turned.1, show("audio_visualizer", "mirrored=false", &busy).1);

    let mut stick = super::drives::Drive::default();
    stick.mount = Some("/stick".into());
    busy.drives = vec![stick];
    let unknown = show("drives", "", &busy);
    busy.disks = [("/stick".into(), (100., 5.))].into();
    assert!(unknown.0 && unknown.1 != show("drives", "", &busy).1);
    busy.clips = (3, None);
    busy.unread = 120;
    for kind in ["clipboard", "notifications"] {
        assert_ne!(show(kind, "", &quiet).1, show(kind, "", &busy).1, "{kind}");
        assert_ne!(show(kind, "look='icon'", &busy).1, show(kind, "", &busy).1, "{kind}");
    }
}
