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
#[serde(default)]
pub struct Shadow {
    pub direction: String,
    pub alpha: f64,
    pub size: f64,
}

impl Default for Shadow {
    fn default() -> Self {
        Self {
            direction: "down_right".into(),
            alpha: 1.,
            size: 12.,
        }
    }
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

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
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
    pub font_family: String,
    pub start: Vec<String>,
    pub center: Vec<String>,
    pub end: Vec<String>,
    pub capsule: bool,
    pub capsule_fill: String,
    pub capsule_foreground: String,
    pub color: String,
    pub icon_color: String,
    pub capsule_padding: f64,
    pub capsule_radius: Option<f64>,
    pub capsule_opacity: f64,
    pub capsule_border: String,
    pub capsule_border_width: f64,
    pub hover_highlight: bool,
    pub show_tooltip: bool,
    /// How long a hidden bar stays after the pointer left it.
    pub auto_hide_delay_ms: u64,
    pub show_on_workspace_switch: bool,
    pub compositor_blur: bool,
    pub actions: Table,
    /// What gestures do where no widget is.
    pub dead_zone: Table,
}

fn finite_clamp(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).into()).collect()
}

impl Default for Bar {
    fn default() -> Self {
        Self {
            enabled: true,
            position: Edge::Top,
            thickness: 28.,
            background_opacity: 1.,
            border: "outline".into(),
            border_width: 0.,
            radius: 0.,
            radius_top_left: None,
            radius_top_right: None,
            radius_bottom_left: None,
            radius_bottom_right: None,
            margin_ends: 0.,
            margin_edge: 0.,
            margin_opposite_edge: 0.,
            panel_overlap: 0.,
            padding: 15.,
            widget_spacing: 6.,
            shadow: true,
            capsule_thickness: 0.76,
            scale: 1.,
            font_scale: 1.,
            font_weight: 500,
            font_family: String::new(),
            start: names(&[
                "control-center",
                "workspaces",
                "rougarou_layout",
                "launcher",
            ]),
            center: names(&["clock"]),
            end: names(&[
                "media",
                "volume",
                "spacer",
                "wallpaper",
                "clipboard",
                "notifications",
                "spacer",
                "tray",
                "spacer",
                "session",
            ]),
            capsule: false,
            capsule_fill: "surface_variant".into(),
            capsule_foreground: String::new(),
            color: String::new(),
            icon_color: String::new(),
            capsule_padding: 6.,
            capsule_radius: None,
            capsule_opacity: 1.,
            capsule_border: String::new(),
            capsule_border_width: 1.,
            hover_highlight: true,
            show_tooltip: true,
            auto_hide_delay_ms: 0,
            show_on_workspace_switch: true,
            compositor_blur: true,
            actions: Table::new(),
            dead_zone: Table::new(),
        }
    }
}

