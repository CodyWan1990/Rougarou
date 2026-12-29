use std::{
    collections::{HashMap, HashSet},
    fs,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};

use smithay::{
    backend::renderer::element::{Id, RenderElementStates, default_primary_scanout_output_compare},
    desktop::{
        Space, Window, WindowSurfaceType, layer_map_for_output,
        space::RenderZindex,
        utils::{
            OutputPresentationFeedback, surface_presentation_feedback_flags_from_states,
            surface_primary_scanout_output, update_surface_primary_scanout_output,
        },
    },
    output::Output,
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel,
        wayland_server::{Client, Resource, protocol::wl_surface::WlSurface},
    },
    utils::{Logical, Monotonic, Point, Rectangle, SERIAL_COUNTER, Size, Time},
    wayland::{
        commit_timing::CommitTimerBarrierStateUserData,
        compositor::{
            CompositorHandler, SurfaceData, TraversalAction, with_states,
            with_surface_tree_downward,
        },
        fifo::FifoBarrierCachedState,
        fractional_scale::with_fractional_scale,
        keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitorSeat,
        seat::WaylandFocus,
        shell::wlr_layer::{KeyboardInteractivity, Layer},
        shell::xdg::{
            SurfaceCachedState, ToplevelSurface, XdgToplevelSurfaceData, dialog::ToplevelDialogHint,
        },
    },
    xwayland::xwm::WmWindowType,
};

mod animation;
mod bars;
mod drag;
mod focus;
mod frame;
mod geometry;
mod minimize;
mod overview;
mod rules;
mod scratchpad;
mod snap;
mod workspace;
use animation::*;
use bars::*;
use drag::*;
use geometry::*;
use overview::*;
use scratchpad::*;
use snap::*;
use workspace::*;
pub(crate) use bars::{BAR_BUTTONS, BarKey, BarPart, bar_buttons_width};
pub(crate) use drag::{FloatingEdge, MouseOperation, resize_cursor};
pub(crate) use focus::is_exclusive_keyboard_layer;
pub(crate) use overview::overview_screen_rect;

use crate::{
    config::{
        Action, Config, DwindleConfig, DwindleSplit, LayoutConfig, LayoutMode, MasterPosition,
        MasterStackConfig, NUMBERED_SCRATCHPAD_COUNT, NUMBERED_SCRATCHPAD_PREFIX, ScratchpadConfig,
        ScratchpadEdge, SlideDirection,
    },
    handlers::KeyboardFocus,
    state::Rougarou,
};

#[derive(Clone, Copy)]
enum Direction {
    Left,
    Right,
    Up,
    Down,
}

pub use rougarou_config::WORKSPACE_COUNT;
/// How often a surface that is on no screen still gets a frame callback. Just
/// under a second, so a 1 Hz client timer is never pushed into the next tick.
const HIDDEN_SURFACE_FRAME_INTERVAL: Duration = Duration::from_millis(995);
const MIN_ROW_HEIGHT: i32 = 48;
/// Leaves room for the buttons of a titlebar.
const MIN_FLOATING_WIDTH: i32 = 160;
pub(crate) const TAB_BAR_HEIGHT: i32 = 24;
/// Screen-space distance between workspace cards once the overview is fully
/// open. It scales with the opening progress, so at rest the active card lands
/// exactly on the output rectangle and the transition has no seam.
const OVERVIEW_GAP: i32 = 24;

#[derive(Clone, Copy)]
pub(crate) struct WindowRenderState {
    pub client: Rectangle<i32, Logical>,
    pub frame: Rectangle<i32, Logical>,
    pub opacity: f32,
    /// Keyed by one of the window's subsurfaces rather than its root. These
    /// only share the root's clip; blur, shadow and rings belong to the root.
    pub subsurface: bool,
    /// Where the screen of a workspace that is sliding is drawn. Its windows
    /// stop there.
    pub clip: Option<Rectangle<i32, Logical>>,
}

/// One column of the scrolling layout, and the row it remembers.
///
/// `focused` is **not** a duplicate of [`Workspace::focused`]. It is this
/// column's own memory of where the user last was in it, which is what lets
/// focus move out of a column and back into the same row - see
/// [`column_neighbor`], which reads it on a column that does *not* have focus.
/// Do not try to derive it from the workspace's focus; that loses the memory.
///
/// It is kept in range by [`Workspace::focus_window`] and
/// [`Workspace::remove_tile_from_column`], the only two places that can put it
#[derive(Clone, Copy, Default)]
struct ManualFloating {
    /// Whether it floats in the tiled layouts; `None` leaves it to the window.
    floating: Option<bool>,
    width: Option<f64>,
    size: Option<Size<i32, Logical>>,
    location: Option<Point<i32, Logical>>,
    /// Overrides `size` and `location`, which are what it goes back to.
    snap: Option<Snap>,
    /// Fills the work area while it is tiled. One that floats is snapped to
    /// [`Snap::FULL`] instead.
    maximized: bool,
}


struct Scroller {
    output: Output,
    /// `Output::name` takes a mutex and clones a `String` on every call, and
    /// this is the identity key for every monitor lookup - including
    /// `window_render_state`, which runs per render element per frame. The name
    /// is invariant for a monitor's lifetime, because `replace_output` is only
    /// reached after finding the monitor by this same name.
    name: String,
    space: Space<Window>,
    workspaces: [Workspace; WORKSPACE_COUNT],
    active_workspace: usize,
    slide: Option<WorkspaceSlide>,
    /// Its workspace was just switched: windows take their places at once, as
    /// they are not new.
    switched: bool,
}

impl Scroller {
    fn new(output: Output, position: Point<i32, Logical>) -> Self {
        let mut space = Space::default();
        space.map_output(&output, position);
        Self {
            name: output.name(),
            output,
            space,
            workspaces: Default::default(),
            active_workspace: 0,
            slide: None,
            switched: false,
        }
    }

    fn replace_output(&mut self, output: Output, position: Point<i32, Logical>) {
        debug_assert_eq!(self.name, output.name());
        self.space.unmap_output(&self.output);
        self.space.map_output(&output, position);
        self.output = output;
    }

    fn remove_where(&mut self, predicate: impl Fn(&Window) -> bool) -> Option<Window> {
        for workspace in &mut self.workspaces {
            if let Some(window) = workspace.remove_where(&predicate) {
                self.space.unmap_elem(&window);
                return Some(window);
            }
        }
        None
    }

    fn take_focused_group(&mut self) -> Option<WindowGroup> {
        let group = self.active_mut().take_focused_group()?;
        for window in &group.windows {
            self.space.unmap_elem(window);
        }
        Some(group)
    }

    /// Where windows may go: this monitor's geometry minus whatever the layer
    /// surfaces on it reserved. `None` while the output has no geometry yet.
    fn work_area(&self) -> Option<Rectangle<i32, Logical>> {
        Some(work_area(
            self.space.output_geometry(&self.output)?,
            layer_map_for_output(&self.output).non_exclusive_zone(),
        ))
    }

    fn active(&self) -> &Workspace {
        &self.workspaces[self.active_workspace]
    }

    /// The display's advertised modes, newest-API-first order preserved, with
    /// the active one flagged. Refresh is millihertz in smithay and Hz in the
    /// config, so it is converted here rather than at every reader.
    fn modes(&self) -> Vec<crate::ipc::ModeState> {
        let current = self.output.current_mode();
        self.output
            .modes()
            .into_iter()
            .map(|mode| crate::ipc::ModeState {
                width: mode.size.w,
                height: mode.size.h,
                refresh: f64::from(mode.refresh) / 1000.0,
                current: Some(mode) == current,
            })
            .collect()
    }

    fn active_mut(&mut self) -> &mut Workspace {
        &mut self.workspaces[self.active_workspace]
    }

    fn switch_workspace(
        &mut self,
        workspace: usize,
        animations: &mut HashMap<usize, WindowAnimation>,
        vertical: bool,
        now: Duration,
        slide: Option<Duration>,
    ) -> bool {
        if workspace == self.active_workspace || workspace >= WORKSPACE_COUNT {
            return false;
        }
        let active = self.active_workspace;
        let offset = self
            .slide
            .take()
            .filter(|old| old.vertical == vertical)
            .map_or(0, |old| old.arriving().x + old.arriving().y);
        if let Some(duration) = slide
            && let Some(screen) = self.space.output_geometry(&self.output)
        {
            let windows = self
                .space
                .elements()
                .filter(|window| self.workspaces[active].windows.contains(window))
                .filter_map(|window| Some((window.clone(), self.space.element_location(window)?)))
                .collect();
            let length = if vertical { screen.size.h } else { screen.size.w };
            let span = if workspace > active { length } else { -length };
            self.slide = Some(WorkspaceSlide::new(
                vertical, active, windows, span, offset, now, duration,
            ));
        }
        self.switched = true;
        for window in &self.workspaces[active].windows {
            self.space.unmap_elem(window);
            animations.remove(&window.id());
        }
        self.active_workspace = workspace;
        true
    }

    /// How far from its place a window is drawn, if it slides. Scratchpads stay
    /// where they are while the workspace under them does.
    fn slide_of(&self, window: &Window) -> Option<Point<i32, Logical>> {
        let slide = self.slide.as_ref()?;
        if self.active().windows.contains(window) {
            Some(slide.arriving())
        } else {
            self.space
                .element_location(window)
                .is_none()
                .then(|| slide.leaving())
        }
    }

    /// Where a window is drawn, which during a slide is not where it is.
    fn drawn_geometry(&self, window: &Window) -> Option<Rectangle<i32, Logical>> {
        let mut geometry = self.space.element_geometry(window).or_else(|| {
            let mut left = self.slide.as_ref()?.windows.iter();
            let (_, location) = left.find(|(left, _)| left == window)?;
            Some(Rectangle::new(*location, window.geometry().size))
        })?;
        geometry.loc += self.slide_of(window).unwrap_or_default();
        Some(geometry)
    }

    fn move_focused_to_workspace(&mut self, workspace: usize) -> bool {
        if workspace == self.active_workspace || workspace >= WORKSPACE_COUNT {
            return false;
        }
        let Some(group) = self.take_focused_group() else {
            return false;
        };
        self.workspaces[workspace].add_group(group);
        true
    }
}

impl Scrollers {
    pub(crate) fn monitors_iter(&self) -> impl Iterator<Item = &Output> {
        self.monitors.iter().map(|monitor| &monitor.output)
    }

    /// Everything a panel draws: the monitors with their workspace strips, and
    /// every window with the workspace it sits on.
    ///
    /// Built here rather than in `ipc` because the workspace fields are private
    /// to this module, and one method beats the five accessors it would take to
    /// assemble this from outside.
    pub fn ipc_state(&self) -> (Vec<crate::ipc::OutputState>, Vec<crate::ipc::WindowState>) {
        let mut outputs = Vec::with_capacity(self.monitors.len());
        let mut windows = Vec::new();
        for monitor in &self.monitors {
            let focused_output = self.focused_output.as_deref() == Some(monitor.name.as_str());
            let active = &monitor.workspaces[monitor.active_workspace];
            outputs.push(crate::ipc::OutputState {
                name: monitor.name.clone(),
                focused: focused_output,
                active: monitor.active_workspace,
                occupied: monitor
                    .workspaces
                    .iter()
                    .map(|workspace| !workspace.windows.is_empty())
                    .collect(),
                layout: active.layout.name().into(),
                modes: monitor.modes(),
            });
            for (index, workspace) in monitor.workspaces.iter().enumerate() {
                for (position, window) in workspace.windows.iter().enumerate() {
                    let (title, app_id) = crate::screencopy::window_metadata(window);
                    windows.push(crate::ipc::WindowState {
                        id: window.id(),
                        // Filled in by the IPC flush, which owns the toplevel list.
                        identifier: String::new(),
                        title,
                        app_id,
                        output: monitor.name.clone(),
                        workspace: index,
                        // Only the focused monitor's active workspace can hold
                        // the window that actually has focus.
                        focused: focused_output
                            && index == monitor.active_workspace
                            && workspace.focused == Some(position),
                        minimized: false,
                    });
                }
            }
        }
        // Listed under the workspace they left, so a taskbar keeps them in place.
        for minimized in &self.minimized {
            let (title, app_id) = crate::screencopy::window_metadata(&minimized.window);
            windows.push(crate::ipc::WindowState {
                id: minimized.window.id(),
                identifier: String::new(),
                title,
                app_id,
                output: minimized.output.clone(),
                workspace: minimized.workspace,
                focused: false,
                minimized: true,
            });
        }
        (outputs, windows)
    }
}

#[derive(Default)]
pub struct Scrollers {
    monitors: Vec<Scroller>,
    focused_output: Option<String>,
    overview: Option<OverviewSelection>,
    /// How far the overview is open: 0.0 is the plain desktop, 1.0 fully zoomed
    /// out. It outlives `overview` so the closing animation still has something
    /// to draw after the selection is gone.
    overview_zoom: Tween,
    /// Which workspace the strip is centred on, as a position in the visible
    /// list, so switching workspace slides rather than jumps.
    overview_scroll: Tween,
    /// The selected workspace's preview offset, so moving along the columns
    /// slides the card rather than jumping it.
    overview_pan: Tween,
    shelf: Shelf,
    parked: [Workspace; WORKSPACE_COUNT],
    animations: HashMap<usize, WindowAnimation>,
    manual_floating: HashMap<usize, ManualFloating>,
    /// Floating windows placed before they had a size. They are placed again
    /// once they do.
    unsized_windows: HashSet<usize>,
    /// Set while a window is resized from its left or top edge.
    resize_anchor: Option<drag::ResizeAnchor>,
    /// Where the window being dragged would snap, by monitor.
    snap_preview: Option<(String, Snap)>,
    /// The window under a mouse move, tiled preview or floating. While held
    /// it is drawn on every monitor it reaches, not just the one that owns it.
    drag_preview: Option<usize>,
    /// The last press on a titlebar - window and time in ms - so a second
    /// one on the same window soon after counts as a double-click.
    last_title_press: Option<(usize, u32)>,
    /// The titlebar button under the pointer, by window id, so it can light up.
    hovered_bar_button: Option<(usize, BarPart)>,
    /// Minimized windows, oldest first. They stay out of every workspace until
    /// restored.
    minimized: Vec<minimize::MinimizedWindow>,
    scratchpads: HashMap<String, ScratchpadRuntime>,
    scratchpad_geometry: HashMap<String, HashMap<String, SavedScratchpadGeometry>>,
    scratchpad_state_path: Option<PathBuf>,
    scratchpad_order: Vec<String>,
    /// Windows promised to a scratchpad the config does not have yet.
    scratchpad_promises: HashMap<String, usize>,
    focused_scratchpad: Option<String>,
    /// The window most recently marked activated in `sync_focus`, so focus
    /// changes only notify the outgoing and incoming windows instead of every
    /// window across all monitors and workspaces.
    last_activated: Option<Window>,
    rules: rules::Rules,
}

