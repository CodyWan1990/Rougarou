pub(crate) mod editor;
pub(crate) mod shortcuts;

use std::{
    collections::BTreeMap,
    env,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};

use serde::Deserialize;
use smithay::reexports::rustix;
use smithay::{
    input::keyboard::{Keysym, ModifiersState, keysyms, xkb},
    utils::Transform,
};

/// Drop-in directory beside `config.toml`. Every `*.toml` in it applies over the
/// user's config in filename order, which is how a settings GUI changes values
/// without ever writing - or reformatting - a hand-edited file.
///
/// A drop-in takes over each section it names *whole* (see [`replace_sections`]),
/// so deleting this directory returns every section to `config.toml` exactly as
/// its author left it.
const OVERLAY_DIR: &str = "config.d";
pub(crate) const NUMBERED_SCRATCHPAD_COUNT: usize = 9;
pub(crate) const NUMBERED_SCRATCHPAD_PREFIX: &str = "__rougarou_numbered_";

/// What Rougarou runs with no configuration: the base layer of every merge, most
/// of the config a first run writes (see `first_run_config`), and what it falls back to when the user's config
/// cannot be parsed. Deliberately no more than enough to not be stuck - move
/// between windows and workspaces, open a terminal, close a window, log out.
///
/// Everything else stays off until a config turns it on. `EXAMPLE.toml` at the
/// repo root is the annotated reference for what can be turned on; it is
/// documentation, not what Rougarou ships as settings.
///
/// The `Default` impls below have to produce exactly this, because a
/// `config.d/` drop-in that owns a section whole never sees this text.
/// `the_fallback_and_the_compiled_defaults_agree` holds the two together.
const FALLBACK_CONFIG: &str = r#"# Rougarou's built-in fallback: enough to move around, open a terminal and log
# out again. Almost everything Rougarou can do beyond this is off until you turn it
# on here - gaps, rounded corners, blur, shadows, animations, the overview,
# scratchpads, and the rest of the keybindings.
#
# The exceptions are the two sections at the bottom. Primary selection and
# fullscreen scanout are not decoration: a session missing them reads as
# broken rather than as minimal.
#
# The annotated reference for all of it is /usr/share/doc/rougarou/EXAMPLE.toml.

[bindings]
focus_left = ["Super+h", "Super+Left"]
focus_right = ["Super+l", "Super+Right"]
focus_up = ["Super+k", "Super+Up"]
focus_down = ["Super+j", "Super+Down"]
swap_left = ["Super+Shift+h", "Super+Shift+Left"]
swap_right = ["Super+Shift+l", "Super+Shift+Right"]
swap_up = ["Super+Shift+k", "Super+Shift+Up"]
swap_down = ["Super+Shift+j", "Super+Shift+Down"]
close_window = ["Super+q", "Super+BackSpace"]
quit = ["Super+Shift+Escape"]

# Triggers mapped to argv arrays, launched on press.
[bindings.commands]
"Super+Return" = ["kitty", "--single-instance"]

# Nine workspaces per monitor. switch and move take exactly nine lists each.
[bindings.workspace]
switch = [
  ["Super+1"], ["Super+2"], ["Super+3"],
  ["Super+4"], ["Super+5"], ["Super+6"],
  ["Super+7"], ["Super+8"], ["Super+9"],
]
move = [
  ["Super+Shift+1"], ["Super+Shift+2"], ["Super+Shift+3"],
  ["Super+Shift+4"], ["Super+Shift+5"], ["Super+Shift+6"],
  ["Super+Shift+7"], ["Super+Shift+8"], ["Super+Shift+9"],
]

[input]
focus_follows_mouse = false
middle_click_paste = true

[backend]
direct_scanout = true

# Empty, so every colour comes from its own section. Present so a settings tool
# reading the effective config over IPC can tell this Rougarou understands it.
[colors]
"#;

/// Keys for the shell that only a first run writes. Not in `FALLBACK_CONFIG`: every existing
/// config merges over that, and one that uses such a key for something else would be rejected.
const FIRST_RUN_KEYS: &[(&str, &str)] = &[
    ("Super+d", "panel-toggle launcher"),
    ("Super+i", "settings-toggle"),
    ("Print", "screenshot-region"),
    ("Shift+Print", "screenshot-window"),
    ("Super+Print", "screenshot-fullscreen"),
];

/// The `config.toml` a first run writes: the fallback, `FIRST_RUN_KEYS` and one of the compositor's own.
fn first_run_config() -> String {
    let table = "[bindings.commands]\n";
    let keys: String = FIRST_RUN_KEYS
        .iter()
        .map(|(key, message)| {
            format!(
                "\"{key}\" = [\"rougarou\", \"msg\", \"{}\"]\n",
                message.replace(' ', "\", \"")
            )
        })
        .collect();
    FALLBACK_CONFIG
        .replacen(table, &format!("{table}{keys}"), 1)
        .replacen(
            "[bindings]\n",
            "[bindings]\ntoggle_maximize = [\"Super+m\"]\n",
            1,
        )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    FocusLeft,
    FocusRight,
    FocusUp,
    FocusDown,
    SwapLeft,
    SwapRight,
    SwapUp,
    SwapDown,
    ConsumeOrExpelLeft,
    ConsumeOrExpelRight,
    TabGroupLeft,
    TabGroupRight,
    PreviousTab,
    NextTab,
    TabGroupDrag,
    CycleColumnWidth,
    CycleLayout,
    SwitchLayout(LayoutMode),
    DecreaseColumnWidth,
    IncreaseColumnWidth,
    DecreaseRowHeight,
    IncreaseRowHeight,
    DecreaseMasterCount,
    IncreaseMasterCount,
    ToggleFloating,
    MinimizeWindow,
    RestoreMinimized,
    CloseWindow,
    ToggleFullscreen,
    ToggleMaximize,
    ToggleOverview,
    ToggleScratchpad(usize),
    ToggleNumberedScratchpad(usize),
    AssignNumberedScratchpad(usize),
    ToggleScratchpadOverview,
    FocusMonitorLeft,
    FocusMonitorRight,
    FocusMonitorUp,
    FocusMonitorDown,
    MoveToMonitorLeft,
    MoveToMonitorRight,
    MoveToMonitorUp,
    MoveToMonitorDown,
    SwitchWorkspace(usize),
    MoveToWorkspace(usize),
    PreviousWorkspace,
    NextWorkspace,
    MoveToPreviousWorkspace,
    MoveToNextWorkspace,
    LaunchCommand(usize),
    Quit,
}

#[derive(serde::Serialize, Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LayoutMode {
    #[default]
    Scrolling,
    Dwindle,
    MasterStack,
    Monocle,
    /// Windows float freely, and snap to parts of the screen.
    Floating,
}

#[derive(serde::Serialize, Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ScratchpadEdge {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

/// The side of the overview the shelf with the scratchpads is on.
#[derive(serde::Serialize, Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ScratchpadOverviewPosition {
    #[default]
    Centered,
    Top,
    Bottom,
    Left,
    Right,
}

impl ScratchpadOverviewPosition {
    /// Centred is what a strip of its own could be; the shelf beside the
    /// workspaces then goes to the right.
    pub fn edge(self) -> ScratchpadEdge {
        match self {
            Self::Top => ScratchpadEdge::Top,
            Self::Bottom => ScratchpadEdge::Bottom,
            Self::Left => ScratchpadEdge::Left,
            Self::Right | Self::Centered => ScratchpadEdge::Right,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScratchpadConfig {
    pub name: String,
    pub command: Vec<String>,
    pub app_id: String,
    pub edge: ScratchpadEdge,
    pub size: [f64; 2],
    pub position: Option<[f64; 2]>,
    pub margin: i32,
    /// Starts hidden with the session, so the first time it is asked for it is there.
    pub autostart: bool,
    /// Slides away once another window is focused.
    pub hide_on_focus_loss: bool,
}

impl ScratchpadConfig {
    /// Applications spell their id in more than one way.
    pub fn is(&self, app_id: &str) -> bool {
        self.app_id.eq_ignore_ascii_case(app_id)
    }
}

impl LayoutMode {
    /// The name this layout is written as in the config, which is also the name
    /// the control socket reports and accepts.
    pub fn name(self) -> &'static str {
        match self {
            Self::Scrolling => "scrolling",
            Self::Dwindle => "dwindle",
            Self::MasterStack => "master_stack",
            Self::Monocle => "monocle",
            Self::Floating => "floating",
        }
    }
}

/// Every field defaults, so a `config.d/` drop-in that owns `[layout]` may name
/// only the keys it has a control for. Unlike the cosmetic sections these
/// defaults are not "off": a layout has to place windows somewhere, and
/// `enabled_layouts` may not be empty.
#[derive(serde::Serialize, Clone, Debug, PartialEq)]
pub struct LayoutConfig {
    pub enabled_layouts: Vec<LayoutMode>,
    /// The layout a workspace starts in. One of `enabled_layouts`.
    pub default: LayoutMode,
    pub tab_grouping: bool,
    pub scrolling: ScrollingConfig,
    pub master_stack: MasterStackConfig,
    pub dwindle: DwindleConfig,
    pub monocle: MonocleConfig,
}

impl Default for LayoutConfig {
    fn default() -> Self {
        Self {
            enabled_layouts: default_enabled_layouts(),
            default: LayoutMode::Scrolling,
            tab_grouping: false,
            scrolling: ScrollingConfig::default(),
            master_stack: MasterStackConfig::default(),
            dwindle: DwindleConfig::default(),
            monocle: MonocleConfig::default(),
        }
    }
}

#[derive(serde::Serialize, Clone, Debug, PartialEq)]
pub struct ScrollingConfig {
    /// Default fraction of the output width a column takes.
    pub column_width: f64,
    /// Widths `cycle_column_width` steps through.
    pub preset_column_widths: Vec<f64>,
    pub center_focused_column: bool,
    /// A workspace's only tiled window spans the whole output, whatever its
    /// column width. `appearance.smart_gaps` implies it.
    pub lone_window_full_width: bool,
}

impl Default for ScrollingConfig {
    fn default() -> Self {
        Self {
            column_width: 0.6,
            preset_column_widths: default_preset_column_widths(),
            center_focused_column: false,
            lone_window_full_width: false,
        }
    }
}

/// Which side of the output the master area takes.
#[derive(serde::Serialize, Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MasterPosition {
    #[default]
    Left,
    Right,
    Top,
    Bottom,
}

impl MasterPosition {
    /// Master and stack sit one above the other rather than side by side.
    pub fn transposed(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }

    /// The master area is at the far end of its axis.
    pub fn mirrored(self) -> bool {
        matches!(self, Self::Right | Self::Bottom)
    }
}

#[derive(serde::Serialize, Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct MasterStackConfig {
    /// The master area's share of the output, until a workspace is resized.
    pub master_ratio: f64,
    /// How many windows start in the master area.
    pub master_count: u8,
    pub position: MasterPosition,
}

impl Default for MasterStackConfig {
    fn default() -> Self {
        Self {
            master_ratio: 0.6,
            master_count: 1,
            position: MasterPosition::Left,
        }
    }
}

/// Which way each dwindle split cuts.
#[derive(serde::Serialize, Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DwindleSplit {
    /// Side by side, then one above the other, and so on.
    #[default]
    Alternate,
    /// Across the longer side of the space being split, so windows stay
    /// closest to square - side by side first on a wide output.
    Longest,
}

#[derive(serde::Serialize, Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct DwindleConfig {
    /// Each new split's share for the window it makes room for.
    pub split_ratio: f64,
    pub split: DwindleSplit,
}

impl Default for DwindleConfig {
    fn default() -> Self {
        Self {
            split_ratio: 0.5,
            split: DwindleSplit::Alternate,
        }
    }
}

#[derive(serde::Serialize, Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct MonocleConfig {
    /// Keep `appearance.gaps` around the window; false fills the output.
    pub gaps: bool,
}

impl Default for MonocleConfig {
    fn default() -> Self {
        Self { gaps: true }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppearanceConfig {
    pub gaps: i32,
    /// A workspace's only tiled window takes its whole area: no gaps around
    /// it and no focus ring.
    pub smart_gaps: bool,
    pub focus_ring_width: i32,
    pub focus_ring_color: [f32; 4],
    pub corner_radius: i32,
    /// Optional explicit window shadow toggle (`None` follows `shadow_radius > 0`).
    pub shadow: Option<bool>,
    pub shadow_radius: i32,
    /// Premultiplied, so the shader can blend it without a second multiply.
    pub shadow_color: [f32; 4],
    pub shadow_offset_x: i32,
    pub shadow_offset_y: i32,
    /// Workspace card shadows in the compositor overview.
    pub overview_shadows: bool,
    pub blur: bool,
    pub blur_radius: i32,
    /// Optional per-target blur overrides (`None` inherits `blur` / `blur_radius`).
    pub window_blur: Option<bool>,
    pub window_blur_radius: Option<i32>,
    pub shell_blur: Option<bool>,
    pub shell_blur_radius: Option<i32>,
    pub transparency: bool,
    pub opacity: f32,
    /// Bars Rougarou draws above windows that let it decorate them.
    pub titlebars: bool,
    pub titlebar_height: i32,
    /// An unfocused bar; the focused one takes `focus_ring_color`.
    pub titlebar_color: [f32; 4],
}

impl AppearanceConfig {
    pub const DEFAULT_SHADOW_RADIUS: i32 = 12;

    /// Effective blur radius for app windows.
    pub fn effective_window_blur_radius(&self) -> i32 {
        self.window_blur_radius.unwrap_or(self.blur_radius)
    }

    /// Effective blur radius for shell/layer surfaces.
    pub fn effective_shell_blur_radius(&self) -> i32 {
        self.shell_blur_radius.unwrap_or(self.blur_radius)
    }

    /// Whether app windows should receive compositor backdrop blur.
    pub fn window_blur_enabled(&self) -> bool {
        self.window_blur.unwrap_or(self.blur) && self.effective_window_blur_radius() > 0
    }

    /// Whether shell/layer surfaces should receive compositor backdrop blur.
    pub fn shell_blur_enabled(&self) -> bool {
        self.shell_blur.unwrap_or(self.blur) && self.effective_shell_blur_radius() > 0
    }

    /// Blur needs at least one target enabled with a non-zero radius to be worth compiling.
    pub fn blur_enabled(&self) -> bool {
        self.window_blur_enabled() || self.shell_blur_enabled()
    }

    /// Effective window shadow radius. When `shadow = true` and `shadow_radius = 0`,
    /// falls back to `DEFAULT_SHADOW_RADIUS` so enabling the toggle works immediately.
    pub fn effective_shadow_radius(&self) -> i32 {
        match self.shadow {
            Some(false) => 0,
            Some(true) => {
                if self.shadow_radius > 0 {
                    self.shadow_radius
                } else {
                    Self::DEFAULT_SHADOW_RADIUS
                }
            }
            None => self.shadow_radius,
        }
    }

    /// A shadow needs somewhere to fall and something to fall in.
    pub fn shadow_enabled(&self) -> bool {
        self.effective_shadow_radius() > 0 && self.shadow_color[3] > 0.0
    }

    /// Window opacity actually in effect; exactly 1.0 while transparency is off.
    pub fn window_opacity(&self) -> f32 {
        if self.transparency { self.opacity } else { 1.0 }
    }
}

/// Position and fade timing. `slowdown` is folded into `duration` at parse time
/// so only one value reaches the renderer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationConfig {
    pub enabled: bool,
    pub duration: Duration,
}

/// How the overview draws itself: how far the workspaces shrink, and what shows
/// through around them once they no longer cover the output.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverviewConfig {
    pub zoom: f64,
    pub backdrop_color: [f32; 4],
    pub scratchpad_position: ScratchpadOverviewPosition,
}

impl AnimationConfig {
    /// Animations need both the switch and a non-zero duration to be visible.
    pub fn active(&self) -> bool {
        self.enabled && !self.duration.is_zero()
    }
}

#[derive(serde::Serialize, Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct InputConfig {
    pub focus_follows_mouse: bool,
    pub middle_click_paste: bool,
    /// Highlighted text goes on the clipboard as well as the primary selection.
    pub copy_on_select: bool,
}

impl Default for InputConfig {
    fn default() -> Self {
        Self {
            focus_follows_mouse: false,
            // Primary selection is what every other desktop does; a session
            // that silently lost middle-click paste reads as broken, not as
            // minimal. It sits with `direct_scanout` on the short list of
            // defaults that are not decoration.
            middle_click_paste: true,
            copy_on_select: false,
        }
    }
}

/// Which clients may watch the clipboard.
///
/// Window titles and per-window capture are not configured here: they follow
/// where a client is installed. See `state::client_trust`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SecurityConfig {
    /// Empty by default, and it must stay that way. `ext-data-control-v1` sees
    /// every copy as it happens, password manager included, so a clipboard
    /// history tool is worth having and worth opting into.
    pub clipboard_clients: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawSecurity {
    clipboard_clients: Vec<String>,
    /// Replaced by install-location trust. Still accepted, and ignored with a
    /// warning, so an older config keeps loading instead of falling back.
    privileged_clients: Option<Vec<String>>,
}

#[derive(Debug)]
pub struct Config {
    pub layout: LayoutConfig,
    pub appearance: AppearanceConfig,
    pub animations: AnimationConfig,
    pub overview: OverviewConfig,
    pub input: InputConfig,
    pub theme: ThemeConfig,
    pub backend: BackendConfig,
    pub security: SecurityConfig,
    pub monitors: Vec<MonitorConfig>,
    pub autostart: Vec<Vec<String>>,
    pub scratchpads: Vec<ScratchpadConfig>,
    pub binding_commands: Vec<Vec<String>>,
    bindings: Vec<(Binding, Action)>,
}

#[derive(Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ThemeConfig {
    pub cursor_theme: Option<String>,
    pub cursor_size: Option<u16>,
    pub icon_theme: Option<String>,
    pub gtk_theme: Option<String>,
    pub qt_style: Option<String>,
    /// `QT_QPA_PLATFORMTHEME` for Qt apps, such as "qt5ct" or "qt6ct". Unset
    /// keeps "gtk3" whenever `icon_theme` or `font` is set, so Qt apps follow them.
    pub qt_platform_theme: Option<String>,
    pub font: Option<String>,
    /// A fontconfig family for titlebar and tab text. Unlike `font` it applies
    /// live; unset falls back to `font`'s family, then the bundled Noto Sans.
    pub titlebar_font: Option<String>,
}

#[derive(serde::Serialize, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct BackendConfig {
    pub direct_scanout: bool,
    pub drm_device: Option<PathBuf>,
    pub connector: Option<String>,
}