impl Bar {
    pub fn lanes(&self) -> [&Vec<String>; 3] {
        [&self.start, &self.center, &self.end]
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
    fn clamp(&mut self) {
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
#[serde(default)]
pub struct Dock {
    pub enabled: bool,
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

impl Default for Dock {
    fn default() -> Self {
        Self {
            enabled: true,
            position: Edge::Bottom,
            active_monitor_only: false,
            icon_size: 32.,
            main_axis_padding: 0.,
            cross_axis_padding: 0.,
            item_spacing: 0.,
            background_opacity: 0.5,
            border: "outline".into(),
            border_width: 0.,
            radius: 0.,
            radius_top_left: None,
            radius_top_right: None,
            radius_bottom_left: None,
            radius_bottom_right: None,
            margin_ends: 0.,
            margin_edge: 15.,
            shadow: true,
            shadow_size: None,
            shadow_opacity: None,
            show_running: true,
            auto_hide: false,
            smart_auto_hide: false,
            layer: "top".into(),
            reserve_space: true,
            active_scale: 1.,
            inactive_scale: 0.85,
            magnification: true,
            magnification_scale: 1.45,
            active_opacity: 1.,
            inactive_opacity: 0.85,
            show_dots: true,
            show_instance_count: true,
            launcher_position: "none".into(),
            launcher_icon: "grid-dots".into(),
            pinned: names(&["rougarou", "kitty"]),
        }
    }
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
#[serde(default)]
pub struct ScreenCorners {
    pub enabled: bool,
    pub size: i64,
}

impl Default for ScreenCorners {
    fn default() -> Self {
        Self {
            enabled: false,
            size: 32,
        }
    }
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
#[serde(default)]
pub struct Rotation {
    pub enabled: bool,
    pub interval_seconds: u64,
    pub order: String,
    pub recursive: bool,
}

impl Default for Rotation {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_seconds: 1800,
            order: "random".into(),
            recursive: false,
        }
    }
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
#[serde(default)]
pub struct Wall {
    pub enabled: bool,
    pub fill_mode: Fill,
    pub fill_color: String,
    pub edge_smoothness: f64,
    pub per_monitor_directories: bool,
    pub transition: Vec<String>,
    pub transition_on_startup: bool,
    pub automation: Rotation,
    pub monitor: std::collections::BTreeMap<String, OwnWall>,
    /// Pictures of single monitors, by connector. Not under `monitors`, where files taken over from paw2-shell may hold long forgotten ones.
    pub outputs: std::collections::BTreeMap<String, Picked>,
}

impl Default for Wall {
    fn default() -> Self {
        Self {
            enabled: true,
            fill_mode: Fill::Crop,
            fill_color: String::new(),
            edge_smoothness: 0.3,
            per_monitor_directories: false,
            transition: ["fade", "wipe", "disc", "stripes", "zoom", "honeycomb"]
                .map(Into::into)
                .into(),
            transition_on_startup: false,
            automation: Rotation::default(),
            monitor: Default::default(),
            outputs: Default::default(),
        }
    }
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
#[serde(default)]
pub struct Sounds {
    pub enable_sounds: bool,
    pub enable_volume_sounds: bool,
    pub enable_notification_sounds: bool,
    pub enable_power_sounds: bool,
    pub enable_screenshot_sounds: bool,
    pub sound_theme: String,
    pub sound_volume: f64,
}

impl Default for Sounds {
    fn default() -> Self {
        Self {
            enable_sounds: true,
            enable_volume_sounds: true,
            enable_notification_sounds: true,
            enable_power_sounds: true,
            enable_screenshot_sounds: true,
            sound_theme: "freedesktop".into(),
            sound_volume: 0.5,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Weather {
    pub enabled: bool,
    pub refresh_minutes: i64,
    pub unit: String,
}

impl Default for Weather {
    fn default() -> Self {
        Self {
            enabled: true,
            refresh_minutes: 30,
            unit: "metric".into(),
        }
    }
}

/// The parts of `[shell]` that style popups and panels.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Shell {
    pub corner_radius_scale: f64,
    pub popup_shadows: bool,
    pub popup_borders: bool,
    pub button_borders: bool,
    pub show_close_buttons: bool,
    pub offline_mode: bool,
    pub launch_apps_as_systemd_services: bool,
    pub launch_apps_custom_command: String,
    pub clipboard_auto_paste: String,
    pub clipboard_enabled: bool,
    pub clipboard_keep_from_closed_apps: bool,
    pub clipboard_history_max_entries: usize,
    pub clipboard_confirm_clear_history: bool,
    pub clipboard_image_action_command: String,
    pub card_borders: bool,
    pub time_format: String,
    pub date_format: String,
    pub avatar_path: String,
    pub show_location: bool,
    pub screen_time_enabled: bool,
    pub panel: Panel,
    pub screenshot: super::capture::Config,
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

impl Default for Shell {
    fn default() -> Self {
        Self {
            corner_radius_scale: 1.,
            popup_shadows: true,
            popup_borders: false,
            button_borders: false,
            show_close_buttons: true,
            offline_mode: false,
            launch_apps_as_systemd_services: false,
            launch_apps_custom_command: String::new(),
            clipboard_auto_paste: "auto".into(),
            clipboard_enabled: true,
            clipboard_keep_from_closed_apps: true,
            clipboard_history_max_entries: 100,
            clipboard_confirm_clear_history: true,
            clipboard_image_action_command: String::new(),
            card_borders: false,
            time_format: "{:%H:%M}".into(),
            date_format: "%A, %x".into(),
            avatar_path: String::new(),
            show_location: true,
            screen_time_enabled: false,
            panel: Panel::default(),
            screenshot: Default::default(),
            session: Default::default(),
            window_switcher: Default::default(),
            screen_corners: Default::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Panel {
    pub transparency_mode: String,
    pub borders: bool,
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
    /// Where a floating panel goes; `auto` is next to the bar.
    pub launcher_position: String,
    pub clipboard_position: String,
    pub control_center_position: String,
    pub session_position: String,
    /// Whether a click on the bar opens the panel there rather than at the middle of the bar.
    pub open_near_click_launcher: bool,
    pub open_near_click_clipboard: bool,
    pub open_near_click_control_center: bool,
    pub open_near_click_session: bool,
}

impl Default for Panel {
    fn default() -> Self {
        let [floating, attached, center, auto] =
            ["floating", "attached", "center", "auto"].map(String::from);
        Self {
            transparency_mode: "solid".into(),
            borders: true,
            border_width: 1.,
            shadow: true,
            list_item_background: false,
            wallpaper_show_names: true,
            floating_layer: "overlay".into(),
            floating_offset: 8.,
            launcher_placement: floating.clone(),
            clipboard_placement: floating,
            control_center_placement: attached.clone(),
            session_placement: attached,
            launcher_position: center.clone(),
            clipboard_position: center,
            control_center_position: auto.clone(),
            session_position: auto,
            open_near_click_launcher: false,
            open_near_click_clipboard: false,
            open_near_click_control_center: true,
            open_near_click_session: false,
        }
    }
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
#[serde(default)]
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

impl Default for Osd {
    fn default() -> Self {
        Self {
            enabled: true,
            position: "top_center".into(),
            position_vertical: "top_center".into(),
            orientation: "horizontal".into(),
            scale: 1.,
            background_opacity: 0.97,
            border: true,
            border_color: "outline".into(),
            border_width: 1.,
            follow_focused_output: false,
            offset_x: 20.,
            offset_y: 8.,
            monitors: vec![],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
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
    /// 0 keeps them for as long as there is room.
    pub history_retention_hours: i64,
    pub filter: std::collections::BTreeMap<String, super::popups::Filter>,
    pub filter_order: Vec<String>,
}

impl Default for Notification {
    fn default() -> Self {
        Self {
            show_app_name: true,
            show_actions: true,
            position: "top_right".into(),
            layer: "top".into(),
            scale: 1.,
            width: 360.,
            background_opacity: 0.97,
            border: true,
            border_color: "outline".into(),
            border_width: 1.,
            follow_focused_output: false,
            offset_x: 20.,
            offset_y: 8.,
            monitors: vec![],
            max_visible: 0,
            collapse_on_dismiss: true,
            keep_dismissed_in_history: true,
            history_retention_hours: 0,
            filter: Default::default(),
            filter_order: vec![],
        }
    }
}

/// A table with optional `[….monitor.<connector>]` overrides.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PerOutput<T> {
    pub base: T,
    outputs: Vec<(String, T)>,
}

impl<T: DeserializeOwned + Default> PerOutput<T> {
    fn read(value: Option<&Value>, fix: impl Fn(&mut T)) -> std::io::Result<Self> {
        let Some(value) = value else {
            return Ok(Self::default());
        };
        let mut table = value
            .as_table()
            .cloned()
            .ok_or_else(|| std::io::Error::other("expected a settings table"))?;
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
            let name = changes.get("match").and_then(Value::as_str).unwrap_or(name);
            outputs.push((name.into(), parse(merged)?));
        }
        Ok(Self {
            base: parse(table)?,
            outputs,
        })
    }

    pub fn get(&self, output: &str) -> &T {
        self.outputs
            .iter()
            .find(|(name, _)| name == output)
            .map_or(&self.base, |(_, cfg)| cfg)
    }
    pub fn all(&self) -> impl Iterator<Item = &T> {
        std::iter::once(&self.base).chain(self.outputs.iter().map(|(_, cfg)| cfg))
    }
}

pub fn bar(value: Option<&Value>) -> std::io::Result<PerOutput<Bar>> {
    PerOutput::read(value, Bar::clamp)
}
pub fn dock(value: Option<&Value>) -> std::io::Result<PerOutput<Dock>> {
    PerOutput::read(value, Dock::clamp)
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
        (28., 15., 6., 0.76)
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
    assert_eq!(bar.end.len(), 10);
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
        (15., 0.5, 1.45)
    );
    let left = docks.get("DP-2");
    assert_eq!(
        (left.position, left.icon_size, left.radii()),
        (Edge::Left, 40., [9., 4., 4., 4.])
    );
    assert_eq!(docks.get("DP-1").pinned, ["rougarou", "kitty"]);
    assert!(dock(Some(&toml::from_str("enabled=2").unwrap())).is_err());
    assert_eq!(Shadow::default().bleed(), [12., 12., 14., 14.]);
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