impl Scrollers {
    /// Lookup by output identity rather than by name. `Output: PartialEq` is an
    /// `Arc::ptr_eq`, so this costs nothing next to `Output::name`, which locks
    /// a mutex and clones a `String` on every call.
    fn monitor_for(&self, output: &Output) -> Option<&Scroller> {
        self.monitors
            .iter()
            .find(|monitor| monitor.output == *output)
    }

    /// The index of the monitor called `output`, for the callers that need to
    /// let the borrow go and come back to it.
    fn monitor_index(&self, output: &str) -> Option<usize> {
        self.monitors
            .iter()
            .position(|monitor| monitor.name == output)
    }

    /// The index of the monitor whose active workspace holds `window`.
    fn monitor_index_holding(&self, window: &Window) -> Option<usize> {
        self.monitors
            .iter()
            .position(|monitor| monitor.active().windows.contains(window))
    }

    fn monitor(&self, output: &str) -> Option<&Scroller> {
        self.monitors.iter().find(|monitor| monitor.name == output)
    }

    fn monitor_mut(&mut self, output: &str) -> Option<&mut Scroller> {
        self.monitors
            .iter_mut()
            .find(|monitor| monitor.name == output)
    }

    fn set_focused_output(&mut self, output: &str) -> bool {
        if self.monitors.iter().any(|monitor| monitor.name == output) {
            let changed = self.focused_output.as_deref() != Some(output);
            self.focused_output = Some(output.into());
            changed
        } else {
            false
        }
    }

    fn focused_mut(&mut self) -> Option<&mut Scroller> {
        let output = self.focused_output.clone()?;
        self.monitor_mut(&output)
    }

    /// The focused workspace, or `None` while it holds a fullscreen window:
    /// layout actions must not disturb a fullscreen client.
    fn active_workspace(&mut self) -> Option<&mut Workspace> {
        let monitor = self.focused_mut()?;
        if monitor.active().fullscreen.is_some() {
            return None;
        }
        Some(monitor.active_mut())
    }

    /// Every workspace holding windows, mapped or parked.
    fn workspaces(&self) -> impl Iterator<Item = &Workspace> {
        self.monitors
            .iter()
            .flat_map(|monitor| &monitor.workspaces)
            .chain(&self.parked)
    }

    fn should_float(&self, window: &Window, automatic: bool) -> bool {
        self.manual_floating
            .get(&window.id())
            .and_then(|override_| override_.floating)
            .unwrap_or(automatic)
    }

    /// Whether a floating window is maximized.
    fn fills_screen(&self, window: &Window) -> bool {
        self.manual_floating
            .get(&window.id())
            .is_some_and(|own| own.snap == Some(Snap::FULL))
    }

    fn is_floating(&self, window: &Window) -> bool {
        self.workspaces()
            .find(|workspace| workspace.windows.contains(window))
            .is_some_and(|workspace| workspace.is_floating(window))
    }

    /// Moves the window into or out of the column layout. Reports whether that
    /// changed anything, so callers only relayout when it did.
    fn set_floating(&mut self, window: &Window, floating: bool) -> bool {
        let Some(workspace) = self
            .monitors
            .iter_mut()
            .flat_map(|monitor| &mut monitor.workspaces)
            .chain(&mut self.parked)
            .find(|workspace| workspace.windows.contains(window))
        else {
            return false;
        };
        if workspace.tiles(window) != floating {
            return false;
        }
        if floating {
            workspace.remove_from_column(window);
            // The corner of the tile it had is no place for it.
            self.unsized_windows.insert(window.id());
        } else {
            workspace.columns.push(Column::new(window.clone()));
        }
        true
    }
}

impl Rougarou {
    pub fn apply_startup_monitor(&mut self) {
        let Some(name) = self.config.startup_monitor().map(str::to_owned) else {
            return;
        };
        let Some((_, geometry)) = self
            .output_geometries()
            .into_iter()
            .find(|(output, _)| output == &name)
        else {
            tracing::warn!(
                monitor = name,
                "startup monitor is unavailable; keeping fallback focus"
            );
            return;
        };
        self.scroller.set_focused_output(&name);
        self.pointer()
            .set_location(geometry.loc.to_f64() + geometry.size.to_f64() / 2.0);
        self.sync_focus();
        tracing::info!(monitor = name, "focused startup monitor");
    }

    pub fn output_added(&mut self, output: &Output, position: Point<i32, Logical>) {
        let name = output.name();
        if let Some(monitor) = self.scroller.monitor_mut(&name) {
            tracing::info!(monitor = %name, ?position, "replaced existing output");
            monitor.replace_output(output.clone(), position);
            self.relayout(true);
            return;
        }
        tracing::info!(monitor = %name, ?position, "added output");
        let mut monitor = Scroller::new(output.clone(), position);
        for (index, parked) in self.scroller.parked.iter_mut().enumerate() {
            if monitor.workspaces[index].windows.is_empty() {
                monitor.workspaces[index].adopt_layout_state(parked);
            }
            for group in parked.drain_groups() {
                monitor.workspaces[index].add_group(group);
            }
        }
        self.scroller.monitors.push(monitor);
        if self.scroller.focused_output.is_none() {
            self.scroller.focused_output = Some(name);
        }
        let display = self.display_handle.clone();
        self.workspace_state.add_output(&display, output, 0);
        self.relayout(true);
        self.sync_focus();
    }

    pub fn output_removed(&mut self, name: &str, destination: Option<&str>) {
        let scratchpads = self
            .scroller
            .scratchpads
            .iter()
            .filter(|(_, runtime)| runtime.visible && runtime.output.as_deref() == Some(name))
            .map(|(scratchpad, _)| scratchpad.clone())
            .collect::<Vec<_>>();
        let Some(index) = self.scroller.monitor_index(name) else {
            return;
        };
        tracing::info!(monitor = %name, ?destination, "removed output");
        let removed_was_focused = self.scroller.focused_output.as_deref() == Some(name);
        self.workspace_state.remove_output(name);
        let mut removed = self.scroller.monitors.remove(index);
        let active = removed.active_workspace;
        for window in &removed.workspaces[active].windows {
            removed.space.unmap_elem(window);
        }
        let mut restore_tiled = Vec::new();
        let mut keep_fullscreen = Vec::new();
        if let Some(destination) = destination
            && let Some(target) = self.scroller.monitor_mut(destination)
        {
            let target_output = target.output.clone();
            for (index, workspace) in removed.workspaces.iter_mut().enumerate() {
                if target.workspaces[index].windows.is_empty() {
                    target.workspaces[index].adopt_layout_state(workspace);
                }
                for mut group in workspace.drain_groups() {
                    if let Some(window) = group.fullscreen.clone() {
                        if target.workspaces[index].fullscreen.is_none() {
                            keep_fullscreen.push((window, target_output.clone()));
                        } else {
                            group.fullscreen = None;
                            restore_tiled.push(window);
                        }
                    }
                    target.workspaces[index].add_group(group);
                }
            }
            if removed_was_focused {
                self.scroller.focused_output = Some(destination.into());
            }
        } else {
            for (index, workspace) in removed.workspaces.iter_mut().enumerate() {
                if self.scroller.parked[index].windows.is_empty() {
                    self.scroller.parked[index].adopt_layout_state(workspace);
                }
                for mut group in workspace.drain_groups() {
                    if let Some(window) = group.fullscreen.take() {
                        restore_tiled.push(window);
                    }
                    self.scroller.parked[index].add_group(group);
                }
            }
            if removed_was_focused {
                self.scroller.focused_output =
                    self.scroller.monitors.first().map(|item| item.name.clone());
            }
        }
        for window in restore_tiled {
            self.set_window_fullscreen(&window, None);
        }
        for (window, output) in keep_fullscreen {
            self.set_window_fullscreen(&window, Some(&output));
        }
        for scratchpad in scratchpads {
            self.show_scratchpad(&scratchpad);
        }
        self.relayout(true);
        self.sync_focus();
    }

    pub fn output_suspended(&mut self, name: &str) {
        if let Some(monitor) = self.scroller.monitor_mut(name) {
            monitor.space.unmap_output(&monitor.output);
        }
    }

    pub fn focus_output_at(&mut self, position: Point<f64, Logical>) {
        let Some(monitor) = self.monitor_at(position) else {
            return;
        };
        if self.scroller.focused_output.as_deref() == Some(monitor.name.as_str()) {
            return;
        }
        let name = monitor.name.clone();
        self.focus_output_by_name(&name);
    }

    pub fn focus_output_by_name(&mut self, name: &str) {
        if self.scroller.set_focused_output(name) {
            self.sync_focus();
            // The shell's panels place themselves on the focused output, and
            // cannot follow a change nothing tells them about.
            self.ipc.touch();
        }
    }

    pub(crate) fn focus_settings(&mut self) {
        if let Some(window) = self
            .find_window(|w| crate::screencopy::window_metadata(w).1 == crate::shell::SETTINGS_ID)
        {
            self.focus_window_by_id(window.id());
        }
    }

    /// Focus a window by the id `ext-foreign-toplevel-list-v1` and the control
    /// socket both use. Reuses the toplevel table rather than walking every
    /// workspace, since that table exists precisely to map ids to windows.
    pub fn focus_window_by_id(&mut self, id: usize) {
        if self.restore_window(id) {
            return;
        }
        let Some(window) = self.toplevel_window(id) else {
            return;
        };
        self.focus_window(&window);
    }

    /// Ask a window to close, as `close_window` does for the focused one.
    pub fn close_window_by_id(&mut self, id: usize) {
        let Some(window) = self.toplevel_window(id) else {
            return;
        };
        close_window(&window);
    }

    pub fn add_window(&mut self, surface: ToplevelSurface) {
        self.add_managed_window(Window::new_wayland_window(surface), false, false);
    }

    pub fn add_x11_window(&mut self, surface: smithay::xwayland::X11Surface) {
        let fullscreen = surface.is_fullscreen();
        let floating = x11_should_float(&surface);
        self.add_managed_window(Window::new_x11_window(surface), fullscreen, floating);
    }

    pub fn add_x11_override(&mut self, surface: smithay::xwayland::X11Surface) {
        let location = surface.last_configure().loc;
        let window = Window::new_x11_window(surface);
        // A menu, tooltip or splash screen: no window the layout places or raises may cover it.
        window.override_z_index(RenderZindex::Shell as u8 + 1);
        let output = self
            .monitor_at(location.to_f64())
            .map(|monitor| monitor.name.clone())
            .or_else(|| self.scroller.focused_output.clone());
        if let Some(monitor) = output.and_then(|name| self.scroller.monitor_mut(&name)) {
            monitor.space.map_element(window, location, true);
        }
    }

    fn add_managed_window(&mut self, window: Window, fullscreen: bool, floating: bool) {
        tracing::debug!(
            id = window.id(),
            fullscreen,
            floating,
            "adding managed window"
        );
        self.capture_window_added(&window);
        if self.claim_scratchpad(&window) {
            self.ipc.touch();
            return;
        }
        let pointer = self.pointer().current_location();
        self.focus_output_at(pointer);
        if let Some(output) = self.scroller.focused_output.clone()
            && let Some(monitor) = self.scroller.monitor_mut(&output)
        {
            monitor.active_mut().add(window.clone(), floating);
            if fullscreen {
                monitor.active_mut().fullscreen = Some(window.clone());
            }
        } else {
            self.scroller.parked[0].add(window.clone(), floating);
        }
        if fullscreen && let Some(output) = self.default_output() {
            self.set_window_fullscreen(&window, Some(&output));
        }
        self.relayout(true);
        self.sync_focus();
        self.place_window(&window);
    }

    /// Re-decide whether `window` floats, now that a hint behind that decision
    /// changed. `automatic` is what the surface's own hints ask for; a manual
    /// override still wins inside `should_float`.
    fn refresh_floating(&mut self, window: &Window, automatic: bool) {
        let floating = self.scroller.should_float(window, automatic);
        if self.scroller.set_floating(window, floating) {
            self.relayout(true);
            self.sync_focus();
        }
    }

    pub fn refresh_wayland_floating(&mut self, surface: &ToplevelSurface) {
        if let Some(window) = self.window_for_surface(surface.wl_surface()).cloned() {
            self.refresh_wayland_floating_window(&window, surface);
        }
    }

    pub fn refresh_wayland_floating_window(
        &mut self,
        window: &Window,
        surface: &ToplevelSurface,
    ) {
        let floating = self
            .scroller
            .should_float(window, wayland_should_float(surface));
        let changed = self.scroller.set_floating(window, floating);
        let became_sized = self.scroller.unsized_windows.contains(&window.id())
            && !floating_size(window).is_empty();
        if changed || became_sized {
            self.relayout(true);
        }
        if changed {
            self.sync_focus();
        }
    }

    pub fn refresh_x11_floating(&mut self, surface: &smithay::xwayland::X11Surface) {
        if let Some(window) = self.window_for_x11_surface(surface).cloned() {
            self.refresh_floating(&window, x11_should_float(surface));
        }
    }

    pub fn remove_window(&mut self, surface: &WlSurface) {
        self.remove_managed_window(|window| window_surface(window).as_ref() == Some(surface));
    }

    pub fn remove_x11_window(&mut self, surface: &smithay::xwayland::X11Surface) {
        let predicate = |window: &Window| window.x11_surface() == Some(surface);
        if self.remove_managed_window(predicate) {
            return;
        }
        // Override-redirect surfaces live directly in a space, never in a workspace.
        let unmapped = self.scroller.monitors.iter_mut().find_map(|monitor| {
            let window = monitor
                .space
                .elements()
                .find(|window| predicate(window))?
                .clone();
            monitor.space.unmap_elem(&window);
            Some(window)
        });
        if let Some(window) = unmapped {
            self.forget_window(&window);
        }
    }

