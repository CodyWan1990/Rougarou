pub mod editor;
pub mod shortcuts;

use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};

use serde::Deserialize;
use xkbcommon::xkb::{self, Keysym, keysyms};

/// Output rotation/reflection, decoupled from Smithay so config & shell don't depend on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Transform {
    #[default]
    Normal,
    _90,
    _180,
    _270,
    Flipped,
    Flipped90,
    Flipped180,
    Flipped270,
}

/// Active modifier keys relevant to bindings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModifiersState {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub logo: bool,
    pub iso_level3_shift: bool,
    pub iso_level5_shift: bool,
}

/// Drop-in directory beside `config.toml`. Every `*.toml` in it applies over the
/// user's config in filename order, which is how a settings GUI changes values
/// without ever writing - or reformatting - a hand-edited file.
///
/// A drop-in takes over each section it names *whole* (see [`replace_sections`]),
/// so deleting this directory returns every section to `config.toml` exactly as
/// its author left it.
const OVERLAY_DIR: &str = "config.d";
pub const NUMBERED_SCRATCHPAD_COUNT: usize = 9;
pub const NUMBERED_SCRATCHPAD_PREFIX: &str = "__rougarou_numbered_";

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
# on here - rounded corners, blur, shadows, animations, the overview,
# scratchpads, and the rest of the keybindings.
#
# Windows do get narrow gaps and a thin border, so the focused one stands out.
# The other exceptions are the two sections at the bottom. Primary selection and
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
touchpad_gestures = true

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

/// What the first lines of the fallback say, and what they say on a first run.
const FIRST_RUN_INTRO: (&str, &str) = (
    r#"# Rougarou's built-in fallback: enough to move around, open a terminal and log
# out again. Almost everything Rougarou can do beyond this is off until you turn it
# on here - rounded corners, blur, shadows, animations, the overview,
# scratchpads, and the rest of the keybindings.
#
# Windows do get narrow gaps and a thin border, so the focused one stands out.
# The other exceptions are the two sections at the bottom. Primary selection and
# fullscreen scanout are not decoration: a session missing them reads as
# broken rather than as minimal.
#
"#,
    r#"# Rougarou's settings for windows, keys and monitors, as a new installation
# starts out. Change them here or in the Settings window, which keeps what you
# change there in config.d/shell.toml.
#
"#,
);

/// How windows look on a new installation. Like the keys, only a first run writes it, so nobody's windows change.
const FIRST_RUN_LOOK: &str = r#"
# How windows look and move. Settings changes these too.
[appearance]
gaps = 15
smart_gaps = true
focus_ring_width = 4
corner_radius = 5
shadow = true
shadow_radius = 20
shadow_opacity = 0.8
shadow_offset_x = 4
shadow_offset_y = 4
blur = true
blur_radius = 43
transparency = true

[animations]
enabled = true
slowdown = 1.17647

[layout.scrolling]
column_width = 0.5
lone_window_full_width = true
preset_column_widths = [0.33333, 0.5, 0.66667, 1.0]

[layout.master_stack]
master_ratio = 0.5
"#;

/// The `config.toml` a first run writes: the fallback, `FIRST_RUN_KEYS`, one of the compositor's own and `FIRST_RUN_LOOK`.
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
        // It comes with a look, so the text must not say that there is none.
        .replacen(FIRST_RUN_INTRO.0, FIRST_RUN_INTRO.1, 1)
        + FIRST_RUN_LOOK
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
    Restart,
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

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct ScratchpadConfig {
    #[serde(skip)]
    pub name: String,
    pub command: Vec<String>,
    pub app_id: String,
    pub edge: ScratchpadEdge,
    /// Centers the scratchpad in the work area instead of anchoring it to its edge.
    pub center: bool,
    pub size: [f64; 2],
    pub position: Option<[f64; 2]>,
    pub margin: i32,
    /// Starts hidden with the session, so the first time it is asked for it is there.
    pub autostart: bool,
    /// Slides away once another window is focused.
    pub hide_on_focus_loss: bool,
}