impl Default for BackendConfig {
    fn default() -> Self {
        Self {
            direct_scanout: true,
            drm_device: None,
            connector: None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MonitorConfig {
    pub connector: String,
    #[serde(default)]
    pub focus_at_startup: bool,
    #[serde(default)]
    pub resolution: Option<[u16; 2]>,
    #[serde(default)]
    pub refresh: Option<f64>,
    #[serde(default)]
    pub position: Option<[i32; 2]>,
    #[serde(default = "default_monitor_scale")]
    pub scale: f64,
    /// Parsed by serde rather than after the fact, which is what lets this be
    /// the deserialised type and not a second `Raw` one. The wording of an
    /// unknown transform is unchanged; toml adds the key path under it.
    #[serde(default, deserialize_with = "transform")]
    pub transform: Transform,
    #[serde(default)]
    pub vrr: VrrPolicy,
}

fn transform<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Transform, D::Error> {
    let value = String::deserialize(deserializer)?;
    parse_transform(&value).map_err(serde::de::Error::custom)
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum VrrPolicy {
    Never,
    #[default]
    Automatic,
    Always,
}

impl VrrPolicy {
    pub fn enabled(self, fullscreen: bool) -> bool {
        match self {
            Self::Never => false,
            Self::Automatic => fullscreen,
            Self::Always => true,
        }
    }
}

impl Config {
    pub fn startup_monitor(&self) -> Option<&str> {
        self.monitors
            .iter()
            .find(|monitor| monitor.focus_at_startup)
            .map(|monitor| monitor.connector.as_str())
    }

    pub fn action(&self, modifiers: &ModifiersState, keysym: Keysym) -> Option<Action> {
        self.triggered(modifiers, BindingTrigger::Key(keysym))
    }

    pub fn wheel_action(
        &self,
        modifiers: &ModifiersState,
        direction: ScrollDirection,
    ) -> Option<Action> {
        self.triggered(modifiers, BindingTrigger::Wheel(direction))
    }

    pub fn tab_group_drag(&self, modifiers: &ModifiersState, button: u32) -> bool {
        self.triggered(modifiers, BindingTrigger::Button(button)) == Some(Action::TabGroupDrag)
    }

    fn triggered(&self, modifiers: &ModifiersState, trigger: BindingTrigger) -> Option<Action> {
        self.bindings.iter().find_map(|(binding, action)| {
            (binding.trigger == trigger
                && binding.matches_modifiers(modifiers)
                && (self.layout.tab_grouping || !action.is_tab_grouping()))
            .then_some(*action)
        })
    }

    pub fn apply_runtime(&mut self, updated: Self) -> bool {
        let restart_required = self.backend != updated.backend
            || monitors_require_restart(&self.monitors, &updated.monitors)
            || self.autostart != updated.autostart
            || self.security != updated.security
            || theme_requires_restart(&self.theme, &updated.theme);
        self.layout = updated.layout;
        self.appearance = updated.appearance;
        self.animations = updated.animations;
        self.overview = updated.overview;
        self.input = updated.input;
        self.theme.cursor_theme = updated.theme.cursor_theme;
        self.theme.cursor_size = updated.theme.cursor_size;
        self.theme.icon_theme = updated.theme.icon_theme;
        self.theme.gtk_theme = updated.theme.gtk_theme;
        self.theme.titlebar_font = updated.theme.titlebar_font;
        apply_live_monitor_fields(&mut self.monitors, &updated.monitors);
        self.binding_commands = updated.binding_commands;
        self.scratchpads = updated.scratchpads;
        self.bindings = updated.bindings;
        restart_required
    }
}

impl Action {
    fn is_tab_grouping(self) -> bool {
        matches!(
            self,
            Self::TabGroupLeft
                | Self::TabGroupRight
                | Self::PreviousTab
                | Self::NextTab
                | Self::TabGroupDrag
        )
    }
}

fn theme_requires_restart(current: &ThemeConfig, updated: &ThemeConfig) -> bool {
    current.qt_style != updated.qt_style
        || current.qt_platform_theme != updated.qt_platform_theme
        || current.font != updated.font
}

fn monitors_require_restart(current: &[MonitorConfig], updated: &[MonitorConfig]) -> bool {
    let left_common = current
        .iter()
        .filter(|m| updated.iter().any(|u| u.connector == m.connector))
        .map(|m| m.connector.as_str());
    let right_common = updated
        .iter()
        .filter(|m| current.iter().any(|c| c.connector == m.connector))
        .map(|m| m.connector.as_str());
    if !left_common.eq(right_common) {
        return true;
    }

    current.iter().any(|old| {
        let new = updated.iter().find(|u| u.connector == old.connector);
        monitor_restart_fields(Some(old)) != monitor_restart_fields(new)
    }) || updated.iter().any(|new| {
        !current.iter().any(|c| c.connector == new.connector)
            && monitor_restart_fields(None) != monitor_restart_fields(Some(new))
    })
}

fn monitor_restart_fields(monitor: Option<&MonitorConfig>) -> (bool, VrrPolicy) {
    monitor.map_or((false, VrrPolicy::Automatic), |monitor| {
        (monitor.focus_at_startup, monitor.vrr)
    })
}

/// Copy only the monitor fields supported at runtime. Existing entries retain
/// restart-only state; a live-only entry can still be added for an active output.
fn apply_live_monitor_fields(current: &mut Vec<MonitorConfig>, updated: &[MonitorConfig]) {
    current.retain_mut(|monitor| {
        if let Some(updated) = updated
            .iter()
            .find(|candidate| candidate.connector == monitor.connector)
        {
            monitor.resolution = updated.resolution;
            monitor.refresh = updated.refresh;
            monitor.position = updated.position;
            monitor.scale = updated.scale;
            monitor.transform = updated.transform;
            true
        } else {
            monitor.resolution = None;
            monitor.refresh = None;
            monitor.position = None;
            monitor.scale = 1.0;
            monitor.transform = Transform::Normal;
            monitor_restart_fields(Some(monitor)) != monitor_restart_fields(None)
        }
    });
    for monitor in updated {
        if current
            .iter()
            .any(|candidate| candidate.connector == monitor.connector)
        {
            continue;
        }
        current.push(MonitorConfig {
            connector: monitor.connector.clone(),
            focus_at_startup: false,
            resolution: monitor.resolution,
            refresh: monitor.refresh,
            position: monitor.position,
            scale: monitor.scale,
            transform: monitor.transform,
            vrr: VrrPolicy::Automatic,
        });
    }
}

/// Merge `overlay` into `base`, key by key.
///
/// This is how `config.toml` lands on the compiled defaults: tables merge, so a
/// hand-written section only has to name what it changes. Everything else
/// replaces, arrays included: `enabled_layouts`, `preset_column_widths`, the
/// keybind lists and `[[monitors]]` are complete statements rather than
/// additions, and appending to them would produce configs nobody asked for.
///
/// `config.d/` drop-ins do not come through here - see [`replace_sections`].
fn merge(base: &mut toml::Value, overlay: toml::Value) {
    match (base, overlay) {
        (toml::Value::Table(base), toml::Value::Table(overlay)) => {
            for (key, value) in overlay {
                match base.get_mut(&key) {
                    Some(existing) => merge(existing, value),
                    None => {
                        base.insert(key, value);
                    }
                }
            }
        }
        (base, overlay) => *base = overlay,
    }
}

/// Overlay a `config.d/` drop-in onto `base`, replacing each section it names
/// whole rather than merging into it key by key.
///
/// A drop-in is generated by a settings UI, and a section it writes is a section
/// it owns. Mixing its `[appearance]` into the user's key by key leaves a
/// coupled rule like `focus_ring_width <= gaps` with two writers and no single
/// one able to keep it - which is exactly how a settings slider once refused
/// every later edit. One section, one owner. It also means deleting `config.d/`
/// hands every section back to `config.toml` precisely as its author left it.
fn replace_sections(base: &mut toml::Value, drop_in: toml::Value) {
    if let (toml::Value::Table(base), toml::Value::Table(drop_in)) = (base, drop_in) {
        for (section, value) in drop_in {
            base.insert(section, value);
        }
    }
}

/// Watches every file feeding the merged config and re-reads them as a set.
pub struct ConfigWatcher {
    path: PathBuf,
    /// Each layer's text in merge order. Compared verbatim so that saving a
    /// file without changing it does not churn the compositor.
    sources: Vec<String>,
    /// The merged document behind the live `Config`. Kept so the IPC layer can
    /// hand a settings tool the effective config without a second copy of the defaults.
    document: toml::Value,
}

impl ConfigWatcher {
    pub(super) fn new(path: PathBuf) -> Self {
        Self {
            path,
            sources: Vec::new(),
            document: toml::Value::Table(toml::Table::new()),
        }
    }

    /// The files that feed the merge, lowest precedence first: `config.toml`,
    /// then every `config.d/*.toml` in filename order.
    ///
    /// The drop-in directory is what lets a settings GUI own one generated file
    /// without ever writing the config a user hand-edits.
    fn layers(&self) -> Vec<PathBuf> {
        let mut layers = vec![self.path.clone()];
        let Some(directory) = self.path.parent().map(|parent| parent.join(OVERLAY_DIR)) else {
            return layers;
        };
        // A missing drop-in directory is the normal case, not an error.
        let Ok(entries) = fs::read_dir(directory) else {
            return layers;
        };
        let mut overlays = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "toml")
            })
            .collect::<Vec<_>>();
        overlays.sort();
        layers.extend(overlays);
        layers
    }

    /// Every layer's text, in merge order.
    ///
    /// Split from [`Self::merge_sources`] so [`Self::reload`] can cache what it
    /// read *before* anything parses it: a config that does not parse must be
    /// reported once, not on every poll for as long as it stays broken.
    fn read_sources(layers: &[PathBuf]) -> io::Result<Vec<String>> {
        layers
            .iter()
            .map(|layer| {
                fs::read_to_string(layer)
                    .map_err(|error| invalid_data(layer, format!("could not read config: {error}")))
            })
            .collect()
    }

    /// Merge every layer over the compiled fallback.
    ///
    /// Starting from `FALLBACK_CONFIG` rather than an empty document is what
    /// keeps the fallback bindings alive under a config that never mentions
    /// them, and it means the merged document is the effective config - which
    /// is what a settings tool is handed over IPC.
    fn merge_sources(layers: &[PathBuf], sources: &[String]) -> io::Result<toml::Value> {
        let mut document = fallback_document().clone();
        for (index, (layer, source)) in layers.iter().zip(sources).enumerate() {
            let overlay = toml::from_str(source)
                .map_err(|error: toml::de::Error| invalid_data(layer, error.to_string()))?;
            // `config.toml` is the base layer and merges key by key, so a partial
            // hand-written section still inherits the compiled defaults around it.
            // Everything after it is a `config.d/` drop-in, which owns whole
            // sections - see `replace_sections`.
            if index == 0 {
                merge(&mut document, overlay);
            } else {
                replace_sections(&mut document, overlay);
            }
        }
        Ok(document)
    }

    fn read(layers: &[PathBuf]) -> io::Result<(toml::Value, Vec<String>)> {
        let sources = Self::read_sources(layers)?;
        Ok((Self::merge_sources(layers, &sources)?, sources))
    }

    /// Watch the directories holding every layer, so an edit is picked up
    /// when it lands instead of on the next poll.
    ///
    /// Directories rather than files: editors and settings tools save by
    /// renaming a new file over the old one, which a watch on the old file
    /// would never see. Call again after each event - `config.d/` may only
    /// have been created since, and re-adding an existing watch is a no-op.
    pub fn watch(&self, inotify: impl rustix::fd::AsFd) {
        use rustix::fs::inotify::{WatchFlags, add_watch};
        let flags = WatchFlags::CLOSE_WRITE
            | WatchFlags::MOVED_TO
            | WatchFlags::MOVED_FROM
            | WatchFlags::CREATE
            | WatchFlags::DELETE;
        let Some(directory) = self.path.parent() else {
            return;
        };
        for (idx, directory) in [directory.to_path_buf(), directory.join(OVERLAY_DIR)]
            .into_iter()
            .enumerate()
        {
            // A missing config.d/ is the normal case; log other errors (e.g. ENOSPC).
            if let Err(error) = add_watch(&inotify, &directory, flags)
                && (idx == 0 || directory.exists())
            {
                tracing::warn!(?error, ?directory, "could not add inotify config watch");
            }
        }
    }

    /// The merged config as it was last parsed successfully.
    pub fn document(&self) -> &toml::Value {
        &self.document
    }

    pub fn reload(&mut self) -> io::Result<Option<Config>> {
        let layers = self.layers();
        // Compared by content, not by mtime. A layer can be rewritten with an
        // older or preserved timestamp - `cp -p`, `rsync --times`, a `git
        // checkout` - and a gate keyed on the newest mtime would call that no
        // change and never reload. Reading three small page-cached files on a
        // slow fallback poll is not worth a class of missed edits.
        let sources = Self::read_sources(&layers)?;
        if sources == self.sources {
            return Ok(None);
        }
        // Cached before the parse, so text that does not parse is reported once
        // rather than on every poll until the user fixes it.
        self.sources = sources;
        let document = Self::merge_sources(&layers, &self.sources)?;
        let config =
            parse_value(document.clone()).map_err(|error| blame(&layers, &self.sources, error))?;
        // Only now: `document()` is what Rougarou is running, and a rejected save
        // must leave the last config that parsed on show, not its own values
        // under a banner saying they were refused.
        self.document = document;
        Ok(Some(config))
    }

    /// Parse `config.toml` alone, ignoring `config.d/`.
    ///
    /// A drop-in is generated by a settings tool. A value it rejects would
    /// otherwise cost the session the whole config, `autostart` included, so
    /// the panel that would show the error - usually autostarted itself - is
    /// the one thing that cannot start. Keeping the hand-written layer breaks that circle.
    ///
    /// `sources` holds the text the failed [`Self::reload`] rejected, so the
    /// next edit to the drop-in - and only an edit - retries the full merge.
    fn base_only(&mut self) -> io::Result<Config> {
        let layers = [self.path.clone()];
        let (document, sources) = Self::read(&layers)?;
        let config =
            parse_value(document.clone()).map_err(|error| blame(&layers, &sources, error))?;
        self.document = document;
        Ok(config)
    }
}

/// Name the layer that broke validation in the error from it.
///
/// Validation runs on the merged document, which carries no record of which
/// layer supplied a given key. So merge the layers one at a time and name the
/// first one whose addition fails - a typo in config.toml is then never pinned
/// on a drop-in, and a settings tool can tell its own write apart from someone
/// else's broken hand edit. Only runs on failure, so the extra merges are free
/// in the normal case.
fn blame(layers: &[PathBuf], sources: &[String], error: String) -> io::Error {
    let Some((first, last)) = layers.first().zip(layers.last()) else {
        return io::Error::new(io::ErrorKind::InvalidData, error);
    };
    if layers.len() <= 1 {
        return invalid_data(first, error);
    }
    let mut document = fallback_document().clone();
    for (index, (layer, source)) in layers.iter().zip(sources).enumerate() {
        let Ok(overlay) = toml::from_str(source) else {
            return invalid_data(layer, error);
        };
        if index == 0 {
            merge(&mut document, overlay);
        } else {
            replace_sections(&mut document, overlay);
        }
        if parse_value(document.clone()).is_err() {
            return invalid_data(layer, error);
        }
    }
    invalid_data(last, error)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Binding {
    ctrl: bool,
    alt: bool,
    shift: bool,
    logo: bool,
    trigger: BindingTrigger,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BindingTrigger {
    Key(Keysym),
    Wheel(ScrollDirection),
    Button(u32),
}

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollDirection {
    Up,
    Down,
}

impl Binding {
    fn parse(value: &str) -> Result<Self, String> {
        let mut parts = value.split('+').peekable();
        let mut ctrl = false;
        let mut alt = false;
        let mut shift = false;
        let mut logo = false;
        let mut trigger = None;

        while let Some(part) = parts.next() {
            if part.is_empty() {
                return Err(format!("invalid empty component in binding `{value}`"));
            }

            if parts.peek().is_none() {
                trigger = Some(if part.eq_ignore_ascii_case("wheelscrollup") {
                    BindingTrigger::Wheel(ScrollDirection::Up)
                } else if part.eq_ignore_ascii_case("wheelscrolldown") {
                    BindingTrigger::Wheel(ScrollDirection::Down)
                } else if part.eq_ignore_ascii_case("mouseleft") {
                    BindingTrigger::Button(BTN_LEFT)
                } else if part.eq_ignore_ascii_case("mouseright") {
                    BindingTrigger::Button(BTN_RIGHT)
                } else if part.eq_ignore_ascii_case("mousemiddle") {
                    BindingTrigger::Button(BTN_MIDDLE)
                } else {
                    let keysym = xkb::keysym_from_name(part, xkb::KEYSYM_CASE_INSENSITIVE);
                    if keysym.raw() == keysyms::KEY_NoSymbol {
                        return Err(format!("unknown key `{part}` in binding `{value}`"));
                    }
                    BindingTrigger::Key(keysym)
                });
                break;
            }

            let modifier =
                if part.eq_ignore_ascii_case("ctrl") || part.eq_ignore_ascii_case("control") {
                    &mut ctrl
                } else if part.eq_ignore_ascii_case("alt") {
                    &mut alt
                } else if part.eq_ignore_ascii_case("shift") {
                    &mut shift
                } else if part.eq_ignore_ascii_case("super") || part.eq_ignore_ascii_case("logo") {
                    &mut logo
                } else {
                    return Err(format!("unknown modifier `{part}` in binding `{value}`"));
                };
            if std::mem::replace(modifier, true) {
                return Err(format!("duplicate modifier `{part}` in binding `{value}`"));
            }
        }

        Ok(Self {
            ctrl,
            alt,
            shift,
            logo,
            trigger: trigger.ok_or_else(|| format!("binding `{value}` has no trigger"))?,
        })
    }

    fn matches_modifiers(&self, modifiers: &ModifiersState) -> bool {
        self.ctrl == modifiers.ctrl
            && self.alt == modifiers.alt
            && self.shift == modifiers.shift
            && self.logo == modifiers.logo
            && !modifiers.iso_level3_shift
            && !modifiers.iso_level5_shift
    }
}

/// `[layout]` as written. The scrolling keys once sat directly in `[layout]`;
/// they still parse there, but `[layout.scrolling]` wins and a warning says so.
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawLayout {
    enabled_layouts: Vec<LayoutMode>,
    default: Option<LayoutMode>,
    tab_grouping: bool,
    scrolling: RawScrolling,
    master_stack: MasterStackConfig,
    dwindle: DwindleConfig,
    monocle: MonocleConfig,
    // The scrolling keys' old home.
    column_width: Option<f64>,
    preset_column_widths: Option<Vec<f64>>,
    center_focused_column: Option<bool>,
}

impl Default for RawLayout {
    fn default() -> Self {
        let defaults = LayoutConfig::default();
        Self {
            enabled_layouts: defaults.enabled_layouts,
            default: None,
            tab_grouping: defaults.tab_grouping,
            scrolling: RawScrolling::default(),
            master_stack: defaults.master_stack,
            dwindle: defaults.dwindle,
            monocle: defaults.monocle,
            column_width: None,
            preset_column_widths: None,
            center_focused_column: None,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawScrolling {
    column_width: Option<f64>,
    preset_column_widths: Option<Vec<f64>>,
    center_focused_column: Option<bool>,
    lone_window_full_width: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    #[serde(default)]
    layout: RawLayout,
    #[serde(default)]
    appearance: RawAppearance,
    #[serde(default)]
    input: InputConfig,
    #[serde(default)]
    theme: ThemeConfig,
    #[serde(default)]
    backend: BackendConfig,
    #[serde(default)]
    security: RawSecurity,
    #[serde(default)]
    monitors: Vec<MonitorConfig>,
    #[serde(default)]
    autostart: RawAutostart,
    #[serde(default)]
    animations: RawAnimations,
    #[serde(default)]
    overview: RawOverview,
    #[serde(default)]
    colors: RawColors,
    #[serde(default)]
    scratchpads: BTreeMap<String, RawScratchpad>,
    #[serde(default)]
    bindings: RawBindings,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawScratchpad {
    command: Vec<String>,
    app_id: String,
    edge: ScratchpadEdge,
    size: [f64; 2],
    position: Option<[f64; 2]>,
    margin: u16,
    autostart: bool,
    hide_on_focus_loss: bool,
}

impl Default for RawScratchpad {
    fn default() -> Self {
        Self {
            command: Vec::new(),
            app_id: String::new(),
            edge: ScratchpadEdge::Top,
            size: [75.0, 60.0],
            position: None,
            margin: 24,
            autostart: false,
            hide_on_focus_loss: false,
        }
    }
}

#[derive(serde::Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawAppearance {
    gaps: u16,
    smart_gaps: bool,
    focus_ring_width: u16,
    focus_ring_color: String,
    corner_radius: u16,
    shadow: Option<bool>,
    shadow_radius: u16,
    shadow_color: String,
    shadow_opacity: f64,
    shadow_offset_x: i16,
    shadow_offset_y: i16,
    overview_shadows: bool,
    blur: bool,
    blur_radius: u16,
    window_blur: Option<bool>,
    window_blur_radius: Option<u16>,
    shell_blur: Option<bool>,
    shell_blur_radius: Option<u16>,
    transparency: bool,
    opacity: f64,
    titlebars: bool,
    titlebar_height: u16,
    titlebar_color: String,
}

impl Default for RawAppearance {
    fn default() -> Self {
        Self {
            gaps: 0,
            smart_gaps: false,
            focus_ring_width: 0,
            focus_ring_color: "#0b3d91".into(),
            corner_radius: 0,
            shadow: None,
            shadow_radius: 0,
            shadow_color: "#000000".into(),
            shadow_opacity: 0.45,
            shadow_offset_x: 0,
            shadow_offset_y: 4,
            overview_shadows: true,
            blur: false,
            blur_radius: 0,
            window_blur: None,
            window_blur_radius: None,
            shell_blur: None,
            shell_blur_radius: None,
            transparency: false,
            opacity: 1.0,
            titlebars: false,
            titlebar_height: 24,
            titlebar_color: "#1f1f24".into(),
        }
    }
}

#[derive(serde::Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawAnimations {
    enabled: bool,
    duration_ms: u16,
    slowdown: f64,
}

impl Default for RawAnimations {
    fn default() -> Self {
        Self {
            enabled: false,
            duration_ms: 150,
            slowdown: 1.0,
        }
    }
}

#[derive(serde::Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawOverview {
    zoom: f64,
    backdrop_color: String,
    scratchpad_position: ScratchpadOverviewPosition,
}

impl Default for RawOverview {
    fn default() -> Self {
        Self {
            zoom: 0.5,
            backdrop_color: "#1c1c1c".into(),
            scratchpad_position: ScratchpadOverviewPosition::Centered,
        }
    }
}

/// Palette overrides, kept apart from `[appearance]` and `[overview]` so a
/// theming tool can own this one section in its own `config.d/` drop-in and
/// leave the hand-written look sections alone. Each key, when set, wins over
/// the matching `*_color` key it names.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawColors {
    /// `appearance.focus_ring_color`
    focus_ring: Option<String>,
    /// `appearance.titlebar_color`
    titlebar: Option<String>,
    /// `appearance.shadow_color`
    shadow: Option<String>,
    /// `overview.backdrop_color`
    backdrop: Option<String>,
}

/// Parse `[colors] override` when it is set, else the section's own key.
fn color_with_override(
    override_value: &Option<String>,
    override_field: &str,
    value: &str,
    field: &str,
) -> Result<[f32; 4], String> {
    match override_value {
        Some(value) => parse_color(value, override_field),
        None => parse_color(value, field),
    }
}

#[derive(Deserialize, serde::Serialize)]
#[serde(default)]
struct RawBindings {
    /// Action name to key list, validated against `DEFAULT_BINDINGS`.
    #[serde(flatten)]
    actions: BTreeMap<String, Vec<String>>,
    commands: BTreeMap<String, Vec<String>>,
    scratchpads: BTreeMap<String, String>,
    numbered_scratchpads: RawNumberedScratchpadBindings,
    workspace: RawWorkspaceBindings,
}

impl Default for RawBindings {
    fn default() -> Self {
        Self {
            actions: BTreeMap::new(),
            // The one command in the fallback, so a `config.d/` drop-in that
            // owns `[bindings]` cannot leave the session with no terminal.
            commands: BTreeMap::from([(
                "Super+Return".into(),
                vec!["kitty".into(), "--single-instance".into()],
            )]),
            scratchpads: BTreeMap::new(),
            numbered_scratchpads: RawNumberedScratchpadBindings::default(),
            workspace: RawWorkspaceBindings::default(),
        }
    }
}

/// Every directly bindable action: its config key and its fallback keys, space
/// separated. An action the config does not mention gets the keys listed here,
/// which for everything outside [`FALLBACK_CONFIG`]'s set is nothing at all -
/// unmentioned is unbound.
///
/// These have to stay in step with `FALLBACK_CONFIG`: that text is what a
/// `config.toml` merges over, and this column is what a `config.d/` drop-in
/// that owns `[bindings]` whole falls back to.
/// Every bindable action's config key and the keys it has when the config
/// does not mention it, for a settings UI to list. `workspace.*` covers the
/// unnumbered `[bindings.workspace]` actions; the numbered ones are lists of
/// nine and not single actions.
pub fn default_bindings() -> Vec<(&'static str, &'static [&'static str])> {
    DEFAULT_BINDINGS
        .iter()
        .map(|&(name, _, keys)| (name, keys))
        .chain([
            ("workspace.previous", [].as_slice()),
            ("workspace.next", [].as_slice()),
            ("workspace.move_previous", [].as_slice()),
            ("workspace.move_next", [].as_slice()),
        ])
        .collect()
}

#[rustfmt::skip]
const DEFAULT_BINDINGS: &[(&str, Action, &[&str])] = &[
    ("focus_left",                 Action::FocusLeft,                         &["Super+h", "Super+Left"]),
    ("focus_right",                Action::FocusRight,                        &["Super+l", "Super+Right"]),
    ("focus_up",                   Action::FocusUp,                           &["Super+k", "Super+Up"]),
    ("focus_down",                 Action::FocusDown,                         &["Super+j", "Super+Down"]),
    ("swap_left",                  Action::SwapLeft,                          &["Super+Shift+h", "Super+Shift+Left"]),
    ("swap_right",                 Action::SwapRight,                         &["Super+Shift+l", "Super+Shift+Right"]),
    ("swap_up",                    Action::SwapUp,                            &["Super+Shift+k", "Super+Shift+Up"]),
    ("swap_down",                  Action::SwapDown,                          &["Super+Shift+j", "Super+Shift+Down"]),
    ("consume_or_expel_left",      Action::ConsumeOrExpelLeft,                &[]),
    ("consume_or_expel_right",     Action::ConsumeOrExpelRight,               &[]),
    ("tab_group_left",             Action::TabGroupLeft,                      &[]),
    ("tab_group_right",            Action::TabGroupRight,                     &[]),
    ("previous_tab",               Action::PreviousTab,                       &[]),
    ("next_tab",                   Action::NextTab,                           &[]),
    ("tab_group_drag",             Action::TabGroupDrag,                      &[]),
    ("cycle_column_width",         Action::CycleColumnWidth,                  &[]),
    ("cycle_layout",               Action::CycleLayout,                       &[]),
    ("switch_layout_scrolling",    Action::SwitchLayout(LayoutMode::Scrolling), &[]),
    ("switch_layout_dwindle",      Action::SwitchLayout(LayoutMode::Dwindle), &[]),
    ("switch_layout_master_stack", Action::SwitchLayout(LayoutMode::MasterStack), &[]),
    ("switch_layout_monocle",      Action::SwitchLayout(LayoutMode::Monocle), &[]),
    ("switch_layout_floating",     Action::SwitchLayout(LayoutMode::Floating), &[]),
    ("decrease_column_width",      Action::DecreaseColumnWidth,               &[]),
    ("increase_column_width",      Action::IncreaseColumnWidth,               &[]),
    ("decrease_row_height",        Action::DecreaseRowHeight,                 &[]),
    ("increase_row_height",        Action::IncreaseRowHeight,                 &[]),
    ("decrease_master_count",      Action::DecreaseMasterCount,               &[]),
    ("increase_master_count",      Action::IncreaseMasterCount,               &[]),
    ("toggle_floating",            Action::ToggleFloating,                    &[]),
    ("minimize_window",            Action::MinimizeWindow,                    &[]),
    ("restore_minimized",          Action::RestoreMinimized,                  &[]),
    ("close_window",               Action::CloseWindow,                       &["Super+q", "Super+BackSpace"]),
    ("toggle_fullscreen",          Action::ToggleFullscreen,                  &[]),
    ("toggle_maximize",            Action::ToggleMaximize,                    &[]),
    ("toggle_overview",            Action::ToggleOverview,                    &[]),
    ("toggle_scratchpad_overview", Action::ToggleScratchpadOverview,          &[]),
    ("focus_monitor_left",         Action::FocusMonitorLeft,                  &[]),
    ("focus_monitor_right",        Action::FocusMonitorRight,                 &[]),
    ("focus_monitor_up",           Action::FocusMonitorUp,                    &[]),
    ("focus_monitor_down",         Action::FocusMonitorDown,                  &[]),
    ("move_to_monitor_left",       Action::MoveToMonitorLeft,                 &[]),
    ("move_to_monitor_right",      Action::MoveToMonitorRight,                &[]),
    ("move_to_monitor_up",         Action::MoveToMonitorUp,                   &[]),
    ("move_to_monitor_down",       Action::MoveToMonitorDown,                 &[]),
    ("quit",                       Action::Quit,                              &["Super+Shift+Escape"]),
];

#[derive(Deserialize, serde::Serialize)]
#[serde(default, deny_unknown_fields)]
struct RawWorkspaceBindings {
    switch: Vec<Vec<String>>,
    r#move: Vec<Vec<String>>,
    previous: Vec<String>,
    next: Vec<String>,
    move_previous: Vec<String>,
    move_next: Vec<String>,
}

impl Default for RawWorkspaceBindings {
    fn default() -> Self {
        Self {
            switch: (1..=9)
                .map(|number| vec![format!("Super+{number}")])
                .collect(),
            r#move: (1..=9)
                .map(|number| vec![format!("Super+Shift+{number}")])
                .collect(),
            previous: Vec::new(),
            next: Vec::new(),
            move_previous: Vec::new(),
            move_next: Vec::new(),
        }
    }
}

#[derive(Deserialize, serde::Serialize)]
#[serde(default, deny_unknown_fields)]
struct RawNumberedScratchpadBindings {
    toggle: Vec<Vec<String>>,
    assign: Vec<Vec<String>>,
}

impl Default for RawNumberedScratchpadBindings {
    fn default() -> Self {
        Self {
            toggle: vec![Vec::new(); NUMBERED_SCRATCHPAD_COUNT],
            assign: vec![Vec::new(); NUMBERED_SCRATCHPAD_COUNT],
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAutostart {
    #[serde(default)]
    commands: Vec<Vec<String>>,
}

fn default_preset_column_widths() -> Vec<f64> {
    vec![0.33333, 0.5, 0.66667]
}

fn default_enabled_layouts() -> Vec<LayoutMode> {
    vec![
        LayoutMode::Scrolling,
        LayoutMode::Dwindle,
        LayoutMode::MasterStack,
        LayoutMode::Monocle,
        LayoutMode::Floating,
    ]
}

fn default_monitor_scale() -> f64 {
    1.0
}

/// Load the config, plus the watcher that keeps it current and the reason the
/// user's config was not fully used, if it was not.
///
/// A broken config is not fatal. At runtime an invalid save already leaves the
/// last working settings active; at startup there are no working settings to
/// keep, so Rougarou drops layers instead. Exiting here would mean a display
/// manager returns the user to the greeter with the reason on a stderr nobody
/// will read - a whole session lost to a typo. Starting means they get a
/// desktop, the error reaches the log and any settings tool, and the watcher
/// picks up the fix as soon as it is saved.
///
/// Layers are dropped in the order that keeps the most of what a person wrote:
/// the full merge, then `config.toml` alone without a settings tool's generated
/// `config.d/`, then the compiled defaults.
pub fn load() -> io::Result<(Config, ConfigWatcher, Option<String>)> {
    let path = config_path()?;
    create_default(&path).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!(
                "{}: could not create default config: {error}",
                path.display()
            ),
        )
    })?;
    let mut watcher = ConfigWatcher::new(path);
    // A fresh watcher has no cached sources, so the change gate cannot
    // short-circuit here; this reads, and seeds them for the poll.
    let error = match watcher.reload() {
        Ok(config) => {
            return Ok((
                config.expect("a fresh watcher always reports the config as changed"),
                watcher,
                None,
            ));
        }
        Err(error) => error.to_string(),
    };
    match watcher.base_only() {
        Ok(config) => {
            tracing::error!(%error, "ignoring config.d/ and starting from config.toml");
            Ok((config, watcher, Some(error)))
        }
        Err(base_error) => {
            tracing::error!(%error, %base_error, "starting with the default configuration");
            // What Rougarou is running, so a settings tool has something to show beside the
            // error rather than an empty document.
            watcher.document = fallback_document().clone();
            Ok((defaults(), watcher, Some(error)))
        }
    }
}

fn fallback_document() -> &'static toml::Value {
    static FALLBACK: OnceLock<toml::Value> = OnceLock::new();
    FALLBACK.get_or_init(|| {
        toml::from_str(FALLBACK_CONFIG).expect("the compiled default config is valid TOML")
    })
}

/// The compiled defaults, as a `Config`. Also the base layer of every merge,
/// so `parse(FALLBACK_CONFIG)` is already covered by the tests.
pub(crate) fn defaults() -> Config {
    parse_value(fallback_document().clone()).expect("the compiled default config is valid")
}

fn config_path() -> io::Result<PathBuf> {
    crate::dirs::base(&["XDG_CONFIG_HOME"], ".config")
        .map(|path| path.join("rougarou/config.toml"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home directory"))
}

fn create_default(path: &Path) -> io::Result<()> {
    let directory = path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "config path has no parent directory",
        )
    })?;
    // Created even when the config already exists, so a settings GUI always has
    // somewhere to write and the drop-in mechanism is visible in a file manager.
    fs::create_dir_all(directory.join(OVERLAY_DIR))?;
    if path.exists() {
        return Ok(());
    }

    match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => file.write_all(first_run_config().as_bytes()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

/// Parse a single config document. Production goes through `ConfigWatcher`,
/// which merges several; this is the one-document form the tests are written
/// against.
#[cfg(test)]
fn parse(source: &str) -> Result<Config, String> {
    parse_value(toml::from_str(source).map_err(|error: toml::de::Error| error.to_string())?)
}

/// A finite number inside `range`.
///
/// The bounds are `{:?}`-formatted so a whole number still reads as `1.0`
/// rather than `1`, which is how every one of these messages is worded.
fn parse_layout(raw: RawLayout) -> Result<LayoutConfig, String> {
    if raw.enabled_layouts.is_empty() {
        return Err("layout.enabled_layouts must not be empty".into());
    }
    if raw
        .enabled_layouts
        .iter()
        .enumerate()
        .any(|(index, layout)| raw.enabled_layouts[..index].contains(layout))
    {
        return Err("layout.enabled_layouts must not contain duplicates".into());
    }
    // Unset means the first layout in the cycle, so trimming `enabled_layouts`
    // never needs a matching edit here.
    let default = raw.default.unwrap_or(raw.enabled_layouts[0]);
    if !raw.enabled_layouts.contains(&default) {
        return Err(format!(
            "layout.default must be one of layout.enabled_layouts, not {}",
            default.name()
        ));
    }

    // The scrolling keys moved to [layout.scrolling] on 2026-10-27. Reading
    // them from [layout] is only for configs written before that, and can go
    // once a release or two has shipped the warning.
    let legacy = RawScrolling {
        column_width: raw.column_width,
        preset_column_widths: raw.preset_column_widths,
        center_focused_column: raw.center_focused_column,
        lone_window_full_width: None,
    };
    if legacy.column_width.is_some()
        || legacy.preset_column_widths.is_some()
        || legacy.center_focused_column.is_some()
    {
        tracing::warn!(
            "column_width, preset_column_widths and center_focused_column belong in [layout.scrolling] now; reading them from [layout] for the moment"
        );
    }
    let defaults = ScrollingConfig::default();
    let current = raw.scrolling;
    let scrolling = ScrollingConfig {
        column_width: current
            .column_width
            .or(legacy.column_width)
            .unwrap_or(defaults.column_width),
        preset_column_widths: current
            .preset_column_widths
            .or(legacy.preset_column_widths)
            .unwrap_or(defaults.preset_column_widths),
        center_focused_column: current
            .center_focused_column
            .or(legacy.center_focused_column)
            .unwrap_or(defaults.center_focused_column),
        lone_window_full_width: current
            .lone_window_full_width
            .unwrap_or(defaults.lone_window_full_width),
    };
    finite_in(
        "layout.scrolling.column_width",
        scrolling.column_width,
        0.1..=1.0,
    )?;
    if scrolling.preset_column_widths.is_empty()
        || scrolling
            .preset_column_widths
            .iter()
            .any(|width| !width.is_finite() || !(0.1..=1.0).contains(width))
    {
        return Err(
            "layout.scrolling.preset_column_widths must contain values between 0.1 and 1.0".into(),
        );
    }

    // The same bounds a split can be dragged or keyed to.
    finite_in(
        "layout.master_stack.master_ratio",
        raw.master_stack.master_ratio,
        0.1..=0.9,
    )?;
    if !(1..=16).contains(&raw.master_stack.master_count) {
        return Err("layout.master_stack.master_count must be between 1 and 16".into());
    }
    finite_in(
        "layout.dwindle.split_ratio",
        raw.dwindle.split_ratio,
        0.1..=0.9,
    )?;

    Ok(LayoutConfig {
        enabled_layouts: raw.enabled_layouts,
        default,
        tab_grouping: raw.tab_grouping,
        scrolling,
        master_stack: raw.master_stack,
        dwindle: raw.dwindle,
        monocle: raw.monocle,
    })
}

fn finite_in(field: &str, value: f64, range: std::ops::RangeInclusive<f64>) -> Result<(), String> {
    if !value.is_finite() || !range.contains(&value) {
        return Err(format!(
            "{field} must be between {:?} and {:?}",
            range.start(),
            range.end()
        ));
    }
    Ok(())
}

/// An upper bound on a size or a duration.
fn at_most<T: PartialOrd + std::fmt::Display>(
    field: &str,
    value: T,
    maximum: T,
) -> Result<(), String> {
    if value > maximum {
        return Err(format!("{field} must be at most {maximum}"));
    }
    Ok(())
}

/// A command must name something to run.
fn executable(field: &str, command: &[String]) -> Result<(), String> {
    if command.is_empty() || command[0].trim().is_empty() {
        return Err(format!("{field} must contain an executable"));
    }
    Ok(())
}

fn parse_value(document: toml::Value) -> Result<Config, String> {
    let raw: RawConfig = document
        .try_into()
        .map_err(|error: toml::de::Error| error.to_string())?;
    let layout = parse_layout(raw.layout)?;
    at_most("appearance.gaps", raw.appearance.gaps, 256)?;
    if raw.appearance.focus_ring_width > raw.appearance.gaps {
        return Err(
            "appearance.focus_ring_width cannot exceed appearance.gaps, which defaults to 0 - set gaps as well"
                .into(),
        );
    }
    at_most("appearance.blur_radius", raw.appearance.blur_radius, 64)?;
    if let Some(radius) = raw.appearance.window_blur_radius {
        at_most("appearance.window_blur_radius", radius, 64)?;
    }
    if let Some(radius) = raw.appearance.shell_blur_radius {
        at_most("appearance.shell_blur_radius", radius, 64)?;
    }
    at_most("appearance.corner_radius", raw.appearance.corner_radius, 64)?;
    at_most("appearance.shadow_radius", raw.appearance.shadow_radius, 64)?;
    finite_in(
        "appearance.shadow_opacity",
        raw.appearance.shadow_opacity,
        0.0..=1.0,
    )?;
    for (name, offset) in [
        ("shadow_offset_x", raw.appearance.shadow_offset_x),
        ("shadow_offset_y", raw.appearance.shadow_offset_y),
    ] {
        if !(-64..=64).contains(&offset) {
            return Err(format!("appearance.{name} must be between -64 and 64"));
        }
    }
    finite_in("appearance.opacity", raw.appearance.opacity, 0.1..=1.0)?;
    if !(16..=48).contains(&raw.appearance.titlebar_height) {
        return Err("appearance.titlebar_height must be between 16 and 48".into());
    }
    let titlebar_color = color_with_override(
        &raw.colors.titlebar,
        "colors.titlebar",
        &raw.appearance.titlebar_color,
        "appearance.titlebar_color",
    )?;
    at_most("animations.duration_ms", raw.animations.duration_ms, 5000)?;
    finite_in("animations.slowdown", raw.animations.slowdown, 0.1..=100.0)?;
    for (name, value) in [
        ("cursor_theme", &raw.theme.cursor_theme),
        ("icon_theme", &raw.theme.icon_theme),
        ("gtk_theme", &raw.theme.gtk_theme),
        ("qt_style", &raw.theme.qt_style),
        ("qt_platform_theme", &raw.theme.qt_platform_theme),
        ("font", &raw.theme.font),
        ("titlebar_font", &raw.theme.titlebar_font),
    ] {
        if value.as_ref().is_some_and(|value| value.trim().is_empty()) {
            return Err(format!("theme.{name} cannot be empty"));
        }
    }
    if raw
        .theme
        .cursor_size
        .is_some_and(|size| !(1..=256).contains(&size))
    {
        return Err("theme.cursor_size must be between 1 and 256".into());
    }
    let focus_ring_color = color_with_override(
        &raw.colors.focus_ring,
        "colors.focus_ring",
        &raw.appearance.focus_ring_color,
        "appearance.focus_ring_color",
    )?;
    let shadow_color = premultiply(
        color_with_override(
            &raw.colors.shadow,
            "colors.shadow",
            &raw.appearance.shadow_color,
            "appearance.shadow_color",
        )?,
        raw.appearance.shadow_opacity as f32,
    );
    finite_in("overview.zoom", raw.overview.zoom, OVERVIEW_ZOOM_RANGE)?;
    let backdrop_color = color_with_override(
        &raw.colors.backdrop,
        "colors.backdrop",
        &raw.overview.backdrop_color,
        "overview.backdrop_color",
    )?;
    if let Some(path) = &raw.backend.drm_device
        && !path.is_absolute()
    {
        return Err("backend.drm_device must be an absolute path".into());
    }
    if raw
        .backend
        .connector
        .as_ref()
        .is_some_and(|connector| connector.trim().is_empty())
    {
        return Err("backend.connector cannot be empty".into());
    }
    if raw
        .security
        .clipboard_clients
        .iter()
        .any(|name| name.trim().is_empty())
    {
        return Err("security.clipboard_clients entries cannot be empty".into());
    }
    if raw.security.privileged_clients.is_some() {
        tracing::warn!(
            "security.privileged_clients is no longer used and can be removed; \
             system-installed programs are trusted automatically, and clipboard \
             access is granted with security.clipboard_clients"
        );
    }
    for (index, command) in raw.autostart.commands.iter().enumerate() {
        executable(&format!("autostart.commands[{index}]"), command)?;
    }
    if raw.backend.connector.is_some() && !raw.monitors.is_empty() {
        return Err("backend.connector cannot be used with [[monitors]]".into());
    }

    let mut monitors = Vec::new();
    for monitor in raw.monitors {
        if monitor.connector.trim().is_empty() {
            return Err("monitors.connector cannot be empty".into());
        }
        if monitors
            .iter()
            .any(|item: &MonitorConfig| item.connector == monitor.connector)
        {
            return Err(format!(
                "duplicate monitor connector `{}`",
                monitor.connector
            ));
        }
        if monitor.focus_at_startup
            && monitors
                .iter()
                .any(|item: &MonitorConfig| item.focus_at_startup)
        {
            return Err("only one monitor can set focus_at_startup = true".into());
        }
        if monitor
            .resolution
            .is_some_and(|[width, height]| width == 0 || height == 0)
        {
            return Err(format!(
                "monitor `{}` resolution must be non-zero",
                monitor.connector
            ));
        }
        if monitor
            .refresh
            .is_some_and(|refresh| !refresh.is_finite() || refresh <= 0.0)
        {
            return Err(format!(
                "monitor `{}` refresh must be positive",
                monitor.connector
            ));
        }
        if !monitor.scale.is_finite() || monitor.scale <= 0.0 {
            return Err(format!(
                "monitor `{}` scale must be positive",
                monitor.connector
            ));
        }
        monitors.push(monitor);
    }

    let mut scratchpads = Vec::new();
    for (name, scratchpad) in raw.scratchpads {
        if name.trim().is_empty() {
            return Err("scratchpad names cannot be empty".into());
        }
        if name.starts_with(NUMBERED_SCRATCHPAD_PREFIX) {
            return Err(format!("scratchpad name `{name}` is reserved"));
        }
        executable(&format!("scratchpads.{name}.command"), &scratchpad.command)?;
        if scratchpad.app_id.trim().is_empty() {
            return Err(format!("scratchpads.{name}.app_id cannot be empty"));
        }
        if scratchpads
            .iter()
            .any(|item: &ScratchpadConfig| item.is(&scratchpad.app_id))
        {
            return Err(format!(
                "scratchpad app_id `{}` is configured more than once",
                scratchpad.app_id
            ));
        }
        if scratchpad
            .size
            .iter()
            .any(|value| !value.is_finite() || !(1.0..=100.0).contains(value))
        {
            return Err(format!(
                "scratchpads.{name}.size values must be between 1 and 100"
            ));
        }
        if let Some(position) = scratchpad.position
            && (position
                .iter()
                .any(|value| !value.is_finite() || !(0.0..=100.0).contains(value))
                || position[0] + scratchpad.size[0] > 100.0
                || position[1] + scratchpad.size[1] > 100.0)
        {
            return Err(format!(
                "scratchpads.{name}.position and size must fit within 100 percent"
            ));
        }
        at_most(
            &format!("scratchpads.{name}.margin"),
            scratchpad.margin,
            256,
        )?;
        scratchpads.push(ScratchpadConfig {
            name,
            command: scratchpad.command,
            app_id: scratchpad.app_id,
            edge: scratchpad.edge,
            size: scratchpad.size,
            position: scratchpad.position,
            margin: scratchpad.margin.into(),
            autostart: scratchpad.autostart,
            hide_on_focus_loss: scratchpad.hide_on_focus_loss,
        });
    }

    let mut bindings = Vec::new();
    let workspace = raw.bindings.workspace;
    let numbered_scratchpads = raw.bindings.numbered_scratchpads;
    let command_bindings = raw.bindings.commands;
    let scratchpad_bindings = raw.bindings.scratchpads;
    if workspace.switch.len() != 9 || workspace.r#move.len() != 9 {
        return Err("bindings.workspace switch and move must each contain exactly 9 lists".into());
    }
    if numbered_scratchpads.toggle.len() != 9 || numbered_scratchpads.assign.len() != 9 {
        return Err(
            "bindings.numbered_scratchpads toggle and assign must each contain exactly 9 lists"
                .into(),
        );
    }
    if let Some(unknown) = raw
        .bindings
        .actions
        .keys()
        .find(|name| !DEFAULT_BINDINGS.iter().any(|(known, _, _)| known == name))
    {
        return Err(format!("unknown binding action `{unknown}`"));
    }
    for (name, action, defaults) in DEFAULT_BINDINGS {
        match raw.bindings.actions.get(*name) {
            Some(values) => {
                for value in values {
                    add_binding(&mut bindings, value, *action)?;
                }
            }
            None => {
                for value in *defaults {
                    add_binding(&mut bindings, value, *action)?;
                }
            }
        }
    }

    let mut bind_list = |values: &[String], action: Action| -> Result<(), String> {
        for value in values {
            add_binding(&mut bindings, value, action)?;
        }
        Ok(())
    };
    bind_list(&workspace.previous, Action::PreviousWorkspace)?;
    bind_list(&workspace.next, Action::NextWorkspace)?;
    bind_list(&workspace.move_previous, Action::MoveToPreviousWorkspace)?;
    bind_list(&workspace.move_next, Action::MoveToNextWorkspace)?;
    for (index, values) in workspace.switch.iter().enumerate() {
        bind_list(values, Action::SwitchWorkspace(index))?;
    }
    for (index, values) in workspace.r#move.iter().enumerate() {
        bind_list(values, Action::MoveToWorkspace(index))?;
    }
    for (index, values) in numbered_scratchpads.toggle.iter().enumerate() {
        bind_list(values, Action::ToggleNumberedScratchpad(index))?;
    }
    for (index, values) in numbered_scratchpads.assign.iter().enumerate() {
        bind_list(values, Action::AssignNumberedScratchpad(index))?;
    }
    let mut binding_commands = Vec::new();
    for (value, command) in command_bindings {
        executable(&format!("bindings.commands.{value}"), &command)?;
        let action = Action::LaunchCommand(binding_commands.len());
        add_binding(&mut bindings, &value, action)?;
        binding_commands.push(command);
    }
    for (value, name) in scratchpad_bindings {
        let Some(index) = scratchpads
            .iter()
            .position(|scratchpad| scratchpad.name == name)
        else {
            return Err(format!(
                "bindings.scratchpads.{value} names unknown scratchpad `{name}`"
            ));
        };
        add_binding(&mut bindings, &value, Action::ToggleScratchpad(index))?;
    }

    Ok(Config {
        layout,
        appearance: AppearanceConfig {
            gaps: raw.appearance.gaps.into(),
            smart_gaps: raw.appearance.smart_gaps,
            focus_ring_width: raw.appearance.focus_ring_width.into(),
            focus_ring_color,
            corner_radius: raw.appearance.corner_radius.into(),
            shadow: raw.appearance.shadow,
            shadow_radius: raw.appearance.shadow_radius.into(),
            shadow_color,
            shadow_offset_x: raw.appearance.shadow_offset_x.into(),
            shadow_offset_y: raw.appearance.shadow_offset_y.into(),
            overview_shadows: raw.appearance.overview_shadows,
            blur: raw.appearance.blur,
            blur_radius: raw.appearance.blur_radius.into(),
            window_blur: raw.appearance.window_blur,
            window_blur_radius: raw.appearance.window_blur_radius.map(Into::into),
            shell_blur: raw.appearance.shell_blur,
            shell_blur_radius: raw.appearance.shell_blur_radius.map(Into::into),
            transparency: raw.appearance.transparency,
            opacity: raw.appearance.opacity as f32,
            titlebars: raw.appearance.titlebars,
            titlebar_height: raw.appearance.titlebar_height.into(),
            titlebar_color,
        },
        animations: AnimationConfig {
            enabled: raw.animations.enabled,
            duration: Duration::from_secs_f64(
                f64::from(raw.animations.duration_ms) / 1000.0 * raw.animations.slowdown,
            ),
        },
        overview: OverviewConfig {
            zoom: raw.overview.zoom,
            backdrop_color,
            scratchpad_position: raw.overview.scratchpad_position,
        },
        input: raw.input,
        theme: raw.theme,
        backend: raw.backend,
        security: SecurityConfig {
            clipboard_clients: raw.security.clipboard_clients,
        },
        monitors,
        autostart: raw.autostart.commands,
        scratchpads,
        binding_commands,
        bindings,
    })
}

fn add_binding(
    bindings: &mut Vec<(Binding, Action)>,
    value: &str,
    action: Action,
) -> Result<(), String> {
    let binding = Binding::parse(value)?;
    match (binding.trigger, action) {
        (BindingTrigger::Button(_), Action::TabGroupDrag) => {}
        (BindingTrigger::Button(_), _) => {
            return Err(format!(
                "binding `{value}` uses a mouse button for a non-drag action"
            ));
        }
        (_, Action::TabGroupDrag) => {
            return Err(format!(
                "binding `{value}` for tab_group_drag must use a mouse button"
            ));
        }
        _ => {}
    }
    if let Some((_, existing_action)) = bindings.iter().find(|(item, _)| *item == binding) {
        if *existing_action != action {
            return Err(format!(
                "binding `{value}` is assigned to more than one action"
            ));
        }
    } else {
        bindings.push((binding, action));
    }
    Ok(())
}

/// Below this the previews stop being readable; above it the strip stops
/// showing more than one workspace, which is the whole point of the overview.
const OVERVIEW_ZOOM_RANGE: std::ops::RangeInclusive<f64> = 0.2..=0.75;

fn parse_color(value: &str, field: &str) -> Result<[f32; 4], String> {
    let complain = || format!("{field} must use #RRGGBB");
    let hex = value
        .strip_prefix('#')
        .filter(|hex| hex.len() == 6)
        .ok_or_else(complain)?;
    let color = u32::from_str_radix(hex, 16).map_err(|_| complain())?;
    Ok([
        ((color >> 16) & 0xff) as f32 / 255.0,
        ((color >> 8) & 0xff) as f32 / 255.0,
        (color & 0xff) as f32 / 255.0,
        1.0,
    ])
}

/// Fold an alpha into an opaque colour. Render blending expects premultiplied
/// components, so a half-transparent red is `[0.5, 0.0, 0.0, 0.5]`.
fn premultiply(color: [f32; 4], alpha: f32) -> [f32; 4] {
    [color[0] * alpha, color[1] * alpha, color[2] * alpha, alpha]
}

fn parse_transform(value: &str) -> Result<Transform, String> {
    if value.eq_ignore_ascii_case("normal") {
        Ok(Transform::Normal)
    } else if value == "90" {
        Ok(Transform::_90)
    } else if value == "180" {
        Ok(Transform::_180)
    } else if value == "270" {
        Ok(Transform::_270)
    } else if value.eq_ignore_ascii_case("flipped") {
        Ok(Transform::Flipped)
    } else if value.eq_ignore_ascii_case("flipped-90") {
        Ok(Transform::Flipped90)
    } else if value.eq_ignore_ascii_case("flipped-180") {
        Ok(Transform::Flipped180)
    } else if value.eq_ignore_ascii_case("flipped-270") {
        Ok(Transform::Flipped270)
    } else {
        Err(format!("unknown monitor transform `{value}`"))
    }
}

fn invalid_data(path: &Path, message: impl std::fmt::Display) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("{}: {message}", path.display()),
    )
}

/// The shipped clipboard allowlist, verbatim, for the tests that swap it out.
#[cfg(test)]
const CLIPBOARD: &str = "clipboard_clients = []\n";

/// The annotated reference at the repo root. It names every option, so the
/// tests use it as the document to mutate one value in - and compiling it here
/// means a typo in the reference fails the test run.
#[cfg(test)]
const EXAMPLE_CONFIG: &str = include_str!("../EXAMPLE.toml");

/// Appended to `EXAMPLE_CONFIG` by the tests that need configured monitors.
#[cfg(test)]
const MONITORS: &str = r#"
[[monitors]]
connector = "DP-2"
# focus_at_startup = true
resolution = [2560, 1440]
refresh = 120.0
position = [0, 0]
scale = 1.0
transform = "normal"
vrr = "automatic"

[[monitors]]
connector = "DP-1"
resolution = [2560, 1440]
refresh = 199.999
position = [2560, 0]
scale = 1.0
transform = "normal"
vrr = "automatic"
"#;

#[cfg(test)]
mod tests;