    /// Removes the window from whichever workspace holds it, mapped or parked.
    fn remove_managed_window(&mut self, predicate: impl Fn(&Window) -> bool) -> bool {
        if let Some(window) = self.forget_minimized(&predicate) {
            self.forget_window(&window);
            return true;
        }
        let scratchpad = self
            .scroller
            .scratchpads
            .iter_mut()
            .find_map(|(name, runtime)| {
                let window = runtime.window.take_if(|window| predicate(window))?;
                runtime.visible = false;
                runtime.hiding = false;
                Some((name.clone(), window))
            });
        if let Some((name, window)) = scratchpad {
            for monitor in &mut self.scroller.monitors {
                monitor.space.unmap_elem(&window);
            }
            self.scroller.scratchpad_order.retain(|item| item != &name);
            if self.scroller.focused_scratchpad.as_deref() == Some(&name) {
                self.scroller.focused_scratchpad = None;
            }
            self.forget_window(&window);
            return true;
        }
        let window = self
            .scroller
            .monitors
            .iter_mut()
            .find_map(|monitor| monitor.remove_where(&predicate))
            .or_else(|| {
                self.scroller
                    .parked
                    .iter_mut()
                    .find_map(|workspace| workspace.remove_where(&predicate))
            });
        let Some(window) = window else {
            return false;
        };
        self.forget_window(&window);
        true
    }

    fn forget_window(&mut self, window: &Window) {
        let id = window.id();
        tracing::debug!(id, "removed managed window");
        self.capture_window_removed(window);
        self.scroller.animations.remove(&id);
        self.scroller.manual_floating.remove(&id);
        self.scroller.unsized_windows.remove(&id);
        self.scroller.rules.forget(id);
        self.scroller
            .scratchpad_promises
            .retain(|_, promised| *promised != id);
        if self.scroller.drag_preview == Some(id) {
            self.scroller.drag_preview = None;
        }
        if self
            .scroller
            .hovered_bar_button
            .is_some_and(|(key, _)| key == id)
        {
            self.scroller.hovered_bar_button = None;
        }
        if self
            .scroller
            .last_activated
            .as_ref()
            .is_some_and(|active| active.id() == id)
        {
            self.scroller.last_activated = None;
        }
        if self
            .scroller
            .last_title_press
            .is_some_and(|(key, _)| key == id)
        {
            self.scroller.last_title_press = None;
        }
        if let Some(overview) = self.scroller.overview.as_mut()
            && overview.window == Some(id)
        {
            overview.window = None;
        }
        if self
            .scroller
            .shelf
            .drag
            .as_ref()
            .is_some_and(|drag| drag.window == id)
        {
            self.scroller.shelf.drag = None;
        }
        self.relayout(true);
        self.sync_focus();
    }

    pub fn configure_x11_override(
        &mut self,
        surface: &smithay::xwayland::X11Surface,
        location: Point<i32, Logical>,
    ) {
        for monitor in &mut self.scroller.monitors {
            let window = monitor
                .space
                .elements()
                .find(|window| window.x11_surface() == Some(surface))
                .cloned();
            if let Some(window) = window {
                monitor.space.map_element(window, location, true);
                return;
            }
        }
    }

    pub fn configure_x11_window(
        &mut self,
        surface: &smithay::xwayland::X11Surface,
        width: Option<u32>,
        height: Option<u32>,
    ) {
        let mut rectangle = surface.last_configure();
        rectangle.size.w = width.map_or(rectangle.size.w, |value| value as i32);
        rectangle.size.h = height.map_or(rectangle.size.h, |value| value as i32);
        let Some(window) = self.window_for_x11_surface(surface).cloned() else {
            if let Err(error) = surface.configure(rectangle) {
                tracing::warn!(?error, "failed to configure unmapped X11 window");
            }
            return;
        };
        if let Some(name) = self.scratchpad_name_for_window(&window)
            && let Some(output) = self
                .scroller
                .scratchpads
                .get(&name)
                .and_then(|runtime| runtime.output.as_deref())
            && let Some(rectangle) = self.scratchpad_rectangle(&name, output)
        {
            configure_window(&window, rectangle, false);
            return;
        }
        if !self.scroller.is_floating(&window) {
            self.relayout(false);
            return;
        }

        let fullscreen = self
            .scroller
            .monitors
            .iter()
            .any(|monitor| monitor.active().fullscreen.as_ref() == Some(&window));
        if fullscreen {
            self.relayout(false);
            return;
        }
        // It has a place of its own already, so only its size is up to it.
        if let Some(own) = self.scroller.manual_floating.get_mut(&window.id())
            && own.size.is_some()
        {
            own.size = Some(rectangle.size);
            self.relayout(false);
            return;
        }
        for monitor in &mut self.scroller.monitors {
            if !monitor.active().windows.contains(&window) {
                continue;
            }
            let Some(area) = monitor.work_area() else {
                return;
            };
            rectangle.loc = centered_rectangle(area, rectangle.size).loc;
            let result = if surface.sync_request_supported() {
                surface.configure_with_sync(rectangle, None)
            } else {
                surface.configure(rectangle)
            };
            if let Err(error) = result {
                tracing::warn!(?error, "failed to configure floating X11 window");
            }
            monitor.space.relocate_element(&window, rectangle.loc);
            return;
        }
    }

    pub fn focus_window(&mut self, window: &Window) {
        self.focus_window_with_behavior(window, true);
    }

    pub fn focus_window_on_hover(&mut self, window: &Window) {
        self.focus_window_with_behavior(window, false);
    }

    fn focus_window_with_behavior(&mut self, window: &Window, reveal_and_raise: bool) {
        if let Some(name) = self.scratchpad_name_for_window(window) {
            let Some(output) = self
                .scroller
                .scratchpads
                .get(&name)
                .filter(|runtime| runtime.visible)
                .and_then(|runtime| runtime.output.clone())
            else {
                return;
            };
            self.scroller.focused_output = Some(output.clone());
            self.scroller.focused_scratchpad = Some(name.clone());
            if reveal_and_raise {
                self.hide_unfocused_scratchpads(window);
                if let Some(monitor) = self.scroller.monitor_mut(&output) {
                    monitor.space.raise_element(window, false);
                }
                self.scroller.scratchpad_order.retain(|item| item != &name);
                self.scroller.scratchpad_order.push(name);
            }
            self.sync_focus();
            return;
        }
        self.scroller.focused_scratchpad = None;
        if reveal_and_raise {
            self.hide_unfocused_scratchpads(window);
        }
        let Some(monitor_index) = self.scroller.monitor_index_holding(window) else {
            return;
        };
        let monitor = &self.scroller.monitors[monitor_index];
        let already_focused = self.scroller.focused_output.as_deref()
            == Some(monitor.name.as_str())
            && monitor
                .active()
                .focused
                .and_then(|index| monitor.active().windows.get(index))
                == Some(window);
        if already_focused && !reveal_and_raise {
            return;
        }
        self.scroller.monitors[monitor_index]
            .active_mut()
            .focus_window(window);
        self.scroller.focused_output = Some(self.scroller.monitors[monitor_index].name.clone());
        self.relayout(reveal_and_raise);
        let floats = self.scroller.monitors[monitor_index].active().layout == LayoutMode::Floating;
        // The floating layout raises what has focus by itself.
        if reveal_and_raise && !floats && self.scroller.is_floating(window) {
            self.scroller.monitors[monitor_index]
                .space
                .raise_element(window, false);
        }
        self.sync_focus();
    }

    pub fn set_fullscreen(&mut self, surface: &ToplevelSurface) {
        let Some(window) = self.window_for_surface(surface.wl_surface()).cloned() else {
            surface.send_configure();
            return;
        };
        self.fullscreen_managed_window(window);
    }

    pub fn set_x11_fullscreen(&mut self, surface: &smithay::xwayland::X11Surface) {
        if let Some(window) = self.window_for_x11_surface(surface).cloned() {
            self.fullscreen_managed_window(window);
        }
    }

    fn fullscreen_managed_window(&mut self, window: Window) {
        let Some((source_monitor, source_workspace, source_window)) =
            self.scroller
                .monitors
                .iter()
                .enumerate()
                .find_map(|(monitor_index, monitor)| {
                    monitor.workspaces.iter().enumerate().find_map(
                        |(workspace_index, workspace)| {
                            workspace
                                .windows
                                .iter()
                                .position(|candidate| candidate == &window)
                                .map(|window_index| (monitor_index, workspace_index, window_index))
                        },
                    )
                })
        else {
            return;
        };

        // The client's requested output is only a hint. Keep fullscreen windows
        // on the monitor where Rougarou originally placed them.
        let target_monitor = source_monitor;
        let target_workspace = self.scroller.monitors[target_monitor].active_workspace;

        if (source_monitor, source_workspace) != (target_monitor, target_workspace) {
            // Read before the move: leaving the column is what floating means.
            let floating =
                !self.scroller.monitors[source_monitor].workspaces[source_workspace].tiles(&window);
            let source = &mut self.scroller.monitors[source_monitor];
            let workspace = &mut source.workspaces[source_workspace];
            let window = workspace.windows.remove(source_window);
            workspace.remove_from_column(&window);
            workspace.fullscreen = None;
            workspace.focused =
                focus_after_removal(workspace.focused, source_window, workspace.windows.len());
            source.space.unmap_elem(&window);

            let target = &mut self.scroller.monitors[target_monitor];
            target.workspaces[target_workspace].add(window.clone(), floating);
        }

        let old_fullscreen = {
            let target = &mut self.scroller.monitors[target_monitor];
            let workspace = &mut target.workspaces[target_workspace];
            workspace.focus_window(&window);
            workspace.fullscreen.replace(window.clone())
        };
        if let Some(previous) = old_fullscreen.filter(|previous| previous != &window) {
            self.set_window_fullscreen(&previous, None);
        }

        let output = self.scroller.monitors[target_monitor].output.clone();
        self.set_window_fullscreen(&window, Some(&output));
        self.scroller.focused_output = Some(output.name());
        self.relayout(true);
        self.sync_focus();
        tracing::info!(output = %output.name(), "window entered fullscreen");
    }

    fn set_window_fullscreen(&self, window: &Window, output: Option<&Output>) {
        if let Some(surface) = window.toplevel() {
            let output_resource = output.and_then(|output| {
                self.display_handle
                    .get_client(surface.wl_surface().id())
                    .ok()
                    .and_then(|client| output.client_outputs(&client).next())
            });
            let size =
                output.and_then(|output| self.output_geometry(output).map(|value| value.size));
            set_fullscreen_state(surface, size, output_resource);
        } else if let Some(surface) = window.x11_surface() {
            let _ = surface.set_fullscreen(output.is_some());
        }
    }

    pub fn unset_fullscreen(&mut self, surface: &ToplevelSurface) {
        let Some(window) = self.window_for_surface(surface.wl_surface()).cloned() else {
            set_fullscreen_state(surface, None, None);
            return;
        };
        self.unfullscreen_window(&window);
    }

    pub fn unset_x11_fullscreen(&mut self, surface: &smithay::xwayland::X11Surface) {
        if let Some(window) = self.window_for_x11_surface(surface).cloned() {
            self.unfullscreen_window(&window);
        }
    }

    fn unfullscreen_window(&mut self, window: &Window) {
        for monitor in &mut self.scroller.monitors {
            for workspace in &mut monitor.workspaces {
                if workspace.fullscreen.as_ref() == Some(window) {
                    workspace.fullscreen = None;
                }
            }
        }
        self.set_window_fullscreen(window, None);
        self.relayout(true);
        self.sync_focus();
        tracing::info!("window left fullscreen");
    }

    /// Both branches relayout and refocus themselves, and the redraw arrives with
    /// the client's configure-commit, so `run_action` has nothing left to do.
    fn toggle_fullscreen(&mut self) {
        if self.scroller.focused_scratchpad.is_some() {
            return;
        }
        let Some(window) = self.scroller.focused_mut().and_then(|scroller| {
            let workspace = scroller.active();
            workspace
                .focused
                .and_then(|index| workspace.windows.get(index).cloned())
        }) else {
            return;
        };
        let is_fullscreen = self
            .scroller
            .monitors
            .iter()
            .flat_map(|monitor| &monitor.workspaces)
            .any(|workspace| workspace.fullscreen.as_ref() == Some(&window));
        if is_fullscreen {
            self.unfullscreen_window(&window);
        } else {
            self.fullscreen_managed_window(window);
        }
    }

    fn toggle_maximize(&mut self) -> bool {
        if self.scroller.focused_scratchpad.is_some() {
            return false;
        }
        let window = self
            .scroller
            .active_workspace()
            .and_then(|workspace| workspace.focused_window().cloned());
        window.is_some_and(|window| self.change_maximized(&window, None))
    }

    /// An app asked for this: its own maximize button, or a double click on
    /// its header bar.
    ///
    /// Many apps also ask while they start, because they were maximized when
    /// they last closed. In a tiled layout that would cover everything, so only
    /// a window that is in use already can do it.
    pub(crate) fn maximize_requested(&mut self, window: &Window, maximized: bool) {
        let in_use = self.scroller.focused_scratchpad.is_none()
            && !floating_size(window).is_empty()
            && self
                .scroller
                .active_workspace()
                .is_some_and(|workspace| workspace.focused_window() == Some(window));
        if (in_use || !maximized) && self.change_maximized(window, Some(maximized)) {
            self.relayout(true);
            self.sync_focus();
            crate::drm::redraw(self);
        }
    }

    /// Fills the work area with a window, or puts it back; `None` is whichever
    /// it is not. Reports whether that changed anything.
    fn change_maximized(&mut self, window: &Window, to: Option<bool>) -> bool {
        let Some((monitor_index, workspace)) =
            self.scroller
                .monitors
                .iter()
                .enumerate()
                .find_map(|(index, monitor)| {
                    let holds = |workspace: &&Workspace| workspace.windows.contains(window);
                    Some((index, monitor.workspaces.iter().find(holds)?))
                })
        else {
            return false;
        };
        if workspace.fullscreen.is_some() {
            return false;
        }
        if workspace.is_floating(window) {
            return self.change_snap(monitor_index, window, |now| {
                let full = now == Some(Snap::FULL);
                match to.unwrap_or(!full) {
                    true => Some(Snap::FULL),
                    false if full => None,
                    false => now,
                }
            });
        }
        let own = self
            .scroller
            .manual_floating
            .entry(window.id())
            .or_default();
        let to = to.unwrap_or(!own.maximized);
        std::mem::replace(&mut own.maximized, to) != to
    }