impl Default for ScratchpadConfig {
    fn default() -> Self {
        Self {
            name: String::new(),
            command: Vec::new(),
            app_id: String::new(),
            edge: ScratchpadEdge::Top,
            center: false,
            size: [75.0, 60.0],
            position: None,
            margin: 24,
            autostart: false,
            hide_on_focus_loss: false,
        }
    }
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
#[derive(serde::Serialize, Clone, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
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

#[derive(serde::Serialize, Clone, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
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

macro_rules! color_de {
    ($fn_name:ident, $field:literal) => {
        fn $fn_name<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[f32; 4], D::Error> {
            let value = String::deserialize(d)?;
            parse_color(&value, $field).map_err(serde::de::Error::custom)
        }
    };
}

color_de!(de_focus_ring_color, "appearance.focus_ring_color");
color_de!(
    de_unfocused_border_color,
    "appearance.unfocused_border_color"
);
color_de!(de_shadow_color, "appearance.shadow_color");
color_de!(de_titlebar_color, "appearance.titlebar_color");
color_de!(de_backdrop_color, "overview.backdrop_color");

fn ser_color<S: serde::Serializer>(color: &[f32; 4], s: S) -> Result<S::Ok, S::Error> {
    let hex = format!(
        "#{:02x}{:02x}{:02x}",
        (color[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[2].clamp(0.0, 1.0) * 255.0).round() as u8,
    );
    s.serialize_str(&hex)
}

fn ser_shadow_color<S: serde::Serializer>(color: &[f32; 4], s: S) -> Result<S::Ok, S::Error> {
    let a = color[3];
    let rgb = if a > 0.0 {
        [color[0] / a, color[1] / a, color[2] / a, 1.0]
    } else {
        [0.0, 0.0, 0.0, 1.0]
    };
    ser_color(&rgb, s)
}

#[derive(serde::Serialize, Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct AppearanceConfig {
    pub gaps: i32,
    /// A workspace's only tiled window takes its whole area: no gaps around
    /// it and no focus ring.
    pub smart_gaps: bool,
    pub focus_ring_width: i32,
    #[serde(deserialize_with = "de_focus_ring_color", serialize_with = "ser_color")]
    pub focus_ring_color: [f32; 4],
    /// A border around the other windows, as wide as the focus ring.
    pub unfocused_borders: bool,
    #[serde(
        deserialize_with = "de_unfocused_border_color",
        serialize_with = "ser_color"
    )]
    pub unfocused_border_color: [f32; 4],
    pub corner_radius: i32,
    /// Optional explicit window shadow toggle (`None` follows `shadow_radius > 0`).
    pub shadow: Option<bool>,
    pub shadow_radius: i32,
    /// Premultiplied, so the shader can blend it without a second multiply.
    #[serde(
        deserialize_with = "de_shadow_color",
        serialize_with = "ser_shadow_color"
    )]
    pub shadow_color: [f32; 4],
    pub shadow_opacity: f64,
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
    #[serde(deserialize_with = "de_titlebar_color", serialize_with = "ser_color")]
    pub titlebar_color: [f32; 4],
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            // Room for the rings of two neighbors side by side.
            gaps: 2 * Self::DEFAULT_FOCUS_RING_WIDTH,
            smart_gaps: false,
            focus_ring_width: Self::DEFAULT_FOCUS_RING_WIDTH,
            focus_ring_color: [11.0 / 255.0, 61.0 / 255.0, 145.0 / 255.0, 1.0],
            unfocused_borders: true,
            unfocused_border_color: [1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0, 1.0],
            corner_radius: 0,
            shadow: None,
            shadow_radius: 0,
            shadow_color: [0.0, 0.0, 0.0, 1.0],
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
            titlebar_height: 28,
            titlebar_color: [31.0 / 255.0, 31.0 / 255.0, 36.0 / 255.0, 1.0],
        }
    }
}

impl AppearanceConfig {
    pub const DEFAULT_SHADOW_RADIUS: i32 = 12;
    pub const DEFAULT_FOCUS_RING_WIDTH: i32 = 2;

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
#[derive(serde::Serialize, Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct AnimationConfig {
    pub enabled: bool,
    pub duration_ms: u16,
    pub slowdown: f64,
    #[serde(skip)]
    pub duration: Duration,
    /// Slides workspaces when they switch. Unset follows `enabled`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspaces: Option<bool>,
    pub workspace_direction: SlideDirection,
    pub workspace_duration_ms: u16,
}

#[derive(serde::Serialize, Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SlideDirection {
    #[default]
    Horizontal,
    Vertical,
}

impl Default for AnimationConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            duration_ms: 150,
            slowdown: 1.0,
            duration: Duration::from_millis(150),
            workspaces: None,
            workspace_direction: SlideDirection::Horizontal,
            workspace_duration_ms: 250,
        }
    }
}

/// How the overview draws itself: how far the workspaces shrink, and what shows
/// through around them once they no longer cover the output.
#[derive(serde::Serialize, Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct OverviewConfig {
    pub zoom: f64,
    #[serde(deserialize_with = "de_backdrop_color", serialize_with = "ser_color")]
    pub backdrop_color: [f32; 4],
    pub scratchpad_position: ScratchpadOverviewPosition,
}

impl Default for OverviewConfig {
    fn default() -> Self {
        Self {
            zoom: 0.5,
            backdrop_color: [28.0 / 255.0, 28.0 / 255.0, 28.0 / 255.0, 1.0],
            scratchpad_position: ScratchpadOverviewPosition::Centered,
        }
    }
}

impl AnimationConfig {
    /// Animations need both the switch and a non-zero duration to be visible.
    pub fn active(&self) -> bool {
        self.enabled && !self.duration.is_zero()
    }

