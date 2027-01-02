//! Where a bar widget is set up: every kind has a place of its own, with the real widget in it
//! as it would look in all the states that its settings are about.
use super::super::{
    Status, art, bar,
    draw::Rect,
    drives, feed, settings,
    settings::Settings,
    status,
    style::{self, *},
    tray::Tray,
    view::{Variant, View},
};
use super::tr;
use super::{
    Act, Page, Slide,
    catalog::{self, Control, Row},
    controls::{SMALL, TALL, act, set},
    popups,
    store::{number, text, trimmed},
};
use serde_json::json;
use std::{cell::RefCell, rc::Rc};
use toml::{Table, Value};

const GAP: f64 = 8.;
const PAD: f64 = 12.;
/// How high the picture at the top is.
const HERO: f64 = 168.;
const SAMPLE: &str = "sample";
/// What a widget is put together from.
const PARTS: [&str; 5] = [
    "show_glyph",
    "show_label",
    "show_value",
    "show_temperature",
    "show_condition",
];

/// What the computer is doing while a widget is shown.
struct Moment {
    status: Status,
    state: serde_json::Value,
    night: bool,
    light: bool,
    /// On a bar at the side.
    side: bool,
}

/// An ordinary afternoon, but for what `what` says.
/// A song that is strong in the low notes.
fn loudness() -> [f64; 32] {
    std::array::from_fn(|i| {
        (1. - i as f64 / 31. * 0.8) * (0.62 + 0.38 * (i as f64 * 2.3).sin().abs())
    })
}

fn moment(what: &str) -> Moment {
    let mut s = Status::default();
    let level = |percent, muted| Some(status::Level { percent, muted });
    s.levels = [level(64, false), level(40, false), level(70, false)];
    (s.battery, s.charge) = (Some(62), "Discharging".into());
    s.flow = Some(status::Flow {
        watts: 12.4,
        minutes: Some(220),
    });
    s.media = Some(status::Track {
        playing: true,
        title: "Night Drive".into(),
        artist: "Nova".into(),
        art: Some(settings::asset("rougarou-default-bg.png")),
        length: 240.,
        position: 96.,
        ..Default::default()
    });
    (s.cpu, s.memory, s.memory_used, s.swap) = (Some(37), Some(52), Some(8400), Some(8));
    (s.cpu_temp, s.cpu_clock) = (Some(54.), Some((3600., 5200.)));
    s.gpu = status::Gpu {
        busy: Some(28.),
        temp: Some(49.),
        vram: Some((3 << 30, 12 << 30)),
    };
    s.network = Some((2.4e6, 3.1e5));
    s.disks.insert("/".into(), (1e12, 3.6e11));
    s.online = Some(feed::Network {
        ok: true,
        wifi: true,
        title: "Home".into(),
        aps: vec![feed::Ap {
            ssid: "Home".into(),
            signal: 52,
            secure: true,
            enterprise: false,
            active: true,
            saved: None,
            mhz: 5200,
        }],
        ..Default::default()
    });
    // A minute of ups and downs.
    s.samples = (0..60)
        .map(|i| {
            let wave = |k: f64| {
                0.5 + 0.3 * (f64::from(i) * k).sin() + 0.2 * (f64::from(i) * k * 2.7).cos()
            };
            status::Sample {
                cpu: 60. * wave(0.31),
                temp: Some(40. + 25. * wave(0.12)),
                memory: 45. + 14. * wave(0.09),
                gpu: Some(50. * wave(0.23)),
                vram: Some(25.),
                gpu_temp: Some(40. + 20. * wave(0.14)),
                down: 2.4e6 * wave(0.52),
                up: 3.1e5 * wave(0.37),
            }
        })
        .collect();
    s.radios = [Some(true); 2];
    s.paired = Some(feed::Bluetooth {
        devices: vec![feed::Device {
            name: "Headphones".into(),
            connected: true,
            battery: Some(80),
            ..Default::default()
        }],
        ..Default::default()
    });
    s.drives = ["/a", "/b"]
        .map(|mount| {
            let mut drive = drives::Drive::default();
            drive.mount = Some(mount.into());
            drive
        })
        .into();
    s.disks.insert("/a".into(), (64e9, 24e9));
    s.disks.insert("/b".into(), (16e9, 1e9));
    s.sound = Some(loudness());
    s.clips = (12, None);
    s.privacy[0] = vec!["Call".into()];
    (s.unread, s.caffeine) = (3, true);
    s.devices[super::super::devices::Panel::Power as usize] = "balanced".into();
    let mut keyboard = json!({"layout": "English (US)", "layouts": ["English (US)", "German"],
        "caps_lock": true, "num_lock": true, "scroll_lock": true});
    let mut windows = json!([
        {"id": 1, "title": "Field notes", "app_id": "", "output": SAMPLE, "workspace": 0, "focused": true},
        {"id": 2, "title": "Music", "app_id": "", "output": SAMPLE, "workspace": 0, "focused": false},
        {"id": 3, "title": "Mail", "app_id": "", "output": SAMPLE, "workspace": 1, "focused": false, "minimized": true}]);
    let mut out = Moment {
        night: true,
        light: false,
        side: false,
        state: json!({}),
        status: Status::default(),
    };
    match what {
        "charging" => s.charge = "Charging".into(),
        "full" => (s.battery, s.charge) = (Some(100), "Full".into()),
        "low" => s.battery = Some(5),
        "muted" => s.levels = [level(64, true), level(40, true), None],
        "unavailable" => s.levels[2] = None,
        "off" => (s.caffeine, out.night) = (false, false),
        "radio off" => (s.radios[1], s.paired) = (Some(false), None),
        "alone" => s.paired = None,
        "quiet" => (s.unread, s.privacy) = (0, Default::default()),
        "long" => {
            if let Some(track) = &mut s.media {
                track.title = "A song with a name that goes on and on and does not come to an end for a long while, as this one".into();
            }
            windows[0]["title"] = "Field notes, a document with a name that goes on and on and does not come to an end for a while".into();
        }
        "silence" => s.media = None,
        "paused" => {
            if let Some(track) = &mut s.media {
                track.playing = false;
            }
        }
        "vpn" => {
            if let Some(net) = &mut s.online {
                net.vpns = vec![("Office".into(), String::new(), true)];
            }
        }
        "performance" | "power-saver" => {
            s.devices[super::super::devices::Panel::Power as usize] = what.into()
        }
        "single" => keyboard["layouts"] = json!(["English (US)"]),
        "unlocked" => {
            for key in ["caps_lock", "num_lock", "scroll_lock"] {
                keyboard[key] = false.into();
            }
        }
        "no window" => windows = json!([]),
        "one app" => {
            for i in 0..3 {
                windows[i]["app_id"] = "app".into();
            }
        }
        "light" => out.light = true,
        "side" => out.side = true,
        _ => (),
    }
    out.state = json!({"windows": windows, "keyboard": keyboard, "outputs": [{"name": SAMPLE, "active": 0,
        "focused": true, "layout": "scrolling", "occupied": [true, true, false, true]}]});
    if what == "monitors" {
        let beside =
            json!({"name": "beside", "active": 1, "focused": false, "occupied": [true, true]});
        if let Some(all) = out.state["outputs"].as_array_mut() {
            all.push(beside);
        }
    }
    out.status = s;
    out
}

/// A switch, shown as the widget in the state it is about.
struct Flip<'a> {
    key: &'a str,
    /// What is going on in its picture.
    what: &'a str,
    /// What it is called there, if not by the name of the setting.
    label: &'a str,
    /// It takes something away instead of adding it.
    hides: bool,
    /// What the sample cannot show, as a glyph in the corner.
    badge: &'a str,
}

/// A part of the widget that can be there or not.
fn part<'a>(key: &'a str, what: &'a str) -> Flip<'a> {
    Flip {
        key,
        what,
        label: "",
        hides: false,
        badge: "",
    }
}

/// A state in which the widget can stay away. Without a setting it always shows.
fn state<'a>(key: &'a str, what: &'a str, label: &'a str) -> Flip<'a> {
    Flip {
        key,
        what,
        label,
        hides: true,
        badge: "",
    }
}

/// The parts a panel is split into: what the widget shows, how that looks, and what is seldom needed.
pub const BASICS: usize = 0;
pub const LOOK: usize = 1;
pub const MORE: usize = 2;

/// Which part of its panel a setting is in.
pub fn section(kind: &str, row: &Row) -> usize {
    let key = key(row);
    if kind == "custom_button"
        && ["actions.left", "actions.middle", "actions.right"].contains(&key.as_str())
    {
        return BASICS;
    }
    if catalog::common(kind, &key) {
        return MORE;
    }
    if kind == "den" {
        return match row.group.as_str() {
            "den.button" | "den.list" => BASICS,
            "den.layout" => LOOK,
            _ => MORE,
        };
    }
    match (kind, key.as_str()) {
        // For these it is what they are about.
        ("workspaces", "style") => BASICS,
        ("caffeine" | "nightlight", "hide_when_off") => BASICS,
        ("taskbar", "show_all_outputs" | "only_active_workspace") => BASICS,
        (
            "custom_button" | "control-center" | "clipboard" | "launcher" | "screenshot"
            | "session" | "settings" | "themes" | "wallpaper" | "drives",
            "glyph" | "custom_image" | "custom_image_colorize",
        ) => BASICS,
        (
            _,
            "look"
            | "style"
            | "underline_width"
            | "glyph"
            | "mute_glyph"
            | "custom_image"
            | "custom_image_colorize"
            | "glyph_position"
            | "icon_size"
            | "follow_bar_height"
            | "art_size"
            | "icon_scale"
            | "item_spacing"
            | "icon_spacing"
            | "active_opacity"
            | "inactive_opacity"
            | "pill_scale"
            | "active_pill_size"
            | "inactive_pill_size"
            | "color_1"
            | "color_2"
            | "change_color_on_hover"
            | "tint",
        ) => LOOK,
        (_, key) if key.ends_with("color") => LOOK,
        (
            _,
            "hide_when_plugged"
            | "hide_when_full"
            | "hide_when_off"
            | "hide_when_adapter_off"
            | "hide_when_no_connected_device"
            | "hide_when_no_media"
            | "hide_when_idle"
            | "hide_when_single_layout"
            | "hide_when_inactive"
            | "show_when_unavailable"
            | "show_when_idle"
            | "show_empty_label"
            | "title_scroll"
            | "vertical_format"
            | "tooltip_format"
            | "timezone"
            | "network_speed_unit"
            | "network_speed_compact"
            | "custom_label"
            | "label_min_width"
            | "label_show_units"
            | "label_overrides"
            | "labels_only_when_occupied"
            | "focused_output_only"
            | "show_all_outputs"
            | "artist_first"
            | "album_art_only"
            | "show_vpn_label"
            | "hidden"
            | "hidden_workspaces",
        ) => MORE,
        _ => BASICS,
    }
}

struct Bench<'a> {
    page: &'a Page,
    /// Which part of the panel is open.
    part: usize,
    rows: &'a [Row],
    kind: String,
    /// What the widget is set to, with what is being dragged right now.
    options: Table,
    base: RefCell<Settings>,
    size: (f64, f64),
    tray: Tray,
    weather: feed::Weather,
    /// The settings that have a place in the pictures.
    drawn: RefCell<Vec<String>>,
}

fn key(row: &Row) -> String {
    row.path[2..].join(".")
}

fn inner([x, y, w, h]: Rect, by: f64) -> Rect {
    [x + by, y + by, w - 2. * by, h - 2. * by]
}

fn line(v: &View, color: u32, points: &[(f64, f64)]) {
    art::line(v.c, color, points);
}

/// Text centred on a point.
fn middle(v: &View, text: &str, (size, weight): (f64, i32), [x, y, w]: [f64; 3], ink: u32) {
    let row = v.c.line(v.font(size, weight), text, Some(w.max(1.)));
    v.c.write(&row, x - row.w.min(w) / 2., y - row.h / 2., ink);
}

fn disc(v: &View, x: f64, y: f64, r: f64, color: u32) {
    art::disc(v.c, x, y, r, color);
}

/// Places next to each other, in as many lines as they need.
fn grid([x, y, w]: [f64; 3], n: usize, least: f64, high: f64) -> (impl Fn(usize) -> Rect, f64) {
    let across = (((w + GAP) / (least + GAP)) as usize).clamp(1, n.max(2));
    let each = (w - (across - 1) as f64 * GAP) / across as f64;
    let at = move |i: usize| {
        [
            x + (i % across) as f64 * (each + GAP),
            y + (i / across) as f64 * (high + GAP),
            each,
            high,
        ]
    };
    (at, y + n.div_ceil(across) as f64 * (high + GAP))
}

impl Page {
    /// Draws what is special about a kind of widget, and takes that out of `left`. Returns where it ends.
    pub fn bench<'a>(
        &self,
        v: &mut View,
        id: &str,
        rows: &'a [Row],
        part: usize,
        left: &mut Vec<&'a Row>,
        at: [f64; 3],
    ) -> f64 {
        let mut options = self
            .store
            .own(&["widget".into(), id.into()])
            .and_then(|t| t.as_table().cloned())
            .unwrap_or_default();
        if let Some((path, value)) = &self.store.live
            && let [root, of, key] = path.as_slice()
            && root == "widget"
            && of == id
        {
            options.insert(key.clone(), value.clone());
        }
        let mut bench = self.workbench(v, rows, self.store.kind(id), options);
        bench.part = part;
        let end = bench.draw(v, at);
        let drawn = bench.drawn.borrow();
        left.retain(|row| !drawn.contains(&key(row)));
        end
    }

    fn workbench<'a>(
        &'a self,
        v: &View,
        rows: &'a [Row],
        kind: String,
        mut options: Table,
    ) -> Bench<'a> {
        options.insert("type".into(), kind.clone().into());
        // Here it shows even while it is switched off on the bar.
        options.remove("enabled");
        let mut base = v.settings.clone();
        (base.weather.enabled, base.auto_locate) = (true, true);
        // There are no pins here, only windows.
        base.docks = super::super::look::dock(None).expect("built-in settings");
        let size = (base.bars.base.scale, base.bars.base.thickness);
        Bench {
            page: self,
            part: BASICS,
            rows,
            kind,
            options,
            base: base.into(),
            size,
            tray: Tray::idle(),
            weather: feed::Weather {
                place: String::new(),
                doc: json!({"current": {"temperature_2m": 18, "weather_code": 2, "is_day": 1}}),
            },
            drawn: Default::default(),
        }
    }

    /// The styles for a whole bar, each on a piece of it. Returns where they end.
    pub(super) fn bar_styles(&self, v: &mut View, path: &[String], at: [f64; 3]) -> f64 {
        let old = [&path[..path.len() - 1], &["capsule".to_string()]].concat();
        let own = self.store.get(path).map(|v| text(&v)).unwrap_or_default();
        let old_way = self.store.get(&old).and_then(|v| v.as_bool()) == Some(true);
        let now = match own.as_str() {
            "" if old_way => "capsule",
            "" => "none",
            style => style,
        };
        let shown = ["clock", "volume"].map(|kind| {
            let options = Table::from_iter([("look".into(), "icon".into())]);
            self.workbench(v, &[], kind.into(), options)
        });
        let (place, end) = grid(at, bar::STYLES.len(), 170., 104.);
        for (i, style) in bar::STYLES.into_iter().enumerate() {
            let rect @ [x, y, w, h] = place(i);
            let lit = v.slab(rect, style == now, v.over(rect));
            let foot = v.height(FONT_CAPTION) + 12.;
            let piece = [x + 8., y + 8., w - 16., h - foot - 10.];
            shown[0].scene(v, piece);
            let strip = [piece[0] + 6., piece[1] + 8., piece[2] - 12., piece[3] - 16.];
            shown[0].plate(v, strip);
            let half = strip[2] / 2.;
            for (bench, left) in shown.iter().zip([0., half]) {
                let spot = [strip[0] + left, strip[1], half, strip[3]];
                let over = [("style", Value::from(style))];
                bench.sample(v, &moment(""), &over, inner(spot, 3.), 1.);
            }
            let label = format!("settings.widgets.options.style-{style}");
            let ink = if style == now || v.over(rect) {
                lit
            } else {
                v.settings.role("on_surface_variant")
            };
            let foot = [x + w / 2., y + h - foot / 2. - 1., w - 16.];
            middle(v, tr(&label), (FONT_CAPTION, 700), foot, ink);
            // Only capsules have the colours and the outline that are set below.
            let run = Act::Set(vec![
                (path.to_vec(), Some(style.into())),
                (old.clone(), Some((style == "capsule").into())),
            ]);
            v.hits.push(bar::hit(rect, act(run)));
        }
        end - GAP
    }
}