    fn toggle_floating(&mut self) -> bool {
        if self.scroller.focused_scratchpad.is_some() {
            return false;
        }
        let pointer_x = self.pointer().current_location().x;
        let Some(output) = self.scroller.focused_output.clone() else {
            return false;
        };
        let Some(monitor_index) = self.scroller.monitor_index(&output) else {
            return false;
        };
        let Some(window) = self.scroller.monitors[monitor_index]
            .active()
            .focused
            .and_then(|index| {
                self.scroller.monitors[monitor_index]
                    .active()
                    .windows
                    .get(index)
            })
            .cloned()
        else {
            return false;
        };
        if self.scroller.monitors[monitor_index]
            .active()
            .fullscreen
            .is_some()
        {
            return false;
        }

        // Everything floats here already; this fills the screen instead.
        if self.scroller.monitors[monitor_index].active().layout == LayoutMode::Floating {
            return self.change_snap(monitor_index, &window, |now| {
                (now != Some(Snap::FULL)).then_some(Snap::FULL)
            });
        }

        let floating = self.scroller.monitors[monitor_index]
            .active()
            .is_floating(&window);
        let remembered_width = self
            .scroller
            .manual_floating
            .get(&window.id())
            .and_then(|override_| override_.width);
        let monitor = &mut self.scroller.monitors[monitor_index];
        let Some(area) = monitor.work_area() else {
            return false;
        };
        let (width, size, location) = if floating {
            let index = column_insertion_at(monitor.active(), &monitor.space, pointer_x);
            monitor
                .active_mut()
                .tile_at(window.clone(), index, remembered_width);
            (remembered_width, None, None)
        } else {
            let width = monitor.active_mut().remove_from_column(&window).flatten();
            let size = (!window_is_fixed_size(&window)).then_some(default_floating_size(area.size));
            let location =
                centered_rectangle(area, size.unwrap_or_else(|| floating_size(&window))).loc;
            (width, size, Some(location))
        };
        self.scroller.manual_floating.insert(
            window.id(),
            ManualFloating {
                floating: Some(!floating),
                width,
                size,
                location,
                snap: None,
                maximized: false,
            },
        );
        true
    }

    /// Snaps a floating window, or frees it when `next` says `None`. Reports
    /// whether that changed anything.
    fn change_snap(
        &mut self,
        monitor_index: usize,
        window: &Window,
        next: impl FnOnce(Option<Snap>) -> Option<Snap>,
    ) -> bool {
        if window_is_fixed_size(window) {
            return false;
        }
        let geometry = self.scroller.monitors[monitor_index]
            .space
            .element_geometry(window);
        let own = self
            .scroller
            .manual_floating
            .entry(window.id())
            .or_default();
        let snap = next(own.snap);
        if snap == own.snap {
            return false;
        }
        // What it goes back to.
        if own.snap.is_none()
            && let Some(geometry) = geometry
        {
            (own.size, own.location) = (Some(geometry.size), Some(geometry.loc));
        }
        own.snap = snap;
        true
    }

    /// Directional focus and movement in the floating layout: focus goes to the
    /// nearest window that way, and moving a window snaps it to that side.
    fn floating_direction(
        &mut self,
        monitor_index: usize,
        direction: Direction,
        swap: bool,
    ) -> bool {
        let monitor = &self.scroller.monitors[monitor_index];
        let workspace = monitor.active();
        let Some(focused) = workspace.focused_window().cloned() else {
            return false;
        };
        if workspace.fullscreen.is_some() {
            return false;
        }
        if swap {
            let horizontal = matches!(direction, Direction::Left | Direction::Right);
            let delta = if matches!(direction, Direction::Left | Direction::Up) {
                -1
            } else {
                1
            };
            return self.change_snap(monitor_index, &focused, |now| {
                Snap::step(now, horizontal, delta)
            });
        }
        let (windows, geometries): (Vec<_>, Vec<_>) = workspace
            .windows
            .iter()
            .filter_map(|window| Some((window.clone(), monitor.space.element_geometry(window)?)))
            .unzip();
        let Some(target) = windows
            .iter()
            .position(|window| *window == focused)
            .and_then(|current| directional_index(current, direction, &geometries, true))
        else {
            return false;
        };
        self.scroller.monitors[monitor_index]
            .active_mut()
            .focus_window(&windows[target]);
        true
    }

    /// Where the window being dragged over `output` would snap to, relative to
    /// that output.
    pub(crate) fn snap_preview(&self, output: &Output) -> Option<Rectangle<i32, Logical>> {
        let (name, snap) = self.scroller.snap_preview.as_ref()?;
        let monitor = self.scroller.monitor_for(output)?;
        if *name != monitor.name {
            return None;
        }
        let area = monitor.work_area()?;
        let mut rectangle = snap.rectangle(area, &self.config);
        rectangle.loc -= self.output_geometry(output)?.loc;
        Some(rectangle)
    }

    pub fn run_action(&mut self, action: Action) {
        let changed = match action {
            Action::FocusLeft => self.directional_layout_action(true, -1, false),
            Action::FocusRight => self.directional_layout_action(true, 1, false),
            Action::FocusUp => self.directional_layout_action(false, -1, false),
            Action::FocusDown => self.directional_layout_action(false, 1, false),
            Action::SwapLeft => self.directional_layout_action(true, -1, true),
            Action::SwapRight => self.directional_layout_action(true, 1, true),
            Action::SwapUp => self.directional_layout_action(false, -1, true),
            Action::SwapDown => self.directional_layout_action(false, 1, true),
            Action::ConsumeOrExpelLeft | Action::ConsumeOrExpelRight => {
                let delta = if action == Action::ConsumeOrExpelLeft {
                    -1
                } else {
                    1
                };
                self.configured_layout_action(|workspace, config| {
                    if workspace.layout == LayoutMode::MasterStack {
                        workspace.adjust_master_count(delta, &config.master_stack)
                    } else {
                        workspace.layout == LayoutMode::Scrolling
                            && workspace.consume_or_expel(delta)
                    }
                })
            }
            Action::DecreaseMasterCount => self.configured_layout_action(|workspace, config| {
                workspace.adjust_master_count(-1, &config.master_stack)
            }),
            Action::IncreaseMasterCount => self.configured_layout_action(|workspace, config| {
                workspace.adjust_master_count(1, &config.master_stack)
            }),
            Action::CycleColumnWidth => {
                self.configured_layout_action(Workspace::cycle_column_width)
            }
            Action::CycleLayout => {
                let enabled = &self.config.layout.enabled_layouts;
                self.scroller
                    .active_workspace()
                    .is_some_and(|workspace| workspace.cycle_layout(enabled))
            }
            Action::SwitchLayout(layout) => {
                let enabled = &self.config.layout.enabled_layouts;
                self.scroller
                    .active_workspace()
                    .is_some_and(|workspace| workspace.switch_layout(layout, enabled))
            }
            Action::DecreaseColumnWidth => self.configured_layout_action(|workspace, config| {
                workspace.adjust_column_width(config, -0.05)
            }),
            Action::IncreaseColumnWidth => self.configured_layout_action(|workspace, config| {
                workspace.adjust_column_width(config, 0.05)
            }),
            Action::DecreaseRowHeight => self.configured_layout_action(|workspace, config| {
                workspace.adjust_row_height(config, -0.05)
            }),
            Action::IncreaseRowHeight => self.configured_layout_action(|workspace, config| {
                workspace.adjust_row_height(config, 0.05)
            }),
            Action::TabGroupLeft => self.tab_group_direction(-1),
            Action::TabGroupRight => self.tab_group_direction(1),
            Action::PreviousTab => self.layout_action(|workspace| workspace.cycle_tab(-1)),
            Action::NextTab => self.layout_action(|workspace| workspace.cycle_tab(1)),
            // Mouse-only: input starts the grab directly so this never reaches
            // the keyboard action dispatcher.
            Action::TabGroupDrag => false,
            Action::ToggleFloating => self.toggle_floating(),
            Action::MinimizeWindow => {
                let window = self
                    .scroller
                    .focused_mut()
                    .and_then(|scroller| scroller.active().focused_window().cloned());
                if let Some(window) = window {
                    self.minimize_window(&window);
                }
                false
            }
            Action::RestoreMinimized => {
                self.restore_last_minimized();
                false
            }
            Action::CloseWindow => {
                let scratchpad = self
                    .scroller
                    .focused_scratchpad
                    .as_ref()
                    .and_then(|name| self.scroller.scratchpads.get(name))
                    .and_then(|runtime| runtime.window.clone());
                let window = scratchpad.or_else(|| {
                    self.scroller
                        .focused_mut()
                        .and_then(|scroller| scroller.active().focused_window().cloned())
                });
                if let Some(window) = window {
                    close_window(&window);
                }
                false
            }
            Action::ToggleFullscreen => {
                self.toggle_fullscreen();
                false
            }
            Action::ToggleMaximize => self.toggle_maximize(),
            Action::ToggleOverview => {
                self.toggle_overview();
                false
            }
            Action::ToggleScratchpad(index) => {
                self.toggle_scratchpad(index);
                false
            }
            Action::ToggleNumberedScratchpad(index) => {
                self.toggle_numbered_scratchpad(index);
                false
            }
            Action::AssignNumberedScratchpad(index) => {
                self.assign_numbered_scratchpad(index);
                false
            }
            Action::ToggleScratchpadOverview => {
                self.toggle_scratchpad_overview();
                false
            }
            Action::FocusMonitorLeft => self.change_monitor(Direction::Left, false),
            Action::FocusMonitorRight => self.change_monitor(Direction::Right, false),
            Action::FocusMonitorUp => self.change_monitor(Direction::Up, false),
            Action::FocusMonitorDown => self.change_monitor(Direction::Down, false),
            Action::MoveToMonitorLeft => self.change_monitor(Direction::Left, true),
            Action::MoveToMonitorRight => self.change_monitor(Direction::Right, true),
            Action::MoveToMonitorUp => self.change_monitor(Direction::Up, true),
            Action::MoveToMonitorDown => self.change_monitor(Direction::Down, true),
            Action::SwitchWorkspace(workspace) => {
                let idx = self
                    .scroller
                    .focused_output
                    .as_deref()
                    .and_then(|name| {
                        self.scroller
                            .monitors
                            .iter()
                            .position(|monitor| monitor.name == name)
                    })
                    .unwrap_or(0);
                self.switch_workspace(idx, workspace)
            }
            Action::MoveToWorkspace(workspace) => self.move_focused_to_workspace(workspace),
            Action::PreviousWorkspace => self.change_workspace(-1, false),
            Action::NextWorkspace => self.change_workspace(1, false),
            Action::MoveToPreviousWorkspace => self.change_workspace(-1, true),
            Action::MoveToNextWorkspace => self.change_workspace(1, true),
            Action::LaunchCommand(index) => {
                if let Some(command) = self.config.binding_commands.get(index)
                    && let Err(error) =
                        crate::spawn(command, &self.cursor_settings(&self.config.theme))
                {
                    tracing::error!(
                        ?error,
                        program = command.first().map(String::as_str).unwrap_or(""),
                        "failed to launch command"
                    );
                }
                false
            }
            Action::Quit => {
                self.begin_shutdown();
                false
            }
        };
        if self.overview_active()
            && matches!(
                action,
                Action::FocusMonitorLeft
                    | Action::FocusMonitorRight
                    | Action::FocusMonitorUp
                    | Action::FocusMonitorDown
                    | Action::MoveToMonitorLeft
                    | Action::MoveToMonitorRight
                    | Action::MoveToMonitorUp
                    | Action::MoveToMonitorDown
                    | Action::SwitchWorkspace(_)
                    | Action::PreviousWorkspace
                    | Action::NextWorkspace
            )
        {
            self.select_active_workspace();
        }
        if changed {
            self.relayout(true);
            self.sync_focus();
            self.sync_workspace_protocol();
            crate::drm::redraw(self);
        }
    }

    fn layout_action(&mut self, action: impl FnOnce(&mut Workspace) -> bool) -> bool {
        self.scroller.active_workspace().is_some_and(action)
    }

    /// [`Self::layout_action`] for actions whose defaults come from `[layout]`.
    fn configured_layout_action(
        &mut self,
        action: impl FnOnce(&mut Workspace, &LayoutConfig) -> bool,
    ) -> bool {
        let config = &self.config.layout;
        self.scroller
            .active_workspace()
            .is_some_and(|workspace| action(workspace, config))
    }

    fn tab_group_direction(&mut self, delta: i32) -> bool {
        let Some(workspace) = self.scroller.active_workspace() else {
            return false;
        };
        let Some(source) = workspace.focused_window().cloned() else {
            return false;
        };
        if workspace.tab_group_index(&source).is_some() {
            return self.layout_action(|workspace| workspace.group_or_expel_tab(None, delta));
        }
        if !self.directional_layout_action(true, delta, false) {
            return false;
        }
        let target = self
            .scroller
            .active_workspace()
            .and_then(|workspace| workspace.focused)
            .and_then(|index| self.scroller.active_workspace()?.windows.get(index))
            .cloned();
        self.layout_action(|workspace| {
            workspace.focus_window(&source);
            workspace.group_or_expel_tab(target, delta)
        })
    }

    fn directional_layout_action(&mut self, horizontal: bool, delta: i32, swap: bool) -> bool {
        let Some(output) = self.scroller.focused_output.clone() else {
            return false;
        };
        let Some(monitor_index) = self.scroller.monitor_index(&output) else {
            return false;
        };
        let layout = self.scroller.monitors[monitor_index].active().layout;
        let direction = match (horizontal, delta < 0) {
            (true, true) => Direction::Left,
            (true, false) => Direction::Right,
            (false, true) => Direction::Up,
            (false, false) => Direction::Down,
        };
        if layout == LayoutMode::Floating {
            return self.floating_direction(monitor_index, direction, swap);
        }
        if !matches!(layout, LayoutMode::MasterStack | LayoutMode::Dwindle) {
            return self.layout_action(|workspace| {
                if swap {
                    workspace.swap_direction(horizontal, delta)
                } else {
                    workspace.focus_direction(horizontal, delta)
                }
            });
        }
        let monitor = &self.scroller.monitors[monitor_index];
        let workspace = monitor.active();
        if layout == LayoutMode::MasterStack && workspace.fullscreen.is_some() {
            return false;
        }
        let tiled = workspace
            .columns
            .iter()
            .flat_map(|column| column.windows.iter())
            .collect::<Vec<_>>();
        let Some(focused) = workspace.focused_tiled_index() else {
            return false;
        };
        // A maximized tile hides the others, so it is about where they would be.
        let geometries = if workspace
            .maximized(&self.scroller.manual_floating)
            .is_some()
        {
            monitor.work_area().map(|area| {
                tile_placements(workspace, area, workspace.offset, &self.config)
                    .into_iter()
                    .map(|(_, rectangle)| rectangle)
                    .collect::<Vec<_>>()
            })
        } else {
            tiled
                .iter()
                .map(|window| monitor.space.element_geometry(window))
                .collect()
        };
        let master_stack = &self.config.layout.master_stack;
        let Some(target) = geometries.and_then(|geometries| match layout {
            LayoutMode::MasterStack => {
                // Asked in the frame where the master area is on the left.
                let frame = MasterFrame::new(
                    monitor.work_area().unwrap_or_default(),
                    master_stack.position,
                );
                let geometries = geometries
                    .into_iter()
                    .map(|geometry| frame.to_frame(geometry))
                    .collect::<Vec<_>>();
                let frame_horizontal = horizontal != master_stack.position.transposed();
                let frame_delta = if frame_horizontal && master_stack.position.mirrored() {
                    -delta
                } else {
                    delta
                };
                master_neighbor(
                    focused,
                    workspace.effective_master_count(tiled.len(), master_stack),
                    frame_horizontal,
                    frame_delta,
                    &geometries,
                )
            }
            LayoutMode::Dwindle => directional_index(focused, direction, &geometries, true),
            _ => None,
        }) else {
            return false;
        };
        let workspace = self.scroller.monitors[monitor_index].active_mut();
        if swap {
            workspace.swap_tiled_at(target)
        } else {
            workspace.focus_tiled_at(target)
        }
    }