    /// How long a workspace switch slides, or `None` when it does not.
    pub fn workspace_slide(&self) -> Option<Duration> {
        (self.workspaces.unwrap_or(self.enabled) && self.workspace_duration_ms > 0)
            .then(|| Duration::from_millis(self.workspace_duration_ms.into()))
    }
}

#[derive(serde::Serialize, Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct InputConfig {
    pub focus_follows_mouse: bool,
    /// Super + right-click drags the nearest edges of a window to resize it.
    pub super_right_click_resize: bool,
    pub middle_click_paste: bool,
    /// Highlighted text goes on the clipboard as well as the primary selection.
    pub copy_on_select: bool,
    /// Swipes with three or four fingers move around the desktop instead of
    /// going to the app under the pointer.
    pub touchpad_gestures: bool,
    /// The monitor a touchscreen belongs to. Unset picks the built-in panel.
    pub touch_monitor: Option<String>,
    /// The monitor a drawing tablet covers. Unset follows the focused one.
    pub tablet_monitor: Option<String>,
}

impl Default for InputConfig {
    fn default() -> Self {
        Self {
            focus_follows_mouse: false,
            super_right_click_resize: false,
            // Primary selection is what every other desktop does; a session
            // that silently lost middle-click paste reads as broken, not as
            // minimal. It sits with `direct_scanout` on the short list of
            // defaults that are not decoration.
            middle_click_paste: true,
            copy_on_select: false,
            touchpad_gestures: true,
            touch_monitor: None,
            tablet_monitor: None,
        }
    }
}

/// Which clients may watch the clipboard.
///
/// Window titles and per-window capture are not configured here: they follow
/// where a client is installed. See `state::client_trust`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct SecurityConfig {
    /// Empty by default, and it must stay that way. `ext-data-control-v1` sees
    /// every copy as it happens, password manager included, so a clipboard
    /// history tool is worth having and worth opting into.
    pub clipboard_clients: Vec<String>,
}

/// What happens at the start and the end of a session.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct SessionConfig {
    /// Starts the apps that were open at the last logout, each where it was.
    pub restore_apps: bool,
}

/// Where the windows of one app open, written as words: `"3 floating"`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowRule {
    /// Counted from zero.
    pub workspace: Option<usize>,
    pub monitor: Option<String>,
    pub floating: Option<bool>,
    pub fullscreen: bool,
    pub maximized: bool,
}

impl WindowRule {
    fn parse(text: &str) -> Result<Self, String> {
        let mut rule = Self::default();
        for word in text.split_whitespace() {
            match word {
                "floating" => rule.floating = Some(true),
                "tiled" => rule.floating = Some(false),
                "fullscreen" => rule.fullscreen = true,
                "maximized" => rule.maximized = true,
                // Every connector has a dash in it, such as DP-1.
                _ if word.contains('-') => rule.monitor = Some(word.into()),
                _ => match word.parse() {
                    Ok(number @ 1..=9) => rule.workspace = Some(number - 1),
                    _ => {
                        return Err(format!(
                            "`{word}` is not a workspace from 1 to 9, a monitor, floating, tiled, fullscreen or maximized"
                        ));
                    }
                },
            }
        }
        Ok(rule)
    }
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
    pub session: SessionConfig,
    /// By app id.
    pub window_rules: Vec<(String, WindowRule)>,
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
    /// Shows what the monitor on this connector shows, instead of being one of its own.
    #[serde(default)]
    pub mirror: Option<String>,
    /// An ICC profile.
    #[serde(default)]
    pub color_profile: Option<PathBuf>,
}

