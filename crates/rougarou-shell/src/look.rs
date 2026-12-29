//! Bar, dock and shadow settings, with the defaults of the original's `config_types.h`.
use serde::{Deserialize, de::DeserializeOwned};
use toml::{Table, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

impl Edge {
    pub fn vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Shadow {
    pub direction: String,
    pub alpha: f64,
    pub size: f64,
}

impl Shadow {
    pub fn offset(&self) -> (f64, f64) {
        let has = |word| self.direction.split(['_', '-']).any(|part| part == word);
        let axis = |minus, plus| {
            if has(minus) {
                -2.
            } else if has(plus) {
                2.
            } else {
                0.
            }
        };
        (axis("left", "right"), axis("up", "down"))
    }

    /// Room a surface needs around its body: left, top, right, bottom.
    pub fn bleed(&self) -> [f64; 4] {
        if self.size <= 0. {
            return [0.; 4];
        }
        let (x, y) = self.offset();
        [
            self.size + (-x).max(0.),
            self.size + (-y).max(0.),
            self.size + x.max(0.),
            self.size + y.max(0.),
        ]
    }
}

/// Widgets that share a capsule.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Group {
    pub id: String,
    pub enabled: bool,
    members: Vec<String>,
    pub fill: String,
    pub foreground: String,
    pub border: String,
    pub border_width: f64,
    /// Without these two it follows the bar.
    pub radius: Option<f64>,
    pub widget_spacing: Option<f64>,
    pub opacity: f64,
    pub padding: f64,
    /// Whether it shows only the first widget until the pointer is on it.
    pub accordion: bool,
    /// The side of the first widget the others come out at.
    pub accordion_direction: String,
}

impl Default for Group {
    fn default() -> Self {
        Self {
            id: String::new(),
            enabled: true,
            members: vec![],
            fill: "surface_variant".into(),
            foreground: String::new(),
            border: String::new(),
            border_width: 1.,
            radius: None,
            widget_spacing: None,
            opacity: 1.,
            padding: 6.,
            accordion: false,
            accordion_direction: "end".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Bar {
    pub enabled: bool,
    pub position: Edge,
    pub thickness: f64,
    pub background_opacity: f64,
    pub border: String,
    pub border_width: f64,
    pub radius: f64,
    pub radius_top_left: Option<f64>,
    pub radius_top_right: Option<f64>,
    pub radius_bottom_left: Option<f64>,
    pub radius_bottom_right: Option<f64>,
    pub margin_ends: f64,
    pub margin_edge: f64,
    pub margin_opposite_edge: f64,
    /// How far an attached panel reaches over the bar.
    pub panel_overlap: f64,
    pub padding: f64,
    pub widget_spacing: f64,
    pub shadow: bool,
    pub capsule_thickness: f64,
    pub scale: f64,
    pub font_scale: f64,
    pub font_weight: i32,
    #[serde(default)]
    pub font_family: String,
    pub start: Vec<String>,
    pub center: Vec<String>,
    pub end: Vec<String>,
    #[serde(default)]
    capsule_group: Vec<Group>,
    /// Which group each widget of the lanes came from.
    #[serde(skip)]
    grouped: [Vec<Option<usize>>; 3],
    pub capsule: bool,
    /// The style of the widgets without one of their own. Bars from before there was a choice
    /// only say whether there are capsules.
    #[serde(default)]
    pub widget_style: String,
    /// Whether widgets are drawn or plain icons, for those without a look of their own.
    #[serde(default)]
    pub widget_look: String,
    pub capsule_fill: String,
    #[serde(default)]
    pub capsule_foreground: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub icon_color: String,
    pub capsule_padding: f64,
    pub capsule_radius: Option<f64>,
    pub capsule_opacity: f64,
    #[serde(default)]
    pub capsule_border: String,
    pub capsule_border_width: f64,
    pub hover_highlight: bool,
    pub show_tooltip: bool,
    /// How long a hidden bar stays after the pointer left it.
    pub auto_hide_delay_ms: u64,
    pub show_on_workspace_switch: bool,
    pub compositor_blur: bool,
    #[serde(default)]
    pub actions: Table,
    /// What gestures do where no widget is.
    pub dead_zone: Table,
}

/// Takes a struct's defaults from its section of `defaults.toml`. It must not also be
/// `#[serde(default)]`, which would ask for them while they are read.
macro_rules! built_in {
    ($($ty:ty: $path:literal),* $(,)?) => {$(
        impl Default for $ty {
            fn default() -> Self {
                super::settings::section(None, $path).expect("built-in settings")
            }
        }
    )*};
}
built_in! {
    Shadow: "shell.shadow",
    Bar: "bar.default",
    Dock: "dock",
    Wall: "wallpaper",
    Weather: "weather",
    Osd: "osd",
    Notification: "notification",
    super::center::Config: "control_center",
    super::lock::Config: "lockscreen",
    super::session::Config: "shell.session",
    super::switcher::Config: "shell.window_switcher",
}

fn finite_clamp(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

impl Bar {
    /// How widgets look that have no style of their own.
    pub fn style(&self) -> &str {
        match self.widget_style.as_str() {
            "" if self.capsule => "capsule",
            "" => "none",
            style => style,
        }
    }
    pub fn lanes(&self) -> [&Vec<String>; 3] {
        [&self.start, &self.center, &self.end]
    }
    /// The widgets of each lane, with the capsule they share.
    pub fn capsules(&self) -> [impl Iterator<Item = (&String, Option<&Group>)>; 3] {
        let mut groups = self.grouped.iter();
        self.lanes().map(|lane| {
            let of = groups.next().into_iter().flatten();
            lane.iter().zip(of.map(|g| {
                g.and_then(|g| self.capsule_group.get(g))
                    .filter(|g| g.enabled)
            }))
        })
    }
    pub fn radii(&self) -> [f64; 4] {
        let base = finite_clamp(self.radius, 0., 80., 0.);
        [
            self.radius_top_left,
            self.radius_top_right,
            self.radius_bottom_right,
            self.radius_bottom_left,
        ]
        .map(|r| finite_clamp(r.unwrap_or(base), 0., 80., base))
    }
    /// Puts the widgets of a group in its place.
    fn ungroup(&mut self) {
        let lanes = [&mut self.start, &mut self.center, &mut self.end];
        for (lane, grouped) in lanes.into_iter().zip(&mut self.grouped) {
            for id in std::mem::take(lane) {
                let Some(name) = id.strip_prefix("group:") else {
                    lane.push(id);
                    grouped.push(None);
                    continue;
                };
                if let Some(at) = self.capsule_group.iter().position(|g| g.id == name) {
                    let members = &self.capsule_group[at].members;
                    lane.extend_from_slice(members);
                    grouped.extend(members.iter().map(|_| Some(at)));
                }
            }
        }
        for group in &mut self.capsule_group {
            group.border_width = finite_clamp(group.border_width, 0., 8., 1.);
            group.opacity = finite_clamp(group.opacity, 0., 1., 1.);
            group.padding = finite_clamp(group.padding, 0., 40., 6.);
            for n in [&mut group.radius, &mut group.widget_spacing] {
                *n = n.map(|n| finite_clamp(n, 0., 80., 0.));
            }
        }
    }
    fn clamp(&mut self) {
        self.ungroup();
        self.thickness = finite_clamp(self.thickness, 10., 120., 28.);
        self.scale = finite_clamp(self.scale, 0.5, 4., 1.);
        self.font_scale = finite_clamp(self.font_scale, 0.5, 2., 1.);
        self.capsule_thickness = finite_clamp(self.capsule_thickness, 0.5, 1., 0.76);
        self.capsule_padding = finite_clamp(self.capsule_padding, 0., 48., 6.);
        self.background_opacity = finite_clamp(self.background_opacity, 0., 1., 1.);
        self.capsule_opacity = finite_clamp(self.capsule_opacity, 0., 1., 1.);
        for n in [
            &mut self.margin_ends,
            &mut self.margin_edge,
            &mut self.margin_opposite_edge,
            &mut self.padding,
            &mut self.widget_spacing,
        ] {
            *n = finite_clamp(*n, 0., 1000., 0.);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Dock {
    pub enabled: bool,
    /// Whether the bar shows it instead of an edge of its own.
    pub in_bar: bool,
    pub position: Edge,
    pub active_monitor_only: bool,
    pub icon_size: f64,
    pub main_axis_padding: f64,
    pub cross_axis_padding: f64,
    pub item_spacing: f64,
    pub background_opacity: f64,
    pub border: String,
    pub border_width: f64,
    pub radius: f64,
    pub radius_top_left: Option<f64>,
    pub radius_top_right: Option<f64>,
    pub radius_bottom_left: Option<f64>,
    pub radius_bottom_right: Option<f64>,
    pub margin_ends: f64,
    pub margin_edge: f64,
    pub shadow: bool,
    pub shadow_size: Option<f64>,
    pub shadow_opacity: Option<f64>,
    pub show_running: bool,
    pub auto_hide: bool,
    pub smart_auto_hide: bool,
    pub layer: String,
    pub reserve_space: bool,
    pub active_scale: f64,
    pub inactive_scale: f64,
    pub magnification: bool,
    pub magnification_scale: f64,
    pub active_opacity: f64,
    pub inactive_opacity: f64,
    pub show_dots: bool,
    pub show_instance_count: bool,
    pub launcher_position: String,
    pub launcher_icon: String,
    pub pinned: Vec<String>,
}

impl Dock {
    pub fn radii(&self) -> [f64; 4] {
        let base = finite_clamp(self.radius, 0., 80., 0.);
        [
            self.radius_top_left,
            self.radius_top_right,
            self.radius_bottom_right,
            self.radius_bottom_left,
        ]
        .map(|r| finite_clamp(r.unwrap_or(base), 0., 80., base))
    }
    pub fn hide(&self) -> super::settings::AutoHide {
        use super::settings::AutoHide::{Off, On, Smart};
        if self.smart_auto_hide {
            Smart
        } else if self.auto_hide {
            On
        } else {
            Off
        }
    }
    fn clamp(&mut self) {
        self.icon_size = finite_clamp(self.icon_size, 16., 128., 32.);
        self.magnification_scale = finite_clamp(self.magnification_scale, 1., 2.5, 1.45);
        self.background_opacity = finite_clamp(self.background_opacity, 0., 1., 0.5);
        self.active_opacity = finite_clamp(self.active_opacity, 0., 1., 1.);
        self.inactive_opacity = finite_clamp(self.inactive_opacity, 0., 1., 0.85);
        for n in [&mut self.active_scale, &mut self.inactive_scale] {
            *n = finite_clamp(*n, 0.1, 2., 1.);
        }
        for n in [
            &mut self.main_axis_padding,
            &mut self.cross_axis_padding,
            &mut self.item_spacing,
            &mut self.margin_ends,
            &mut self.margin_edge,
        ] {
            *n = finite_clamp(*n, 0., 1000., 0.);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ScreenCorners {
    pub enabled: bool,
    pub size: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct HotCorner {
    pub action: String,
    pub command: String,
}

/// `[hot_corners]`
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct HotCorners {
    pub enabled: bool,
    pub delay_ms: u64,
    pub top_left: HotCorner,
    pub top_right: HotCorner,
    pub bottom_right: HotCorner,
    pub bottom_left: HotCorner,
}

impl HotCorners {
    /// What a corner does, clockwise from the top left: a shell command, if anything.
    pub fn act(&self, corner: u8) -> Option<String> {
        let c = *([
            &self.top_left,
            &self.top_right,
            &self.bottom_right,
            &self.bottom_left,
        ]
        .get(usize::from(corner))?);
        Some(match c.action.as_str() {
            _ if !self.enabled => return None,
            "launcher" => "panel-toggle launcher".into(),
            "control_center" => "panel-toggle control-center".into(),
            "window_switcher" => "window-switcher".into(),
            "command" if !c.command.trim().is_empty() => format!("exec {}", c.command),
            _ => return None,
        })
    }
}

/// How a wallpaper meets the shape of a screen.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fill {
    Center,
    Crop,
    Fit,
    Stretch,
    Repeat,
    Span,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Rotation {
    pub enabled: bool,
    pub interval_seconds: u64,
    pub order: String,
    pub recursive: bool,
}

/// `[wallpaper.monitor.*]`: what one monitor does differently.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct OwnWall {
    pub enabled: Option<bool>,
    pub fill_color: String,
    pub directory: String,
    pub directory_light: String,
    pub directory_dark: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Picked {
    pub path: String,
}

/// `[wallpaper]`; the general picture and folders are read separately.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Wall {
    pub enabled: bool,
    pub fill_mode: Fill,
    pub fill_color: String,
    pub edge_smoothness: f64,
    pub per_monitor_directories: bool,
    pub transition: Vec<String>,
    pub transition_on_startup: bool,
    pub automation: Rotation,
    #[serde(default)]
    pub monitor: std::collections::BTreeMap<String, OwnWall>,
    #[serde(default)]
    /// Pictures of single monitors, by connector. Not under `monitors`, where files taken over from paw2-shell may hold long forgotten ones.
    pub outputs: std::collections::BTreeMap<String, Picked>,
}

impl Wall {
    pub fn on(&self, output: &str) -> bool {
        self.monitor
            .get(output)
            .and_then(|m| m.enabled)
            .unwrap_or(self.enabled)
    }
}

/// `[theme]`, without the mode.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Theme {
    /// `builtin`, `custom` or `wallpaper`.
    pub source: String,
    pub builtin: String,
    pub custom_palette: String,
    pub wallpaper_scheme: String,
    /// The monitor whose picture gives the colours.
    pub wallpaper_monitor: String,
    pub sync_color_scheme: bool,
    /// A role or `#rrggbb`. Empty follows the compositor's config, and without one the palette.
    pub focus_ring_color: String,
    /// The apps that get the colours too.
    pub apps: Vec<String>,
}

impl Theme {
    pub fn colors(&self) -> super::appearance::Colors {
        use super::appearance::Colors;
        match self.source.as_str() {
            "wallpaper" => Colors {
                lead: self.wallpaper_monitor.clone(),
                ..Colors::new("wallpaper", &self.wallpaper_scheme)
            },
            "custom" => Colors::new("custom", &self.custom_palette),
            _ => Colors::new("builtin", &self.builtin),
        }
    }
}

/// `[audio]`, as far as it is about the shell's own sounds.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Sounds {
    pub enable_sounds: bool,
    pub enable_volume_sounds: bool,
    pub enable_notification_sounds: bool,
    pub enable_power_sounds: bool,
    pub enable_screenshot_sounds: bool,
    pub sound_theme: String,
    pub sound_volume: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Weather {
    pub enabled: bool,
    pub refresh_minutes: i64,
    pub unit: String,
}

/// The parts of `[shell]` that style popups and panels.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Shell {
    pub corner_radius_scale: f64,
    pub popup_shadows: bool,
    pub popup_borders: bool,
    pub button_borders: bool,
    /// Bar styles for parts of the shell that do not follow the bar.
    pub surface_style: std::collections::BTreeMap<String, String>,
    pub show_close_buttons: bool,
    pub offline_mode: bool,
    pub launch_apps_as_systemd_services: bool,
    pub launch_apps_custom_command: String,
    pub clipboard_auto_paste: String,
    pub clipboard_enabled: bool,
    pub clipboard_keep_from_closed_apps: bool,
    /// Lets `rougarou msg clipboard-text` print what was copied last.
    pub clipboard_read_command: bool,
    pub clipboard_history_max_entries: usize,
    pub clipboard_confirm_clear_history: bool,
    pub clipboard_image_action_command: String,
    pub card_borders: bool,
    pub time_format: String,
    pub date_format: String,
    pub avatar_path: String,
    pub show_location: bool,
    pub screen_time_enabled: bool,
    /// Whether the shell asks for passwords when polkit wants one.
    pub polkit_agent: bool,
    pub panel: Panel,
    pub screenshot: super::capture::Config,
    pub recording: super::record::Config,
    pub privacy: super::privacy::Config,
    pub session: super::session::Config,
    pub window_switcher: super::switcher::Config,
    pub screen_corners: ScreenCorners,
}

impl Shell {
    /// Whether applications start in another way than the usual one.
    pub fn launches_differently(&self) -> bool {
        self.launch_apps_as_systemd_services || !self.launch_apps_custom_command.trim().is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Panel {
    pub transparency_mode: String,
    pub borders: bool,
    pub border_color: String,
    pub border_width: f64,
    pub shadow: bool,
    pub list_item_background: bool,
    pub wallpaper_show_names: bool,
    pub floating_layer: String,
    pub floating_offset: f64,
    /// `attached` to the bar or `floating`.
    pub launcher_placement: String,
    pub clipboard_placement: String,
    pub control_center_placement: String,
    pub session_placement: String,
    pub polkit_placement: String,
    /// Where a floating panel goes; `auto` is next to the bar.
    pub launcher_position: String,
    pub clipboard_position: String,
    pub control_center_position: String,
    pub session_position: String,
    pub polkit_position: String,
    /// Whether a click on the bar opens the panel there rather than at the middle of the bar.
    pub open_near_click_launcher: bool,
    pub open_near_click_clipboard: bool,
    pub open_near_click_control_center: bool,
    pub open_near_click_session: bool,
}

impl Panel {
    /// Opacity of a floating panel's background.
    pub fn opacity(&self) -> f64 {
        match self.transparency_mode.as_str() {
            "soft" => 0.8,
            "glass" => 0.55,
            _ => 1.,
        }
    }
    /// Opacity of the cards on a panel attached to a bar of the given opacity.
    pub fn attached_card(&self, bar: f64) -> f64 {
        match self.transparency_mode.as_str() {
            "soft" => (bar + 0.08).clamp(0.82, 0.92),
            "glass" => (bar + 0.1).clamp(0.62, 0.75),
            _ => 1.,
        }
    }
    /// Opacity of the cards on it.
    pub fn card(&self) -> f64 {
        match self.transparency_mode.as_str() {
            "soft" => 0.88,
            "glass" => 0.65,
            _ => 1.,
        }
    }
}

/// `[osd]`; how long it shows and for what is read separately.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Osd {
    pub enabled: bool,
    pub position: String,
    pub position_vertical: String,
    pub orientation: String,
    pub scale: f64,
    pub background_opacity: f64,
    pub border: bool,
    pub border_color: String,
    pub border_width: f64,
    pub follow_focused_output: bool,
    pub offset_x: f64,
    pub offset_y: f64,
    pub monitors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Notification {
    pub show_app_name: bool,
    pub show_actions: bool,
    pub position: String,
    pub layer: String,
    pub scale: f64,
    pub width: f64,
    pub background_opacity: f64,
    pub border: bool,
    pub border_color: String,
    pub border_width: f64,
    pub follow_focused_output: bool,
    pub offset_x: f64,
    pub offset_y: f64,
    pub monitors: Vec<String>,
    /// 0 shows as many as fit.
    pub max_visible: usize,
    /// Whether cards move up when one before them goes.
    pub collapse_on_dismiss: bool,
    pub keep_dismissed_in_history: bool,
    /// Whether they are still there after a restart.
    pub save_history: bool,
    /// 0 keeps them for as long as there is room.
    pub history_retention_hours: i64,
    #[serde(default)]
    pub filter: std::collections::BTreeMap<String, super::popups::Filter>,
    #[serde(default)]
    pub filter_order: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct Override<T> {
    connector: String,
    /// The name of its table, which is not the connector when it has a `match`.
    table: String,
    /// Whether it has a list of pins of its own.
    pins: bool,
    cfg: T,
}

/// A table with optional `[….monitor.<connector>]` overrides.
#[derive(Debug, Clone, PartialEq)]
pub struct PerOutput<T> {
    pub base: T,
    outputs: Vec<Override<T>>,
}

impl<T: DeserializeOwned> PerOutput<T> {
    fn read(value: Option<&Value>, path: &str, fix: impl Fn(&mut T)) -> std::io::Result<Self> {
        let mut table: Table = super::settings::section(value, path)?;
        // A corner of its own is only for one that was set: the others follow `radius`.
        table.retain(|key, _| {
            !key.starts_with("radius_") || value.is_some_and(|v| v.get(key).is_some())
        });
        let monitors = table.remove("monitor");
        let parse = |table: Table| -> std::io::Result<T> {
            let mut out = Value::Table(table)
                .try_into::<T>()
                .map_err(std::io::Error::other)?;
            fix(&mut out);
            Ok(out)
        };
        let mut outputs = Vec::new();
        for (name, monitor) in monitors
            .as_ref()
            .and_then(Value::as_table)
            .into_iter()
            .flatten()
        {
            let Some(changes) = monitor.as_table() else {
                continue;
            };
            let mut merged = table.clone();
            merged.extend(changes.clone());
            // shortcut: matches connector names only, match descriptions too once someone selects a monitor that way
            let connector = changes.get("match").and_then(Value::as_str).unwrap_or(name);
            outputs.push(Override {
                connector: connector.into(),
                table: name.clone(),
                pins: changes.contains_key("pinned"),
                cfg: parse(merged)?,
            });
        }
        Ok(Self {
            base: parse(table)?,
            outputs,
        })
    }

    fn over(&self, output: &str) -> Option<&Override<T>> {
        self.outputs.iter().find(|o| o.connector == output)
    }
    pub fn get(&self, output: &str) -> &T {
        self.over(output).map_or(&self.base, |o| &o.cfg)
    }
    /// Where, inside this table, the pins `output` shows are kept.
    pub fn pins(&self, output: &str) -> Vec<String> {
        match self.over(output) {
            Some(o) if o.pins => {
                vec!["monitor".into(), o.table.clone(), "pinned".into()]
            }
            _ => vec!["pinned".into()],
        }
    }
    pub fn all(&self) -> impl Iterator<Item = &T> {
        std::iter::once(&self.base).chain(self.outputs.iter().map(|o| &o.cfg))
    }
}

pub fn bar(value: Option<&Value>) -> std::io::Result<PerOutput<Bar>> {
    PerOutput::read(value, "bar.default", Bar::clamp)
}
pub fn dock(value: Option<&Value>) -> std::io::Result<PerOutput<Dock>> {
    PerOutput::read(value, "dock", Dock::clamp)
}

/// Built-in widget entries derived from `assets/shell/defaults.toml`; user `[widget.*]` tables go on top.
pub fn widgets() -> Table {
    let empty = Value::Table(Table::new());
    super::settings::defaults(&empty)
        .get("widget")
        .and_then(Value::as_table)
        .cloned()
        .unwrap_or_default()
}

#[test]
fn defaults_and_monitor_overrides_match_the_original() {
    let bar = bar(None).unwrap().base;
    assert_eq!(
        (
            bar.thickness,
            bar.padding,
            bar.widget_spacing,
            bar.capsule_thickness
        ),
        (28., 0., 6., 0.8)
    );
    let defaults = super::settings::defaults(&Value::Table(Table::new()));
    let from_toml = self::bar(defaults.get("bar").and_then(|b| b.get("default")))
        .unwrap()
        .base;
    assert_eq!(
        bar.show_on_workspace_switch,
        from_toml.show_on_workspace_switch
    );
    assert_eq!(bar.thickness, from_toml.thickness);
    assert_eq!(bar.end.len(), 16);
    let doc: Value = toml::from_str(
        "radius=4\nicon_size=40\nmonitor.DP-2={position='left',pinned=['kitty'],radius_top_left=9}",
    )
    .unwrap();
    let docks = dock(Some(&doc)).unwrap();
    assert_eq!(
        (
            docks.base.margin_edge,
            docks.base.background_opacity,
            docks.base.magnification_scale
        ),
        (15., 1., 1.45)
    );
    let left = docks.get("DP-2");
    assert_eq!(
        (left.position, left.icon_size, left.radii()),
        (Edge::Left, 40., [9., 4., 4., 4.])
    );
    assert_eq!(docks.get("DP-1").pinned, ["rougarou", "kitty"]);
    // A change goes to the list the monitor shows, whatever its table is called.
    let doc: Value = toml::from_str(
        "monitor.DP-1={radius=2}\nmonitor.DP-2={pinned=[]}\nmonitor.desk={match='DP-3',pinned=[]}",
    )
    .unwrap();
    let docks = dock(Some(&doc)).unwrap();
    assert_eq!(docks.pins("DP-1"), ["pinned"]);
    assert_eq!(docks.pins("DP-2"), ["monitor", "DP-2", "pinned"]);
    assert_eq!(docks.pins("DP-3"), ["monitor", "desk", "pinned"]);
    assert_eq!(docks.pins("DP-4"), ["pinned"]);
    assert!(dock(Some(&toml::from_str("enabled=2").unwrap())).is_err());
    assert_eq!(Shadow::default().bleed(), [20., 20., 22., 22.]);
    assert!(widgets().contains_key("clock"));
}

#[test]
fn nan_floats_are_sanitized_and_hot_corners_guard_bounds() {
    let mut b = Bar {
        thickness: f64::NAN,
        scale: f64::INFINITY,
        ..Bar::default()
    };
    b.clamp();
    assert!(b.thickness.is_finite() && b.scale.is_finite());
    let hc = HotCorners {
        enabled: true,
        ..HotCorners::default()
    };
    assert_eq!(hc.act(99), None);
}