    fn change_monitor(&mut self, direction: Direction, move_window: bool) -> bool {
        self.try_change_monitor(direction, move_window).is_some()
    }

    /// Shows another workspace on a monitor. Returns whether that is a change,
    /// which the caller then has to lay out.
    fn switch_workspace(&mut self, monitor_index: usize, workspace: usize) -> bool {
        // The overview shows a switch in its own way.
        let slide = (!self.overview_visible())
            .then(|| self.config.animations.workspace_slide())
            .flatten();
        let vertical = self.config.animations.workspace_direction == SlideDirection::Vertical;
        let now = self.start_time.elapsed();
        let animations = &mut self.scroller.animations;
        self.scroller
            .monitors
            .get_mut(monitor_index)
            .is_some_and(|monitor| {
                monitor.switch_workspace(workspace, animations, vertical, now, slide)
            })
    }

    fn change_workspace(&mut self, delta: i32, move_window: bool) -> bool {
        let target = {
            let idx = self
                .scroller
                .focused_output
                .as_deref()
                .and_then(|name| {
                    self.scroller
                        .monitors
                        .iter()
                        .position(|monitor| monitor.name == name)
                })
                .unwrap_or(0);
            let Some(scroller) = self.scroller.monitors.get(idx) else {
                return false;
            };
            let target = workspace_neighbor(scroller.active_workspace, delta);
            if !move_window {
                return self.switch_workspace(idx, target);
            }
            target
        };
        self.move_focused_to_workspace(target)
    }

    fn move_focused_to_workspace(&mut self, workspace: usize) -> bool {
        let Some(scroller) = self.scroller.focused_mut() else {
            return false;
        };
        let active = scroller.active_workspace;
        if active == workspace || workspace >= WORKSPACE_COUNT {
            return false;
        }
        let moved = scroller.active().focused.and_then(|index| {
            let window = scroller.active().windows.get(index)?;
            (scroller.active().fullscreen.as_ref() == Some(window)).then(|| window.clone())
        });
        let conflict = moved.is_some() && scroller.workspaces[workspace].fullscreen.is_some();
        let changed = scroller.move_focused_to_workspace(workspace);
        if conflict && let Some(window) = moved {
            self.set_window_fullscreen(&window, None);
        }
        changed
    }

    pub(crate) fn workspace_outputs(&self) -> Vec<(Output, usize)> {
        self.scroller
            .monitors
            .iter()
            .map(|monitor| (monitor.output.clone(), monitor.active_workspace))
            .collect()
    }

    pub(crate) fn activate_workspace(&mut self, output: &str, workspace: usize) {
        if self.overview_active() && workspace < WORKSPACE_COUNT {
            self.scroller.overview = self
                .scroller
                .monitor(output)
                .map(|monitor| OverviewSelection::new(monitor, workspace));
            self.retarget_overview(true);
        }
        let changed = self
            .scroller
            .monitor_index(output)
            .is_some_and(|index| self.switch_workspace(index, workspace));
        if changed {
            self.scroller.focused_output = Some(output.into());
            self.relayout(true);
            self.sync_focus();
            self.sync_workspace_protocol();
            crate::drm::redraw(self);
        }
    }

    fn sync_workspace_protocol(&mut self) {
        self.ipc.touch();
        let active = self
            .scroller
            .monitors
            .iter()
            .map(|monitor| (monitor.name.clone(), monitor.active_workspace))
            .collect::<Vec<_>>();
        for (output, workspace) in active {
            self.workspace_state.set_active(&output, workspace);
        }
    }

    fn try_change_monitor(&mut self, direction: Direction, move_window: bool) -> Option<()> {
        let current = self.scroller.focused_output.clone()?;
        let geometries = self.output_geometries();
        let target = directional_neighbor(&current, direction, &geometries)?;
        let mut moved_fullscreen = None;

        if move_window {
            let target_has_fullscreen = self
                .scroller
                .monitor(&target)?
                .active()
                .fullscreen
                .is_some();
            let mut group = self.scroller.monitor_mut(&current)?.take_focused_group()?;
            let fullscreen = group.fullscreen.clone();
            if target_has_fullscreen {
                group.fullscreen = None;
            }
            let target_scroller = self.scroller.monitor_mut(&target)?;
            target_scroller.active_mut().add_group(group);
            if let Some(window) = fullscreen {
                if target_has_fullscreen {
                    self.set_window_fullscreen(&window, None);
                } else {
                    moved_fullscreen = Some(window);
                }
            }
        }
        if let Some(window) = moved_fullscreen {
            let output = self.scroller.monitor(&target)?.output.clone();
            self.set_window_fullscreen(&window, Some(&output));
        }
        self.scroller.focused_output = Some(target.clone());
        self.relayout(true);
        self.sync_focus();

        if let Some((_, geometry)) = geometries.iter().find(|(name, _)| name == &target) {
            let location = geometry.loc.to_f64() + geometry.size.to_f64() / 2.0;
            let pointer = self.pointer();
            pointer.motion(
                self,
                self.surface_under(location),
                &smithay::input::pointer::MotionEvent {
                    location,
                    serial: SERIAL_COUNTER.next_serial(),
                    time: smithay::backend::input::InputTime::from_millis(
                        self.start_time.elapsed().as_millis() as u32,
                    ),
                },
            );
            pointer.frame(self);
        }
        Some(())
    }

    pub fn nearest_output(&self, removed: &str) -> Option<String> {
        let geometries = self.output_geometries();
        let (_, source) = geometries.iter().find(|(name, _)| name == removed)?;
        let source = center(*source);
        geometries
            .iter()
            .filter(|(name, _)| name != removed)
            .min_by_key(|(_, geometry)| {
                let target = center(*geometry);
                let dx = target.x - source.x;
                let dy = target.y - source.y;
                dx * dx + dy * dy
            })
            .map(|(name, _)| name.clone())
    }

    pub(super) fn output_geometries(&self) -> Vec<(String, Rectangle<i32, Logical>)> {
        self.scroller
            .monitors
            .iter()
            .filter_map(|monitor| {
                monitor
                    .space
                    .output_geometry(&monitor.output)
                    .map(|geometry| (monitor.name.clone(), geometry))
            })
            .collect()
    }

    /// Geometry of the output the pointer should treat as current: the focused
    /// one, else the first. Split out so the absolute-motion path, which runs on
    /// every event, does not have to build the whole name/geometry vector.
    pub fn focused_output_geometry(&self) -> Option<Rectangle<i32, Logical>> {
        let focused = self.scroller.focused_output.as_deref();
        // Falls through to the first monitor that *has* geometry, not simply the
        // first monitor: a suspended output is unmapped from its space, and the
        // pointer still has to land somewhere.
        let mut mapped = self
            .scroller
            .monitors
            .iter()
            .filter_map(|monitor| {
                let geometry = monitor.space.output_geometry(&monitor.output)?;
                Some((monitor.name.as_str(), geometry))
            })
            .peekable();
        let first = mapped.peek().map(|(_, geometry)| *geometry);
        mapped
            .find(|(name, _)| Some(*name) == focused)
            .map(|(_, geometry)| geometry)
            .or(first)
    }