impl MonitorConfig {
    /// The connector to copy. A monitor cannot copy itself, and an empty name means none.
    pub fn copies(&self) -> Option<&str> {
        self.mirror
            .as_deref()
            .filter(|name| !name.is_empty() && *name != self.connector)
    }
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
    /// The rule for an app. A `*` at the end of its name stands for anything.
    pub fn window_rule(&self, app_id: &str) -> Option<&WindowRule> {
        let app_id = app_id.to_lowercase();
        self.window_rules
            .iter()
            .find(|(name, _)| match name.strip_suffix('*') {
                Some(start) => app_id.starts_with(start),
                None => app_id == *name,
            })
            .map(|(_, rule)| rule)
    }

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
        self.session = updated.session;
        self.window_rules = updated.window_rules;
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
            monitor.mirror.clone_from(&updated.mirror);
            monitor.color_profile.clone_from(&updated.color_profile);
            true
        } else {
            monitor.resolution = None;
            monitor.refresh = None;
            monitor.position = None;
            monitor.scale = 1.0;
            monitor.transform = Transform::Normal;
            monitor.mirror = None;
            monitor.color_profile = None;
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
            mirror: monitor.mirror.clone(),
            color_profile: monitor.color_profile.clone(),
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
pub fn merge(base: &mut toml::Value, overlay: toml::Value) {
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

/// `config.toml` is the base layer and merges key by key, so a partial
/// hand-written section still inherits the compiled defaults around it.
/// Everything after it is a `config.d/` drop-in, which owns whole sections -
/// see `replace_sections`.
fn apply_layer(document: &mut toml::Value, index: usize, overlay: toml::Value) {
    if index == 0 {
        merge(document, overlay);
    } else {
        replace_sections(document, overlay);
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
            apply_layer(&mut document, index, overlay);
        }
        Ok(document)
    }

    fn read_parsed(layers: &[PathBuf]) -> io::Result<Vec<toml::Value>> {
        Self::read_sources(layers)?
            .into_iter()
            .zip(layers)
            .map(|(source, layer)| {
                toml::from_str(&source)
                    .map_err(|error: toml::de::Error| invalid_data(layer, error.to_string()))
            })
            .collect()
    }

    fn merge_values(values: &[toml::Value]) -> toml::Value {
        let mut document = fallback_document().clone();
        for (index, overlay) in values.iter().enumerate() {
            apply_layer(&mut document, index, overlay.clone());
        }
        document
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
        let mut dirs = vec![directory.to_path_buf(), directory.join(OVERLAY_DIR)];
        for path in self.layers() {
            if fs::symlink_metadata(&path)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false)
                && let Ok(real) = fs::canonicalize(&path)
                && let Some(parent) = real.parent()
                && !dirs.iter().any(|d| d == parent)
            {
                dirs.push(parent.to_path_buf());
            }
        }
        for (idx, directory) in dirs.into_iter().enumerate() {
            // A missing config.d/ is the normal case; log other errors (e.g. ENOSPC).
            if let Err(error) = add_watch(&inotify, &directory, flags)
                && (idx == 0 || directory.exists())
            {
                tracing::warn!(?error, ?directory, "could not add inotify config watch");
            }
        }
    }

    /// Whether any config path or directory is a symlink (e.g. Stow dotfiles) or
    /// lives on a network filesystem where inotify may miss remote edits.
    pub fn needs_fallback_poll(&self) -> bool {
        let is_symlink = |p: &Path| {
            fs::symlink_metadata(p)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false)
        };
        if is_symlink(&self.path) {
            return true;
        }
        if let Some(dir) = self.path.parent() {
            if is_symlink(dir) || is_symlink(&dir.join(OVERLAY_DIR)) {
                return true;
            }
        }
        self.layers().iter().any(|p| is_symlink(p))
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
        apply_layer(&mut document, index, overlay);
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

            let lower = part.to_ascii_lowercase();
            if parts.peek().is_none() {
                trigger = Some(match lower.as_str() {
                    "wheelscrollup" => BindingTrigger::Wheel(ScrollDirection::Up),
                    "wheelscrolldown" => BindingTrigger::Wheel(ScrollDirection::Down),
                    "mouseleft" => BindingTrigger::Button(BTN_LEFT),
                    "mouseright" => BindingTrigger::Button(BTN_RIGHT),
                    "mousemiddle" => BindingTrigger::Button(BTN_MIDDLE),
                    _ => {
                        let keysym = xkb::keysym_from_name(part, xkb::KEYSYM_CASE_INSENSITIVE);
                        if keysym.raw() == keysyms::KEY_NoSymbol {
                            return Err(format!("unknown key `{part}` in binding `{value}`"));
                        }
                        BindingTrigger::Key(keysym)
                    }
                });
                break;
            }

            let modifier = match lower.as_str() {
                "ctrl" | "control" => &mut ctrl,
                "alt" => &mut alt,
                "shift" => &mut shift,
                "super" | "logo" => &mut logo,
                _ => return Err(format!("unknown modifier `{part}` in binding `{value}`")),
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    #[serde(default)]
    layout: LayoutConfig,
    #[serde(default)]
    appearance: AppearanceConfig,
    #[serde(default)]
    input: InputConfig,
    #[serde(default)]
    theme: ThemeConfig,
    #[serde(default)]
    backend: BackendConfig,
    #[serde(default)]
    security: SecurityConfig,
    #[serde(default)]
    monitors: Vec<MonitorConfig>,
    #[serde(default)]
    autostart: RawAutostart,
    #[serde(default)]
    session: SessionConfig,
    #[serde(default)]
    window_rules: BTreeMap<String, String>,
    #[serde(default)]
    animations: AnimationConfig,
    #[serde(default)]
    overview: OverviewConfig,
    #[serde(default)]
    scratchpads: BTreeMap<String, ScratchpadConfig>,
    #[serde(default)]
    bindings: RawBindings,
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

/// Every bindable action's config key and the keys it has when the config
/// does not mention it, for a settings UI to list. `workspace.*` covers the
/// unnumbered `[bindings.workspace]` actions; the numbered ones are lists of
/// nine and not single actions.
pub fn default_bindings() -> Vec<(&'static str, &'static [&'static str])> {
    action_entries()
        .map(|(_, name, keys)| (name, keys))
        .collect()
}

/// `(group, name, default_keys)` in Settings display order.
pub(super) fn action_entries()
-> impl Iterator<Item = (&'static str, &'static str, &'static [&'static str])> {
    const WORKSPACE: &[(&str, &str, &[&str])] = &[
        ("workspaces", "workspace.previous", &[]),
        ("workspaces", "workspace.next", &[]),
        ("workspaces", "workspace.move_previous", &[]),
        ("workspaces", "workspace.move_next", &[]),
    ];
    let split = DEFAULT_BINDINGS
        .iter()
        .position(|&(group, _, _, _)| group == "monitors")
        .unwrap_or(DEFAULT_BINDINGS.len());
    DEFAULT_BINDINGS[..split]
        .iter()
        .map(|&(g, n, _, k)| (g, n, k))
        .chain(WORKSPACE.iter().copied())
        .chain(
            DEFAULT_BINDINGS[split..]
                .iter()
                .map(|&(g, n, _, k)| (g, n, k)),
        )
}

/// Every directly bindable action: its Settings group, config key and fallback
/// keys. These have to stay in step with `FALLBACK_CONFIG`: that text is what a
/// `config.toml` merges over, and this column is what a `config.d/` drop-in
/// that owns `[bindings]` whole falls back to.
#[rustfmt::skip]
const DEFAULT_BINDINGS: &[(&str, &str, Action, &[&str])] = &[
    ("focus",    "focus_left",                 Action::FocusLeft,                             &["Super+h", "Super+Left"]),
    ("focus",    "focus_right",                Action::FocusRight,                            &["Super+l", "Super+Right"]),
    ("focus",    "focus_up",                   Action::FocusUp,                               &["Super+k", "Super+Up"]),
    ("focus",    "focus_down",                 Action::FocusDown,                             &["Super+j", "Super+Down"]),
    ("focus",    "swap_left",                  Action::SwapLeft,                              &["Super+Shift+h", "Super+Shift+Left"]),
    ("focus",    "swap_right",                 Action::SwapRight,                             &["Super+Shift+l", "Super+Shift+Right"]),
    ("focus",    "swap_up",                    Action::SwapUp,                                &["Super+Shift+k", "Super+Shift+Up"]),
    ("focus",    "swap_down",                  Action::SwapDown,                              &["Super+Shift+j", "Super+Shift+Down"]),
    ("windows",  "close_window",               Action::CloseWindow,                           &["Super+q", "Super+BackSpace"]),
    ("windows",  "toggle_floating",            Action::ToggleFloating,                        &[]),
    ("windows",  "toggle_maximize",            Action::ToggleMaximize,                        &[]),
    ("windows",  "toggle_fullscreen",          Action::ToggleFullscreen,                      &[]),
    ("windows",  "minimize_window",            Action::MinimizeWindow,                        &[]),
    ("windows",  "restore_minimized",          Action::RestoreMinimized,                      &[]),
    ("windows",  "consume_or_expel_left",      Action::ConsumeOrExpelLeft,                    &[]),
    ("windows",  "consume_or_expel_right",     Action::ConsumeOrExpelRight,                   &[]),
    ("layout",   "cycle_layout",               Action::CycleLayout,                           &[]),
    ("layout",   "switch_layout_scrolling",    Action::SwitchLayout(LayoutMode::Scrolling),   &[]),
    ("layout",   "switch_layout_dwindle",      Action::SwitchLayout(LayoutMode::Dwindle),     &[]),
    ("layout",   "switch_layout_master_stack", Action::SwitchLayout(LayoutMode::MasterStack), &[]),
    ("layout",   "switch_layout_monocle",      Action::SwitchLayout(LayoutMode::Monocle),     &[]),
    ("layout",   "switch_layout_floating",     Action::SwitchLayout(LayoutMode::Floating),    &[]),
    ("sizing",   "cycle_column_width",         Action::CycleColumnWidth,                      &[]),
    ("sizing",   "decrease_column_width",      Action::DecreaseColumnWidth,                   &[]),
    ("sizing",   "increase_column_width",      Action::IncreaseColumnWidth,                   &[]),
    ("sizing",   "decrease_row_height",        Action::DecreaseRowHeight,                     &[]),
    ("sizing",   "increase_row_height",        Action::IncreaseRowHeight,                     &[]),
    ("sizing",   "decrease_master_count",      Action::DecreaseMasterCount,                   &[]),
    ("sizing",   "increase_master_count",      Action::IncreaseMasterCount,                   &[]),
    ("monitors", "focus_monitor_left",         Action::FocusMonitorLeft,                      &[]),
    ("monitors", "focus_monitor_right",        Action::FocusMonitorRight,                     &[]),
    ("monitors", "focus_monitor_up",           Action::FocusMonitorUp,                        &[]),
    ("monitors", "focus_monitor_down",         Action::FocusMonitorDown,                      &[]),
    ("monitors", "move_to_monitor_left",       Action::MoveToMonitorLeft,                     &[]),
    ("monitors", "move_to_monitor_right",      Action::MoveToMonitorRight,                    &[]),
    ("monitors", "move_to_monitor_up",         Action::MoveToMonitorUp,                       &[]),
    ("monitors", "move_to_monitor_down",       Action::MoveToMonitorDown,                     &[]),
    ("tabs",     "tab_group_left",             Action::TabGroupLeft,                          &[]),
    ("tabs",     "tab_group_right",            Action::TabGroupRight,                         &[]),
    ("tabs",     "previous_tab",               Action::PreviousTab,                           &[]),
    ("tabs",     "next_tab",                   Action::NextTab,                               &[]),
    ("tabs",     "tab_group_drag",             Action::TabGroupDrag,                          &[]),
    ("session",  "toggle_overview",            Action::ToggleOverview,                        &[]),
    ("session",  "toggle_scratchpad_overview", Action::ToggleScratchpadOverview,              &[]),
    ("session",  "restart",                    Action::Restart,                               &[]),
    ("session",  "quit",                       Action::Quit,                                  &["Super+Shift+Escape"]),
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
pub fn defaults() -> Config {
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

/// Pre-processes legacy keys, `[colors]` overrides, and `layout.default` fallback
/// directly on the `toml::Value` so the real config structs can deserialize directly.
fn prepare_document(document: &mut toml::Value) -> Result<(), String> {
    let Some(root) = document.as_table_mut() else {
        return Ok(());
    };
    if let Some(layout) = root.get_mut("layout").and_then(toml::Value::as_table_mut) {
        let legacy: Vec<_> = [
            "column_width",
            "preset_column_widths",
            "center_focused_column",
        ]
        .into_iter()
        .filter_map(|k| layout.remove(k).map(|v| (k, v)))
        .collect();
        if !legacy.is_empty() {
            let scrolling = layout
                .entry("scrolling")
                .or_insert_with(|| toml::Value::Table(toml::Table::new()));
            if let Some(scrolling) = scrolling.as_table_mut() {
                for (k, v) in legacy {
                    scrolling.entry(k).or_insert(v);
                }
            }
            tracing::warn!(
                "column_width, preset_column_widths and center_focused_column belong in [layout.scrolling] now; reading them from [layout] for the moment"
            );
        }
        if !layout.contains_key("default")
            && let Some(first) = layout
                .get("enabled_layouts")
                .and_then(toml::Value::as_array)
                .and_then(|arr| arr.first())
                .cloned()
        {
            layout.insert("default".into(), first);
        }
    }
    if let Some(security) = root.get_mut("security").and_then(toml::Value::as_table_mut)
        && let Some(val) = security.remove("privileged_clients")
    {
        let _: Vec<String> = val.try_into().map_err(|e: toml::de::Error| e.to_string())?;
        tracing::warn!(
            "security.privileged_clients is no longer used and can be removed; \
             system-installed programs are trusted automatically, and clipboard \
             access is granted with security.clipboard_clients"
        );
    }
    if let Some(colors_val) = root.remove("colors") {
        let colors = colors_val
            .as_table()
            .ok_or_else(|| "colors must be a table".to_string())?;
        const MAP: &[(&str, &str, &str)] = &[
            ("focus_ring", "appearance", "focus_ring_color"),
            ("unfocused_border", "appearance", "unfocused_border_color"),
            ("titlebar", "appearance", "titlebar_color"),
            ("shadow", "appearance", "shadow_color"),
            ("backdrop", "overview", "backdrop_color"),
        ];
        for (key, value) in colors {
            let Some(&(_, section, target)) = MAP.iter().find(|&&(k, _, _)| k == key) else {
                return Err(format!("unknown field `{key}` in [colors]"));
            };
            let s = value
                .as_str()
                .ok_or_else(|| format!("colors.{key} must be a string"))?;
            parse_color(s, &format!("colors.{key}"))?;
            let sec = root
                .entry(section)
                .or_insert_with(|| toml::Value::Table(toml::Table::new()));
            if let Some(table) = sec.as_table_mut() {
                table.insert(target.into(), value.clone());
            }
        }
    }
    Ok(())
}

fn validate_layout(layout: &LayoutConfig) -> Result<(), String> {
    if layout.enabled_layouts.is_empty() {
        return Err("layout.enabled_layouts must not be empty".into());
    }
    if layout
        .enabled_layouts
        .iter()
        .enumerate()
        .any(|(index, item)| layout.enabled_layouts[..index].contains(item))
    {
        return Err("layout.enabled_layouts must not contain duplicates".into());
    }
    if !layout.enabled_layouts.contains(&layout.default) {
        return Err(format!(
            "layout.default must be one of layout.enabled_layouts, not {}",
            layout.default.name()
        ));
    }
    finite_in(
        "layout.scrolling.column_width",
        layout.scrolling.column_width,
        0.1..=1.0,
    )?;
    if layout.scrolling.preset_column_widths.is_empty()
        || layout
            .scrolling
            .preset_column_widths
            .iter()
            .any(|width| !width.is_finite() || !(0.1..=1.0).contains(width))
    {
        return Err(
            "layout.scrolling.preset_column_widths must contain values between 0.1 and 1.0".into(),
        );
    }
    finite_in(
        "layout.master_stack.master_ratio",
        layout.master_stack.master_ratio,
        0.1..=0.9,
    )?;
    in_range(
        "layout.master_stack.master_count",
        layout.master_stack.master_count,
        1..=16,
    )?;
    finite_in(
        "layout.dwindle.split_ratio",
        layout.dwindle.split_ratio,
        0.1..=0.9,
    )?;
    Ok(())
}

fn in_range<T: PartialOrd + std::fmt::Display>(
    field: &str,
    value: T,
    range: std::ops::RangeInclusive<T>,
) -> Result<(), String> {
    if !range.contains(&value) {
        return Err(format!(
            "{field} must be between {} and {}",
            range.start(),
            range.end()
        ));
    }
    Ok(())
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

/// An upper bound on a non-negative size or duration.
fn at_most<T: PartialOrd + Default + std::fmt::Display>(
    field: &str,
    value: T,
    maximum: T,
) -> Result<(), String> {
    if value < T::default() || value > maximum {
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

fn parse_value(mut document: toml::Value) -> Result<Config, String> {
    prepare_document(&mut document)?;
    let mut raw: RawConfig = document
        .try_into()
        .map_err(|error: toml::de::Error| error.to_string())?;
    validate_layout(&raw.layout)?;
    let a = &mut raw.appearance;
    for (field, value, max) in [
        ("appearance.gaps", a.gaps, 256),
        ("appearance.blur_radius", a.blur_radius, 64),
        ("appearance.corner_radius", a.corner_radius, 64),
        ("appearance.shadow_radius", a.shadow_radius, 64),
    ] {
        at_most(field, value, max)?;
    }
    // A config that only turns the gaps off never asked for the default ring.
    if a.focus_ring_width == AppearanceConfig::DEFAULT_FOCUS_RING_WIDTH {
        a.focus_ring_width = a.focus_ring_width.min(a.gaps);
    }
    if a.focus_ring_width < 0 || a.focus_ring_width > a.gaps {
        return Err(
            "appearance.focus_ring_width cannot exceed appearance.gaps, which defaults to 4 - set gaps as well"
                .into(),
        );
    }
    for (field, value) in [
        ("appearance.window_blur_radius", a.window_blur_radius),
        ("appearance.shell_blur_radius", a.shell_blur_radius),
    ] {
        if let Some(radius) = value {
            at_most(field, radius, 64)?;
        }
    }
    for (field, value, range) in [
        ("appearance.shadow_opacity", a.shadow_opacity, 0.0..=1.0),
        ("appearance.opacity", f64::from(a.opacity), 0.1..=1.0),
        ("animations.slowdown", raw.animations.slowdown, 0.1..=100.0),
        ("overview.zoom", raw.overview.zoom, OVERVIEW_ZOOM_RANGE),
    ] {
        finite_in(field, value, range)?;
    }
    for (field, value, range) in [
        ("appearance.shadow_offset_x", a.shadow_offset_x, -64..=64),
        ("appearance.shadow_offset_y", a.shadow_offset_y, -64..=64),
        ("appearance.titlebar_height", a.titlebar_height, 16..=48),
    ] {
        in_range(field, value, range)?;
    }
    a.shadow_color = premultiply(a.shadow_color, a.shadow_opacity as f32);
    at_most("animations.duration_ms", raw.animations.duration_ms, 5000)?;
    at_most(
        "animations.workspace_duration_ms",
        raw.animations.workspace_duration_ms,
        5000,
    )?;
    raw.animations.duration = Duration::from_secs_f64(
        f64::from(raw.animations.duration_ms) / 1000.0 * raw.animations.slowdown,
    );
    for (name, value) in [
        ("theme.cursor_theme", &raw.theme.cursor_theme),
        ("theme.icon_theme", &raw.theme.icon_theme),
        ("theme.gtk_theme", &raw.theme.gtk_theme),
        ("theme.qt_style", &raw.theme.qt_style),
        ("theme.qt_platform_theme", &raw.theme.qt_platform_theme),
        ("theme.font", &raw.theme.font),
        ("theme.titlebar_font", &raw.theme.titlebar_font),
        ("backend.connector", &raw.backend.connector),
        ("input.touch_monitor", &raw.input.touch_monitor),
        ("input.tablet_monitor", &raw.input.tablet_monitor),
    ] {
        if value.as_ref().is_some_and(|v| v.trim().is_empty()) {
            return Err(format!("{name} cannot be empty"));
        }
    }
    if let Some(size) = raw.theme.cursor_size {
        in_range("theme.cursor_size", size, 1..=256)?;
    }
    if let Some(path) = &raw.backend.drm_device
        && !path.is_absolute()
    {
        return Err("backend.drm_device must be an absolute path".into());
    }
    if raw
        .security
        .clipboard_clients
        .iter()
        .any(|name| name.trim().is_empty())
    {
        return Err("security.clipboard_clients entries cannot be empty".into());
    }
    for (index, command) in raw.autostart.commands.iter().enumerate() {
        executable(&format!("autostart.commands[{index}]"), command)?;
    }
    if raw.backend.connector.is_some() && !raw.monitors.is_empty() {
        return Err("backend.connector cannot be used with [[monitors]]".into());
    }

    let mut window_rules = Vec::new();
    for (name, rule) in &raw.window_rules {
        if name.trim().is_empty() {
            return Err("window_rules names cannot be empty".into());
        }
        let rule = WindowRule::parse(rule).map_err(|e| format!("window_rules.{name}: {e}"))?;
        window_rules.push((name.to_lowercase(), rule));
    }
    // A full name goes before one with a `*`, and a longer one before a shorter.
    window_rules.sort_by_key(|(name, _)| (name.ends_with('*'), std::cmp::Reverse(name.len())));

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
    for (name, mut scratchpad) in raw.scratchpads {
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
        scratchpad.name = name;
        scratchpads.push(scratchpad);
    }

    let mut bindings = Vec::new();
    let workspace = raw.bindings.workspace;
    let numbered_scratchpads = raw.bindings.numbered_scratchpads;
    if workspace.switch.len() != 9 || workspace.r#move.len() != 9 {
        return Err("bindings.workspace switch and move must each contain exactly 9 lists".into());
    }
    if numbered_scratchpads.toggle.len() != 9 || numbered_scratchpads.assign.len() != 9 {
        return Err(
            "bindings.numbered_scratchpads toggle and assign must each contain exactly 9 lists"
                .into(),
        );
    }
    if let Some(unknown) = raw.bindings.actions.keys().find(|name| {
        !DEFAULT_BINDINGS
            .iter()
            .any(|(_, known, _, _)| known == name)
    }) {
        return Err(format!("unknown binding action `{unknown}`"));
    }
    for (_, name, action, defaults) in DEFAULT_BINDINGS {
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
    for (values, action) in [
        (&workspace.previous, Action::PreviousWorkspace),
        (&workspace.next, Action::NextWorkspace),
        (&workspace.move_previous, Action::MoveToPreviousWorkspace),
        (&workspace.move_next, Action::MoveToNextWorkspace),
    ] {
        bind_list(values, action)?;
    }
    for (lists, ctor) in [
        (
            &workspace.switch,
            Action::SwitchWorkspace as fn(usize) -> Action,
        ),
        (&workspace.r#move, Action::MoveToWorkspace),
        (
            &numbered_scratchpads.toggle,
            Action::ToggleNumberedScratchpad,
        ),
        (
            &numbered_scratchpads.assign,
            Action::AssignNumberedScratchpad,
        ),
    ] {
        for (index, values) in lists.iter().enumerate() {
            bind_list(values, ctor(index))?;
        }
    }
    let mut binding_commands = Vec::new();
    for (value, command) in raw.bindings.commands {
        executable(&format!("bindings.commands.{value}"), &command)?;
        add_binding(
            &mut bindings,
            &value,
            Action::LaunchCommand(binding_commands.len()),
        )?;
        binding_commands.push(command);
    }
    for (value, name) in raw.bindings.scratchpads {
        let Some(index) = scratchpads.iter().position(|s| s.name == name) else {
            return Err(format!(
                "bindings.scratchpads.{value} names unknown scratchpad `{name}`"
            ));
        };
        add_binding(&mut bindings, &value, Action::ToggleScratchpad(index))?;
    }

    Ok(Config {
        layout: raw.layout,
        appearance: raw.appearance,
        animations: raw.animations,
        overview: raw.overview,
        input: raw.input,
        theme: raw.theme,
        backend: raw.backend,
        security: raw.security,
        monitors,
        autostart: raw.autostart.commands,
        session: raw.session,
        window_rules,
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
    match value.to_ascii_lowercase().as_str() {
        "normal" => Ok(Transform::Normal),
        "90" => Ok(Transform::_90),
        "180" => Ok(Transform::_180),
        "270" => Ok(Transform::_270),
        "flipped" => Ok(Transform::Flipped),
        "flipped-90" => Ok(Transform::Flipped90),
        "flipped-180" => Ok(Transform::Flipped180),
        "flipped-270" => Ok(Transform::Flipped270),
        _ => Err(format!("unknown monitor transform `{value}`")),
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
const EXAMPLE_CONFIG: &str = include_str!("../../../EXAMPLE.toml");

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