impl<'a> Bench<'a> {
    /// A setting of the part that is open, while it applies.
    fn row(&self, name: &str) -> Option<&'a Row> {
        self.any(name)
            .filter(|row| section(&self.kind, row) == self.part)
            .filter(|row| !row.advanced || self.page.advanced())
    }

    /// A setting while it applies, for the picture at the top, which all parts have.
    fn any(&self, name: &str) -> Option<&'a Row> {
        self.rows
            .iter()
            .find(|row| key(row) == name && row.visible(&self.page.store))
    }

    fn value(&self, name: &str) -> Option<Value> {
        let row = self.rows.iter().find(|row| key(row) == name)?;
        self.page.store.get(&row.path)
    }
    fn on(&self, name: &str) -> bool {
        self.value(name).and_then(|v| v.as_bool()).unwrap_or(false)
    }
    fn num(&self, name: &str) -> f64 {
        self.value(name).as_ref().and_then(number).unwrap_or(0.)
    }
    fn word(&self, name: &str) -> String {
        self.value(name).map(|v| text(&v)).unwrap_or_default()
    }
    fn ink(&self, v: &View, name: &str, role: &str) -> u32 {
        v.settings
            .spec(&self.word(name))
            .unwrap_or(v.settings.role(role))
    }

    /// The setting is set at this place, so no row is needed for it.
    fn mark(&self, at: Rect, row: &Row) {
        self.page.tip(at, row);
        self.drawn.borrow_mut().push(key(row));
    }

    /// Draws the widget as it is on the bar, `k` times as large, with some options as given.
    fn sample(
        &self,
        v: &View,
        m: &Moment,
        over: &[(&str, Value)],
        rect @ [x, y, w, h]: Rect,
        k: f64,
    ) {
        let mut settings = self.base.borrow_mut();
        let mut options = self.options.clone();
        if self.kind == "text" && self.word("text").is_empty() {
            options.insert("text".into(), "Text".into());
        }
        for (key, value) in over {
            options.insert((*key).into(), value.clone());
        }
        // Nothing of it can be drawn here, so another widget wears its style.
        if self.kind == "tray" {
            options.insert("type".into(), "custom_button".into());
            options.insert("glyph".into(), "message".into());
        }
        settings.widgets = Table::from_iter([(SAMPLE.to_string(), Value::Table(options))]);
        settings.bars.base.position = if m.side {
            super::super::look::Edge::Left
        } else {
            super::super::look::Edge::Top
        };
        settings.night = [m.night, false];
        // Only this one shows the mode itself. The others are drawn in the colors that are used now.
        if self.kind == "theme_mode" {
            settings.light = m.light;
        }
        let mut k = k;
        // One that is too long is shown smaller.
        for last in [false, true] {
            let cfg = &mut settings.bars.base;
            (cfg.scale, cfg.thickness) = (self.size.0 * k, self.size.1 * k);
            let bar = bar::Bar {
                output: SAMPLE,
                settings: &settings,
                state: &m.state,
                apps: &[],
                status: &m.status,
                tray: &self.tray,
                weather: Some(&self.weather),
                pictures: None,
                pointer: None,
            };
            if last {
                return bar.sample(v.c, SAMPLE, rect);
            }
            let Some(long) = bar.length(v.c, SAMPLE) else {
                break;
            };
            let room = if m.side { h } else { w };
            if long > room {
                // Small type does not shrink quite as much as its size does.
                k *= (room / long * 0.95).max(0.3);
            }
        }
        v.c.glyph(
            style::glyph("eye-off"),
            20.,
            x + w / 2.,
            y + h / 2.,
            style::alpha(v.settings.role("on_surface_variant"), 0.5),
        );
    }

    /// The wallpaper with the edges of a picture.
    fn scene(&self, v: &View, rect: Rect) {
        let round = v.settings.radius(14.);
        self.page.scenery(v, rect, round);
        v.c.border(rect, [round; 4], 1., v.settings.role("outline"));
    }

    /// The widget on a piece of the bar.
    fn on_bar(&self, v: &View, what: &str, rect: Rect, k: f64) {
        self.plate(v, rect);
        self.sample(v, &moment(what), &[], inner(rect, 4.), k);
    }
    fn plate(&self, v: &View, rect: Rect) {
        let round = [v.settings.radius(12.).min(rect[3] / 2.); 4];
        let color = style::alpha(v.settings.role("surface"), 0.92);
        v.c.fill(rect, round, color);
        v.c.border(rect, round, 1., v.settings.role("outline"));
    }

    /// One thing to click, with a picture above its name.
    #[allow(clippy::too_many_arguments)]
    fn tile(
        &self,
        v: &mut View,
        rect @ [x, y, w, h]: Rect,
        row: &Row,
        (lit, undo): (bool, bool),
        label: &str,
        run: Act,
        picture: &dyn Fn(&View, Rect),
    ) {
        let ink = v.slab(rect, lit, v.over(rect));
        self.mark(rect, row);
        let foot = v.height(FONT_CAPTION) + 10.;
        picture(v, [x + 8., y + 8., w - 16., h - foot - 12.]);
        let ink = if lit || v.over(rect) {
            ink
        } else {
            v.settings.role("on_surface_variant")
        };
        let at = [x + w / 2., y + h - foot / 2. - 2., w - 16.];
        middle(v, label, (FONT_CAPTION, 700), at, ink);
        if undo {
            self.undo(v, row, rect);
        }
        v.hits.push(bar::hit(rect, act(run)));
    }

    fn undo(&self, v: &mut View, row: &Row, [x, y, w, _]: Rect) {
        if self.page.changed(row) {
            let color = v.settings.role("primary");
            v.c.fill([x + 8., y + 8., 6., 6.], [3.; 4], color);
        }
        self.page.undo(v, row, x + w - 4., y + 4., 26.);
    }

    /// The name of a setting whose choices follow. Returns where they start.
    fn head(&self, v: &mut View, row: &Row, [x, y, w]: [f64; 3]) -> f64 {
        self.page.title(v, row, [x + 2., y + 6., w - 4.], 1) + 8.
    }

    /// Below the first few of a long list: shows the others, or puts them away again.
    fn all(&self, v: &mut View, id: &str, label: &str, [x, y, w]: [f64; 3]) -> f64 {
        let (glyph, label) = if self.page.unfolded(id) {
            ("chevron-up", "Show fewer")
        } else {
            ("chevron-down", label)
        };
        let wide = v.button_width(glyph, label);
        let rect = [x + w - wide, y, wide, SMALL];
        v.button(
            rect,
            glyph,
            label,
            Variant::Ghost,
            act(Act::Group(id.into())),
        );
        y + SMALL + GAP
    }

    /// Every choice as the widget would look with it.
    fn choice(
        &self,
        v: &mut View,
        name: &str,
        what: &str,
        at: [f64; 3],
        (least, high): (f64, f64),
    ) -> f64 {
        let m = moment(what);
        self.choices(v, name, at, (least, high), &|v, value, rect| {
            self.sample(v, &m, &[(name, value.clone())], rect, 1.25);
        })
    }

    fn choices(
        &self,
        v: &mut View,
        name: &str,
        at @ [x, _, w]: [f64; 3],
        (least, high): (f64, f64),
        picture: &dyn Fn(&View, &Value, Rect),
    ) -> f64 {
        let Some(row) = self.row(name) else {
            return at[1];
        };
        let Control::Pick { options, .. } = &row.control else {
            return at[1];
        };
        let top = self.head(v, row, at);
        let now = self.word(name);
        let (place, end) = grid([x, top, w], options.len(), least, high);
        for (i, (value, label)) in options.iter().enumerate() {
            let lit = text(value) == now;
            let run = set(&row.path, value.clone());
            self.tile(v, place(i), row, (lit, false), label, run, &|v, rect| {
                picture(v, value, rect)
            });
        }
        end
    }

    /// Switches as pictures of the widget: with a part of it, or in a state in which it may stay away.
    fn flips(&self, v: &mut View, all: &[Flip], at: [f64; 3], (least, high): (f64, f64)) -> f64 {
        let all: Vec<_> = all
            .iter()
            .filter_map(|f| Some((f, self.row(f.key)?)))
            .collect();
        if all.is_empty() {
            return at[1];
        }
        let mut at = at;
        let title = if all.iter().all(|(flip, _)| flip.hides) {
            "Also show it when"
        } else if all.iter().all(|(flip, _)| PARTS.contains(&flip.key)) {
            "Include"
        } else {
            ""
        };
        if !title.is_empty() {
            let ink = v.settings.role("on_surface");
            let line = v.height(FONT_CAPTION);
            let place = (at[0] + 2., at[1] + 6. + line / 2.);
            v.text(title, (FONT_CAPTION, 700), place.0, place.1, at[2], ink);
            at[1] += line + 14.;
        }
        let (place, end) = grid(at, all.len(), least, high);
        for (i, (flip, row)) in all.into_iter().enumerate() {
            let (rect, m) = (place(i), moment(flip.what));
            let on = self.on(flip.key);
            let mut label = if flip.label.is_empty() {
                row.title.clone()
            } else {
                flip.label.into()
            };
            if flip.hides && on {
                label += "  ·  Hidden";
            }
            let run = set(&row.path, !on);
            self.tile(
                v,
                rect,
                row,
                (on != flip.hides, true),
                &label,
                run,
                &|v, rect| {
                    let over: Vec<_> = match flip.key {
                        _ if flip.hides => vec![],
                        // Each part by itself, or they would all look the same.
                        key if PARTS.contains(&key) => PARTS
                            .iter()
                            .map(|part| (*part, Value::from(*part == key)))
                            .chain([("visualization", "none".into())])
                            .collect(),
                        key => vec![(key, true.into())],
                    };
                    self.sample(v, &m, &over, rect, 1.25);
                    let ink = v.settings.role("primary");
                    let at = (rect[0] + rect[2] - 14., rect[1] + rect[3] - 8.);
                    if !flip.badge.is_empty() {
                        v.c.glyph(style::glyph(flip.badge), 17., at.0, at.1, ink);
                    }
                },
            );
        }
        end
    }

    /// A number to drag anywhere on its card, with a picture of what it does.
    fn scrub(
        &self,
        v: &mut View,
        name: &str,
        rect @ [x, y, w, h]: Rect,
        picture: &dyn Fn(&View, Rect, f64),
    ) {
        let Some(row) = self.row(name) else { return };
        let Control::Slider {
            min,
            max,
            step,
            int,
            ..
        } = row.control
        else {
            return;
        };
        let n = self.num(name);
        v.slab(rect, false, v.over(rect));
        self.mark(rect, row);
        let top = self.page.title(v, row, [x + PAD, y + 10., w - 2. * PAD], 1) + 4.;
        let track = y + h - 14.;
        picture(v, [x + PAD, top, w - 2. * PAD, track - 12. - top], n);
        let shown = if int {
            trimmed(n.round())
        } else {
            trimmed((n * 100.).round() / 100.)
        };
        let accent = v.settings.role("primary");
        let label = v.c.line(v.font(FONT_CAPTION, 700), &shown, None);
        let room = w - 2. * PAD - 44.;
        v.c.write(&label, x + w - PAD - label.w, track - label.h / 2., accent);
        let part = ((n - min) / (max - min)).clamp(0., 1.);
        let outline = v.settings.role("outline");
        v.c.fill([x + PAD, track - 2., room, 4.], [2.; 4], outline);
        v.c.fill([x + PAD, track - 2., room * part, 4.], [2.; 4], accent);
        let knob = x + PAD + 6. + (room - 12.) * part;
        if v.over(rect) {
            disc(v, knob, track, 10., style::alpha(accent, 0.2));
        }
        disc(v, knob, track, 6., accent);
        v.hits.push(bar::hit(
            rect,
            act(Act::Slide(Slide {
                path: row.path.clone(),
                high: None,
                item: None,
                left: x + PAD,
                wide: room,
                min,
                max,
                step,
                int,
                floor: f64::MIN,
            })),
        ));
    }

    /// The numbers that are there, side by side.
    fn scrubs(
        &self,
        v: &mut View,
        all: &[&str],
        at: [f64; 3],
        (least, high): (f64, f64),
        picture: &dyn Fn(&View, &str, Rect, f64),
    ) -> f64 {
        let all: Vec<_> = all.iter().filter(|k| self.row(k).is_some()).collect();
        if all.is_empty() {
            return at[1];
        }
        let (place, end) = grid(at, all.len(), least, high);
        for (i, name) in all.into_iter().enumerate() {
            self.scrub(v, name, place(i), &|v, rect, n| picture(v, name, rect, n));
        }
        end
    }

    /// Paint pots: what each colour is for, on the colour.
    fn dyes(&self, v: &mut View, all: &[(&str, &str)], at: [f64; 3]) -> f64 {
        self.pots(v, all, at, 200.)
    }

    fn pots(&self, v: &mut View, all: &[(&str, &str)], at: [f64; 3], least: f64) -> f64 {
        let all: Vec<_> = all
            .iter()
            .filter_map(|(name, glyph)| Some((self.row(name)?, *name, *glyph)))
            .collect();
        if all.is_empty() {
            return at[1];
        }
        let (place, end) = grid(at, all.len(), least, 58.);
        for (i, (row, name, glyph)) in all.into_iter().enumerate() {
            let rect @ [x, y, w, h] = place(i);
            let none = match &row.control {
                Control::Color(none) => none.as_deref(),
                _ => None,
            };
            let now = self.word(name);
            let color = v.settings.spec(&now);
            let ink = v.lit(
                rect,
                color.unwrap_or(v.settings.role("outline")),
                color.is_some(),
                v.over(rect),
            );
            self.mark(rect, row);
            let (cx, cy) = (x + PAD + 17., y + h / 2.);
            let surface = v.settings.role("surface");
            disc(v, cx, cy, 17., color.unwrap_or(surface));
            v.c.ring(cx, cy, 17., 1.5, 1., v.settings.role("outline"));
            v.c.glyph(
                style::glyph(glyph),
                16.,
                cx,
                cy,
                color.map_or(v.settings.role("on_surface"), |c| {
                    super::super::generate::readable(surface, c, 3.)
                }),
            );
            let left = x + PAD + 34. + SPACE_MD;
            let room = x + w - left - PAD - if self.page.changed(row) { 24. } else { 0. };
            v.text(&row.title, (FONT_CAPTION, 700), left, cy - 9., room, ink);
            let label = if now.is_empty() {
                none.unwrap_or("As on the bar")
            } else {
                &now
            };
            let quiet = if color.is_some() { ink } else { v.settings.role("on_surface_variant") };
            v.text(label, (FONT_MINI, 400), left, cy + 10., room, quiet);
            self.page.undo(v, row, x + w - 4., y + 4., 26.);
            let ask = self.page.colors(v, rect, &row.path, none);
            v.hits.push(bar::hit(rect, act(Act::Ask(ask))));
        }
        end
    }

    /// Settings that are typed or chosen from a list, side by side.
    fn fields(&self, v: &mut View, all: &[(&str, &str)], at: [f64; 3], least: f64) -> f64 {
        let all: Vec<_> = all
            .iter()
            .filter_map(|(name, label)| Some((self.row(name)?, *label)))
            .collect();
        if all.is_empty() {
            return at[1];
        }
        let high = all
            .iter()
            .map(|(row, _)| self.page.tall(v, row))
            .fold(0., f64::max)
            + v.height(FONT_CAPTION)
            + 30.;
        let (place, end) = grid(at, all.len(), least, high);
        for (i, (row, label)) in all.into_iter().enumerate() {
            let rect @ [x, y, w, _] = place(i);
            // Darker than the others, for the field to stand out.
            let round = [v.settings.radius(10.); 4];
            v.c.fill(rect, round, v.settings.role("surface"));
            v.c.border(rect, round, 1., v.settings.role("outline"));
            self.mark(rect, row);
            let mut named = row.clone();
            if !label.is_empty() {
                named.title = label.into();
            }
            let top = self
                .page
                .title(v, &named, [x + PAD, y + 11., w - 2. * PAD], 1)
                + 8.;
            let tall = self.page.tall(v, row);
            self.page
                .control(v, row, [x + PAD, top, w - 2. * PAD, tall]);
        }
        end
    }

    /// Icons that suit the widget, all the others, and a picture of one's own.
    fn gallery(
        &self,
        v: &mut View,
        name: &str,
        fallback: &str,
        icons: &[&str],
        at @ [x, _, w]: [f64; 3],
    ) -> f64 {
        const CELL: f64 = 46.;
        let Some(row) = self.row(name) else {
            return at[1];
        };
        let top = self.head(v, row, at);
        let image = (name == "glyph")
            .then(|| self.row("custom_image"))
            .flatten();
        let picture = self.word("custom_image");
        let pictured = image.is_some() && !picture.is_empty();
        let now = self.word(name);
        let now = if now.is_empty() { fallback } else { &now };
        // The first of them is what the widget comes with.
        let mut shown = vec![fallback];
        // Two names may stand for one glyph.
        let mut seen = vec![style::glyph(fallback), style::glyph("dots")];
        for icon in icons {
            let glyph = style::glyph(icon);
            if !seen.contains(&glyph) {
                seen.push(glyph);
                shown.push(icon);
            }
        }
        if !shown.contains(&now) {
            shown.push(now);
        }
        let own = catalog::widget_default(&self.kind, name).map(|d| text(&d));
        let across = (((w + GAP) / (CELL + GAP)) as usize).max(1);
        let place = |i: usize| {
            [
                x + (i % across) as f64 * (CELL + GAP),
                top + (i / across) as f64 * (CELL + GAP),
                CELL,
                CELL,
            ]
        };
        let count = shown.len() + 1 + usize::from(image.is_some());
        let end = top + count.div_ceil(across) as f64 * (CELL + GAP);
        self.mark([x, at[1], w, end - at[1]], row);
        let path = row.path.clone();
        let clear = image.filter(|_| pictured).map(|row| row.path.clone());
        let choose = move |glyph: &str| {
            let mut all = vec![(path.clone(), Some(Value::from(glyph)))];
            all.extend(clear.clone().map(|path| (path, Some("".into()))));
            Act::Set(all)
        };
        for (i, icon) in shown.iter().enumerate() {
            let rect = place(i);
            let lit = *icon == now && !pictured;
            let ink = v.slab(rect, lit, v.over(rect));
            let ink = if lit { ink } else { v.settings.role("on_surface_variant") };
            v.c.glyph(
                style::glyph(icon),
                22.,
                rect[0] + CELL / 2.,
                rect[1] + CELL / 2.,
                ink,
            );
            let value = if i == 0 && own.as_deref() == Some("") {
                ""
            } else {
                icon
            };
            v.hits.push(bar::hit(rect, act(choose(value))));
        }
        let quiet = v.settings.role("on_surface_variant");
        let (rect, start) = (place(shown.len()), now.to_string());
        v.slab(rect, false, v.over(rect));
        let dots = style::glyph("dots");
        v.c.glyph(dots, 20., rect[0] + CELL / 2., rect[1] + CELL / 2., quiet);
        let pick: popups::Pick = Rc::new(choose);
        let more = Act::Open(Rc::new(move || popups::Ask::glyphs(&start, pick.clone())));
        v.hits.push(bar::hit(rect, act(more)));
        let Some(image) = image else { return end };
        let rect = place(shown.len() + 1);
        v.slab(rect, pictured, v.over(rect));
        self.mark(rect, image);
        let file = if picture.contains('/') {
            settings::expand(&picture)
        } else {
            settings::asset(&picture)
        };
        let drawn = pictured
            && super::super::draw::with_image(&file, |icon| {
                v.c.picture(icon, rect[0] + 9., rect[1] + 9., CELL - 18., 1.)
            })
            .is_some();
        if !drawn {
            let plus = style::glyph("photo-plus");
            v.c.glyph(plus, 20., rect[0] + CELL / 2., rect[1] + CELL / 2., quiet);
        }
        let path = image.path.clone();
        let pick: popups::Pick = Rc::new(move |file: &str| set(&path, file));
        let ask = Act::Open(Rc::new(move || {
            popups::Ask::files(&picture, false, pick.clone())
        }));
        v.hits.push(bar::hit(rect, act(ask)));
        if !pictured {
            // There is nothing to colour.
            self.drawn.borrow_mut().push("custom_image_colorize".into());
            return end;
        }
        self.flips(
            v,
            &[part("custom_image_colorize", "")],
            [x, end, w.min(260.)],
            (200., 84.),
        )
    }

    /// How long the widget may get, on a ruler below it.
    fn ruler(&self, v: &mut View, low: &str, high: &str, what: &str, [x, y, w]: [f64; 3]) -> f64 {
        const HIGH: f64 = 128.;
        let Some(top) = self.row(high) else { return y };
        let Control::Slider { max, step, .. } = top.control else {
            return y;
        };
        let bottom = self.row(low);
        let rect = [x, y, w, HIGH];
        v.slab(rect, false, v.over(rect));
        self.mark(rect, top);
        if let Some(row) = bottom {
            self.mark(rect, row);
        }
        let (role, left, wide) = (
            |name| v.settings.role(name),
            x + PAD + 4.,
            w - 2. * PAD - 8.,
        );
        let (accent, quiet, ink) = (
            role("primary"),
            role("on_surface_variant"),
            role("on_surface"),
        );
        let k = wide / max;
        let (from, to) = (bottom.map_or(0., |_| self.num(low)), self.num(high));
        let title = match bottom {
            Some(_) => format!("Between {from:.0} and {to:.0} pixels long"),
            None => format!("Up to {to:.0} pixels long"),
        };
        v.text(&title, (FONT_CAPTION, 700), x + PAD, y + 20., w * 0.7, ink);
        let place = [left, y + 36., (to * k).max(24.), 44.];
        self.plate(v, place);
        self.sample(v, &moment(what), &[], inner(place, 3.), k.min(1.2));
        let track = y + 96.;
        for n in 0..=(max / 20.) as i32 {
            let long = if n % 5 == 0 { 10. } else { 5. };
            let at = left + f64::from(n) * 20. * k;
            v.c.fill([at, track, 1., long], [0.; 4], style::alpha(quiet, 0.6));
            if n % 10 == 0 {
                let at = [at, track + 18., 60.];
                middle(v, &(n * 20).to_string(), (FONT_MINI, 400), at, quiet);
            }
        }
        v.c.fill(
            [left + from * k, track - 3., (to - from).max(0.) * k, 4.],
            [2.; 4],
            accent,
        );
        for n in [bottom.map(|_| from), Some(to)].into_iter().flatten() {
            v.c.fill([left + n * k - 4., track - 11., 8., 20.], [4.; 4], accent);
        }
        let mut right = x + w - 4.;
        for row in [Some(top), bottom].into_iter().flatten() {
            right -= self.page.undo(v, row, right, y + 5., 26.);
        }
        let slide = Slide {
            path: bottom.unwrap_or(top).path.clone(),
            high: bottom.map(|_| top.path.clone()),
            item: None,
            left: left - 2.,
            wide: wide + 4.,
            min: 0.,
            max,
            step,
            int: true,
            floor: f64::MIN,
        };
        v.hits.push(bar::hit(rect, act(Act::Slide(slide))));
        y + HIGH + GAP
    }

    /// A long title, and how it gets through when there is no room for it.
    fn titles(&self, v: &mut View, at: [f64; 3]) -> f64 {
        self.choices(v, "title_scroll", at, (170., 92.), &|v, value, rect| {
            let [x, y, w, h] = inner(rect, 4.);
            let (ink, accent) = (v.settings.role("on_surface"), v.settings.role("primary"));
            let font = v.font(FONT_BODY, 500);
            let text = "A title that is too long for its place on the bar";
            let mode = value.as_str().unwrap_or_default();
            let row = v.c.line(font, text, (mode == "none").then_some(w));
            let away = if mode == "none" { 0. } else { 46. };
            v.c.clip([x, y, w, h], [0.; 4], || {
                v.c.write(&row, x - away, y + h / 2. - row.h / 2. - 6., ink)
            });
            let low = y + h - 6.;
            match mode {
                "always" => {
                    v.c.glyph(style::glyph("arrow-left"), 16., x + w / 2., low, accent)
                }
                "on_hover" => {
                    v.c.glyph(
                        style::glyph("arrow-left"),
                        16.,
                        x + w / 2. - 12.,
                        low,
                        accent,
                    );
                    v.c.glyph(
                        style::glyph("hand-finger"),
                        16.,
                        x + w / 2. + 12.,
                        low,
                        accent,
                    )
                }
                _ => {
                    v.c.glyph(style::glyph("dots"), 16., x + w / 2., low, accent)
                }
            };
        })
    }

    fn draw(&self, v: &mut View, at @ [x, y, w]: [f64; 3]) -> f64 {
        let end = self.kind(v, at);
        let Some(end) = end else { return y };
        let end = self.choice(v, "look", "", [x, end, w], (200., 88.));
        if self.kind == "workspaces" {
            return end;
        }
        let end = if self.kind == "spacer" {
            // A gap has no look of its own, only its divider has a colour.
            let mut drawn = self.drawn.borrow_mut();
            drawn.extend(["style", "underline_width"].map(String::from));
            end
        } else {
            self.style(v, [x, end, w])
        };
        let end = self.dyes(v, &[("color", "palette")], [x, end, w]);
        if self.kind == "spacer" {
            return end;
        }
        self.scrubs(
            v,
            &["underline_width"],
            [x, end, w],
            (200., 104.),
            &|v, _, rect, _| {
                self.sample(v, &moment(""), &[], rect, 1.);
            },
        )
    }

    fn kind(&self, v: &mut View, at: [f64; 3]) -> Option<f64> {
        Some(match self.kind.as_str() {
            "active_window" => self.window(v, at),
            "audio_visualizer" => self.visualizer(v, at),
            "battery" => self.battery(v, at),
            "bluetooth" => self.bluetooth(v, at),
            "brightness" => self.brightness(v, at),
            "clock" => self.clock(v, at),
            "custom_button" => self.button(v, at),
            "caffeine" | "nightlight" => self.night(v, at),
            "keyboard_layout" => self.keyboard(v, at),
            "rougarou_layout" => self.tiling(v, at),
            "lock_keys" => self.locks(v, at),
            "media" => self.media(v, at),
            "network" => self.network(v, at),
            "notifications" => self.bell(v, at),
            "power_profile" => self.profile(v, at),
            "dock" => self.dock(v, at),
            "drives" => self.drives(v, at),
            "privacy" => self.privacy(v, at),
            "spacer" => self.spacer(v, at),
            "sysmon" => self.sysmon(v, at),
            "taskbar" => self.taskbar(v, at),
            "text" => self.words(v, at),
            "theme_mode" => self.day(v, at),
            "tray" => self.shelf(v, at),
            "volume" => self.volume(v, at),
            "weather" => self.weather(v, at),
            "workspaces" => self.workspaces(v, at),
            "control-center" | "clipboard" | "den" | "launcher" | "screenshot" | "session" | "settings"
            | "themes" | "wallpaper" => self.opener(v, at),
            // One that this shell does not know.
            _ => return None,
        })
    }

    /// The styles, and a way to give the one that is chosen to the whole bar.
    fn style(&self, v: &mut View, at @ [x, y, w]: [f64; 3]) -> f64 {
        let end = self.choices(v, "style", at, (128., 88.), &|v, value, rect| {
            // A capsule can have the colour of the tile, so a piece of the bar goes behind it.
            self.plate(v, rect);
            let over = [("style", value.clone())];
            self.sample(v, &moment(""), &over, inner(rect, 4.), 1.25);
        });
        let own = self.word("style");
        let Some(row) = self.row("style").filter(|_| end > y && !own.is_empty()) else {
            return end;
        };
        let label = "Use for the whole bar";
        let wide = v.button_width("check", label);
        let bar = vec!["bar".into(), catalog::bar(&self.page.store).to_string()];
        let of = |key: &str| [bar.clone(), vec![key.into()]].concat();
        let run = Act::Set(vec![
            (of("widget_style"), Some(own.as_str().into())),
            (of("capsule"), Some((own == "capsule").into())),
            (row.path.clone(), Some("".into())),
        ]);
        let rect = [x + w - wide, end, wide, TALL];
        v.button(rect, "check", label, Variant::Default, act(run));
        end + TALL + GAP
    }

    // ---- One for each kind ----

    /// A window with its title, and the bar above that says the same.
    fn window(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        let rect = [x, y, w, HERO];
        self.scene(v, rect);
        self.on_bar(v, "", [x + 12., y + 10., w - 24., 40.], 1.1);
        let role = |name| v.settings.role(name);
        let body = [x + w * 0.16, y + 66., w * 0.68, HERO - 66.];
        let r = v.settings.radius(10.);
        v.c.fill(body, [r, r, 0., 0.], role("surface"));
        v.c.fill(
            [body[0], body[1], body[2], 28.],
            [r, r, 0., 0.],
            role("surface_variant"),
        );
        let title = "Field notes";
        let at = [x + w / 2., body[1] + 14., body[2] - 90.];
        middle(v, title, (FONT_CAPTION, 700), at, role("on_surface"));
        for (i, color) in ["error", "tertiary", "primary"].into_iter().enumerate() {
            let at = body[0] + body[2] - 18. - 16. * i as f64;
            disc(v, at, body[1] + 14., 5., role(color));
        }
        for (i, part) in [0.7, 0.86, 0.5].into_iter().enumerate() {
            let at = [
                body[0] + 18.,
                body[1] + 44. + 16. * i as f64,
                body[2] * part - 18.,
                5.,
            ];
            v.c.fill(at, [2.5; 4], style::alpha(role("on_surface_variant"), 0.35));
        }
        let mut y = y + HERO + GAP;
        y = self.choices(v, "display", [x, y, w], (170., 92.), &|v, value, rect| {
            // The least length would push a lone icon to the side.
            let over = [("display", value.clone()), ("min_length", 0.into())];
            self.sample(v, &moment(""), &over, rect, 1.25);
        });
        y = self.ruler(v, "min_length", "max_length", "long", [x, y, w]);
        y = self.titles(v, [x, y, w]);
        let half = (w - GAP) / 2.;
        self.scrub(v, "icon_size", [x, y, half, 104.], &|v, [x, y, w, h], n| {
            let glyph = style::glyph("app-window");
            let color = v.settings.role("primary");
            v.c.glyph(glyph, n.min(h), x + w / 2., y + h / 2., color);
        });
        if self.row("icon_size").is_some() {
            y += 104. + GAP;
        }
        let empty = [part("show_empty_label", "no window")];
        self.flips(v, &empty, [x, y, w], (200., 88.))
    }

    /// The bars themselves, as many, as wide and in the colours that are set.
    fn visualizer(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        let shade = v.settings.role("surface");
        let bars = |v: &View, rect: Rect, count: usize, flags: [bool; 3]| {
            let colors = (
                self.ink(v, "color_1", "primary"),
                self.ink(v, "color_2", "primary"),
            );
            art::wave(v.c, rect, &loudness(), count, flags, colors, false);
        };
        let flags = ["mirrored", "reversed", "centered"].map(|k| self.on(k));
        let count = (self.num("bands") as usize).clamp(2, 128);
        let rect = [x, y, w, HERO];
        let round = [v.settings.radius(14.); 4];
        v.c.fill(rect, round, shade);
        v.c.border(rect, round, 1., v.settings.role("outline"));
        bars(v, inner(rect, 22.), count, flags);
        let mut y = y + HERO + GAP;
        let keys = ["mirrored", "reversed", "centered"];
        let (place, end) = grid([x, y, w], keys.len(), 150., 92.);
        if self.part == BASICS {
            y = end;
        }
        for (i, name) in keys.into_iter().enumerate() {
            let Some(row) = self.row(name) else { continue };
            let on = self.on(name);
            let mut with = flags;
            with[i] = true;
            let run = set(&row.path, !on);
            self.tile(v, place(i), row, (on, true), &row.title, run, &|v, rect| {
                bars(v, inner(rect, 6.), 17, with)
            });
        }
        y = self.dyes(
            v,
            &[("color_1", "volume"), ("color_2", "volume")],
            [x, y, w],
        );
        self.scrubs(
            v,
            &["bands", "width"],
            [x, y, w],
            (240., 104.),
            &|v, name, rect, n| {
                if name == "bands" {
                    bars(v, rect, (n as usize).clamp(2, 128), flags);
                } else {
                    let part = (n / 2048.).sqrt();
                    let [x, y, w, h] = rect;
                    bars(v, [x + w * (1. - part) / 2., y, w * part, h], 16, flags);
                }
            },
        )
    }

    /// A battery large enough to see into.
    fn battery(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        self.scene(v, [x, y, w, HERO]);
        let role = |name| v.settings.role(name);
        let (bw, bh) = ((w * 0.42).min(300.), 92.);
        let [bx, by] = [x + w * 0.27 - bw / 2., y + (HERO - bh) / 2.];
        let back = style::alpha(role("surface"), 0.9);
        art::battery(
            v.c,
            [bx, by, bw, bh],
            0.62,
            role("primary"),
            role("on_surface"),
            back,
        );
        self.on_bar(
            v,
            "",
            [x + w * 0.58, y + HERO / 2. - 26., w * 0.36, 52.],
            1.5,
        );
        let mut y = y + HERO + GAP;
        y = self.flips(
            v,
            &[
                state("hide_when_plugged", "charging", "Plugged in"),
                state("hide_when_full", "full", "Full"),
            ],
            [x, y, w],
            (150., 88.),
        );
        y = self.flips(v, &[part("show_label", "")], [x, y, w], (150., 88.));
        y = self.choice(v, "label_content", "", [x, y, w], (150., 88.));
        y = self.choice(v, "display_mode", "", [x, y, w], (150., 88.));
        let half = (w - GAP) / 2.;
        if self.row("warning_color").is_some() {
            self.on_bar(v, "low", [x + half + GAP, y, half, 58.], 1.2);
        }
        self.dyes(v, &[("warning_color", "battery-1")], [x, y, half])
    }

    /// What is in reach, around the adapter.
    fn bluetooth(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        let rect = [x, y, w, HERO];
        self.scene(v, rect);
        let accent = v.settings.role("primary");
        let surface = v.settings.role("surface");
        let (cx, cy) = (x + w / 2., y + HERO / 2.);
        v.c.clip(rect, [v.settings.radius(14.); 4], || {
            for i in (1..=5).rev() {
                let r = 44. * f64::from(i) + 20.;
                disc(v, cx, cy, r, style::alpha(surface, 0.18));
                v.c.ring(cx, cy, r, 1.5, 1., style::alpha(accent, 0.5));
            }
        });
        for (glyph, across, down, near) in [
            ("headphones", -0.24, -0.2, true),
            ("mouse-2", 0.25, 0.22, false),
            ("device-gamepad-2", -0.37, 0.24, false),
            ("device-mobile", 0.38, -0.2, false),
        ] {
            let (px, py) = (cx + w * across, cy + HERO * down);
            if near {
                // From the edge of what covers the middle.
                let out = 80. / (px - cx).abs().max(80.);
                line(
                    v,
                    accent,
                    &[(cx + (px - cx) * out, cy + (py - cy) * out), (px, py)],
                );
            }
            disc(v, px, py, 20., if near { accent } else { surface });
            let ink = v.settings.role(if near {
                "on_primary"
            } else {
                "on_surface_variant"
            });
            v.c.glyph(style::glyph(glyph), 20., px, py, ink);
        }
        self.on_bar(v, "", [cx - 80., cy - 24., 160., 48.], 1.2);
        let y = self.flips(
            v,
            &[
                state(
                    "hide_when_no_connected_device",
                    "alone",
                    "Nothing connected",
                ),
                state("hide_when_adapter_off", "radio off", "Bluetooth off"),
            ],
            [x, y + HERO + GAP, w],
            (150., 88.),
        );
        let parts = [part("show_glyph", ""), part("show_label", "")];
        self.flips(v, &parts, [x, y, w], (150., 88.))
    }

    /// The sun, over a room that gets lighter towards it.
    fn brightness(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        let (rect, round) = ([x, y, w, HERO], [v.settings.radius(14.); 4]);
        v.c.gradient(
            rect,
            round,
            false,
            &[(0., 0xff12_1420), (0.55, 0xff5a_4a48), (1., 0xffff_d58a)],
        );
        let (cx, cy) = (x + w * 0.8, y + HERO / 2.);
        for i in 0..12 {
            let turn = f64::from(i) / 12. * std::f64::consts::TAU;
            let at = |r: f64| (cx + r * turn.cos(), cy + r * turn.sin());
            line(v, 0xffff_f3d0, &[at(46.), at(60.)]);
        }
        disc(v, cx, cy, 36., 0xffff_f3d0);
        self.on_bar(v, "", [x + w * 0.1, cy - 26., w * 0.42, 52.], 1.5);
        self.flips(
            v,
            &[
                part("show_glyph", ""),
                part("show_label", ""),
                Flip {
                    label: "Without a screen to dim",
                    ..part("show_when_unavailable", "unavailable")
                },
            ],
            [x, y + HERO + GAP, w],
            (170., 92.),
        )
    }

    /// A clock on the wall, faces for it, and places in the world.
    fn clock(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        /// How many formats there are at first.
        const FACES: usize = 7;
        const ZONES: [(&str, &str); 12] = [
            ("", "Here"),
            ("America/Los_Angeles", "Los Angeles"),
            ("America/New_York", "New York"),
            ("America/Sao_Paulo", "São Paulo"),
            ("UTC", "UTC"),
            ("Europe/London", "London"),
            ("Europe/Berlin", "Berlin"),
            ("Africa/Cairo", "Cairo"),
            ("Asia/Dubai", "Dubai"),
            ("Asia/Kolkata", "Mumbai"),
            ("Asia/Tokyo", "Tokyo"),
            ("Australia/Sydney", "Sydney"),
        ];
        self.scene(v, [x, y, w, HERO]);
        let role = |name| v.settings.role(name);
        let zone = self.word("timezone");
        // The hour, and how much of it is over.
        let read = |zone: &str| {
            let now = style::time_in("{:%H:%M}", zone);
            let (h, m) = now.split_once(':').unwrap_or_default();
            let n = |t: &str| t.parse::<f64>().unwrap_or(0.);
            n(h) + n(m) / 60.
        };
        let (cx, cy, r) = (x + w * 0.17, y + HERO / 2., 66.);
        disc(v, cx, cy, r, style::alpha(role("surface"), 0.95));
        v.c.ring(cx, cy, r, 3., 1., role("primary"));
        let at = |part: f64, r: f64| {
            let turn = (part - 0.25) * std::f64::consts::TAU;
            (cx + r * turn.cos(), cy + r * turn.sin())
        };
        for i in 0..12 {
            let (px, py) = at(f64::from(i) / 12., r - 11.);
            let size = if i % 3 == 0 { 3. } else { 1.5 };
            disc(v, px, py, size, role("on_surface_variant"));
        }
        let hour = read(&zone);
        line(v, role("on_surface"), &[(cx, cy), at(hour / 12., 30.)]);
        line(v, role("primary"), &[(cx, cy), at(hour.fract(), 46.)]);
        disc(v, cx, cy, 5., role("primary"));
        self.on_bar(v, "", [x + w * 0.34, cy - 28., w * 0.62, 56.], 1.4);
        let mut y = y + HERO + GAP;

        if let Some(row) = self.row("format") {
            y = self.head(v, row, [x, y, w]);
            let faces = catalog::formats(catalog::Time::Clock);
            let chosen = self.page.preset(row, catalog::Time::Clock);
            let now = self.word("format");
            // A handful with the chosen one, until all are asked for.
            let few = chosen.filter(|i| *i >= FACES).into_iter();
            let shown: Vec<_> = if self.page.unfolded("widget-faces") {
                (0..=faces.len()).collect()
            } else {
                (0..FACES).chain(few).chain([faces.len()]).collect()
            };
            let (place, end) = grid([x, y, w], shown.len(), 200., 44.);
            for (n, i) in shown.into_iter().enumerate() {
                let rect @ [left, top, wide, high] = place(n);
                let lit = chosen.unwrap_or(faces.len()) == i;
                let ink = v.slab(rect, lit, v.over(rect));
                let (shown, run) = match faces.get(i) {
                    Some(face) => (
                        style::time_in(&face.replace("\\n", "\n"), &zone),
                        set(&row.path, *face),
                    ),
                    None => ("Write your own…".into(), Act::Custom(row.path.clone())),
                };
                let lines: Vec<_> = shown.trim().lines().collect();
                for (n, part) in lines.iter().enumerate() {
                    let down = top + high * (n as f64 + 1.) / (lines.len() as f64 + 1.);
                    // Two lines go a little further apart than thirds.
                    let down = down
                        + if lines.len() == 2 {
                            [2., -2.][n % 2]
                        } else {
                            0.
                        };
                    let long = lines.len() > 1 || part.chars().count() > 26;
                    let size = if long { FONT_CAPTION } else { FONT_BODY };
                    middle(
                        v,
                        part,
                        (size, 600),
                        [left + wide / 2., down, wide - 16.],
                        ink,
                    );
                }
                v.hits.push(bar::hit(rect, act(run)));
            }
            y = self.all(v, "widget-faces", "All formats", [x, end, w]);
            let path = row.path.clone();
            if chosen.is_none() {
                self.page.input(
                    v,
                    &path.join("."),
                    [x, y, w, TALL],
                    &now,
                    "{:%H:%M}",
                    FONT_BODY,
                    Rc::new(move |t: &str| set(&path, t)),
                );
                y += TALL + GAP;
            }
            self.mark([x, y - GAP, w, 0.], row);
            let all = [x, place(0)[1], w, y - place(0)[1]];
            self.mark(all, row);
        }
        if let Some(row) = self.row("timezone") {
            y = self.head(v, row, [x, y, w]);
            let start = y;
            let (place, end) = grid([x, y, w], ZONES.len(), 118., 58.);
            for (i, (name, city)) in ZONES.into_iter().enumerate() {
                let rect @ [left, top, wide, _] = place(i);
                let hour = read(name);
                // Night, the edges of the day and the day itself.
                let (sky, glyph) = match hour as u32 {
                    7..=16 => ([0xff4f_9bd9, 0xff9c_cdf0], "sun"),
                    5 | 6 => ([0xff5b_5a8f, 0xfff0_a98a], "sunrise"),
                    17..=19 => ([0xff6a_4c8c, 0xffe8_8a5f], "sunset"),
                    _ => ([0xff12_1638, 0xff2c_3563], "moon-stars"),
                };
                let round = [v.settings.radius(10.); 4];
                v.c.gradient(rect, round, true, &[(0., sky[0]), (1., sky[1])]);
                let lit = zone == name;
                if lit || v.over(rect) {
                    let edge = v.settings.role("primary");
                    v.c.border(rect, round, if lit { 3. } else { 1.5 }, edge);
                }
                // The sky can be any theme's, so what is on it is not.
                let ink = if matches!(glyph, "sun") {
                    0xff0d_1b2a
                } else {
                    0xffff_ffff
                };
                v.text(
                    city,
                    (FONT_MINI, 600),
                    left + 10.,
                    top + 17.,
                    wide - 38.,
                    ink,
                );
                let time = style::time_in(&v.settings.shell.time_format, name);
                v.text(
                    time.trim(),
                    (FONT_TITLE, 700),
                    left + 10.,
                    top + 39.,
                    wide - 20.,
                    ink,
                );
                v.c.glyph(style::glyph(glyph), 14., left + wide - 16., top + 17., ink);
                v.hits.push(bar::hit(rect, act(set(&row.path, name))));
            }
            y = end;
            let path = row.path.clone();
            self.page.input(
                v,
                &path.join("."),
                [x, y, w, TALL],
                &zone,
                "Somewhere else, such as Europe/Oslo",
                FONT_BODY,
                Rc::new(move |t: &str| set(&path, t.trim())),
            );
            self.mark([x, start, w, y + TALL - start], row);
            y += TALL + GAP;
        }
        let half = (w - GAP) / 2.;
        let end = self.fields(
            v,
            &[
                ("vertical_format", "On a bar at the side"),
                ("tooltip_format", "When you point at it"),
            ],
            [x, y, w],
            240.,
        );
        if self.part != MORE {
            return end;
        }
        // How both look, below what sets them.
        let side = [x + half / 2. - 28., end, 56., 104.];
        self.plate(v, side);
        self.sample(v, &moment("side"), &[], inner(side, 4.), 1.);
        let hint = self.word("tooltip_format");
        let said = if hint.is_empty() {
            "Nothing".into()
        } else {
            style::time_in(&hint, &zone)
        };
        let bubble = [x + half + GAP + 20., end + 32., half - 40., 40.];
        self.plate(v, bubble);
        let at = [bubble[0] + bubble[2] / 2., bubble[1] + 20., bubble[2] - 16.];
        middle(
            v,
            said.trim(),
            (FONT_BODY, 500),
            at,
            v.settings.role("on_surface"),
        );
        end + 104. + GAP
    }

    /// A button to press, with what happens then.
    fn button(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        self.scene(v, [x, y, w, HERO]);
        let role = |name| v.settings.role(name);
        let (cx, wide) = (x + w / 2., (w * 0.44).max(200.));
        let cap = [cx - wide / 2., y + 62., wide, 78.];
        let r = v.settings.radius(18.);
        let below = [cap[0], cap[1] + 8., cap[2], cap[3]];
        v.c.fill(below, [r; 4], style::alpha(role("shadow"), 0.6));
        v.c.fill(cap, [r; 4], role("surface_variant"));
        v.c.border(cap, [r; 4], 1.5, role("outline"));
        self.sample(v, &moment(""), &[], inner(cap, 6.), 2.);
        let hint = self.word("tooltip");
        let said = if hint.is_empty() {
            "Point at it, and this says what it does"
        } else {
            &hint
        };
        let font = v.font(FONT_CAPTION, 500);
        let room = v.c.line(font, said, Some(w * 0.7)).w.min(w * 0.7);
        let bubble = [cx - room / 2. - 12., y + 16., room + 24., 30.];
        self.plate(v, bubble);
        let faint = if hint.is_empty() { 0.55 } else { 1. };
        let ink = style::alpha(role("on_surface"), faint);
        middle(v, said, (FONT_CAPTION, 500), [cx, y + 31., room], ink);
        let mut y = y + HERO + GAP;
        y = self.fields(
            v,
            &[("label", "Written on it"), ("tooltip", "Said about it")],
            [x, y, w],
            240.,
        );
        let clicks = [
            ("actions.left", "Click"),
            ("actions.middle", "Middle click"),
            ("actions.right", "Right click"),
        ];
        y = self.fields(v, &clicks, [x, y, w], 220.);
        let icons = [
            "rocket",
            "terminal",
            "code",
            "world",
            "folder",
            "mail",
            "message",
            "calendar",
            "home",
            "bookmark",
            "star",
            "heart",
            "flame",
            "ghost",
            "skull",
            "tool",
            "wand",
            "command",
            "trash",
            "headphones",
            "device-gamepad-2",
            "compass",
        ];
        self.gallery(v, "glyph", "circuit-pushbutton", &icons, [x, y, w])
    }

    /// Coffee for the caffeine widget, and the evening for night light.
    fn night(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        let (rect, round) = ([x, y, w, HERO], [v.settings.radius(14.); 4]);
        let coffee = self.kind == "caffeine";
        let (cx, cy) = (x + w * 0.28, y + HERO / 2.);
        if coffee {
            v.c.gradient(rect, round, true, &[(0., 0xff3a_2618), (1., 0xff7a_5233)]);
            let cream = 0xfff3_e3cf;
            v.c.ring(cx + 46., cy + 18., 24., 8., 1., cream);
            v.c.fill([cx - 50., cy - 14., 96., 70.], [8., 8., 32., 32.], cream);
            v.c.fill([cx - 43., cy - 7., 82., 12.], [6.; 4], 0xff4a_2c17);
            for i in 0..3 {
                let left = cx - 28. + 26. * f64::from(i);
                let points: Vec<_> = (0..=12)
                    .map(|n| {
                        let t = f64::from(n);
                        (left + 5. * (t * 0.7).sin(), cy - 24. - 3.4 * t)
                    })
                    .collect();
                line(v, style::alpha(cream, 0.55), &points);
            }
        } else {
            v.c.gradient(
                rect,
                round,
                true,
                &[(0., 0xff10_1433), (0.6, 0xff4a_2f55), (1., 0xffe0_8a4e)],
            );
            for i in 0..26 {
                let part = |k: f64| (f64::from(i) * k).fract();
                let (px, py) = (
                    x + 12. + (w - 24.) * part(0.618),
                    y + 10. + 90. * part(0.377),
                );
                disc(v, px, py, 1. + part(0.71), 0xb0ff_ffff);
            }
            disc(v, cx, cy - 8., 40., 0xffff_e2b0);
            for (dx, dy, r) in [(-12., -8., 7.), (14., 6., 9.), (-4., 16., 5.)] {
                disc(v, cx + dx, cy - 8. + dy, r, 0x30a0_6a30);
            }
        }
        let place = [x + w * 0.56, cy - 26., w * 0.34, 52.];
        self.on_bar(v, "", place, 1.7);
        let y = self.flips(
            v,
            &[state("hide_when_off", "off", "It is off")],
            [x, y + HERO + GAP, w],
            (170., 92.),
        );
        let glyph = if coffee {
            "caffeine-on"
        } else {
            "nightlight-on"
        };
        self.dyes(v, &[("active_color", glyph)], [x, y, w])
    }

    /// The layout on the key that switches it.
    fn keyboard(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        let rect = [x, y, w, HERO];
        self.scene(v, rect);
        let role = |name| v.settings.role(name);
        let (each, r) = ((w - 24.) / 11., v.settings.radius(8.));
        v.c.clip(rect, [v.settings.radius(14.); 4], || {
            for (line, letters) in ["QWERTYUIOPÜ", "ASDFGHJKLÖÄ", "YXCVBNM,.-#"]
                .iter()
                .enumerate()
            {
                for (i, letter) in letters.chars().enumerate() {
                    let at = [
                        x + 12. + i as f64 * each + 10. * line as f64,
                        y + 12. + 48. * line as f64,
                        each - 6.,
                        42.,
                    ];
                    v.c.fill(at, [r; 4], style::alpha(role("surface"), 0.72));
                    let ink = style::alpha(role("on_surface"), 0.45);
                    let at = [at[0] + at[2] / 2., at[1] + 21., at[2]];
                    middle(v, &letter.to_string(), (FONT_CAPTION, 600), at, ink);
                }
            }
        });
        let cap = [x + w * 0.29, y + HERO / 2. - 34., w * 0.42, 68.];
        v.c.fill(
            [cap[0], cap[1] + 7., cap[2], cap[3]],
            [r + 4.; 4],
            role("primary"),
        );
        v.c.fill(cap, [r + 4.; 4], role("surface"));
        self.sample(v, &moment(""), &[], inner(cap, 4.), 1.6);
        let mut y = y + HERO + GAP;
        y = self.choice(v, "display", "", [x, y, w], (170., 88.));
        y = self.flips(
            v,
            &[
                part("show_glyph", ""),
                part("show_label", ""),
                state("hide_when_single_layout", "single", "Only one layout"),
            ],
            [x, y, w],
            (150., 88.),
        );
        let icons = [
            "language",
            "world",
            "flag",
            "letter-case",
            "text-size",
            "letter-t",
        ];
        self.gallery(v, "glyph", "keyboard", &icons, [x, y, w])
    }

    /// The five ways windows are laid out, each with what the widget says about it.
    fn tiling(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        const ALL: [(&str, &[Rect]); 5] = [
            (
                "scrolling",
                &[[0., 0., 0.42, 1.], [0.45, 0., 0.42, 1.], [0.9, 0., 0.1, 1.]],
            ),
            (
                "dwindle",
                &[
                    [0., 0., 0.5, 1.],
                    [0.53, 0., 0.47, 0.5],
                    [0.53, 0.55, 0.22, 0.45],
                    [0.78, 0.55, 0.22, 0.45],
                ],
            ),
            (
                "master_stack",
                &[
                    [0., 0., 0.6, 1.],
                    [0.63, 0., 0.37, 0.3],
                    [0.63, 0.35, 0.37, 0.3],
                    [0.63, 0.7, 0.37, 0.3],
                ],
            ),
            ("monocle", &[[0., 0., 1., 1.]]),
            (
                "floating",
                &[[0.02, 0.05, 0.5, 0.55], [0.38, 0.3, 0.55, 0.6]],
            ),
        ];
        let (place, end) = grid([x, y, w], ALL.len(), 116., 126.);
        let mut m = moment("");
        for (i, (name, windows)) in ALL.into_iter().enumerate() {
            let [left, top, wide, high] = place(i);
            self.scene(v, [left, top, wide, high - 44.]);
            let [sx, sy, sw, sh] = inner([left, top, wide, high - 44.], 9.);
            for (n, [a, b, c, d]) in windows.iter().enumerate() {
                let at = [sx + sw * a, sy + sh * b, sw * c, sh * d];
                v.c.fill(
                    at,
                    [4.; 4],
                    v.settings.role(if n == 0 { "primary" } else { "surface" }),
                );
                v.c.border(at, [4.; 4], 1., v.settings.role("outline"));
            }
            m.state["outputs"][0]["layout"] = name.into();
            let below = [left, top + high - 38., wide, 38.];
            self.plate(v, below);
            self.sample(v, &m, &[], inner(below, 3.), 0.95);
        }
        let parts = [part("show_glyph", ""), part("show_label", "")];
        self.flips(v, &parts, [x, end, w], (200., 88.))
    }

    /// Three keys with their lamps: a click puts one on the bar or takes it off.
    fn locks(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        let (rect, round) = ([x, y, w, HERO], [v.settings.radius(14.); 4]);
        v.c.fill(rect, round, v.settings.role("surface"));
        v.c.border(rect, round, 1., v.settings.role("outline"));
        self.on_bar(v, "", [x + w * 0.25, y + 12., w * 0.5, 44.], 1.2);
        let keys = [
            ("show_caps_lock", "Caps Lock", "A"),
            ("show_num_lock", "Num Lock", "1"),
            ("show_scroll_lock", "Scroll Lock", "↕"),
        ];
        let (place, _) = grid(
            [x + PAD, y + 66., w - 2. * PAD],
            3,
            100.,
            HERO - 66. - PAD - 6.,
        );
        for (i, (name, title, sign)) in keys.into_iter().enumerate() {
            let Some(row) = self.any(name) else { continue };
            let (cap @ [left, top, wide, high], on) = (place(i), self.on(name));
            let role = |name| v.settings.role(name);
            let r = v.settings.radius(10.);
            let edge = if on { role("primary") } else { role("outline") };
            v.c.fill([left, top + 6., wide, high], [r; 4], edge);
            v.c.fill(
                cap,
                [r; 4],
                role(if v.over(cap) {
                    "hover"
                } else {
                    "surface_variant"
                }),
            );
            let ink = role(if v.over(cap) {
                "on_hover"
            } else {
                "on_surface"
            });
            v.text(
                sign,
                (22., 700),
                left + 14.,
                top + high / 2. - 10.,
                30.,
                ink,
            );
            v.text(
                title,
                (FONT_CAPTION, 600),
                left + 14.,
                top + high - 18.,
                wide - 28.,
                ink,
            );
            let lamp = (left + wide - 20., top + 20.);
            if on {
                disc(v, lamp.0, lamp.1, 11., style::alpha(role("primary"), 0.3));
            }
            disc(
                v,
                lamp.0,
                lamp.1,
                6.,
                if on { role("primary") } else { role("outline") },
            );
            self.mark(cap, row);
            let run = set(&row.path, !on);
            self.page.undo(v, row, left + wide - 34., top + 6., 26.);
            v.hits.push(bar::hit(cap, act(run)));
        }
        let y = self.choice(v, "display", "", [x, y + HERO + GAP, w], (200., 88.));
        let states = [state("hide_when_off", "unlocked", "None is on")];
        self.flips(v, &states, [x, y, w], (200., 88.))
    }

    /// A record player.
    fn media(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        let rect = [x, y, w, HERO];
        self.scene(v, rect);
        let role = |name| v.settings.role(name);
        let deck = [x + 14., y + 14., HERO + 30., HERO - 28.];
        self.plate(v, deck);
        let (cx, cy, r) = (deck[0] + HERO / 2. - 6., y + HERO / 2., 60.);
        disc(v, cx, cy, r, 0xff12_1215);
        for i in 0..5 {
            v.c.ring(cx, cy, r - 5. - 6. * f64::from(i), 1., 1., 0x30ff_ffff);
        }
        let art = settings::asset("rougarou-default-bg.png");
        let shown = !self.on("hide_album_art");
        let angle = if self.on("rotate_album_art") { 0.6 } else { 0. };
        let size = 26.;
        let cover = [cx - size, cy - size, 2. * size, 2. * size];
        v.c.fill(cover, [size; 4], role("primary"));
        if shown {
            super::super::draw::with_image(&art, |icon| {
                v.c.clip(cover, [size; 4], || {
                    v.c.turned(cx, cy, angle, || {
                        v.c.picture(icon, cover[0], cover[1], 2. * size, 1.)
                    })
                })
            });
        }
        disc(v, cx, cy, 4., role("surface"));
        let base = (deck[0] + deck[2] - 22., deck[1] + 22.);
        line(
            v,
            role("on_surface"),
            &[base, (base.0 - 4., cy + 20.), (cx + 34., cy + 38.)],
        );
        disc(v, base.0, base.1, 9., role("on_surface_variant"));
        let left = deck[0] + deck[2] + 14.;
        self.on_bar(v, "", [left, cy - 27., x + w - 14. - left, 54.], 1.3);
        let mut y = y + HERO + GAP;
        y = self.flips(
            v,
            &[
                state("hide_album_art", "", "Album art"),
                state("hide_artist", "", "Artist"),
                part("artist_first", ""),
                part("album_art_only", ""),
                Flip {
                    badge: "rotate-clockwise",
                    ..part("rotate_album_art", "")
                },
                part("show_progress", ""),
            ],
            [x, y, w],
            (190., 88.),
        );
        y = self.ruler(v, "min_length", "max_length", "long", [x, y, w]);
        y = self.titles(v, [x, y, w]);
        y = self.flips(
            v,
            &[
                state("hide_when_idle", "paused", "Paused"),
                state("hide_when_no_media", "silence", "Nothing to play"),
            ],
            [x, y, w],
            (150., 88.),
        );
        self.scrubs(
            v,
            &["art_size"],
            [x, y, w],
            (200., 128.),
            &|v, _, [x, y, w, h], n| {
                let size = (n * 0.8).min(h);
                let at = [x + (w - size) / 2., y + (h - size) / 2., size, size];
                super::super::draw::with_image(&art, |icon| {
                    v.c.clip(at, [size / 2.; 4], || {
                        v.c.picture(icon, at[0], at[1], size, 1.)
                    })
                });
            },
        )
    }

    /// The way from here to everywhere else, through a tunnel or not.
    fn network(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        self.scene(v, [x, y, w, HERO]);
        let role = |name| v.settings.role(name);
        let cy = y + 62.;
        let stops = [
            ("device-laptop", 0.16),
            ("shield-check", 0.5),
            ("world", 0.84),
        ];
        let (from, to) = (x + w * 0.16, x + w * 0.84);
        for i in 0..24 {
            let at = from + (to - from) * f64::from(i) / 24.;
            v.c.fill(
                [at, cy - 2., (to - from) / 40., 4.],
                [2.; 4],
                role("primary"),
            );
        }
        let tunnel = [x + w * 0.3, cy - 20., w * 0.4, 40.];
        v.c.fill(tunnel, [20.; 4], style::alpha(role("tertiary"), 0.35));
        v.c.border(tunnel, [20.; 4], 1.5, role("tertiary"));
        for (glyph, part) in stops {
            disc(v, x + w * part, cy, 30., role("surface"));
            v.c.ring(x + w * part, cy, 30., 2., 1., role("primary"));
            v.c.glyph(style::glyph(glyph), 28., x + w * part, cy, role("primary"));
        }
        let half = w / 2. - 18.;
        self.on_bar(v, "", [x + 12., y + HERO - 54., half, 42.], 1.1);
        self.on_bar(
            v,
            "vpn",
            [x + w - 12. - half, y + HERO - 54., half, 42.],
            1.1,
        );
        let y = self.choice(v, "vpn_status", "vpn", [x, y + HERO + GAP, w], (150., 88.));
        let parts = [part("show_label", ""), part("show_vpn_label", "vpn")];
        self.flips(v, &parts, [x, y, w], (200., 88.))
    }

    /// Messages piling up under the bell.
    fn bell(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        self.scene(v, [x, y, w, HERO]);
        let role = |name| v.settings.role(name);
        self.on_bar(
            v,
            "",
            [x + w * 0.08, y + HERO / 2. - 34., w * 0.28, 68.],
            2.,
        );
        for (i, (glyph, who)) in [
            ("mail", "Mail"),
            ("message", "Sam"),
            ("calendar", "Calendar"),
        ]
        .into_iter()
        .enumerate()
        {
            let back = 2. - i as f64;
            let wide = w * 0.48 - 24. * back;
            let at = [
                x + w * 0.45 + 12. * back,
                y + 22. + 32. * i as f64,
                wide,
                58.,
            ];
            v.c.shadow(
                at,
                [12.; 4],
                10.,
                (0., 3.),
                style::alpha(role("shadow"), 0.4),
            );
            self.plate(v, at);
            v.badge(
                [at[0] + 12., at[1] + 13., 32.],
                glyph,
                role("primary"),
                i == 2,
            );
            let ink = role("on_surface");
            v.text(
                who,
                (FONT_CAPTION, 700),
                at[0] + 56.,
                at[1] + 20.,
                wide - 70.,
                ink,
            );
            let bar = [at[0] + 56., at[1] + 36., (wide - 70.) * 0.7, 5.];
            v.c.fill(bar, [2.5; 4], style::alpha(role("on_surface_variant"), 0.4));
        }
        let y = self.choice(v, "badge", "", [x, y + HERO + GAP, w], (150., 88.));
        let states = [state("hide_when_no_unread", "quiet", "Nothing new")];
        self.flips(v, &states, [x, y, w], (200., 88.))
    }

    /// A dial from saving to racing.
    fn profile(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        const TALL: f64 = 216.;
        self.scene(v, [x, y, w, TALL]);
        let role = |name| v.settings.role(name);
        let (cx, cy, r) = (x + w / 2., y + 136., 112.);
        let area = [cx - r - 12., cy - r - 12., 2. * r + 24., r + 12.];
        v.c.clip(area, [0.; 4], || {
            disc(v, cx, cy, r + 12., style::alpha(role("surface"), 0.92));
            // From the left over the top to the right, in three parts.
            v.c.turned(cx, cy, -std::f64::consts::FRAC_PI_2, || {
                v.c.ring(cx, cy, r, 22., 0.5, role("error"));
                v.c.ring(cx, cy, r, 22., 1. / 3., role("primary"));
                v.c.ring(cx, cy, r, 22., 1. / 6., role("tertiary"));
            });
        });
        for (glyph, turn) in [
            ("powersaver", 210.),
            ("balanced", 270.),
            ("performance", 330.),
        ] {
            let turn = f64::to_radians(turn);
            let at = (cx + (r - 42.) * turn.cos(), cy + (r - 42.) * turn.sin());
            v.c.glyph(style::glyph(glyph), 22., at.0, at.1, role("on_surface"));
        }
        line(v, role("on_surface"), &[(cx, cy - 4.), (cx, cy - 46.)]);
        disc(v, cx, cy - 4., 8., role("on_surface"));
        let (place, _) = grid([x + PAD, y + TALL - 56., w - 2. * PAD], 3, 100., 44.);
        for (i, what) in ["power-saver", "", "performance"].into_iter().enumerate() {
            self.on_bar(v, what, place(i), 1.1);
        }
        let parts = [
            part("show_label", "performance"),
            part("tint", "performance"),
        ];
        self.flips(v, &parts, [x, y + TALL + GAP, w], (200., 88.))
    }

    /// A stick going into its slot.
    fn drives(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        self.scene(v, [x, y, w, HERO]);
        let role = |name| v.settings.role(name);
        let (left, cy) = (x + w * 0.06, y + HERO / 2.);
        let body = [left, cy - 30., w * 0.24, 60.];
        v.c.fill(
            [left + body[2], cy - 19., 46., 38.],
            [0., 3., 3., 0.],
            0xffc9_cdd6,
        );
        for dy in [-10., 4.] {
            v.c.fill(
                [left + body[2] + 24., cy + dy, 10., 7.],
                [1.; 4],
                0xff4a_4e58,
            );
        }
        v.c.fill(body, [16., 6., 6., 16.], role("primary"));
        v.c.glyph(
            style::glyph("device-usb"),
            30.,
            left + body[2] / 2.,
            cy,
            role("on_primary"),
        );
        disc(v, left + 14., cy, 4., role("tertiary"));
        let port = [x + w * 0.42, y + 18., 18., HERO - 36.];
        v.c.fill(port, [6.; 4], role("surface"));
        v.c.fill([port[0] + 4., cy - 21., 10., 42.], [2.; 4], 0xff0c_0d10);
        self.on_bar(v, "", [x + w * 0.52, cy - 28., w * 0.42, 56.], 1.7);
        let y = y + HERO + GAP;
        let icons = [
            "device-sd-card",
            "device-floppy",
            "server",
            "archive",
            "plug",
            "database",
            "folder",
        ];
        let y = self.gallery(v, "glyph", "device-usb", &icons, [x, y, w]);
        self.flips(v, &[part("show_count", "")], [x, y, w], (200., 88.))
    }

    /// Lamps that say who is listening, watching or looking at the screen.
    fn privacy(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        let (rect, round) = ([x, y, w, HERO], [v.settings.radius(14.); 4]);
        v.c.fill(rect, round, v.settings.role("surface"));
        v.c.border(rect, round, 1., v.settings.role("outline"));
        let (active, idle) = (
            self.ink(v, "active_color", "primary"),
            self.ink(v, "inactive_color", "outline"),
        );
        let hides = self.on("hide_inactive");
        for (i, (name, glyph, _)) in super::super::privacy::SENSES.into_iter().enumerate() {
            let (cx, cy) = (x + w * (0.2 + 0.3 * i as f64), y + 54.);
            let on = i == 0;
            let color = if on { active } else { idle };
            if on {
                for r in [44., 36.] {
                    disc(v, cx, cy, r, style::alpha(color, 0.18));
                }
            }
            v.c.ring(cx, cy, 28., 3., 1., color);
            let dim = if on || !hides { 1. } else { 0.3 };
            v.c.glyph(style::glyph(glyph), 26., cx, cy, style::alpha(color, dim));
            let what = match (on, hides) {
                (true, _) => "in use",
                (_, true) => "not shown",
                _ => "idle",
            };
            let ink = v.settings.role("on_surface_variant");
            middle(
                v,
                &format!("{name}, {what}"),
                (FONT_MINI, 500),
                [cx, y + 106., w * 0.29],
                ink,
            );
        }
        self.on_bar(v, "", [x + w * 0.25, y + HERO - 48., w * 0.5, 38.], 1.1);
        let mut y = y + HERO + GAP;
        let pots = [("active_color", "eye"), ("inactive_color", "eye-off")];
        y = self.dyes(v, &pots, [x, y, w]);
        let half = (w - GAP) / 2.;
        self.scrub(v, "icon_spacing", [x, y, half, 104.], &|v, rect, _| {
            self.sample(v, &moment(""), &[("hide_inactive", false.into())], rect, 1.);
        });
        if self.row("icon_spacing").is_some() {
            y += 104. + GAP;
        }
        let quiet = [state("hide_inactive", "quiet", "Nobody is there")];
        self.flips(v, &quiet, [x, y, w], (200., 88.))
    }

    /// Two widgets to pull apart.
    fn spacer(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        const TALL: f64 = 148.;
        let rect = [x, y, w, TALL];
        self.scene(v, rect);
        let between = |v: &View, over: &[(&str, Value)], [x, y, w, h]: Rect, long: f64| {
            let (role, block) = (|name| v.settings.role(name), 40f64.min(w / 5.));
            let long = long.min(w - 2. * block);
            for (glyph, left) in [
                ("clock", w / 2. - long / 2. - block),
                ("volume", w / 2. + long / 2.),
            ] {
                let at = [x + left, y + h / 2. - 14., block, 28.];
                v.c.fill(at, [v.settings.radius(8.); 4], role("primary"));
                v.c.glyph(
                    style::glyph(glyph),
                    16.,
                    at[0] + block / 2.,
                    y + h / 2.,
                    role("on_primary"),
                );
            }
            self.sample(v, &moment(""), over, [x + (w - long) / 2., y, long, h], 1.);
        };
        if let Some(row) = self.any("length") {
            let n = self.num("length");
            let (pad, wide) = (56., w - 112.);
            let strip = [x + 12., y + 22., w - 24., 48.];
            self.plate(v, strip);
            let long = wide * n / 400.;
            between(v, &[], strip, long);
            let (accent, cy) = (v.settings.role("primary"), y + 96.);
            let [from, to] = [x + w / 2. - long / 2., x + w / 2. + long / 2.];
            v.c.fill([from, cy - 1., to - from, 2.], [0.; 4], accent);
            for at in [from, to] {
                v.c.fill([at - 1., cy - 12., 2., 24.], [1.; 4], accent);
            }
            let label = [x + w / 2. - 34., cy + 14., 68., 24.];
            v.c.fill(label, [12.; 4], accent);
            let at = [x + w / 2., cy + 26., 64.];
            middle(
                v,
                &format!("{n:.0} px"),
                (FONT_CAPTION, 700),
                at,
                v.settings.role("on_primary"),
            );
            self.mark(rect, row);
            self.page.undo(v, row, x + w - 8., y + TALL - 34., 26.);
            // The right one follows the pointer, and the left one goes the other way.
            v.hits.push(bar::hit(
                rect,
                act(Act::Slide(Slide {
                    path: row.path.clone(),
                    high: None,
                    item: None,
                    left: x + w / 2. - 2.,
                    wide: (w / 2. - pad) + 4.,
                    min: 0.,
                    max: 400.,
                    step: 1.,
                    int: true,
                    floor: f64::MIN,
                })),
            ));
        }
        let at = [x, y + TALL + GAP, w];
        self.choices(v, "mark", at, (150., 88.), &|v, value, rect| {
            between(v, &[("mark", value.clone())], rect, 36.)
        })
    }

    /// A wall of instruments, one of which goes on the bar.
    fn sysmon(&self, v: &mut View, [x, mut y, w]: [f64; 3]) -> f64 {
        type Part = (
            &'static str,
            &'static str,
            &'static [(&'static str, &'static str)],
        );
        const ALL: [Part; 5] = [
            (
                "Processor",
                "cpu",
                &[
                    ("cpu_usage", "Usage"),
                    ("cpu_temp", "Heat"),
                    ("cpu_freq", "Speed"),
                ],
            ),
            (
                "Graphics",
                "device-desktop",
                &[
                    ("gpu_usage", "Usage"),
                    ("gpu_temp", "Heat"),
                    ("gpu_vram", "Memory %"),
                    ("gpu_vram_used", "Memory"),
                ],
            ),
            (
                "Memory",
                "server",
                &[
                    ("ram_used", "Used"),
                    ("ram_pct", "Used %"),
                    ("swap_pct", "Swap %"),
                ],
            ),
            (
                "Disk",
                "database",
                &[
                    ("disk_used", "Used"),
                    ("disk_used_pct", "Used %"),
                    ("disk_free", "Free"),
                    ("disk_free_pct", "Free %"),
                ],
            ),
            ("Network", "world", &[("net_rx", "Down"), ("net_tx", "Up")]),
        ];
        let mut m = moment("");
        // The readings are about whatever disk or connection it is set to.
        m.status.disks.insert(self.word("path"), (1e12, 3.6e11));
        m.status
            .interfaces
            .insert(self.word("interface"), (2.4e6, 3.1e5));
        let shown = [x, y, w, 72.];
        self.scene(v, shown);
        let place = [x + w * 0.25, y + 12., w * 0.5, 48.];
        self.plate(v, place);
        self.sample(v, &m, &[], inner(place, 4.), 1.5);
        y += 72. + GAP;
        if let Some(row) = self.row("stat") {
            let now = self.word("stat");
            y = self.head(v, row, [x, y, w]);
            let start = y;
            let open = ALL
                .iter()
                .position(|(_, _, stats)| stats.iter().any(|(stat, _)| now == *stat))
                .unwrap_or(0);
            // First the part of the computer, then what there is to read from it.
            let (place, end) = grid([x, y, w], ALL.len(), 110., 64.);
            for (i, (group, glyph, stats)) in ALL.into_iter().enumerate() {
                let (rect, lit) = (place(i), i == open);
                let ink = v.slab(rect, lit, v.over(rect));
                let ink = if lit { ink } else { v.settings.role("on_surface_variant") };
                let cx = rect[0] + rect[2] / 2.;
                v.c.glyph(style::glyph(glyph), 22., cx, rect[1] + 23., ink);
                let at = [cx, rect[1] + 48., rect[2] - 12.];
                middle(v, group, (FONT_CAPTION, 700), at, ink);
                if !lit {
                    v.hits.push(bar::hit(rect, act(set(&row.path, stats[0].0))));
                }
            }
            let stats = ALL[open].2;
            let (place, end) = grid([x, end, w], stats.len(), 150., 54.);
            for (i, (stat, name)) in stats.iter().enumerate() {
                let rect @ [left, y, each, _] = place(i);
                let lit = now == *stat;
                let ink = v.slab(rect, lit, v.over(rect));
                let (glyph, said, level) = bar::gauge(&m.status, stat);
                // Traffic has no end to be measured against.
                let level = match *stat {
                    "net_rx" => 0.6,
                    "net_tx" => 0.2,
                    _ => level,
                };
                let (cx, cy) = (left + 27., y + 27.);
                let role = |name| v.settings.role(name);
                v.c.ring(cx, cy, 19., 4., 1., style::alpha(role("outline"), 0.8));
                v.c.ring(cx, cy, 19., 4., level, role("primary"));
                v.c.glyph(style::glyph(glyph), 15., cx, cy, ink);
                let (left, room) = (left + 54., each - 60.);
                v.text(name, (FONT_CAPTION, 700), left, cy - 9., room, ink);
                let quiet = if lit { ink } else { role("on_surface_variant") };
                v.text(&said, (FONT_MINI, 400), left, cy + 10., room, quiet);
                v.hits.push(bar::hit(rect, act(set(&row.path, *stat))));
            }
            y = end;
            self.mark([x, start, w, y - start], row);
        }
        y = self.fields(
            v,
            &[("path", ""), ("interface", ""), ("network_speed_unit", "")],
            [x, y, w],
            240.,
        );
        let half = (w - GAP) / 2.;
        y = self.choice(v, "visualization", "", [x, y, w], (150., 88.));
        y = self.choice(v, "glyph_position", "", [x, y, w], (150., 88.));
        y = self.flips(
            v,
            &[
                part("show_glyph", ""),
                part("show_value", ""),
                part("label_show_units", ""),
                part("network_speed_compact", ""),
            ],
            [x, y, w],
            (150., 88.),
        );
        if self.row("highlight_color").is_some() {
            // From calm to critical, in the colour it takes on.
            let alarm = self.ink(v, "highlight_color", "error");
            let strip = [x + half + GAP, y, half, 58.];
            let round = [v.settings.radius(10.); 4];
            let calm = v.settings.role("surface_variant");
            v.c.gradient(strip, round, false, &[(0., calm), (0.5, calm), (1., alarm)]);
            let ink = v.settings.role("on_surface");
            v.text(
                "Calm",
                (FONT_CAPTION, 600),
                strip[0] + 14.,
                y + 29.,
                half / 3.,
                ink,
            );
            let end = [strip[0] + half - 40., y + 29., 70.];
            let on = super::super::generate::readable(ink, alarm, 4.5);
            middle(v, "Critical", (FONT_CAPTION, 700), end, on);
        }
        y = self.dyes(v, &[("highlight_color", "flame")], [x, y, half]);
        y = self.fields(v, &[("custom_label", "")], [x, y, w], 240.);
        y = self.scrubs(
            v,
            &["label_min_width"],
            [x, y, w],
            (200., 104.),
            &|v, _, rect, _| {
                self.sample(v, &moment(""), &[], rect, 1.);
            },
        );
        let (fallback, ..) = bar::gauge(&m.status, &self.word("stat"));
        let icons = [
            "cpu",
            "flame",
            "gauge",
            "bolt",
            "server",
            "database",
            "device-desktop",
            "download",
            "upload",
            "rocket",
        ];
        self.gallery(v, "glyph", fallback, &icons, [x, y, w])
    }

    /// The dock on a piece of the bar, as large and as far apart as it is there.
    fn dock(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        self.scene(v, [x, y, w, HERO]);
        self.on_bar(v, "", [x + 12., y + HERO / 2. - 23., w - 24., 46.], 1.4);
        let y = y + HERO + GAP;
        let y = self.flips(v, &[part("follow_bar_height", "")], [x, y, w], (170., 88.));
        self.scrubs(v, &["icon_size", "item_spacing"], [x, y, w], (240., 100.), &|v, _, rect, _| {
            self.sample(v, &moment(""), &[], rect, 1.2);
        })
    }

    /// Windows in a row, as solid, as large and as far apart as they are on the bar.
    fn taskbar(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        self.scene(v, [x, y, w, HERO]);
        for (i, left) in [0.08, 0.36, 0.64].into_iter().enumerate() {
            let role = |name| v.settings.role(name);
            let at = [x + w * left, y + 16., w * 0.28, 84.];
            let key = if i == 0 {
                "active_opacity"
            } else {
                "inactive_opacity"
            };
            let part = self.num(key).max(0.15);
            v.c.fill(at, [8.; 4], style::alpha(role("surface"), part));
            v.c.fill(
                [at[0], at[1], at[2], 16.],
                [8., 8., 0., 0.],
                style::alpha(role("surface_variant"), part),
            );
            v.c.border(
                at,
                [8.; 4],
                if i == 0 { 2. } else { 1. },
                role(if i == 0 { "primary" } else { "outline" }),
            );
        }
        self.on_bar(v, "", [x + 12., y + HERO - 56., w - 24., 46.], 1.4);
        let mut y = y + HERO + GAP;
        let numbers = [
            "active_opacity",
            "inactive_opacity",
            "icon_scale",
            "item_spacing",
        ];
        y = self.scrubs(v, &numbers, [x, y, w], (240., 100.), &|v, _, rect, _| {
            self.sample(v, &moment(""), &[], rect, 1.2);
        });
        y = self.flips(
            v,
            &[
                part("show_window_title", ""),
                part("group_apps", "one app"),
                part("follow_bar_height", ""),
                part("show_active_indicator", ""),
                part("only_active_workspace", ""),
                Flip {
                    badge: "device-desktop",
                    ..part("show_all_outputs", "")
                },
            ],
            [x, y, w],
            (170., 88.),
        );
        self.dyes(v, &[("active_indicator_color", "point")], [x, y, w])
    }

    /// A sign to write on, and stamps for it.
    fn words(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        const STAMPS: [&str; 14] = [
            "•", "│", "/", "~", "→", "❯", "◆", "★", "♥", "☾", "☀", "♪", "✓", "∞",
        ];
        self.scene(v, [x, y, w, HERO]);
        let role = |name| v.settings.role(name);
        for part in [0.2, 0.8] {
            v.c.fill([x + w * part - 1., y, 2., 44.], [0.; 4], role("on_surface"));
        }
        let sign = [x + w * 0.12, y + 44., w * 0.76, 88.];
        v.c.shadow(
            sign,
            [12.; 4],
            14.,
            (0., 5.),
            style::alpha(role("shadow"), 0.5),
        );
        self.plate(v, sign);
        let now = self.word("text");
        if now.is_empty() {
            let at = [x + w / 2., y + 88., sign[2] - 20.];
            middle(
                v,
                "Nothing on it yet",
                (FONT_TITLE, 500),
                at,
                role("on_surface_variant"),
            );
        } else {
            self.sample(v, &moment(""), &[], inner(sign, 8.), 2.2);
        }
        let mut y = y + HERO + GAP;
        y = self.fields(v, &[("text", "")], [x, y, w], 240.);
        let Some(row) = self.row("text") else {
            return y;
        };
        let (place, end) = grid([x, y, w], STAMPS.len(), 44., 44.);
        for (i, stamp) in STAMPS.into_iter().enumerate() {
            let rect = place(i);
            v.slab(rect, false, v.over(rect));
            let at = [rect[0] + rect[2] / 2., rect[1] + 22., rect[2]];
            middle(
                v,
                stamp,
                (FONT_TITLE, 600),
                at,
                v.settings.role("on_surface"),
            );
            let next = format!("{now}{stamp}");
            v.hits.push(bar::hit(rect, act(set(&row.path, next))));
        }
        end
    }

    /// Day on one side and night on the other.
    fn day(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        let (round, half) = (v.settings.radius(14.), w / 2.);
        let cy = y + 58.;
        let sky = |v: &View, left: f64, radii, stops: [u32; 2]| {
            let rect = [left, y, half, HERO];
            v.c.gradient(rect, radii, true, &[(0., stops[0]), (1., stops[1])]);
        };
        sky(v, x, [round, 0., 0., round], [0xff8c_c8f2, 0xfff6_efd9]);
        sky(
            v,
            x + half,
            [0., round, round, 0.],
            [0xff0d_1130, 0xff33_2b5c],
        );
        disc(v, x + half / 2., cy, 44., 0x50ff_f0b0);
        disc(v, x + half / 2., cy, 32., 0xffff_d257);
        disc(v, x + half * 1.5, cy, 32., 0xffe9_ecf7);
        disc(v, x + half * 1.5 + 14., cy - 8., 27., 0xff17_1a3f);
        for (dx, dy) in [
            (-80., -20.),
            (70., 26.),
            (88., -30.),
            (-60., 34.),
            (20., 50.),
        ] {
            disc(v, x + half * 1.5 + dx, cy + dy, 1.8, 0xffff_ffff);
        }
        for (what, left) in [("light", x), ("", x + half)] {
            self.on_bar(
                v,
                what,
                [left + half * 0.25, y + HERO - 56., half * 0.5, 44.],
                1.4,
            );
        }
        self.choice(v, "symbol", "", [x, y + HERO + GAP, w], (200., 88.))
    }

    /// Things kept on a shelf, or in the drawer below it.
    fn shelf(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        const ITEMS: [(&str, bool); 7] = [
            ("message", true),
            ("cloud", true),
            ("music", true),
            ("shield-check", true),
            ("headphones", false),
            ("package", false),
            ("printer", false),
        ];
        self.scene(v, [x, y, w, HERO]);
        let role = |name| v.settings.role(name);
        let hides = self.on("hide_passive");
        let icons = |v: &View, [x, y, w, h]: Rect, all: &[(&str, bool)], ink: u32| {
            let step = (w / all.len().max(1) as f64).min(44.);
            let left = x + (w - step * all.len() as f64) / 2.;
            for (i, (glyph, _)) in all.iter().enumerate() {
                let at = left + step * (i as f64 + 0.5);
                v.c.glyph(style::glyph(glyph), 22., at, y + h / 2., ink);
            }
        };
        let (busy, idle): (Vec<_>, Vec<_>) = ITEMS.into_iter().partition(|i| i.1 || !hides);
        let shelf = [x + 14., y + 14., w - 28., 54.];
        self.plate(v, shelf);
        icons(v, shelf, &busy, role("on_surface"));
        let drawer = [x + w * 0.2, y + 84., w * 0.6, 66.];
        v.c.fill(drawer, [10.; 4], style::alpha(role("surface_variant"), 0.9));
        v.c.border(drawer, [10.; 4], 1., role("outline"));
        if idle.is_empty() {
            let at = [x + w / 2., y + 117., drawer[2]];
            middle(
                v,
                "Nothing is hidden",
                (FONT_CAPTION, 500),
                at,
                role("on_surface_variant"),
            );
        } else {
            icons(
                v,
                drawer,
                &idle,
                style::alpha(role("on_surface_variant"), 0.5),
            );
        }
        let y = y + HERO + GAP;
        let Some(row) = self.row("hide_passive") else {
            return y;
        };
        let (place, end) = grid([x, y, w], 2, 200., 88.);
        for (i, on) in [true, false].into_iter().enumerate() {
            let label = if on {
                "Only what is in use"
            } else {
                "Everything"
            };
            let shown = &ITEMS[..if on { 4 } else { 7 }];
            let run = set(&row.path, on);
            self.tile(
                v,
                place(i),
                row,
                (hides == on, i == 0),
                label,
                run,
                &|v, rect| icons(v, rect, shown, v.settings.role("on_surface")),
            );
        }
        end
    }

    /// A speaker or a microphone, whichever it is about.
    fn volume(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        self.scene(v, [x, y, w, HERO]);
        let role = |name| v.settings.role(name);
        let input = self.word("device") == "input";
        let (cx, cy) = (x + w * 0.24, y + HERO / 2.);
        let accent = role("primary");
        let (case, edge) = (role("surface"), role("outline"));
        if input {
            art::microphone(
                v.c,
                cx,
                cy,
                1.,
                0.6,
                [case, edge, role("on_surface"), accent],
            );
        } else {
            art::speaker(
                v.c,
                cx,
                cy,
                1.,
                1.,
                [case, edge, role("surface_variant"), accent],
            );
        }
        self.on_bar(v, "", [x + w * 0.52, cy - 56., w * 0.4, 48.], 1.5);
        self.on_bar(v, "muted", [x + w * 0.52, cy + 8., w * 0.4, 48.], 1.5);
        let mut y = y + HERO + GAP;
        y = self.choice(v, "device", "", [x, y, w], (200., 88.));
        y = self.flips(
            v,
            &[
                part("show_glyph", ""),
                part("show_label", ""),
                state("hide_when_inactive", "quiet", "Nobody listens"),
            ],
            [x, y, w],
            (150., 88.),
        );
        y = self.dyes(v, &[("mute_color", "volume-mute")], [x, y, w]);
        let (loud, mute): (&[&str], _) = if input {
            (
                &["microphone", "microphone-2", "headset", "ear", "broadcast"],
                "microphone-mute",
            )
        } else {
            (
                &[
                    "volume",
                    "speakerphone",
                    "device-speaker",
                    "headphones",
                    "music",
                    "wave-sine",
                ],
                "volume-mute",
            )
        };
        y = self.gallery(v, "glyph", loud[0], loud, [x, y, w]);
        let quiet = ["bell-off", "ear-off", "music-off", "ban", "zzz", "volume-3"];
        self.gallery(v, "mute_glyph", mute, &quiet, [x, y, w])
    }

    /// The sky, with a cloud in front of the sun.
    fn weather(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        let (rect, round) = ([x, y, w, HERO], v.settings.radius(14.));
        art::sky(v.c, rect, round, 2, true);
        self.on_bar(v, "", [x + w * 0.44, y + HERO - 76., w * 0.5, 54.], 1.5);
        let y = y + HERO + GAP;
        let parts = [part("show_temperature", ""), part("show_condition", "")];
        let y = self.flips(v, &parts, [x, y, w], (200., 88.));
        self.ruler(v, "", "max_length", "", [x, y, w])
    }

    /// Pills in every state, to paint and to stretch.
    fn workspaces(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        self.scene(v, [x, y, w, 120.]);
        self.on_bar(v, "", [x + w * 0.1, y + 26., w * 0.8, 68.], 1.8);
        let mut y = y + 120. + GAP;
        y = self.choice(v, "style", "", [x, y, w], (150., 88.));
        let sizes = [
            "active_pill_size",
            "inactive_pill_size",
            "pill_scale",
            "underline_width",
        ];
        y = self.scrubs(v, &sizes, [x, y, w], (200., 100.), &|v, _, rect, _| {
            self.sample(v, &moment(""), &[], rect, 1.2);
        });
        let pots = [
            ("focused_color", "focus-centered"),
            ("occupied_color", "app-window"),
            ("empty_color", "square"),
            ("urgent_color", "bell-ringing"),
        ];
        // Two and two, or all of them in a line.
        let least = if w > 700. { 160. } else { 240. };
        y = self.pots(v, &pots, [x, y, w], least);
        y = self.dyes(v, &[("color", "palette")], [x, y, w]);
        y = self.flips(
            v,
            &[
                part("show_labels", ""),
                Flip {
                    label: "Only on used ones",
                    ..part("labels_only_when_occupied", "")
                },
                Flip {
                    label: "Without empty ones",
                    ..part("hide_when_empty", "")
                },
                Flip {
                    badge: "pointer",
                    ..part("change_color_on_hover", "")
                },
                Flip {
                    label: "Highlight only here",
                    badge: "focus-centered",
                    ..part("focused_output_only", "monitors")
                },
                part("show_all_outputs", "monitors"),
            ],
            [x, y, w],
            (170., 88.),
        );
        self.names(v, [x, y, w])
    }

    /// Each workspace with a place to write its name.
    fn names(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        let Some(row) = self.row("label_overrides") else {
            return y;
        };
        let names = self
            .value("label_overrides")
            .and_then(|t| t.as_table().cloned())
            .unwrap_or_default();
        // The nine that have a key; for more there is the list.
        if names
            .keys()
            .any(|k| !(1..=9).any(|n: u8| n.to_string() == *k))
        {
            return y;
        }
        let top = self.head(v, row, [x, y, w]);
        let (place, end) = grid([x, top, w], 9, 190., 40.);
        for n in 1..=9 {
            let [left, top, wide, high] = place(n - 1);
            let number = n.to_string();
            let accent = v.settings.role("primary");
            v.c.fill([left, top + 6., 34., high - 12.], [14.; 4], accent);
            let at = [left + 17., top + high / 2., 30.];
            middle(
                v,
                &number,
                (FONT_CAPTION, 700),
                at,
                v.settings.role("on_primary"),
            );
            let path: Vec<_> = row.path.iter().cloned().chain([number.clone()]).collect();
            let (id, list) = (path.join("."), row.path.clone());
            let now = names.get(&number).map(text).unwrap_or_default();
            let commit: popups::Pick = Rc::new(move |name: &str| match name.trim() {
                "" => Act::Table(list.clone(), number.clone()),
                name => set(&path, name),
            });
            let field = [left + 42., top, wide - 42., high];
            self.page
                .input(v, &id, field, &now, "Just the number", FONT_BODY, commit);
        }
        self.mark([x, y, w, end - y], row);
        end
    }

    /// The buttons that open something: a small one of what that is, with the button in front.
    fn opener(&self, v: &mut View, [x, y, w]: [f64; 3]) -> f64 {
        let rect = [x, y, w, HERO];
        self.scene(v, rect);
        let role = |name| v.settings.role(name);
        let (accent, ink, quiet) = (
            role("primary"),
            role("on_surface"),
            role("on_surface_variant"),
        );
        // The button on the left, what it opens on the right.
        let [ax, ay, aw, ah] = [x + w * 0.38, y + 14., w * 0.58, HERO - 28.];
        let bar = |x: f64, y: f64, w: f64, color: u32| v.c.fill([x, y, w, 5.], [2.5; 4], color);
        let icons: &[&str] = match self.kind.as_str() {
            "launcher" => {
                self.plate(v, [ax, ay, aw, ah]);
                let field = [ax + 12., ay + 12., aw - 24., 34.];
                v.c.fill(field, [17.; 4], role("surface_variant"));
                v.c.glyph(style::glyph("search"), 16., ax + 32., ay + 29., accent);
                v.text("files", (FONT_BODY, 500), ax + 48., ay + 29., aw - 80., ink);
                for (i, glyph) in ["folder", "file-text", "world"].into_iter().enumerate() {
                    let top = ay + 56. + 27. * i as f64;
                    let (_, tint) = v.pick([ax + 12., top, aw - 24., 26.], i == 0, false);
                    v.c.glyph(
                        style::glyph(glyph),
                        16.,
                        ax + 32.,
                        top + 13.,
                        tint,
                    );
                    bar(
                        ax + 50.,
                        top + 11.,
                        aw * [0.5, 0.36, 0.44][i],
                        style::alpha(ink, 0.4),
                    );
                }
                &[
                    "search",
                    "rocket",
                    "apps",
                    "grid-dots",
                    "layout-grid",
                    "command",
                    "terminal",
                    "menu-2",
                    "sparkles",
                    "compass",
                    "planet",
                    "wand",
                    "zoom-in",
                    "category",
                ]
            }
            "den" => {
                self.plate(v, [ax, ay, aw, ah]);
                disc(v, ax + 26., ay + 24., 12., accent);
                bar(ax + 46., ay + 21., aw * 0.2, style::alpha(ink, 0.6));
                for (i, glyph) in ["settings", "lock", "door-exit"].into_iter().enumerate() {
                    let at = ax + aw - 72. + 24. * i as f64;
                    v.c.glyph(style::glyph(glyph), 16., at, ay + 24., quiet);
                }
                let split = ax + aw * 0.62;
                for (i, glyph) in ["star", "history", "apps", "world"].into_iter().enumerate() {
                    let top = ay + 44. + 24. * i as f64;
                    v.badge([ax + 16., top, 18.], ["world", "photo", "code", "player-play"][i], accent, true);
                    bar(ax + 42., top + 7., aw * [0.3, 0.42, 0.24, 0.36][i], style::alpha(ink, 0.4));
                    let (_, tint) = v.pick([split, top - 2., ax + aw - split - 10., 22.], i == 0, false);
                    v.c.glyph(style::glyph(glyph), 14., split + 18., top + 9., tint);
                    bar(split + 32., top + 7., aw * [0.16, 0.2, 0.13, 0.18][i], style::alpha(ink, 0.4));
                }
                &[
                    "wolf",
                    "paw",
                    "menu-2",
                    "apps",
                    "category",
                    "layout-grid",
                    "grid-dots",
                    "home",
                    "moon-stars",
                    "campfire",
                    "tent",
                    "trees",
                    "ghost",
                    "star",
                    "command",
                    "rocket",
                    "compass",
                ]
            }
            "clipboard" => {
                for (i, angle) in [-0.16, 0.12, -0.02].into_iter().enumerate() {
                    let (cx, cy) = (ax + aw * (0.3 + 0.2 * i as f64), y + HERO / 2.);
                    v.c.turned(cx, cy, angle, || {
                        let at = [cx - 50., cy - 56., 100., 112.];
                        v.c.shadow(
                            at,
                            [6.; 4],
                            10.,
                            (0., 3.),
                            style::alpha(role("shadow"), 0.4),
                        );
                        v.c.fill(at, [6.; 4], role("surface"));
                        v.c.border(at, [6.; 4], 1., role("outline"));
                        v.c.fill([cx - 18., cy - 62., 36., 12.], [4.; 4], accent);
                        for (n, part) in [0.8, 0.6, 0.72, 0.4].into_iter().enumerate() {
                            bar(
                                cx - 38.,
                                cy - 32. + 18. * n as f64,
                                76. * part,
                                style::alpha(ink, 0.35),
                            );
                        }
                    });
                }
                &[
                    "clipboard-text",
                    "clipboard-list",
                    "copy",
                    "note",
                    "paperclip",
                    "cut",
                    "scissors",
                    "archive",
                    "bookmark",
                    "pencil",
                    "history",
                    "stack-2",
                ]
            }
            "session" => {
                for (i, (glyph, color)) in [
                    ("lock", "primary"),
                    ("zzz", "secondary"),
                    ("logout", "tertiary"),
                    ("refresh", "primary"),
                    ("power", "error"),
                ]
                .into_iter()
                .enumerate()
                {
                    let turn = std::f64::consts::TAU * (i as f64 / 5. - 0.25);
                    let (cx, cy) = (
                        ax + aw / 2. + (aw * 0.34).min(130.) * turn.cos(),
                        y + HERO / 2. + 48. * turn.sin() + 4.,
                    );
                    disc(v, cx, cy, 23., role("surface"));
                    v.c.ring(cx, cy, 23., 2.5, 1., role(color));
                    v.c.glyph(style::glyph(glyph), 22., cx, cy, role(color));
                }
                &[
                    "power",
                    "logout",
                    "door-exit",
                    "lock",
                    "moon",
                    "zzz",
                    "plug",
                    "bolt",
                    "skull",
                    "ghost",
                    "hexagon",
                    "circle-dotted",
                    "tent",
                ]
            }
            "screenshot" => {
                self.page.scenery(v, [ax, ay, aw, ah], 6.);
                v.c.fill([ax, ay, aw, ah], [6.; 4], 0x7000_0000);
                let cut = [ax + aw * 0.2, ay + 20., aw * 0.56, ah - 46.];
                v.c.clip(cut, [0.; 4], || self.page.scenery(v, [ax, ay, aw, ah], 6.));
                v.c.border(cut, [0.; 4], 1.5, accent);
                for (cx, cy) in [(0., 0.), (1., 0.), (0., 1.), (1., 1.)] {
                    disc(v, cut[0] + cut[2] * cx, cut[1] + cut[3] * cy, 5., accent);
                }
                let tag = [cut[0], cut[1] + cut[3] + 6., 78., 18.];
                v.c.fill(tag, [5.; 4], role("surface"));
                middle(
                    v,
                    "640 × 360",
                    (FONT_MINI, 600),
                    [tag[0] + 39., tag[1] + 9., 74.],
                    ink,
                );
                &[
                    "camera",
                    "crop",
                    "focus",
                    "scissors",
                    "photo",
                    "aperture",
                    "camera-selfie",
                    "video",
                    "eye",
                    "maximize",
                    "capture",
                    "polaroid",
                ]
            }
            "themes" => {
                let shades = ["primary", "secondary", "tertiary", "error", "surface"];
                let (cx, cy) = (ax + aw / 2., ay + ah + 34.);
                v.c.clip(rect, [0.; 4], || {
                    for (i, shade) in shades.into_iter().enumerate() {
                        v.c.turned(cx, cy, (i as f64 - 2.) * 0.32, || {
                            let at = [cx - 28., cy - 158., 56., 140.];
                            v.c.fill(at, [8.; 4], role("on_surface"));
                            v.c.fill([at[0] + 4., at[1] + 4., 48., 96.], [5.; 4], role(shade));
                            bar(at[0] + 8., at[1] + 110., 30., role("surface"));
                        });
                    }
                });
                &[
                    "palette",
                    "brush",
                    "color-swatch",
                    "paint",
                    "droplet",
                    "sparkles",
                    "wand",
                    "contrast-filled",
                    "sun",
                    "moon-stars",
                    "flame",
                    "feather",
                ]
            }
            "wallpaper" => {
                for (i, part) in [0., 0.62, 0.2].into_iter().enumerate() {
                    let large = i == 2;
                    let at = [
                        ax + aw * part,
                        ay + if large { 8. } else { 26. },
                        aw * if large { 0.6 } else { 0.38 },
                        if large { ah - 16. } else { ah - 52. },
                    ];
                    v.c.shadow(
                        at,
                        [4.; 4],
                        10.,
                        (0., 4.),
                        style::alpha(role("shadow"), 0.5),
                    );
                    v.c.fill(at, [4.; 4], role("surface"));
                    self.page.scenery(v, inner(at, 6.), 2.);
                }
                &[
                    "library-photo",
                    "photo",
                    "mountain",
                    "camera",
                    "frame",
                    "sunset",
                    "trees",
                    "device-desktop",
                    "aperture",
                    "layout-grid",
                    "brush",
                    "planet",
                ]
            }
            "settings" => {
                self.plate(v, [ax, ay, aw, ah]);
                for (i, part) in [0.7, 0.35, 0.55].into_iter().enumerate() {
                    let cy = ay + ah * (i as f64 + 0.7) / 3.4 + 4.;
                    let (left, wide) = (ax + 24., aw - 48.);
                    v.c.fill([left, cy - 3., wide, 6.], [3.; 4], role("outline"));
                    v.c.fill([left, cy - 3., wide * part, 6.], [3.; 4], accent);
                    disc(v, left + wide * part, cy, 11., accent);
                    disc(v, left + wide * part, cy, 6., role("surface"));
                }
                &[
                    "settings",
                    "adjustments",
                    "tool",
                    "tools",
                    "hexagon",
                    "command",
                    "menu-2",
                    "dots",
                    "category",
                    "wand",
                    "circuit-pushbutton",
                    "gauge",
                ]
            }
            // The control center.
            _ => {
                let on = [true, false, true, true, false, true];
                let glyphs = ["wifi", "bluetooth", "moon", "volume", "mug", "bell"];
                let (place, _) = grid(
                    [ax, ay + 8., aw],
                    6,
                    (aw - 2. * GAP) / 3. - 1.,
                    (ah - GAP) / 2. - 8.,
                );
                for (i, glyph) in glyphs.into_iter().enumerate() {
                    let at = place(i);
                    v.c.fill(
                        at,
                        [v.settings.radius(12.); 4],
                        if on[i] { accent } else { role("surface") },
                    );
                    let ink = if on[i] { role("on_primary") } else { quiet };
                    v.c.glyph(
                        style::glyph(glyph),
                        24.,
                        at[0] + at[2] / 2.,
                        at[1] + at[3] / 2.,
                        ink,
                    );
                }
                &[
                    "paw",
                    "adjustments",
                    "layout-grid",
                    "category",
                    "ghost",
                    "skull",
                    "moon-stars",
                    "flame",
                    "hexagon",
                    "feather",
                    "home",
                    "star",
                    "heart",
                    "command",
                    "menu-2",
                    "planet",
                ]
            }
        };
        let cy = y + HERO / 2.;
        self.on_bar(v, "", [x + w * 0.05, cy - 40., w * 0.24, 80.], 2.4);
        v.c.glyph(style::glyph("arrow-right"), 22., x + w * 0.335, cy, ink);
        let fallback = catalog::widget_default(&self.kind, "glyph")
            .map(|g| text(&g))
            .unwrap_or_default();
        self.gallery(v, "glyph", &fallback, icons, [x, y + HERO + GAP, w])
    }
}