    /// Output rectangles without their names, for callers that only need geometry.
    /// `output_geometries` clones a `String` per output, and the pointer path runs
    /// on every motion event.
    pub fn output_rects(&self) -> impl Iterator<Item = Rectangle<i32, Logical>> + '_ {
        self.scroller
            .monitors
            .iter()
            .filter_map(|monitor| monitor.space.output_geometry(&monitor.output))
    }

    pub fn output_geometry(&self, output: &Output) -> Option<Rectangle<i32, Logical>> {
        let monitor = self.scroller.monitor_for(output)?;
        monitor.space.output_geometry(&monitor.output)
    }

    pub fn reposition_output(&mut self, output: &Output, position: Point<i32, Logical>) {
        let Some(monitor) = self
            .scroller
            .monitors
            .iter_mut()
            .find(|monitor| monitor.output == *output)
        else {
            return;
        };
        monitor.space.map_output(&monitor.output, position);
        monitor
            .output
            .change_current_state(None, None, None, Some(position));
    }

    pub fn outputs(&self) -> Vec<Output> {
        self.scroller
            .monitors
            .iter()
            .map(|monitor| monitor.output.clone())
            .collect()
    }

    pub fn default_output(&self) -> Option<Output> {
        self.scroller
            .focused_output
            .as_deref()
            .and_then(|name| self.scroller.monitor(name))
            .or_else(|| self.scroller.monitors.first())
            .map(|monitor| monitor.output.clone())
    }

    pub fn space_for_output(&self, output: &Output) -> Option<&Space<Window>> {
        self.scroller
            .monitor_for(output)
            .map(|monitor| &monitor.space)
    }

    /// The windows on `output` while its workspaces slide, front to back, and
    /// where to draw them on it. `None` while nothing slides.
    pub(crate) fn sliding_windows(
        &self,
        output: &Output,
    ) -> Option<Vec<(Window, Point<i32, Logical>)>> {
        let monitor = self.scroller.monitor_for(output)?;
        let slide = monitor.slide.as_ref()?;
        let origin = monitor.space.output_geometry(output)?.loc;
        let gone = slide.windows.iter().rev().map(|(window, _)| window);
        // A fullscreen window hides the rest of its workspace.
        let hidden = |window: &Window| {
            [monitor.active(), &monitor.workspaces[slide.from]]
                .iter()
                .any(|workspace| {
                    workspace.windows.contains(window)
                        && workspace.fullscreen.as_ref().is_some_and(|full| full != window)
                })
        };
        Some(
            monitor
                .space
                .elements()
                .rev()
                // One that came along to the new workspace is drawn there.
                .chain(gone.filter(|window| monitor.space.element_location(window).is_none()))
                .filter(|window| !hidden(window))
                .filter_map(|window| {
                    let drawn = monitor.drawn_geometry(window)?.loc;
                    Some((window.clone(), drawn - origin - window.geometry().loc))
                })
                .collect(),
        )
    }

    /// Computes the visible overview workspace cards for `monitor` / `output`.
    /// Every window an output draws or previews.
    fn windows_on(&self, output: &Output) -> impl Iterator<Item = Window> {
        self.space_for_output(output)
            .into_iter()
            .flat_map(|space| space.elements().cloned())
            .chain(self.overview_inactive_windows(output))
    }

    /// Whether `output`'s focused window is its workspace's only tiled window
    /// under `appearance.smart_gaps`, and so wears no focus ring.
    pub fn focused_window_is_lone(&self, output: &Output) -> bool {
        if !self.config.appearance.smart_gaps {
            return false;
        }
        let Some(monitor) = self.scroller.monitor_for(output) else {
            return false;
        };
        let workspace = monitor.active();
        if workspace.layout == LayoutMode::Floating {
            return workspace
                .focused_window()
                .and_then(|window| self.scroller.manual_floating.get(&window.id()))
                .is_some_and(|own| own.snap == Some(Snap::FULL))
                && self.scroller.focused_scratchpad.is_none();
        }
        // A visible scratchpad holds the focus over the workspace beneath it.
        let scratchpad_focused = self
            .scroller
            .focused_scratchpad
            .as_ref()
            .and_then(|name| self.scroller.scratchpads.get(name))
            .is_some_and(|runtime| runtime.visible);
        !scratchpad_focused
            && (workspace.tiled_count() == 1
                || workspace
                    .maximized(&self.scroller.manual_floating)
                    .is_some())
            && workspace
                .focused_window()
                .is_some_and(|window| !workspace.is_floating(window))
    }

    pub fn focused_window_render_state(
        &self,
        output: &Output,
    ) -> Option<(Rectangle<i32, Logical>, Id)> {
        let monitor = self.scroller.monitor_for(output)?;
        if self.scroller.focused_output.as_deref() != Some(monitor.name.as_str()) {
            return None;
        }
        let window = self.focused_window_on(monitor)?;
        let mut frame = self.window_frame(monitor, window)?;
        frame.loc += monitor.slide_of(window).unwrap_or_default();
        Some((frame, Id::from_wayland_resource(&window_surface(window)?)))
    }

    /// The window with the focus while `monitor` has it: a scratchpad before the workspace.
    fn focused_window_on<'a>(&'a self, monitor: &'a Scroller) -> Option<&'a Window> {
        self.scroller
            .focused_scratchpad
            .as_ref()
            .and_then(|name| self.scroller.scratchpads.get(name))
            .filter(|runtime| runtime.visible && runtime.output.as_deref() == Some(&monitor.name))
            .and_then(|runtime| runtime.window.as_ref())
            .or_else(|| {
                let workspace = monitor.active();
                workspace.windows.get(workspace.focused?)
            })
    }

    /// Where a window is, together with its bar.
    fn window_frame(&self, monitor: &Scroller, window: &Window) -> Option<Rectangle<i32, Logical>> {
        let client = monitor.space.element_geometry(window)?;
        Some(if has_bar(monitor.active(), window, &self.config) {
            bar_outer_rectangle(client, bar_height(&self.config))
        } else {
            client
        })
    }

    /// The monitor under the pointer, and the visible part of every window on
    /// the monitors, topmost first and in their monitor's own coordinates.
    pub fn window_geometry(&self) -> (Option<String>, Vec<crate::ipc::WindowGeometry>) {
        let pointer = self
            .monitor_at(self.pointer().current_location())
            .map(|monitor| monitor.name.clone());
        let mut windows = Vec::new();
        if self.session_locked() || self.overview_visible() {
            return (pointer, windows);
        }
        for monitor in &self.scroller.monitors {
            let Some(screen) = monitor.space.output_geometry(&monitor.output) else {
                continue;
            };
            let focused = self
                .focused_window_on(monitor)
                .filter(|_| self.scroller.focused_output.as_deref() == Some(&monitor.name));
            let fullscreen = monitor.active().fullscreen.as_ref();
            for window in monitor.space.elements().rev() {
                // Only a scratchpad shows above a fullscreen window.
                let frame = if fullscreen == Some(window) {
                    aspect_fit(window.geometry(), screen.size).map(|placement| {
                        let mut target = placement.target.to_i32_round();
                        target.loc += screen.loc;
                        target
                    })
                } else if fullscreen.is_some() && !self.is_scratchpad_window(window) {
                    None
                } else {
                    self.window_frame(monitor, window)
                };
                let Some(shown) = frame.and_then(|frame| frame.intersection(screen)) else {
                    continue;
                };
                if shown.is_empty() {
                    continue;
                }
                windows.push(crate::ipc::WindowGeometry {
                    id: window.id(),
                    output: monitor.name.clone(),
                    focused: focused == Some(window),
                    x: shown.loc.x - screen.loc.x,
                    y: shown.loc.y - screen.loc.y,
                    w: shown.size.w,
                    h: shown.size.h,
                });
            }
        }
        (pointer, windows)
    }

    pub fn fullscreen_window(&self, output: &Output) -> Option<&Window> {
        self.scroller
            .monitor_for(output)?
            .active()
            .fullscreen
            .as_ref()
    }

    pub(crate) fn renders_fullscreen(&self, output: &Output) -> bool {
        if self.overview_visible() {
            return false;
        }
        let Some(monitor) = self.scroller.monitor_for(output) else {
            return false;
        };
        if monitor.active().fullscreen.is_none() || monitor.slide.is_some() {
            return false;
        }
        let name = monitor.name.as_str();
        !self
            .scroller
            .scratchpads
            .values()
            .any(|runtime| runtime.visible && runtime.output.as_deref() == Some(name))
    }

    pub fn x11_override_windows(&self, output: &Output) -> Vec<(Window, Point<i32, Logical>)> {
        let Some(monitor) = self.scroller.monitor_for(output) else {
            return Vec::new();
        };
        let Some(output_location) = monitor.space.output_geometry(output).map(|value| value.loc)
        else {
            return Vec::new();
        };
        monitor
            .space
            .elements()
            .filter(|window| {
                window
                    .x11_surface()
                    .is_some_and(|surface| surface.is_override_redirect())
            })
            .filter_map(|window| {
                monitor
                    .space
                    .element_location(window)
                    .map(|location| (window.clone(), location - output_location))
            })
            .collect()
    }

    /// Output-relative geometry and effective opacity for every window that is
    /// rendering on `output`, keyed by the render element id of its root
    /// surface.
    ///
    /// Built once per frame rather than answered per element. It used to be the
    /// latter, which meant walking every window on every workspace of every
    /// monitor for each of the frame's elements - and doing the whole walk
    /// twice over for the elements that are not windows at all, like layer
    /// surfaces and the cursor.
    ///
    /// Subsurfaces appear too, marked `subsurface`, so they are clipped to the
    /// window like the root is. Chromium draws its frame in subsurfaces that
    /// reach past its window geometry; left unclipped, they cover the focus
    /// ring.
    // `Id` hashes by the render element's identity - a `wl_resource` id or an
    // allocation - which never changes. The interior mutability clippy sees is
    // in the object it points at, not in what the hash is taken from.
    #[allow(clippy::mutable_key_type)]
    pub(crate) fn window_render_states(&self, output: &Output) -> HashMap<Id, WindowRenderState> {
        let Some(monitor) = self.scroller.monitor_for(output) else {
            return HashMap::new();
        };
        let Some(screen) = monitor.space.output_geometry(output) else {
            return HashMap::new();
        };
        let output_location = screen.loc;
        let now = self.start_time.elapsed();
        let opacity = self.config.appearance.window_opacity();
        let workspace = monitor.active();

        // Four kinds of window can be on screen here: the active workspace's
        // own, those of one sliding away, a scratchpad shown on this output,
        // and a window being dragged.
        let leaving = monitor.slide.iter().flat_map(|slide| {
            let home = &monitor.workspaces[slide.from];
            slide.windows.iter().map(move |(window, _)| (window, home))
        });
        let scratchpads = self
            .scroller
            .scratchpads
            .values()
            .filter(|runtime| {
                runtime.visible && runtime.output.as_deref() == Some(monitor.name.as_str())
            })
            .filter_map(|runtime| runtime.window.as_ref());
        let dragged = self.dragged_from_elsewhere(monitor);

        let mut states = HashMap::with_capacity(workspace.windows.len() * 2 + 4);
        for (window, home) in workspace
            .windows
            .iter()
            .map(|window| (window, workspace))
            .chain(leaving)
            .chain(scratchpads.map(|window| (window, workspace)))
            .chain(dragged)
        {
            let Some(root) = window_surface(window) else {
                continue;
            };
            let element = Id::from_wayland_resource(&root);
            let Some(mut client) = monitor.drawn_geometry(window) else {
                continue;
            };
            client.loc -= output_location;
            let frame = if has_bar(home, window, &self.config) {
                bar_outer_rectangle(client, bar_height(&self.config))
            } else {
                client
            };
            let fade = self
                .scroller
                .animations
                .get(&window.id())
                .map_or(1.0, |animation| animation.opacity(now));
            let clip = monitor
                .slide_of(window)
                .map(|by| Rectangle::new(by, screen.size));
            // Fullscreen windows are opaque, and sliding does not change that.
            let solid = clip.is_some() && home.fullscreen.as_ref() == Some(window);
            let state = WindowRenderState {
                client,
                frame,
                opacity: if solid { 1.0 } else { opacity * fade },
                subsurface: false,
                clip,
            };
            states.insert(element, state);
            let subsurface = WindowRenderState {
                subsurface: true,
                ..state
            };
            with_surface_tree_downward(
                &root,
                (),
                |_, _, _| TraversalAction::DoChildren(()),
                |surface, _, _| {
                    if *surface != root {
                        states.insert(Id::from_wayland_resource(surface), subsurface);
                    }
                },
                |_, _, _| true,
            );
        }
        states
    }

    pub fn window_for_surface(&self, surface: &WlSurface) -> Option<&Window> {
        self.find_window(|window| window_surface(window).as_ref() == Some(surface))
    }

    pub fn window_for_x11_surface(
        &self,
        surface: &smithay::xwayland::X11Surface,
    ) -> Option<&Window> {
        self.find_window(|window| window.x11_surface() == Some(surface))
    }

    pub(crate) fn capture_output_for_window(&self, window: &Window) -> Option<Output> {
        if let Some(output) = self
            .scratchpad_name_for_window(window)
            .and_then(|name| self.scroller.scratchpads.get(&name))
            .and_then(|runtime| runtime.output.as_deref())
            .and_then(|output| self.scroller.monitor(output))
            .map(|monitor| monitor.output.clone())
        {
            return Some(output);
        }
        if self.is_scratchpad_window(window) {
            // Hidden, or never shown yet.
            return self
                .scroller
                .monitors
                .first()
                .map(|monitor| monitor.output.clone());
        }
        self.scroller.monitors.iter().find_map(|monitor| {
            monitor
                .workspaces
                .iter()
                .any(|workspace| workspace.windows.contains(window))
                .then(|| monitor.output.clone())
        })
    }

    pub(crate) fn capture_window_location(&self, window: &Window) -> Option<Point<i32, Logical>> {
        self.scroller
            .monitors
            .iter()
            .find_map(|monitor| monitor.space.element_location(window))
    }

    /// Mapped windows first, then every workspace: a window on an inactive
    /// workspace belongs to no space.
    fn find_window(&self, predicate: impl Fn(&Window) -> bool) -> Option<&Window> {
        self.scroller
            .scratchpads
            .values()
            .filter_map(|runtime| runtime.window.as_ref())
            .find(|window| predicate(window))
            .or_else(|| {
                self.scroller
                    .monitors
                    .iter()
                    .flat_map(|monitor| monitor.space.elements())
                    .find(|window| predicate(window))
                    .or_else(|| {
                        self.scroller
                            .monitors
                            .iter()
                            .flat_map(|monitor| &monitor.workspaces)
                            .flat_map(|workspace| &workspace.windows)
                            .find(|window| predicate(window))
                    })
            })
            .or_else(|| {
                self.scroller
                    .minimized
                    .iter()
                    .map(|minimized| &minimized.window)
                    .find(|window| predicate(window))
            })
    }

    pub(crate) fn iter_outputs(&self) -> impl Iterator<Item = &Output> {
        self.scroller.monitors.iter().map(|monitor| &monitor.output)
    }

    pub fn window_location(&self, surface: &WlSurface) -> Option<Point<i32, Logical>> {
        let window = self.window_for_surface(surface)?;
        self.capture_window_location(window)
    }

    pub fn window_under(&self, position: Point<f64, Logical>) -> Option<Window> {
        if self.session_locked() {
            return None;
        }
        let monitor = self.monitor_at(position)?;
        let geometry = monitor.space.output_geometry(&monitor.output)?;
        let local = position - geometry.loc.to_f64();
        // Nothing reaches through an overlay, such as the one that selects a screenshot region.
        let layers = layer_map_for_output(&monitor.output);
        if layers
            .layer_under(smithay::wayland::shell::wlr_layer::Layer::Overlay, local)
            .and_then(|layer| {
                let location = layers.layer_geometry(layer)?.loc;
                layer.surface_under(local - location.to_f64(), WindowSurfaceType::ALL)
            })
            .is_some()
        {
            return None;
        }
        drop(layers);
        if let Some(window) = self.bar_window_at(position) {
            return Some(window);
        }
        if let Some((window, _)) = monitor.space.element_under(position)
            && self.is_scratchpad_window(window)
        {
            return Some(window.clone());
        }
        if let Some(window) = monitor.active().fullscreen.as_ref() {
            return aspect_fit(window.geometry(), geometry.size)
                .filter(|placement| placement.target.contains(local))
                .map(|_| window.clone());
        }
        monitor
            .space
            .element_under(position)
            .map(|(window, _)| window.clone())
    }

    pub fn keyboard_layer_under(&self, position: Point<f64, Logical>) -> Option<WlSurface> {
        if self.session_locked() {
            return None;
        }
        let monitor = self.monitor_at(position)?;
        let geometry = monitor.space.output_geometry(&monitor.output)?;
        let local = position - geometry.loc.to_f64();
        let layers = layer_map_for_output(&monitor.output);
        let mut layer =
            layers.layer_under(smithay::wayland::shell::wlr_layer::Layer::Overlay, local);
        if layer.is_none() && monitor.active().fullscreen.is_none() {
            layer = layers.layer_under(smithay::wayland::shell::wlr_layer::Layer::Top, local);
        }
        let layer = layer.filter(|layer| layer.can_receive_keyboard_focus())?;
        let location = layers.layer_geometry(layer)?.loc;
        layer
            .surface_under(local - location.to_f64(), WindowSurfaceType::ALL)
            .map(|_| layer.wl_surface().clone())
    }

    pub fn surface_under(
        &self,
        position: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        if self.session_locked() {
            return self.lock_surface_under(position);
        }
        let monitor = self.monitor_at(position)?;
        let output_geometry = monitor.space.output_geometry(&monitor.output)?;
        let local = position - output_geometry.loc.to_f64();
        let layers = layer_map_for_output(&monitor.output);
        let layer_surface = |layer: &smithay::desktop::LayerSurface| {
            let layer_location = layers.layer_geometry(layer)?.loc;
            layer
                .surface_under(local - layer_location.to_f64(), WindowSurfaceType::ALL)
                .map(|(surface, offset)| {
                    (
                        surface,
                        (offset + layer_location + output_geometry.loc).to_f64(),
                    )
                })
        };
        use smithay::wayland::shell::wlr_layer::Layer;
        let overlay = layers
            .layer_under(Layer::Overlay, local)
            .and_then(layer_surface);
        let top = layers
            .layer_under(Layer::Top, local)
            .and_then(layer_surface);
        let scratchpad = monitor
            .space
            .element_under(position)
            .filter(|(window, _)| self.is_scratchpad_window(window))
            .and_then(|(window, location)| {
                window
                    .surface_under(position - location.to_f64(), WindowSurfaceType::ALL)
                    .map(|(surface, offset)| (surface, (offset + location).to_f64()))
            });
        if let Some(window) = monitor.active().fullscreen.as_ref() {
            return overlay.or(scratchpad).or_else(|| {
                let placement = aspect_fit(window.geometry(), output_geometry.size)?;
                if !placement.target.contains(local) {
                    return None;
                }
                let source_point = placement.source_point(local);
                window
                    .surface_under(source_point, WindowSurfaceType::ALL)
                    .map(|(surface, offset)| {
                        let surface_point = source_point - offset.to_f64();
                        (surface, position - surface_point)
                    })
            });
        }
        if overlay.is_none()
            && top.is_none()
            && (self.uncovered_resize_handle_at(position).is_some()
                || self.uncovered_title_bar_at(position).is_some())
        {
            return None;
        }
        overlay
            .or(top)
            .or_else(|| {
                monitor
                    .space
                    .element_under(position)
                    .and_then(|(window, location)| {
                        window
                            .surface_under(position - location.to_f64(), WindowSurfaceType::ALL)
                            .map(|(surface, offset)| (surface, (offset + location).to_f64()))
                    })
            })
            .or_else(|| {
                layers
                    .layer_under(Layer::Bottom, local)
                    .or_else(|| layers.layer_under(Layer::Background, local))
                    .and_then(layer_surface)
            })
    }

    fn monitor_index_at(&self, position: Point<f64, Logical>) -> Option<usize> {
        self.scroller.monitors.iter().position(|monitor| {
            monitor
                .space
                .output_geometry(&monitor.output)
                .is_some_and(|geometry| geometry.to_f64().contains(position))
        })
    }

    fn monitor_at(&self, position: Point<f64, Logical>) -> Option<&Scroller> {
        self.monitor_index_at(position)
            .map(|index| &self.scroller.monitors[index])
    }

    /// The monitor whose active workspace holds `window`.
    fn monitor_showing(&self, window: &Window) -> Option<&Scroller> {
        self.scroller
            .monitors
            .iter()
            .find(|monitor| monitor.active().windows.contains(window))
    }

    pub fn relayout(&mut self, reveal_focus: bool) {
        self.relayout_with_animation(reveal_focus, true);
    }

    fn relayout_with_animation(&mut self, reveal_focus: bool, animate: bool) {
        self.relayout_monitors(None, reveal_focus, animate);
    }

    fn relayout_monitor_with_animation(
        &mut self,
        monitor_index: usize,
        reveal_focus: bool,
        animate: bool,
    ) {
        self.relayout_monitors(Some(monitor_index), reveal_focus, animate);
    }

    fn relayout_monitors(
        &mut self,
        only_monitor: Option<usize>,
        reveal_focus: bool,
        animate: bool,
    ) {
        if only_monitor.is_none() {
            let enabled_layouts = &self.config.layout.enabled_layouts;
            let default_layout = self.config.layout.default;
            for workspace in self
                .scroller
                .monitors
                .iter_mut()
                .flat_map(|monitor| &mut monitor.workspaces)
                .chain(&mut self.scroller.parked)
            {
                if !workspace.layout_chosen && workspace.layout != default_layout {
                    workspace.layout = default_layout;
                    workspace.offset = 0;
                }
                if !enabled_layouts.contains(&workspace.layout) {
                    workspace.layout = enabled_layouts[0];
                    workspace.offset = 0;
                }
            }
        }
        // Keyed by index rather than name: the geometry has to be collected up
        // front to release the borrow, and re-finding each monitor by name
        // afterwards costs a lock and an allocation per monitor per pass.
        let work_areas = self
            .scroller
            .monitors
            .iter()
            .enumerate()
            .filter(|(index, _)| only_monitor.is_none_or(|target| target == *index))
            .filter_map(|(index, monitor)| {
                let output = monitor.space.output_geometry(&monitor.output)?;
                let zone = layer_map_for_output(&monitor.output).non_exclusive_zone();
                Some((index, output, work_area(output, zone)))
            })
            .collect::<Vec<_>>();
        // Resolved before the mutable borrows below, which run to the end of
        // the loop.
        let duration = animate.then(|| self.animation_duration()).flatten();
        let now = self.start_time.elapsed();
        self.scroller.resize_anchor = None;
        let manual_floating = &mut self.scroller.manual_floating;
        let unsized_windows = &mut self.scroller.unsized_windows;
        let animations = &mut self.scroller.animations;
        let focused_output = self.scroller.focused_output.clone();
        let monitors = &mut self.scroller.monitors;
        for (index, output_geometry, geometry) in work_areas {
            let Some(monitor) = monitors.get_mut(index) else {
                continue;
            };
            let reveal_output =
                should_reveal_output(reveal_focus, focused_output.as_deref(), &monitor.name);
            let duration = duration.filter(|_| !std::mem::take(&mut monitor.switched));
            let Scroller {
                space,
                workspaces,
                active_workspace,
                ..
            } = monitor;
            let workspace = &mut workspaces[*active_workspace];
            let floats = workspace.layout == LayoutMode::Floating;
            if floats {
                // A group's windows would lie exactly on top of each other.
                workspace.dissolve_tab_groups();
            }
            if floats && workspace.laid_out != LayoutMode::Floating {
                // Windows stay where the tiled layout had them, unless they
                // have floated here before.
                for window in &workspace.windows {
                    let own = manual_floating.entry(window.id()).or_default();
                    if own.size.is_none()
                        && own.location.is_none()
                        && let Some(mut geometry) = space.element_geometry(window)
                        && !geometry.is_empty()
                        && workspace.fullscreen.as_ref() != Some(window)
                    {
                        if let Some(motion) = animations.get(&window.id()) {
                            geometry.loc = motion.to;
                        }
                        own.size = (!window_is_fixed_size(window)).then_some(geometry.size);
                        own.location = Some(geometry.loc);
                    }
                }
            }
            workspace.laid_out = workspace.layout;
            if floats {
                for window in &workspace.windows {
                    if let Some(own) = manual_floating.get_mut(&window.id())
                        && std::mem::take(&mut own.maximized)
                    {
                        let size = default_floating_size(geometry.size);
                        own.size = Some(size);
                        own.location = Some(centered_rectangle(geometry, size).loc);
                        own.snap = Some(Snap::FULL);
                    }
                }
            } else {
                workspace.settle_maximized(manual_floating);
            }
            let maximized = workspace.maximized(manual_floating).cloned();
            for window in &workspace.windows {
                let snapped = || {
                    workspace.is_floating(window)
                        && manual_floating
                            .get(&window.id())
                            .is_some_and(|own| own.snap == Some(Snap::FULL))
                };
                set_maximized_state(window, maximized.as_ref() == Some(window) || snapped());
            }
            // Windows with a bar above them, which comes out of their tile.
            let barred = workspace
                .windows
                .iter()
                .filter(|window| has_bar(workspace, window, &self.config))
                .map(Window::id)
                .collect::<HashSet<_>>();
            let bar = bar_height(&self.config);
            for window in workspace.tab_groups.iter().flat_map(|group| {
                group
                    .windows
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| *index != group.active)
                    .map(|(_, window)| window)
            }) {
                space.unmap_elem(window);
            }
            let floating_locations = workspace
                .windows
                .iter()
                .filter(|window| workspace.is_floating(window))
                .filter_map(|window| {
                    space
                        .element_location(window)
                        .map(|location| (window.id(), location))
                })
                .collect::<HashMap<_, _>>();
            let tiled = workspace
                .columns
                .iter()
                .flat_map(|column| column.windows.iter().cloned())
                .collect::<Vec<_>>();
            workspace.sync_layout_sizes(tiled.len());
            let mut placements = if workspace.layout == LayoutMode::Scrolling {
                let (gap, widths) = column_widths(
                    &workspace.columns,
                    geometry.size,
                    self.config.layout.scrolling.column_width,
                    workspace_gap(workspace, &self.config),
                    lone_full_width(&self.config),
                );
                workspace.offset = viewport_offset(
                    workspace.offset,
                    workspace.focused_column(),
                    &widths,
                    geometry.size.w,
                    gap,
                    self.config.layout.scrolling.center_focused_column && animate && reveal_output,
                    reveal_output,
                );
                place_columns(&workspace.columns, geometry, &widths, gap, workspace.offset)
            } else {
                workspace.offset = 0;
                let mut cuts = Vec::new();
                let rects = layout_rectangles_with_cuts(
                    workspace,
                    geometry,
                    tiled.len(),
                    workspace_gap(workspace, &self.config),
                    &self.config.layout,
                    Some(&mut cuts),
                );
                if workspace.layout == LayoutMode::Dwindle {
                    workspace.dwindle_vertical = cuts;
                }
                rects
                    .into_iter()
                    .zip(tiled)
                    .map(|(rectangle, window)| (window, rectangle))
                    .collect()
            };
            if let Some(maximized) = &maximized {
                // Hidden rather than covered: they would show through a
                // window that is not opaque, and in the gaps around it.
                for (window, _) in placements.extract_if(.., |(window, _)| window != maximized) {
                    space.unmap_elem(&window);
                    animations.remove(&window.id());
                }
                for (_, rectangle) in &mut placements {
                    *rectangle = Snap::FULL.rectangle(geometry, &self.config);
                }
            }
            let mut floating = workspace
                .windows
                .iter()
                .filter(|window| workspace.is_floating(window))
                .cloned()
                .collect::<Vec<_>>();
            // Placing a window raises it, so they are placed from the bottom of
            // the stack up; new ones go on top.
            floating.sort_by_key(|window| {
                space
                    .elements()
                    .position(|placed| placed == window)
                    .unwrap_or(usize::MAX)
            });
            {
                // Sizes the window, then glides it from wherever it currently sits.
                let mut place = |window: &Window,
                                 rectangle: Rectangle<i32, Logical>,
                                 client_sized: bool,
                                 fresh: bool| {
                    configure_window(window, rectangle, client_sized);
                    let current = space.element_location(window).filter(|_| !fresh);
                    let position = start_motion(
                        animations,
                        window.id(),
                        current,
                        rectangle.loc,
                        now,
                        duration,
                    );
                    space.map_element(window.clone(), position, false);
                };

                for (window, rectangle) in &placements {
                    let rectangle = if workspace.fullscreen.as_ref() == Some(window) {
                        output_geometry
                    } else if barred.contains(&window.id()) {
                        bar_client_rectangle(*rectangle, bar)
                    } else {
                        *rectangle
                    };
                    place(window, rectangle, false, false);
                }
                for window in &floating {
                    let fullscreen = workspace.fullscreen.as_ref() == Some(window);
                    let override_ = manual_floating.get(&window.id()).copied();
                    // Whatever place it got before it had a size was a guess.
                    let fresh = unsized_windows.remove(&window.id());
                    let size = floating_size(window);
                    if size.is_empty() {
                        unsized_windows.insert(window.id());
                    }
                    let current = floating_locations
                        .get(&window.id())
                        .copied()
                        .filter(|_| !fresh);
                    let mut rectangle = if fullscreen {
                        output_geometry
                    } else {
                        floating_rectangle(
                            window,
                            geometry,
                            if barred.contains(&window.id()) {
                                bar
                            } else {
                                0
                            },
                            override_.as_ref(),
                            current,
                            &self.config,
                        )
                    };
                    let own_place = override_.is_some_and(|own| own.location.is_some());
                    if floats && !fullscreen && !own_place {
                        // A new window steps aside from those already there.
                        if current.is_none() {
                            let taken = |at: Point<i32, Logical>| {
                                floating_locations.iter().any(|(id, other)| {
                                    *id != window.id()
                                        && (other.x - at.x).abs() < 8
                                        && (other.y - at.y).abs() < 8
                                })
                            };
                            for _ in 0..floating_locations.len() {
                                if !taken(rectangle.loc) {
                                    break;
                                }
                                rectangle.loc = constrain_window(
                                    geometry,
                                    rectangle.size,
                                    rectangle.loc + Point::from((32, 32)),
                                );
                            }
                        }
                        // From here on it stays there.
                        if !size.is_empty() {
                            let own = manual_floating.entry(window.id()).or_default();
                            own.location = Some(rectangle.loc);
                            own.size = (!window_is_fixed_size(window)).then_some(rectangle.size);
                        }
                    }
                    let sized =
                        override_.is_some_and(|own| own.size.is_some() || own.snap.is_some());
                    place(window, rectangle, !fullscreen && !sized, fresh);
                }
            }
            if workspace.layout == LayoutMode::Monocle
                && let Some(window) = workspace
                    .focused_window()
                    .filter(|window| !workspace.is_floating(window))
            {
                space.raise_element(window, false);
            }
            for window in floating {
                space.raise_element(&window, false);
            }
            if floats
                && reveal_output
                && let Some(focused) = workspace.focused_window()
            {
                space.raise_element(focused, false);
                // Its dialogs stay in front of it.
                for window in &workspace.windows {
                    let parent = window.toplevel().and_then(|surface| surface.parent());
                    if parent.is_some() && parent == window_surface(focused) {
                        space.raise_element(window, false);
                    }
                }
            }
        }
        let scratchpad_placements = self
            .scroller
            .scratchpads
            .iter()
            .filter_map(|(name, runtime)| {
                let window = runtime.window.clone()?;
                let output = runtime.output.clone()?;
                let rectangle = runtime
                    .visible
                    .then(|| self.scratchpad_rectangle(name, &output))??;
                Some((output, window, rectangle))
            })
            .collect::<Vec<_>>();
        for (output, window, rectangle) in scratchpad_placements {
            set_maximized_state(&window, false);
            configure_window(&window, rectangle, false);
            if !self.scroller.animations.contains_key(&window.id())
                && let Some(monitor) = self.scroller.monitor_mut(&output)
            {
                monitor.space.map_element(window, rectangle.loc, true);
            }
        }
        let ordered = self
            .scroller
            .scratchpad_order
            .iter()
            .filter_map(|name| {
                let runtime = self.scroller.scratchpads.get(name)?;
                Some((
                    runtime.output.clone()?,
                    runtime.window.clone()?,
                    runtime.visible,
                ))
            })
            .collect::<Vec<_>>();
        for (output, window, visible) in ordered {
            if visible && let Some(monitor) = self.scroller.monitor_mut(&output) {
                monitor.space.raise_element(&window, false);
            }
        }
    }

    /// How long a motion should take, or `None` when animation is off - which
    /// `start_motion` reads as "go straight there".
    fn animation_duration(&self) -> Option<Duration> {
        self.config
            .animations
            .active()
            .then_some(self.config.animations.duration)
    }

    /// Re-maps every animating window at its position for the current instant.
    /// Progress comes from absolute time, so calling this repeatedly within one
    /// frame - once per output, and again per screencopy capture - is a no-op
    /// beyond the first.
    pub fn advance_animations(&mut self) {
        let now = self.start_time.elapsed();
        for monitor in &mut self.scroller.monitors {
            monitor.slide.take_if(|slide| !slide.advance(now));
        }
        if self.scroller.animations.is_empty() {
            return;
        }
        let mut animations = std::mem::take(&mut self.scroller.animations);
        for monitor in &mut self.scroller.monitors {
            let moved = monitor.workspaces[monitor.active_workspace]
                .windows
                .iter()
                .filter_map(|window| {
                    let animation = animations.get(&window.id())?;
                    Some((window.clone(), animation.position(now)))
                })
                .collect::<Vec<_>>();
            for (window, position) in moved {
                // Mapping it again would also raise it, over the floating windows that keep still.
                monitor.space.relocate_element(&window, position);
            }
        }
        let scratchpads = self
            .scroller
            .scratchpads
            .iter()
            .filter_map(|(name, runtime)| {
                let window = runtime.window.clone()?;
                let output = runtime.output.clone()?;
                let animation = animations.get(&window.id())?;
                Some((
                    name.clone(),
                    window,
                    output,
                    animation.position(now),
                    runtime.hiding,
                ))
            })
            .collect::<Vec<_>>();
        for (_, window, output, position, _) in &scratchpads {
            if let Some(monitor) = self.scroller.monitor_mut(output)
                && monitor.space.element_location(window) != Some(*position)
            {
                monitor.space.map_element(window.clone(), *position, true);
                monitor.space.raise_element(window, false);
            }
        }
        let hidden = scratchpads
            .into_iter()
            .filter_map(|(name, window, output, _, hiding)| {
                (hiding
                    && animations
                        .get(&window.id())
                        .is_some_and(|value| value.finished(now)))
                .then_some((name, window, output))
            })
            .collect::<Vec<_>>();
        let visibility_changed = !hidden.is_empty();
        animations.retain(|_, animation| !animation.finished(now));
        for (name, window, output) in hidden {
            if let Some(monitor) = self.scroller.monitor_mut(&output) {
                monitor.space.unmap_elem(&window);
            }
            if let Some(runtime) = self.scroller.scratchpads.get_mut(&name) {
                runtime.visible = false;
                runtime.hiding = false;
            }
        }
        self.scroller.animations = animations;
        if visibility_changed {
            self.ipc.touch();
        }
    }

    /// Whether anything on screen is still moving, so the backend keeps queueing
    /// repaints. The overview tweens count: without them the transition would
    /// stall on the first frame that produced no damage.
    #[allow(dead_code)]
    pub fn animations_active(&self) -> bool {
        let now = self.start_time.elapsed();
        !self.scroller.animations.is_empty()
            || self.scroller.monitors.iter().any(|m| m.slide.is_some())
            || !self.scroller.overview_zoom.finished(now)
            || !self.scroller.overview_scroll.finished(now)
            || !self.scroller.overview_pan.finished(now)
    }

    /// Whether anything visible on `output` is still animating. Scoping this per
    /// output avoids driving empty-frame repaint timers on idle sibling monitors.
    pub fn animations_active_on(&self, output: &Output) -> bool {
        let now = self.start_time.elapsed();
        if !self.scroller.overview_zoom.finished(now)
            || !self.scroller.overview_scroll.finished(now)
            || !self.scroller.overview_pan.finished(now)
        {
            return true;
        }
        let Some(monitor) = self.scroller.monitor_for(output) else {
            return false;
        };
        if monitor.slide.is_some() {
            return true;
        }
        if self.scroller.animations.is_empty() {
            return false;
        }
        if monitor.workspaces[monitor.active_workspace]
            .windows
            .iter()
            .any(|w| self.scroller.animations.contains_key(&w.id()))
        {
            return true;
        }
        let name = monitor.name.as_str();
        self.scroller.scratchpads.values().any(|runtime| {
            runtime.output.as_deref() == Some(name)
                && runtime
                    .window
                    .as_ref()
                    .is_some_and(|w| self.scroller.animations.contains_key(&w.id()))
        })
    }

}

fn close_window(window: &Window) {
    if let Some(surface) = window.toplevel() {
        surface.send_close();
    } else if let Some(surface) = window.x11_surface()
        && let Err(error) = surface.close()
    {
        tracing::debug!(?error, "failed to close X11 window");
    }
}

fn window_surface(window: &Window) -> Option<WlSurface> {
    window
        .toplevel()
        .map(|surface| surface.wl_surface().clone())
        .or_else(|| {
            window
                .x11_surface()
                .and_then(|surface| surface.wl_surface())
        })
}

fn wayland_should_float(surface: &ToplevelSurface) -> bool {
    let (min_size, max_size, dialog) = with_states(surface.wl_surface(), |states| {
        let mut cached = states.cached_state.get::<SurfaceCachedState>();
        let cached = cached.current();
        let dialog = states
            .data_map
            .get::<XdgToplevelSurfaceData>()
            .map(|data| {
                data.lock().unwrap_or_else(|e| e.into_inner()).dialog_hint
                    != ToplevelDialogHint::Unknown
            })
            .unwrap_or(false);
        (cached.min_size, cached.max_size, dialog)
    });
    surface.parent().is_some() || dialog || fixed_size(min_size, max_size)
}

fn x11_should_float(surface: &smithay::xwayland::X11Surface) -> bool {
    let dialog_type = x11_dialog_type(surface.window_type());
    dialog_type
        || surface.is_modal()
        || surface.is_transient_for().is_some()
        || surface
            .min_size()
            .zip(surface.max_size())
            .is_some_and(|(min_size, max_size)| fixed_size(min_size, max_size))
}