#[test]
fn every_style_draws_every_widget_in_its_own_way() {
    let m = moment("");
    let own = "[bar.default]\ncapsule_radius=RADIUS\ncapsule_opacity=0.6\ncapsule_thickness=0.78\nwidget_style='STYLE'\nstart=['control-center','workspaces','rougarou_layout','launcher','active_window','taskbar','keyboard_layout','lock_keys','privacy']\ncenter=['clock','date','weather','bluetooth','network','drives']\nend=['media','cpu','ram','net','volume','brightness','battery','power_profile','caffeine','nightlight','themes','notifications','audio_visualizer','wallpaper','clipboard','theme_mode','session']\n[widget]\ndate={type='clock',format='{:%a %d %b}'}\nclock.format='{:%H:%M}'\nactive_window.max_length=120\nram={type='sysmon',stat='ram_used',visualization='ring'}\ncpu={type='sysmon',visualization='graph'}\nnet={type='sysmon',stat='net_rx',visualization='graph'}\n[weather]\nenabled=true\nauto_locate=true\n[theme]\nbuiltin='THEME'\n";
    let weather = feed::Weather {
        place: String::new(),
        doc: json!({"current": {"temperature_2m": 18, "weather_code": 2, "is_day": 1}}),
    };
    let mut seen: Vec<(Vec<u8>, usize)> = vec![];
    // Wide enough for every widget in a wide system font, such as Adwaita Sans on Arch.
    let (wide, high) = (3440, 34);
    for (theme, radius, light) in [("Nord", "0", false), ("Tokyo-Night", "8", true)] {
        for style in bar::STYLES {
            let text = own
                .replace("STYLE", style)
                .replace("RADIUS", radius)
                .replace("THEME", theme);
            let mut settings = Settings::read(&text);
            (settings.light, settings.night) = (light, [true, false]);
            let place = bar::place(settings.bars.get(SAMPLE), &settings.shadow, true, false);
            let (mut hits, mut data) = (vec![], vec![0; (wide * high * 4) as usize]);
            super::super::draw::Canvas::paint(&mut data, wide, high, 1., |c| {
                bar::Bar {
                    output: SAMPLE,
                    settings: &settings,
                    state: &m.state,
                    apps: &[],
                    status: &m.status,
                    tray: &Tray::idle(),
                    weather: Some(&weather),
                    pictures: None,
                    pointer: None,
                }
                .draw(c, &place, &mut Default::default(), &mut hits)
            });
            seen.push((data, hits.len()));
        }
    }
    assert!(
        seen.iter().all(|s| s.1 == seen[0].1 && s.1 >= 31),
        "a widget is missing"
    );
    for (i, a) in seen.iter().enumerate() {
        assert!(
            seen[..i].iter().all(|b| b.0 != a.0),
            "style {i} is like another"
        );
    }
    if let Some(out) = std::env::var_os("ROUGAROU_BENCHES") {
        let rows: Vec<&[u8]> = seen
            .iter()
            .flat_map(|s| s.0.chunks(wide as usize * 4))
            .collect();
        let rgba: Vec<u8> = rows
            .iter()
            .rev()
            .flat_map(|row| row.chunks(4).flat_map(|p| [p[2], p[1], p[0], 255]))
            .collect();
        let file = std::path::Path::new(&out).join("styles.png");
        super::super::draw::save_preview(&file, wide, rows.len() as i32, &rgba).unwrap();
    }
}