fn x11_dialog_type(window_type: Option<WmWindowType>) -> bool {
    matches!(
        window_type,
        Some(WmWindowType::Dialog | WmWindowType::Splash | WmWindowType::Utility)
    )
}

fn fixed_size(min_size: Size<i32, Logical>, max_size: Size<i32, Logical>) -> bool {
    min_size.w > 0 && min_size.h > 0 && min_size == max_size
}

fn floating_size(window: &Window) -> Size<i32, Logical> {
    window
        .x11_surface()
        .map(|surface| surface.last_configure().size)
        .unwrap_or_else(|| window.geometry().size)
}

/// The smallest and largest size the app asked for; zero is no limit.
fn size_hints(window: &Window) -> (Size<i32, Logical>, Size<i32, Logical>) {
    if let Some(surface) = window.toplevel() {
        return with_states(surface.wl_surface(), |states| {
            let mut cached = states.cached_state.get::<SurfaceCachedState>();
            let cached = cached.current();
            (cached.min_size, cached.max_size)
        });
    }
    window
        .x11_surface()
        .map_or_else(Default::default, |surface| {
            (
                surface.min_size().unwrap_or_default(),
                surface.max_size().unwrap_or_default(),
            )
        })
}

fn window_is_fixed_size(window: &Window) -> bool {
    let (minimum, maximum) = size_hints(window);
    fixed_size(minimum, maximum)
}

/// The smallest and largest size a window can be dragged to.
fn resize_limits(window: &Window) -> (Size<i32, Logical>, Size<i32, Logical>) {
    let (minimum, maximum) = size_hints(window);
    let smallest = Size::from((
        minimum.w.max(MIN_FLOATING_WIDTH),
        minimum.h.max(MIN_ROW_HEIGHT),
    ));
    let limit = |asked: i32, least: i32| {
        if asked > 0 {
            asked.max(least)
        } else {
            i32::MAX
        }
    };
    let largest = (limit(maximum.w, smallest.w), limit(maximum.h, smallest.h)).into();
    (smallest, largest)
}

fn configure_window(window: &Window, rectangle: Rectangle<i32, Logical>, client_sized: bool) {
    if let Some(surface) = window.toplevel() {
        surface.with_pending_state(|state| state.size = (!client_sized).then_some(rectangle.size));
        if surface.is_initial_configure_sent() {
            surface.send_pending_configure();
        }
    } else if let Some(surface) = window.x11_surface() {
        let result = if surface.sync_request_supported() {
            surface.configure_with_sync(rectangle, None)
        } else {
            surface.configure(rectangle)
        };
        if let Err(error) = result {
            tracing::warn!(?error, "failed to configure X11 window");
        }
    }
}

/// Tells the app, so that its button offers the way back. A Wayland window
/// hears it with its next size.
fn set_maximized_state(window: &Window, maximized: bool) {
    if let Some(surface) = window.toplevel() {
        surface.with_pending_state(|state| {
            if maximized {
                state.states.set(xdg_toplevel::State::Maximized);
            } else {
                state.states.unset(xdg_toplevel::State::Maximized);
            }
        });
    } else if let Some(surface) = window.x11_surface()
        && surface.is_maximized() != maximized
        && let Err(error) = surface.set_maximized(maximized)
    {
        tracing::warn!(?error, "failed to update the X11 maximized state");
    }
}

fn set_fullscreen_state(
    surface: &ToplevelSurface,
    size: Option<Size<i32, Logical>>,
    output: Option<smithay::reexports::wayland_server::protocol::wl_output::WlOutput>,
) {
    surface.with_pending_state(|state| {
        if size.is_some() {
            state.states.set(xdg_toplevel::State::Fullscreen);
        } else {
            state.states.unset(xdg_toplevel::State::Fullscreen);
        }
        state.size = size;
        state.fullscreen_output = output;
    });
    if surface.is_initial_configure_sent() {
        surface.send_pending_configure();
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct FitPlacement {
    source: Rectangle<f64, Logical>,
    target: Rectangle<f64, Logical>,
    scale: f64,
}

impl FitPlacement {
    fn source_point(&self, target_point: Point<f64, Logical>) -> Point<f64, Logical> {
        let point = target_point - self.target.loc;
        self.source.loc + Point::<f64, Logical>::from((point.x / self.scale, point.y / self.scale))
    }
}

fn aspect_fit(source: Rectangle<i32, Logical>, target: Size<i32, Logical>) -> Option<FitPlacement> {
    if source.size.w <= 0 || source.size.h <= 0 || target.w <= 0 || target.h <= 0 {
        return None;
    }
    let source = source.to_f64();
    let target = target.to_f64();
    let scale = (target.w / source.size.w).min(target.h / source.size.h);
    let size = source.size * scale;
    let location = ((target.w - size.w) / 2.0, (target.h - size.h) / 2.0).into();
    Some(FitPlacement {
        source,
        target: Rectangle::new(location, size),
        scale,
    })
}

fn directional_neighbor(
    current: &str,
    direction: Direction,
    geometries: &[(String, Rectangle<i32, Logical>)],
) -> Option<String> {
    let current = geometries.iter().position(|(name, _)| name == current)?;
    let rectangles = geometries
        .iter()
        .map(|(_, geometry)| *geometry)
        .collect::<Vec<_>>();
    directional_index(current, direction, &rectangles, false)
        .map(|index| geometries[index].0.clone())
}

fn directional_index(
    current: usize,
    direction: Direction,
    geometries: &[Rectangle<i32, Logical>],
    prefer_aligned: bool,
) -> Option<usize> {
    let source_geometry = *geometries.get(current)?;
    let source = center(source_geometry);
    geometries
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != current)
        .filter_map(|(index, geometry)| {
            let target = center(*geometry);
            let (primary, secondary) = match direction {
                Direction::Left => (source.x - target.x, (source.y - target.y).abs()),
                Direction::Right => (target.x - source.x, (source.y - target.y).abs()),
                Direction::Up => (source.y - target.y, (source.x - target.x).abs()),
                Direction::Down => (target.y - source.y, (source.x - target.x).abs()),
            };
            let aligned = match direction {
                Direction::Left | Direction::Right => {
                    geometry.loc.y < source_geometry.loc.y + source_geometry.size.h
                        && source_geometry.loc.y < geometry.loc.y + geometry.size.h
                }
                Direction::Up | Direction::Down => {
                    geometry.loc.x < source_geometry.loc.x + source_geometry.size.w
                        && source_geometry.loc.x < geometry.loc.x + geometry.size.w
                }
            };
            (primary > 0).then_some((
                usize::from(prefer_aligned && !aligned),
                primary as i64 * primary as i64 + secondary as i64 * secondary as i64,
                index,
            ))
        })
        .min_by_key(|(alignment, score, _)| (*alignment, *score))
        .map(|(_, _, index)| index)
}

fn center(rectangle: Rectangle<i32, Logical>) -> Point<i32, Logical> {
    rectangle.loc + rectangle.size / 2
}

fn default_floating_size(size: Size<i32, Logical>) -> Size<i32, Logical> {
    ((size.w / 2).max(1), (size.h / 2).max(1)).into()
}

fn master_neighbor(
    focused: usize,
    master_count: usize,
    horizontal: bool,
    delta: i32,
    geometries: &[Rectangle<i32, Logical>],
) -> Option<usize> {
    let source = center(*geometries.get(focused)?);
    let master_count = master_count.min(geometries.len());
    let in_master = focused < master_count;
    let range = if horizontal {
        match (in_master, delta.signum()) {
            (true, 1) => master_count..geometries.len(),
            (false, -1) => 0..master_count,
            _ => return None,
        }
    } else if in_master {
        0..master_count
    } else {
        master_count..geometries.len()
    };
    range
        .filter(|index| *index != focused)
        .filter_map(|index| {
            let target = center(geometries[index]);
            if !horizontal && (target.y - source.y).signum() != delta.signum() {
                return None;
            }
            Some((index, (target.y - source.y).abs()))
        })
        .min_by_key(|(_, distance)| *distance)
        .map(|(index, _)| index)
}

fn centered_rectangle(
    area: Rectangle<i32, Logical>,
    size: Size<i32, Logical>,
) -> Rectangle<i32, Logical> {
    Rectangle::new(area.loc + (area.size - size) / 2, size)
}

fn constrain_window(
    area: Rectangle<i32, Logical>,
    size: Size<i32, Logical>,
    location: Point<i32, Logical>,
) -> Point<i32, Logical> {
    let max: Point<i32, Logical> = (
        area.loc.x + (area.size.w - size.w).max(0),
        area.loc.y + (area.size.h - size.h).max(0),
    )
        .into();
    (
        location.x.clamp(area.loc.x, max.x),
        location.y.clamp(area.loc.y, max.y),
    )
        .into()
}

/// Lets a window hang off the sides and the bottom of `area`, as long as enough
/// of it is left to drag it back by. Its top, where its bar is, stays in.
fn reachable_location(
    area: Rectangle<i32, Logical>,
    size: Size<i32, Logical>,
    location: Point<i32, Logical>,
) -> Point<i32, Logical> {
    let grip = (size.w.min(MIN_FLOATING_WIDTH), size.h.min(MIN_ROW_HEIGHT));
    let right = area.loc.x + area.size.w - grip.0;
    let bottom = area.loc.y + area.size.h - grip.1;
    (
        location.x.min(right).max(area.loc.x + grip.0 - size.w),
        location.y.min(bottom).max(area.loc.y),
    )
        .into()
}

/// Where the tiles of `workspace` sit in `area`, with their bars.
fn tile_placements(
    workspace: &Workspace,
    area: Rectangle<i32, Logical>,
    offset: i32,
    config: &Config,
) -> Vec<(Window, Rectangle<i32, Logical>)> {
    let tiled = workspace
        .columns
        .iter()
        .flat_map(|column| column.windows.iter().cloned())
        .collect::<Vec<_>>();
    if workspace.layout == LayoutMode::Scrolling {
        let (gap, widths) = column_widths(
            &workspace.columns,
            area.size,
            config.layout.scrolling.column_width,
            workspace_gap(workspace, config),
            lone_full_width(config),
        );
        place_columns(&workspace.columns, area, &widths, gap, offset)
    } else {
        layout_rectangles(
            workspace,
            area,
            tiled.len(),
            workspace_gap(workspace, config),
            &config.layout,
        )
        .into_iter()
        .zip(tiled)
        .map(|(rectangle, window)| (window, rectangle))
        .collect()
    }
}

/// Which of the `marked` tiles stays maximized. It ends when another tile gets
/// the focus, which would otherwise be behind it, and moves along with the tab
/// of a group. A dialog or another floating window (`None`) leaves it.
fn keep_maximized(
    marked: &[usize],
    focused: Option<usize>,
    grouped: impl Fn(usize) -> bool,
) -> Option<usize> {
    match focused {
        Some(id) => marked
            .iter()
            .any(|other| *other == id || grouped(*other))
            .then_some(id),
        None => marked.first().copied(),
    }
}

fn work_area(
    output: Rectangle<i32, Logical>,
    non_exclusive_zone: Rectangle<i32, Logical>,
) -> Rectangle<i32, Logical> {
    Rectangle::new(output.loc + non_exclusive_zone.loc, non_exclusive_zone.size)
}


fn should_reveal_output(reveal_focus: bool, focused_output: Option<&str>, output: &str) -> bool {
    reveal_focus && focused_output == Some(output)
}

#[cfg(test)]
mod tests;
