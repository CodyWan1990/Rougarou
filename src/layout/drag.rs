//! Pointer-driven window manipulation: moving and resizing floating windows,
//! dragging tiles between columns and monitors, dragging tab groups, and
//! dragging the dividers between tiles.
//!
//! Every one of these begins in [`Rougarou::begin_mouse_operation`], is carried by
//! [`Rougarou::update_mouse_operation`], and ends in
//! [`Rougarou::finish_mouse_operation`].

use smithay::{
    input::pointer::CursorIcon,
    reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::ResizeEdge,
    wayland::shell::xdg::ToplevelSurface,
};

use super::*;

/// How far the pointer travels before a press on a titlebar becomes a move,
/// in logical pixels. Below it the press is a click.
pub(super) const TITLE_DRAG_THRESHOLD: f64 = 6.0;
/// The most time between two presses on a titlebar that still makes a
/// double-click, in milliseconds.
const DOUBLE_CLICK_MS: u32 = 400;

impl Rougarou {
    /// A left press on a bar, its window already focused. Returns the grab to
    /// start when the press may turn into a drag.
    pub(crate) fn press_title_bar(
        &mut self,
        window: Window,
        part: BarPart,
        time: u32,
    ) -> Option<MouseOperation> {
        match part {
            BarPart::Close => {
                self.run_action(Action::CloseWindow);
                None
            }
            BarPart::Minimize => {
                self.minimize_window(&window);
                None
            }
            BarPart::Float => {
                self.run_action(Action::ToggleFloating);
                None
            }
            // A tab only selects; its group moves with the tab-group drag.
            BarPart::Title if self.in_tab_group(&window) => None,
            BarPart::Title => {
                let previous = self.scroller.last_title_press.replace((window.id(), time));
                if previous.is_some_and(|(id, at)| {
                    id == window.id() && time.wrapping_sub(at) <= DOUBLE_CLICK_MS
                }) {
                    self.scroller.last_title_press = None;
                    self.run_action(Action::ToggleFloating);
                    return None;
                }
                Some(MouseOperation::PressTitle { window })
            }
        }
    }

    fn in_tab_group(&self, window: &Window) -> bool {
        self.scroller.monitors.iter().any(|monitor| {
            monitor.active().windows.contains(window)
                && monitor.active().tab_group_index(window).is_some()
        })
    }

    /// A titlebar always moves its window, never resizes it: a floating window
    /// follows the pointer, a tiled one becomes the drag preview Super+drag
    /// gives.
    fn begin_titlebar_move(
        &mut self,
        window: Window,
        location: Point<f64, Logical>,
    ) -> Option<MouseOperation> {
        let monitor = self.monitor_showing(&window)?;
        let workspace = monitor.active();
        if workspace.fullscreen.is_some() {
            return None;
        }
        if workspace.is_floating(&window) {
            return Some(MouseOperation::MoveFloating {
                initial_location: monitor.space.element_location(&window)?,
                window,
            });
        }
        self.begin_tiled_drag(window, location, false)
    }

    /// An app asked to move its window - a drag on its own header bar.
    pub(crate) fn app_move_operation(
        &mut self,
        surface: &ToplevelSurface,
        location: Point<f64, Logical>,
    ) -> Option<MouseOperation> {
        let window = self
            .find_window(|window| window.toplevel() == Some(surface))?
            .clone();
        self.begin_titlebar_move(window, location)
    }

    /// An app asked to resize its window from `edges`. Only a floating window
    /// can be: the layout sizes tiles.
    pub(crate) fn app_resize_operation(
        &mut self,
        surface: &ToplevelSurface,
        edges: ResizeEdge,
    ) -> Option<MouseOperation> {
        let window = self
            .find_window(|window| window.toplevel() == Some(surface))?
            .clone();
        let x = match edges {
            ResizeEdge::Left | ResizeEdge::TopLeft | ResizeEdge::BottomLeft => {
                Some(FloatingEdge::Start)
            }
            ResizeEdge::Right | ResizeEdge::TopRight | ResizeEdge::BottomRight => {
                Some(FloatingEdge::End)
            }
            _ => None,
        };
        let y = match edges {
            ResizeEdge::Top | ResizeEdge::TopLeft | ResizeEdge::TopRight => {
                Some(FloatingEdge::Start)
            }
            ResizeEdge::Bottom | ResizeEdge::BottomLeft | ResizeEdge::BottomRight => {
                Some(FloatingEdge::End)
            }
            _ => None,
        };
        self.resize_operation(&window, (x, y))
    }

    /// Drag these edges of a floating window or a scratchpad. `None` for a tile
    /// and for a window of a fixed size.
    pub(crate) fn resize_operation(
        &self,
        window: &Window,
        (x, y): ResizeEdges,
    ) -> Option<MouseOperation> {
        if (x.is_none() && y.is_none()) || window_is_fixed_size(window) {
            return None;
        }
        if let Some(name) = self.scratchpad_name_for_window(window) {
            let output = self.scroller.scratchpads.get(&name)?.output.as_deref()?;
            let monitor = self.scroller.monitor(output)?;
            return Some(MouseOperation::ResizeScratchpad {
                name,
                initial_geometry: monitor.space.element_geometry(window)?,
                x,
                y,
            });
        }
        let monitor = self.monitor_showing(window)?;
        let workspace = monitor.active();
        if workspace.fullscreen.is_some() || !workspace.is_floating(window) {
            return None;
        }
        Some(MouseOperation::ResizeFloating {
            window: window.clone(),
            initial_geometry: monitor.space.element_geometry(window)?,
            x,
            y,
        })
    }

    /// The floating window or scratchpad whose border is under `position`, and
    /// the edges a press there drags. Nothing on a maximized one, whose edges
    /// belong to its buttons and scrollbars.
    pub(crate) fn resize_handle_at(
        &self,
        position: Point<f64, Logical>,
    ) -> Option<(Window, ResizeEdges)> {
        self.uncovered_resize_handle_at(position)
            .filter(|_| !self.shell_covers(position))
    }

    /// Like [`Rougarou::uncovered_title_bar_at`], for callers that already hold
    /// Smithay's layer-map lock.
    pub(super) fn uncovered_resize_handle_at(
        &self,
        position: Point<f64, Logical>,
    ) -> Option<(Window, ResizeEdges)> {
        if self.session_locked() || self.overview_visible() {
            return None;
        }
        let monitor = self.monitor_at(position)?;
        let workspace = monitor.active();
        if workspace.fullscreen.is_some() {
            return None;
        }
        for window in monitor.space.elements().rev() {
            let Some(client) = monitor.space.element_geometry(window) else {
                continue;
            };
            // A menu may reach past the border.
            let origin = client.loc - window.geometry().loc;
            if window
                .surface_under(position - origin.to_f64(), WindowSurfaceType::POPUP)
                .is_some()
            {
                return None;
            }
            let frame = self.window_frame(monitor, window)?;
            let floats = workspace.windows.contains(window)
                && workspace.is_floating(window)
                && !self.scroller.fills_screen(window);
            if let Some(edges) = border_edges(position, frame)
                && (floats || self.is_scratchpad_window(window))
                && !window_is_fixed_size(window)
            {
                return Some((window.clone(), edges));
            }
            if frame.to_f64().contains(position) {
                return None;
            }
        }
        None
    }

    pub(crate) fn begin_mouse_operation(
        &mut self,
        window: Window,
        location: Point<f64, Logical>,
    ) -> Option<MouseOperation> {
        if let Some(name) = self.scratchpad_name_for_window(&window) {
            let runtime = self.scroller.scratchpads.get(&name)?;
            let output = runtime.output.as_deref()?;
            let monitor = self.scroller.monitor(output)?;
            let geometry = monitor.space.element_geometry(&window)?;
            let edges = floating_resize_edges(location, geometry, 8);
            if let Some(resize) = self.resize_operation(&window, edges) {
                return Some(resize);
            }
            return Some(MouseOperation::MoveScratchpad {
                name,
                initial_location: geometry.loc,
            });
        }
        let monitor = self.monitor_showing(&window)?;
        let workspace = monitor.active();
        if workspace.fullscreen.is_some() {
            return None;
        }
        if workspace.is_floating(&window) {
            let geometry = monitor.space.element_geometry(&window)?;
            let edges = floating_resize_edges(location, geometry, 8);
            if let Some(resize) = self.resize_operation(&window, edges) {
                return Some(resize);
            }
            return Some(MouseOperation::MoveFloating {
                initial_location: monitor.space.element_location(&window)?,
                window,
            });
        }
        // It has no edge that borders on another tile.
        if workspace
            .maximized(&self.scroller.manual_floating)
            .is_some()
        {
            return self.begin_tiled_drag(window, location, false);
        }
        if workspace.layout != LayoutMode::Scrolling {
            if let Some(operation) =
                self.begin_layout_resize(monitor, workspace, window.clone(), location, 8)
            {
                return Some(operation);
            }
            return self.begin_tiled_drag(window, location, false);
        }
        let geometry = monitor.space.element_geometry(&window)?;
        let column = workspace
            .columns
            .iter()
            .find(|column| column.windows.contains(&window))?;
        let row = column.windows.iter().position(|item| item == &window)?;
        let column_edge = column_edge(location.x, geometry, 8);
        let row_edge = row_boundary(location.y, geometry, row, column.windows.len(), 8);
        // A lone window held at full width has no column edge to drag.
        let full_width = lone_full_width(&self.config) && is_lone_window(&workspace.columns);
        let x = column_edge
            .filter(|_| !full_width)
            .map(|(edge, _)| AxisResize::Column {
                edge,
                initial_width: column
                    .width
                    .unwrap_or(self.config.layout.scrolling.column_width),
                initial_offset: workspace.offset,
            });
        let y = row_edge.and_then(|(boundary, _)| {
            let initial_heights = column
                .windows
                .iter()
                .map(|window| {
                    monitor
                        .space
                        .element_geometry(window)
                        .map(|geometry| f64::from(geometry.size.h))
                })
                .collect::<Option<Vec<_>>>()?;
            Some(AxisResize::Rows {
                master: false,
                start: 0,
                boundary,
                initial_heights,
            })
        });
        if x.is_some() || y.is_some() {
            return Some(MouseOperation::ResizeTiled { window, x, y });
        }
        self.begin_tiled_drag(window, location, false)
    }

    /// Resize `window` from anywhere inside it (used by Super+right-click),
    /// picking the nearest corner for floating/scratchpad windows or the
    /// nearest tile edges/dividers for tiled windows.
    pub(crate) fn begin_mouse_resize(
        &mut self,
        window: Window,
        location: Point<f64, Logical>,
    ) -> Option<MouseOperation> {
        if let Some(name) = self.scratchpad_name_for_window(&window) {
            let runtime = self.scroller.scratchpads.get(&name)?;
            let output = runtime.output.as_deref()?;
            let monitor = self.scroller.monitor(output)?;
            let geometry = monitor.space.element_geometry(&window)?;
            let edges = quadrant_resize_edges(location, geometry);
            return self.resize_operation(&window, edges);
        }
        let monitor = self.monitor_showing(&window)?;
        let workspace = monitor.active();
        if workspace.fullscreen.is_some() {
            return None;
        }
        if workspace.is_floating(&window) {
            let geometry = monitor.space.element_geometry(&window)?;
            let edges = quadrant_resize_edges(location, geometry);
            return self.resize_operation(&window, edges);
        }
        if workspace
            .maximized(&self.scroller.manual_floating)
            .is_some()
        {
            return None;
        }
        if workspace.layout != LayoutMode::Scrolling {
            return self.begin_layout_resize(monitor, workspace, window, location, i32::MAX);
        }
        let geometry = monitor.space.element_geometry(&window)?;
        let column = workspace
            .columns
            .iter()
            .find(|column| column.windows.contains(&window))?;
        let row = column.windows.iter().position(|item| item == &window)?;
        let column_edge = column_edge(location.x, geometry, i32::MAX);
        let row_edge = row_boundary(location.y, geometry, row, column.windows.len(), i32::MAX);
        let full_width = lone_full_width(&self.config) && is_lone_window(&workspace.columns);
        let x = column_edge
            .filter(|_| !full_width)
            .map(|(edge, _)| AxisResize::Column {
                edge,
                initial_width: column
                    .width
                    .unwrap_or(self.config.layout.scrolling.column_width),
                initial_offset: workspace.offset,
            });
        let y = row_edge.and_then(|(boundary, _)| {
            let initial_heights = column
                .windows
                .iter()
                .map(|window| {
                    monitor
                        .space
                        .element_geometry(window)
                        .map(|geometry| f64::from(geometry.size.h))
                })
                .collect::<Option<Vec<_>>>()?;
            Some(AxisResize::Rows {
                master: false,
                start: 0,
                boundary,
                initial_heights,
            })
        });
        (x.is_some() || y.is_some()).then_some(MouseOperation::ResizeTiled { window, x, y })
    }

    fn begin_tiled_drag(
        &mut self,
        window: Window,
        location: Point<f64, Logical>,
        tab_group: bool,
    ) -> Option<MouseOperation> {
        // Held, it is a tile again, and shows the others to drop it on.
        if let Some(own) = self.scroller.manual_floating.get_mut(&window.id())
            && std::mem::take(&mut own.maximized)
        {
            self.relayout_with_animation(false, false);
        }
        let monitor_index = self.scroller.monitor_index_holding(&window)?;
        let monitor = &self.scroller.monitors[monitor_index];
        let origin_workspace = monitor.active_workspace;
        let origin_geometry = monitor.space.element_geometry(&window)?;
        let preview_size = drag_preview_size(origin_geometry.size);
        let grab_offset = drag_grab_offset(location, origin_geometry);
        let area = monitor.work_area()?;
        let preview_location =
            constrain_window(area, preview_size, (location - grab_offset).to_i32_round());
        configure_window(
            &window,
            Rectangle::new(preview_location, preview_size),
            false,
        );
        let monitor = &mut self.scroller.monitors[monitor_index];
        monitor
            .space
            .map_element(window.clone(), preview_location, true);
        monitor.space.raise_element(&window, false);
        self.scroller.animations.remove(&window.id());
        self.scroller.drag_preview = Some(window.id());
        Some(MouseOperation::MoveTiled {
            window,
            tab_group,
            origin_output: monitor.name.clone(),
            origin_workspace,
            origin_geometry,
            preview_size,
            grab_offset,
        })
    }

    pub(crate) fn begin_tab_group_drag(
        &mut self,
        window: Window,
        location: Point<f64, Logical>,
    ) -> Option<MouseOperation> {
        let tiled = self.scroller.monitors.iter().any(|monitor| {
            let workspace = monitor.active();
            workspace.fullscreen.is_none() && !workspace.is_floating(&window)
        });
        tiled.then(|| self.begin_tiled_drag(window, location, true))?
    }

    fn begin_layout_resize(
        &self,
        monitor: &Scroller,
        workspace: &Workspace,
        window: Window,
        location: Point<f64, Logical>,
        margin: i32,
    ) -> Option<MouseOperation> {
        let area = monitor.work_area()?;
        let tiled = workspace
            .columns
            .iter()
            .flat_map(|column| column.windows.iter())
            .collect::<Vec<_>>();
        let index = tiled.iter().position(|candidate| *candidate == &window)?;
        let gap = effective_gap(
            workspace_gap(workspace, &self.config),
            area.size.w,
            area.size,
        );
        let inner = inset_rectangle(area, gap);
        match workspace.layout {
            LayoutMode::Dwindle => {
                let config = &self.config.layout.dwindle;
                let cuts = dwindle_cuts(inner, tiled.len(), gap, &workspace.dwindle_ratios, config);
                let (vertical, horizontal) = dwindle_dividers_at(&cuts, location, margin);
                let split = |hit: DividerHit| AxisResize::Split {
                    target: LayoutResizeTarget::Dwindle(hit.split),
                    initial_ratio: workspace
                        .dwindle_ratios
                        .get(hit.split)
                        .copied()
                        .flatten()
                        .unwrap_or(config.split_ratio),
                    length: hit.length,
                    reversed: false,
                };
                (vertical.is_some() || horizontal.is_some()).then(|| MouseOperation::ResizeTiled {
                    window,
                    x: vertical.map(split),
                    y: horizontal.map(split),
                })
            }
            LayoutMode::MasterStack if !tiled.is_empty() => {
                // Worked out with the master area on the left (see `MasterFrame`),
                // then handed back on the axes the output actually has.
                let config = &self.config.layout.master_stack;
                let frame = MasterFrame::new(inner, config.position);
                let inner = frame.area();
                let pointer = frame.point_to_frame(location);
                let master_count = workspace.effective_master_count(tiled.len(), config);
                let ratio = workspace.master_ratio(config);
                let split = (master_count < tiled.len())
                    .then(|| {
                        let (master, stack) = split_rectangle(inner, true, ratio, gap);
                        divider_distance(pointer, master, stack, true, margin).map(|_| {
                            AxisResize::Split {
                                target: LayoutResizeTarget::Master,
                                initial_ratio: ratio,
                                length: split_length(inner, true, gap),
                                // With the master area on the right or at the
                                // bottom, dragging towards it shrinks it.
                                reversed: config.position.mirrored(),
                            }
                        })
                    })
                    .flatten();
                let range = if index < master_count {
                    0..master_count
                } else {
                    master_count..tiled.len()
                };
                let frame_geometry = |window: &Window| {
                    monitor
                        .space
                        .element_geometry(window)
                        .map(|geometry| frame.to_frame(geometry))
                };
                let row = frame_geometry(&window).and_then(|geometry| {
                    row_boundary(pointer.y, geometry, index - range.start, range.len(), margin)
                });
                let rows = row.and_then(|(boundary, _)| {
                    let initial_heights = tiled[range.clone()]
                        .iter()
                        .map(|window| {
                            frame_geometry(window).map(|geometry| f64::from(geometry.size.h))
                        })
                        .collect::<Option<Vec<_>>>()?;
                    Some(AxisResize::Rows {
                        master: true,
                        start: range.start,
                        boundary,
                        initial_heights,
                    })
                });
                let (x, y) = if config.position.transposed() {
                    (rows, split)
                } else {
                    (split, rows)
                };
                (x.is_some() || y.is_some()).then(|| MouseOperation::ResizeTiled { window, x, y })
            }
            LayoutMode::MasterStack
            | LayoutMode::Monocle
            | LayoutMode::Scrolling
            | LayoutMode::Floating => None,
        }
    }

    pub(crate) fn update_mouse_operation(
        &mut self,
        operation: &mut MouseOperation,
        start: Point<f64, Logical>,
        location: Point<f64, Logical>,
    ) {
        if let MouseOperation::PressTitle { window } = operation {
            let travel = location - start;
            if travel.x.hypot(travel.y) < TITLE_DRAG_THRESHOLD {
                return;
            }
            let Some(moving) = self.begin_titlebar_move(window.clone(), start) else {
                return;
            };
            *operation = moving;
        }
        self.scroller.resize_anchor = None;
        match operation {
            MouseOperation::PressTitle { .. } => {}
            MouseOperation::MoveScratchpad {
                name,
                initial_location,
            } => self.drag_scratchpad(name, *initial_location, None, None, location - start),
            MouseOperation::ResizeScratchpad {
                name,
                initial_geometry,
                x,
                y,
            } => self.drag_scratchpad(
                name,
                initial_geometry.loc,
                Some(*initial_geometry),
                Some((*x, *y)),
                location - start,
            ),
            MouseOperation::MoveTiled {
                window,
                preview_size,
                grab_offset,
                ..
            } => self.drag_tiled_preview(window, *preview_size, *grab_offset, location),
            MouseOperation::MoveFloating {
                window,
                initial_location,
            } => self.drag_floating(window, initial_location, start, location),
            MouseOperation::ResizeFloating {
                window,
                initial_geometry,
                x,
                y,
            } => self.drag_floating_resize(window, *initial_geometry, *x, *y, location - start),
            MouseOperation::ResizeTiled { window, x, y } => {
                let mut changed = false;
                if let Some(resize) = x {
                    changed |= self.drag_axis_resize(window, resize, location.x - start.x);
                }
                if let Some(resize) = y {
                    changed |= self.drag_axis_resize(window, resize, location.y - start.y);
                }
                if changed {
                    if let Some(monitor_index) = self.scroller.monitor_index_holding(window) {
                        self.relayout_monitor_with_animation(monitor_index, false, false);
                    } else {
                        self.relayout_with_animation(false, false);
                    }
                }
            }
        }
    }

    fn drag_scratchpad(
        &mut self,
        name: &str,
        initial_location: Point<i32, Logical>,
        initial_geometry: Option<Rectangle<i32, Logical>>,
        edges: Option<ResizeEdges>,
        delta: Point<f64, Logical>,
    ) {
        let Some(runtime) = self.scroller.scratchpads.get(name) else {
            return;
        };
        let (Some(window), Some(output)) = (runtime.window.clone(), runtime.output.clone()) else {
            return;
        };
        let Some(monitor) = self.scroller.monitor_mut(&output) else {
            return;
        };
        let Some(area) = monitor.work_area() else {
            return;
        };
        let rectangle = match (initial_geometry, edges) {
            (Some(initial), Some((x, y))) => {
                let limits = resize_limits(&window);
                resized_floating_rectangle(initial, x, y, delta, area, limits)
            }
            _ => {
                let size = monitor
                    .space
                    .element_geometry(&window)
                    .map(|geometry| geometry.size)
                    .unwrap_or_else(|| floating_size(&window));
                Rectangle::new(
                    constrain_window(
                        area,
                        size,
                        (initial_location.to_f64() + delta).to_i32_round(),
                    ),
                    size,
                )
            }
        };
        configure_window(&window, rectangle, false);
        let anchor = edges.map(|edges| ResizeAnchor::new(&window, rectangle, edges));
        let location = anchor
            .as_ref()
            .map_or(rectangle.loc, |anchor| anchor.location(rectangle.loc));
        monitor.space.map_element(window.clone(), location, true);
        monitor.space.raise_element(&window, false);
        self.scroller.resize_anchor = anchor;
        self.scroller.animations.remove(&window.id());
    }

    fn drag_axis_resize(&mut self, window: &Window, resize: &AxisResize, delta: f64) -> bool {
        match resize {
            AxisResize::Column {
                edge,
                initial_width,
                initial_offset,
            } => self.drag_column_edge(window, *edge, *initial_width, *initial_offset, delta),
            AxisResize::Rows {
                master,
                start,
                boundary,
                initial_heights,
            } if *master => {
                self.drag_master_row_boundary(window, *start, *boundary, initial_heights, delta)
            }
            AxisResize::Rows {
                boundary,
                initial_heights,
                ..
            } => self.drag_row_boundary(window, *boundary, initial_heights, delta),
            AxisResize::Split {
                target,
                initial_ratio,
                length,
                reversed,
            } => {
                let delta = if *reversed { -delta } else { delta };
                self.drag_layout_split(window, *target, *initial_ratio, delta, *length)
            }
        }
    }

    fn drag_floating(
        &mut self,
        window: &Window,
        initial_location: &mut Point<i32, Logical>,
        start: Point<f64, Logical>,
        pointer: Point<f64, Logical>,
    ) {
        let Some(source) = self.scroller.monitor_index_holding(window) else {
            return;
        };
        let delta = pointer - start;
        if let Some(own) = self.scroller.manual_floating.get(&window.id()).copied()
            && own.snap.is_some()
        {
            if delta.x.hypot(delta.y) < TITLE_DRAG_THRESHOLD {
                return;
            }
            // Pulled off its place, it takes its old size back under the
            // pointer, held at the same part of its width.
            let size = own.size.unwrap_or_else(|| floating_size(window));
            let snapped = self.scroller.monitors[source]
                .space
                .element_geometry(window)
                .unwrap_or_else(|| Rectangle::new(*initial_location, size));
            let grab = start - initial_location.to_f64();
            let part = (grab.x / f64::from(snapped.size.w.max(1))).clamp(0.0, 1.0);
            initial_location.x = (start.x - part * f64::from(size.w)).round() as i32;
            if grab.y > f64::from(size.h) {
                initial_location.y = (start.y - f64::from(size.h) / 2.0).round() as i32;
            }
            if let Some(own) = self.scroller.manual_floating.get_mut(&window.id()) {
                own.snap = None;
            }
            configure_window(window, Rectangle::new(*initial_location, size), false);
        }
        let size = self
            .scroller
            .manual_floating
            .get(&window.id())
            .and_then(|override_| override_.size)
            .unwrap_or_else(|| floating_size(window));
        let desired = initial_location.to_f64() + delta;
        let Some(target) = self.monitor_index_at(pointer) else {
            return;
        };
        if source != target {
            if self.scroller.monitors[target].active().fullscreen.is_some() {
                return;
            }
            // One the floating layout holds still tiles on a monitor that does.
            let tiles = self.scroller.monitors[source].active().tiles(window);
            let Some(window) =
                self.scroller.monitors[source].remove_where(|candidate| candidate == window)
            else {
                return;
            };
            self.scroller.monitors[target]
                .active_mut()
                .add(window, !tiles);
            self.scroller.focused_output = Some(self.scroller.monitors[target].name.clone());
        }
        // Held, the window follows the pointer exactly, even across a monitor
        // edge; it is pulled back inside its monitor when it is let go.
        let mut location = desired.to_i32_round();
        self.scroller.snap_preview = None;
        let monitor = &self.scroller.monitors[target];
        if monitor.active().layout == LayoutMode::Floating
            && let Some(area) = monitor.work_area()
            && let Some(output) = monitor.space.output_geometry(&monitor.output)
        {
            let snap = Snap::at(output, area, pointer).filter(|_| !window_is_fixed_size(window));
            if let Some(snap) = snap {
                self.scroller.snap_preview = Some((monitor.name.clone(), snap));
            } else {
                let frame = |window: &Window, client| {
                    if has_bar(monitor.active(), window, &self.config) {
                        bar_outer_rectangle(client, bar_height(&self.config))
                    } else {
                        client
                    }
                };
                let others = monitor
                    .active()
                    .windows
                    .iter()
                    .filter(|other| *other != window)
                    .filter_map(|other| Some(frame(other, monitor.space.element_geometry(other)?)))
                    .collect::<Vec<_>>();
                let held = frame(window, Rectangle::new(location, size));
                location +=
                    magnetic_location(held, area, &others, self.config.appearance.gaps) - held.loc;
            }
        }
        self.scroller.drag_preview = Some(window.id());
        self.map_dragged_window(window, target, Rectangle::new(location, size));
        self.scroller.animations.remove(&window.id());
        if let Some(override_) = self.scroller.manual_floating.get_mut(&window.id()) {
            override_.location = Some(location);
        }
        if source != target {
            self.sync_focus();
        }
    }

    /// Shows a dragged window at `rectangle` on `owner` and on every other
    /// monitor its frame reaches, so it straddles a monitor edge instead of
    /// jumping across when the pointer does.
    fn map_dragged_window(
        &mut self,
        window: &Window,
        owner: usize,
        rectangle: Rectangle<i32, Logical>,
    ) {
        let frame = bar_outer_rectangle(rectangle, bar_height(&self.config));
        for (index, monitor) in self.scroller.monitors.iter_mut().enumerate() {
            let reaches = monitor
                .space
                .output_geometry(&monitor.output)
                .is_some_and(|geometry| geometry.overlaps(frame));
            // A fullscreen game keeps its screen to itself.
            let shown = index == owner || (reaches && monitor.active().fullscreen.is_none());
            if shown {
                monitor
                    .space
                    .map_element(window.clone(), rectangle.loc, true);
                monitor.space.raise_element(window, false);
            } else {
                monitor.space.unmap_elem(window);
            }
        }
    }

    /// Takes a dragged window off every monitor but `owner`.
    fn unmap_dragged_window(&mut self, window: &Window, owner: usize) {
        self.scroller.drag_preview = None;
        for (index, monitor) in self.scroller.monitors.iter_mut().enumerate() {
            if index != owner {
                monitor.space.unmap_elem(window);
            }
        }
    }

    fn drag_floating_resize(
        &mut self,
        window: &Window,
        initial: Rectangle<i32, Logical>,
        x: Option<FloatingEdge>,
        y: Option<FloatingEdge>,
        delta: Point<f64, Logical>,
    ) {
        let Some(monitor) = self
            .scroller
            .monitors
            .iter_mut()
            .find(|monitor| monitor.active().windows.contains(window))
        else {
            return;
        };
        let Some(area) = monitor.work_area() else {
            return;
        };
        let floats = !monitor.active().tiles(window);
        // The bar has to stay on the screen too.
        let area = if has_bar(monitor.active(), window, &self.config) {
            bar_client_rectangle(area, bar_height(&self.config))
        } else {
            area
        };
        let limits = resize_limits(window);
        let rectangle = resized_floating_rectangle(initial, x, y, delta, area, limits);
        configure_window(window, rectangle, false);
        let anchor = ResizeAnchor::new(window, rectangle, (x, y));
        monitor
            .space
            .map_element(window.clone(), anchor.location(rectangle.loc), true);
        monitor.space.raise_element(window, false);
        self.scroller.resize_anchor = Some(anchor);
        self.scroller.animations.remove(&window.id());
        let override_ =
            self.scroller
                .manual_floating
                .entry(window.id())
                .or_insert(ManualFloating {
                    floating: floats.then_some(true),
                    ..ManualFloating::default()
                });
        override_.snap = None;
        override_.size = Some(rectangle.size);
        override_.location = Some(rectangle.loc);
    }

    /// A window being resized drew itself at another size: its far edges stay
    /// where they are, whatever size the app settled on.
    pub(crate) fn hold_resize_anchor(&mut self, window: &Window) {
        let Some(anchor) = &self.scroller.resize_anchor else {
            return;
        };
        if anchor.window != *window {
            return;
        }
        for monitor in &mut self.scroller.monitors {
            if let Some(current) = monitor.space.element_location(window) {
                let location = anchor.location(current);
                monitor.space.relocate_element(window, location);
                if let Some(own) = self.scroller.manual_floating.get_mut(&window.id()) {
                    own.location = Some(location);
                }
            }
        }
    }

    fn drag_tiled_preview(
        &mut self,
        window: &Window,
        size: Size<i32, Logical>,
        grab_offset: Point<f64, Logical>,
        pointer: Point<f64, Logical>,
    ) {
        let Some(target) = self.monitor_index_at(pointer) else {
            return;
        };
        if self.scroller.monitors[target].active().fullscreen.is_some() {
            return;
        }
        let location = (pointer - grab_offset).to_i32_round();
        self.map_dragged_window(window, target, Rectangle::new(location, size));
    }

    pub(crate) fn finish_mouse_operation(
        &mut self,
        operation: &MouseOperation,
        pointer: Point<f64, Logical>,
    ) {
        match operation {
            MouseOperation::MoveScratchpad { name, .. }
            | MouseOperation::ResizeScratchpad { name, .. } => {
                self.remember_scratchpad_geometry(name);
                return;
            }
            MouseOperation::MoveFloating { window, .. } => {
                self.finish_floating_move(window);
                return;
            }
            _ => {}
        }
        let MouseOperation::MoveTiled {
            window,
            tab_group,
            origin_output,
            origin_workspace,
            origin_geometry,
            ..
        } = operation
        else {
            return;
        };
        let Some(source) = self.scroller.monitor_index(origin_output) else {
            self.clear_dragged_window(window);
            return;
        };
        if !self.scroller.monitors[source].workspaces[*origin_workspace]
            .windows
            .contains(window)
        {
            self.clear_dragged_window(window);
            return;
        }
        if *tab_group {
            self.finish_tab_group_drag(window, source, *origin_workspace, pointer);
            return;
        }
        let Some(target) = self.monitor_index_at(pointer) else {
            self.restore_tiled_drag(window, source);
            return;
        };
        let same_origin = source == target
            && self.scroller.monitors[source].active_workspace == *origin_workspace;
        let target_window = if same_origin && origin_geometry.to_f64().contains(pointer) {
            None
        } else {
            tiled_drop_target(
                self.scroller.monitors[target].active(),
                &self.scroller.monitors[target].space,
                window,
                pointer,
            )
        };
        if same_origin {
            // Dropping onto another window on the screen you are already on is a
            // reorder, and trading places is what that should do.
            if let Some(target_window) = target_window {
                let workspace = &mut self.scroller.monitors[source].workspaces[*origin_workspace];
                if let Some(index) = workspace.tiled_slots().iter().position(|&(column, row)| {
                    workspace.columns[column].windows[row] == target_window
                }) {
                    workspace.focus_window(window);
                    workspace.swap_tiled_at(index);
                }
            }
        } else {
            // Onto another monitor it is a move, never a trade: nothing comes
            // back the other way. `target_window` only says *where* to land -
            // `tiled_drop_target` falls back to the nearest window by centre, so
            // it is set for any drop onto a workspace that is not empty, and
            // treating it as a swap partner is what made every drag exchange.
            let dragged = window;
            let moved = self.scroller.monitors[source].workspaces[*origin_workspace]
                .remove_where(|candidate| candidate == window);
            if let Some(window) = moved {
                let target_workspace = self.scroller.monitors[target].active_mut();
                let column = target_window.and_then(|target| {
                    target_workspace
                        .columns
                        .iter()
                        .position(|column| column.windows.contains(&target))
                });
                match column {
                    Some(index) => target_workspace.add_group_at(
                        WindowGroup {
                            windows: vec![window.clone()],
                            tiled: vec![window],
                            row_weights: vec![1.0],
                            focused: 0,
                            width: None,
                            fullscreen: None,
                            floating: false,
                            tab_groups: Vec::new(),
                        },
                        index,
                    ),
                    // Nothing under the pointer to land beside: the workspace is
                    // empty, so the usual placement is the only placement.
                    None => target_workspace.add(window, false),
                }
                self.scroller.focused_output = Some(self.scroller.monitors[target].name.clone());
                if self.scroller.monitors[target].active().layout == LayoutMode::Floating {
                    // It stays where it was dropped, at the size it had.
                    let dropped = self.scroller.monitors[target]
                        .space
                        .element_location(dragged);
                    let own = self
                        .scroller
                        .manual_floating
                        .entry(dragged.id())
                        .or_default();
                    (own.size, own.location) = (Some(origin_geometry.size), dropped);
                    own.snap = None;
                }
            }
        }
        self.unmap_dragged_window(window, target);
        self.relayout(true);
        self.sync_focus();
    }

    /// Removes stray preview mappings across all monitors when a dragged window
    /// closed, moved away, or lost its origin monitor mid-drag.
    fn clear_dragged_window(&mut self, window: &Window) {
        for monitor in &mut self.scroller.monitors {
            monitor.space.unmap_elem(window);
        }
        self.scroller.drag_preview = None;
        self.relayout(true);
        self.sync_focus();
    }

    fn finish_tab_group_drag(
        &mut self,
        window: &Window,
        source: usize,
        origin_workspace: usize,
        pointer: Point<f64, Logical>,
    ) {
        let target_monitor = self.monitor_index_at(pointer);
        let Some(target_monitor) = target_monitor else {
            self.restore_tiled_drag(window, source);
            return;
        };
        let monitor = &self.scroller.monitors[target_monitor];
        let workspace = monitor.active();
        if workspace.fullscreen.is_some() {
            self.restore_tiled_drag(window, source);
            return;
        }
        let target_window = self
            .tab_at(pointer)
            .filter(|target| target != window && workspace.windows.contains(target))
            .or_else(|| {
                workspace
                    .columns
                    .iter()
                    .flat_map(|column| column.windows.iter())
                    .rev()
                    .find(|target| {
                        *target != window
                            && monitor
                                .space
                                .element_geometry(target)
                                .is_some_and(|geometry| geometry.to_f64().contains(pointer))
                    })
                    .cloned()
            });
        let Some(target_window) = target_window else {
            self.restore_tiled_drag(window, source);
            return;
        };
        let moved = self.scroller.monitors[source].workspaces[origin_workspace]
            .remove_where(|candidate| candidate == window);
        let Some(moved) = moved else {
            self.restore_tiled_drag(window, source);
            return;
        };
        let workspace = self.scroller.monitors[target_monitor].active_mut();
        workspace.windows.push(moved.clone());
        if !workspace.add_tab(moved.clone(), target_window) {
            workspace.windows.pop();
            self.scroller.monitors[source].workspaces[origin_workspace].add(moved, false);
            self.restore_tiled_drag(window, source);
            return;
        }
        self.scroller.focused_output = Some(self.scroller.monitors[target_monitor].name.clone());
        self.unmap_dragged_window(window, target_monitor);
        self.relayout(true);
        self.sync_focus();
    }

    /// A floating window let go: it settles inside the monitor it was
    /// dropped on, gliding there if it hangs over an edge.
    fn finish_floating_move(&mut self, window: &Window) {
        let snap = self.scroller.snap_preview.take().map(|(_, snap)| snap);
        let Some(owner) = self.scroller.monitor_index_holding(window) else {
            self.clear_dragged_window(window);
            return;
        };
        self.unmap_dragged_window(window, owner);
        if snap.is_some() {
            let size = floating_size(window);
            let own = self
                .scroller
                .manual_floating
                .entry(window.id())
                .or_default();
            own.snap = snap;
            own.size.get_or_insert(size);
        }
        // It may hang off the desktop, but between two monitors it would be cut
        // off at the seam, so there it goes back inside its own.
        let monitor = &self.scroller.monitors[owner];
        if let Some(frame) = self.window_frame(monitor, window)
            && let Some(client) = monitor.space.element_geometry(window)
            && let Some(area) = monitor.work_area()
            && self
                .scroller
                .monitors
                .iter()
                .enumerate()
                .any(|(index, other)| {
                    index != owner
                        && other
                            .space
                            .output_geometry(&other.output)
                            .is_some_and(|screen| screen.overlaps(frame))
                })
        {
            let area = bar_client_rectangle(area, client.loc.y - frame.loc.y);
            let location = constrain_window(area, client.size, client.loc);
            self.scroller
                .manual_floating
                .entry(window.id())
                .or_default()
                .location = Some(location);
        }
        self.relayout(true);
    }

    fn restore_tiled_drag(&mut self, window: &Window, source: usize) {
        self.unmap_dragged_window(window, source);
        self.relayout(true);
        self.sync_focus();
    }

    fn drag_column_edge(
        &mut self,
        window: &Window,
        edge: ColumnEdge,
        initial_width: f64,
        initial_offset: i32,
        delta: f64,
    ) -> bool {
        let Some(monitor) = self
            .scroller
            .monitors
            .iter_mut()
            .find(|monitor| monitor.active().windows.contains(window))
        else {
            return false;
        };
        let Some(area) = monitor.work_area() else {
            return false;
        };
        let requested_width = monitor
            .active()
            .columns
            .iter()
            .map(|column| {
                let fraction = column
                    .width
                    .unwrap_or(self.config.layout.scrolling.column_width);
                (f64::from(area.size.w) * fraction).round() as i32
            })
            .min()
            .unwrap_or(area.size.w);
        let gap = effective_gap(
            workspace_gap(monitor.active(), &self.config),
            requested_width,
            area.size,
        );
        let (width, offset) =
            resized_column(initial_width, initial_offset, edge, delta, area.size.w, gap);
        let workspace = monitor.active_mut();
        let Some(column) = workspace
            .columns
            .iter_mut()
            .find(|column| column.windows.contains(window))
        else {
            return false;
        };
        column.width = Some(width);
        workspace.offset = offset;
        true
    }

    fn drag_row_boundary(
        &mut self,
        window: &Window,
        boundary: usize,
        initial_heights: &[f64],
        delta: f64,
    ) -> bool {
        let Some(column) = self.scroller.monitors.iter_mut().find_map(|monitor| {
            monitor
                .active_mut()
                .columns
                .iter_mut()
                .find(|column| column.windows.contains(window))
        }) else {
            return false;
        };
        if boundary + 1 >= column.windows.len() || initial_heights.len() != column.windows.len() {
            return false;
        }
        let Some(weights) = resized_row_weights(initial_heights, boundary, delta, MIN_ROW_HEIGHT)
        else {
            return false;
        };
        column.row_weights = weights;
        true
    }

    fn drag_layout_split(
        &mut self,
        window: &Window,
        target: LayoutResizeTarget,
        initial_ratio: f64,
        delta: f64,
        length: i32,
    ) -> bool {
        let Some(workspace) = self.scroller.monitors.iter_mut().find_map(|monitor| {
            monitor
                .active()
                .windows
                .contains(window)
                .then(|| monitor.active_mut())
        }) else {
            return false;
        };
        let ratio = adjusted_split_ratio(initial_ratio, delta / f64::from(length.max(1)));
        match target {
            LayoutResizeTarget::Master if workspace.layout == LayoutMode::MasterStack => {
                workspace.master_ratio = Some(ratio);
            }
            LayoutResizeTarget::Dwindle(split) if workspace.layout == LayoutMode::Dwindle => {
                let tiled = workspace.tiled_count();
                workspace.sync_layout_sizes(tiled);
                let Some(target) = workspace.dwindle_ratios.get_mut(split) else {
                    return false;
                };
                *target = Some(ratio);
            }
            _ => return false,
        }
        true
    }

    fn drag_master_row_boundary(
        &mut self,
        window: &Window,
        start: usize,
        boundary: usize,
        initial_heights: &[f64],
        delta: f64,
    ) -> bool {
        let Some(workspace) = self.scroller.monitors.iter_mut().find_map(|monitor| {
            let workspace = monitor.active_mut();
            (workspace.layout == LayoutMode::MasterStack && workspace.windows.contains(window))
                .then_some(workspace)
        }) else {
            return false;
        };
        let Some(weights) = resized_row_weights(initial_heights, boundary, delta, MIN_ROW_HEIGHT)
        else {
            return false;
        };
        workspace.sync_layout_sizes(workspace.tiled_count());
        let Some(target) = workspace
            .master_weights
            .get_mut(start..start + weights.len())
        else {
            return false;
        };
        target.copy_from_slice(&weights);
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ColumnEdge {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FloatingEdge {
    Start,
    End,
}

/// Which side of each axis a resize drags.
pub(crate) type ResizeEdges = (Option<FloatingEdge>, Option<FloatingEdge>);

/// The pointer that goes with dragging these edges.
pub(crate) fn resize_cursor(edges: ResizeEdges) -> CursorIcon {
    match edges {
        (Some(x), Some(y)) if x == y => CursorIcon::NwseResize,
        (Some(_), Some(_)) => CursorIcon::NeswResize,
        (Some(_), None) => CursorIcon::EwResize,
        (None, Some(_)) => CursorIcon::NsResize,
        (None, None) => CursorIcon::Default,
    }
}

/// The far edges of a window dragged by its left or top one. An app takes a
/// moment to draw a new size, and may round it; without this those edges
/// would wobble.
pub(super) struct ResizeAnchor {
    window: Window,
    right: Option<i32>,
    bottom: Option<i32>,
}

impl ResizeAnchor {
    fn new(window: &Window, to: Rectangle<i32, Logical>, (x, y): ResizeEdges) -> Self {
        Self {
            window: window.clone(),
            right: (x == Some(FloatingEdge::Start)).then_some(to.loc.x + to.size.w),
            bottom: (y == Some(FloatingEdge::Start)).then_some(to.loc.y + to.size.h),
        }
    }

    fn location(&self, or: Point<i32, Logical>) -> Point<i32, Logical> {
        let size = floating_size(&self.window);
        (
            self.right.map_or(or.x, |right| right - size.w),
            self.bottom.map_or(or.y, |bottom| bottom - size.h),
        )
            .into()
    }
}

pub(crate) enum MouseOperation {
    /// A press on a titlebar: a click until the pointer travels, then a move.
    PressTitle { window: Window },
    MoveScratchpad {
        name: String,
        initial_location: Point<i32, Logical>,
    },
    ResizeScratchpad {
        name: String,
        initial_geometry: Rectangle<i32, Logical>,
        x: Option<FloatingEdge>,
        y: Option<FloatingEdge>,
    },
    MoveTiled {
        window: Window,
        tab_group: bool,
        origin_output: String,
        origin_workspace: usize,
        origin_geometry: Rectangle<i32, Logical>,
        preview_size: Size<i32, Logical>,
        grab_offset: Point<f64, Logical>,
    },
    MoveFloating {
        window: Window,
        initial_location: Point<i32, Logical>,
    },
    ResizeFloating {
        window: Window,
        initial_geometry: Rectangle<i32, Logical>,
        x: Option<FloatingEdge>,
        y: Option<FloatingEdge>,
    },
    ResizeTiled {
        window: Window,
        x: Option<AxisResize>,
        y: Option<AxisResize>,
    },
}

impl MouseOperation {
    /// The pointer to show for as long as this lasts, if not the usual one.
    pub(crate) fn cursor(&self) -> Option<CursorIcon> {
        match self {
            Self::ResizeScratchpad { x, y, .. } | Self::ResizeFloating { x, y, .. } => {
                Some(resize_cursor((*x, *y)))
            }
            _ => None,
        }
    }
}

pub(crate) enum AxisResize {
    Column {
        edge: ColumnEdge,
        initial_width: f64,
        initial_offset: i32,
    },
    Rows {
        master: bool,
        start: usize,
        boundary: usize,
        initial_heights: Vec<f64>,
    },
    Split {
        target: LayoutResizeTarget,
        initial_ratio: f64,
        length: i32,
        /// The pointer moving forward on its axis shrinks the first part.
        reversed: bool,
    },
}

#[derive(Clone, Copy)]
pub(crate) enum LayoutResizeTarget {
    Master,
    Dwindle(usize),
}

pub(super) fn column_edge(
    pointer_x: f64,
    geometry: Rectangle<i32, Logical>,
    margin: i32,
) -> Option<(ColumnEdge, f64)> {
    let left = (pointer_x - f64::from(geometry.loc.x)).abs();
    let right = (pointer_x - f64::from(geometry.loc.x + geometry.size.w)).abs();
    if left.min(right) > f64::from(margin) {
        None
    } else if left <= right {
        Some((ColumnEdge::Left, left))
    } else {
        Some((ColumnEdge::Right, right))
    }
}

pub(super) fn row_boundary(
    pointer_y: f64,
    geometry: Rectangle<i32, Logical>,
    row: usize,
    rows: usize,
    margin: i32,
) -> Option<(usize, f64)> {
    let top = (row > 0).then(|| (row - 1, (pointer_y - f64::from(geometry.loc.y)).abs()));
    let bottom = (row + 1 < rows).then(|| {
        (
            row,
            (pointer_y - f64::from(geometry.loc.y + geometry.size.h)).abs(),
        )
    });
    [top, bottom]
        .into_iter()
        .flatten()
        .filter(|(_, distance)| *distance <= f64::from(margin))
        .min_by(|left, right| left.1.total_cmp(&right.1))
}


pub(super) fn resized_column(
    initial_width: f64,
    initial_offset: i32,
    edge: ColumnEdge,
    delta: f64,
    output_width: i32,
    gap: i32,
) -> (f64, i32) {
    let direction = if edge == ColumnEdge::Left { -1.0 } else { 1.0 };
    let width = adjusted_column_width(
        initial_width,
        direction * delta / f64::from((output_width - gap).max(1)),
    );
    let offset = if edge == ColumnEdge::Left {
        initial_offset + column_width(output_width, width, gap)
            - column_width(output_width, initial_width, gap)
    } else {
        initial_offset
    };
    (width, offset)
}

pub(super) fn resized_row_weights(
    initial_heights: &[f64],
    boundary: usize,
    delta: f64,
    requested_minimum: i32,
) -> Option<Vec<f64>> {
    if boundary + 1 >= initial_heights.len() {
        return None;
    }
    let available = initial_heights.iter().sum::<f64>();
    let minimum = f64::from(requested_minimum).min(available / initial_heights.len() as f64);
    let pair_height = initial_heights[boundary] + initial_heights[boundary + 1];
    let floor = minimum.min(pair_height.max(0.0) / 2.0);
    let upper = (initial_heights[boundary] + delta).clamp(floor, pair_height - floor);
    let mut heights = initial_heights.to_vec();
    heights[boundary] = upper;
    heights[boundary + 1] = pair_height - upper;
    Some(
        heights
            .into_iter()
            .map(|height| (height - minimum).max(0.0))
            .collect(),
    )
}


impl Rougarou {
    /// The window being dragged, when `monitor` shows it but another monitor's
    /// workspace holds it, paired with that workspace. Its bar and frame
    /// follow the workspace it belongs to.
    pub(super) fn dragged_from_elsewhere<'a>(
        &'a self,
        monitor: &'a Scroller,
    ) -> Option<(&'a Window, &'a Workspace)> {
        let id = self.scroller.drag_preview?;
        let window = monitor.space.elements().find(|window| window.id() == id)?;
        if monitor.active().windows.contains(window) {
            return None;
        }
        let home = self
            .scroller
            .monitors
            .iter()
            .map(Scroller::active)
            .find(|workspace| workspace.windows.contains(window))?;
        Some((window, home))
    }

}

pub(super) fn drag_preview_size(size: Size<i32, Logical>) -> Size<i32, Logical> {
    ((size.w * 3 / 4).max(1), (size.h * 3 / 4).max(1)).into()
}


pub(super) fn drag_grab_offset(
    pointer: Point<f64, Logical>,
    geometry: Rectangle<i32, Logical>,
) -> Point<f64, Logical> {
    let offset = pointer - geometry.loc.to_f64();
    (offset.x * 0.75, offset.y * 0.75).into()
}

pub(super) fn quadrant_resize_edges(
    pointer: Point<f64, Logical>,
    geometry: Rectangle<i32, Logical>,
) -> ResizeEdges {
    let x = if pointer.x < f64::from(geometry.loc.x) + f64::from(geometry.size.w) / 2.0 {
        FloatingEdge::Start
    } else {
        FloatingEdge::End
    };
    let y = if pointer.y < f64::from(geometry.loc.y) + f64::from(geometry.size.h) / 2.0 {
        FloatingEdge::Start
    } else {
        FloatingEdge::End
    };
    (Some(x), Some(y))
}

pub(super) fn floating_resize_edges(
    pointer: Point<f64, Logical>,
    geometry: Rectangle<i32, Logical>,
    margin: i32,
) -> ResizeEdges {
    let edge = |position: f64, start: i32, length: i32| {
        let start_distance = (position - f64::from(start)).abs();
        let end_distance = (position - f64::from(start + length)).abs();
        match (
            start_distance <= f64::from(margin),
            end_distance <= f64::from(margin),
        ) {
            (true, true) if start_distance <= end_distance => Some(FloatingEdge::Start),
            (true, false) => Some(FloatingEdge::Start),
            (_, true) => Some(FloatingEdge::End),
            _ => None,
        }
    };
    (
        edge(pointer.x, geometry.loc.x, geometry.size.w),
        edge(pointer.y, geometry.loc.y, geometry.size.h),
    )
}

/// How far outside a window its border can be grabbed, how far inside, and how
/// far along an edge from its end still counts as the corner.
const BORDER_OUTSIDE: f64 = 8.0;
const BORDER_INSIDE: f64 = 4.0;
const BORDER_CORNER: f64 = 20.0;

/// The edges of `frame` that `pointer` is on the border of.
pub(super) fn border_edges(
    pointer: Point<f64, Logical>,
    frame: Rectangle<i32, Logical>,
) -> Option<ResizeEdges> {
    // How far inside each edge the pointer is; negative is outside.
    let inside = |position: f64, start: i32, length: i32| {
        (
            position - f64::from(start),
            f64::from(start + length) - position,
        )
    };
    let (left, right) = inside(pointer.x, frame.loc.x, frame.size.w);
    let (top, bottom) = inside(pointer.y, frame.loc.y, frame.size.h);
    let nearest = left.min(right).min(top).min(bottom);
    if !(-BORDER_OUTSIDE..BORDER_INSIDE).contains(&nearest) {
        return None;
    }
    let edge = |start: f64, end: f64| {
        (start.min(end) < BORDER_CORNER).then_some(if start <= end {
            FloatingEdge::Start
        } else {
            FloatingEdge::End
        })
    };
    Some((edge(left, right), edge(top, bottom)))
}

/// `limits` are the smallest and the largest size it may take. An edge stops at
/// the end of `area`, unless it is past that already.
pub(super) fn resized_floating_rectangle(
    initial: Rectangle<i32, Logical>,
    x: Option<FloatingEdge>,
    y: Option<FloatingEdge>,
    delta: Point<f64, Logical>,
    area: Rectangle<i32, Logical>,
    (smallest, largest): (Size<i32, Logical>, Size<i32, Logical>),
) -> Rectangle<i32, Logical> {
    let resize_axis = |(start, length): (i32, i32),
                       (area_start, area_length): (i32, i32),
                       edge: Option<FloatingEdge>,
                       delta: f64,
                       (minimum, maximum): (i32, i32)| {
        let delta = delta.round() as i32;
        let end = start + length;
        // One that is smaller than that already does not jump.
        let minimum = minimum.min(length);
        let fit = |wanted: i32, room: i32| wanted.min(maximum).min(room.max(length)).max(minimum);
        match edge {
            Some(FloatingEdge::Start) => {
                let length = fit(length - delta, end - area_start);
                (end - length, length)
            }
            Some(FloatingEdge::End) => {
                (start, fit(length + delta, area_start + area_length - start))
            }
            None => (start, length),
        }
    };
    let (x, width) = resize_axis(
        (initial.loc.x, initial.size.w),
        (area.loc.x, area.size.w),
        x,
        delta.x,
        (smallest.w, largest.w),
    );
    let (y, height) = resize_axis(
        (initial.loc.y, initial.size.h),
        (area.loc.y, area.size.h),
        y,
        delta.y,
        (smallest.h, largest.h),
    );
    Rectangle::new((x, y).into(), (width, height).into())
}

pub(super) fn tiled_drop_target(
    workspace: &Workspace,
    space: &Space<Window>,
    dragged: &Window,
    pointer: Point<f64, Logical>,
) -> Option<Window> {
    let candidates = workspace
        .columns
        .iter()
        .flat_map(|column| &column.windows)
        .filter(|window| *window != dragged)
        .filter_map(|window| {
            space
                .element_geometry(window)
                .map(|geometry| (window, geometry))
        })
        .collect::<Vec<_>>();
    candidates
        .iter()
        .find(|(_, geometry)| geometry.to_f64().contains(pointer))
        .or_else(|| {
            candidates.iter().min_by_key(|(_, geometry)| {
                let target = center(*geometry).to_f64();
                let delta = target - pointer;
                (delta.x * delta.x + delta.y * delta.y) as i64
            })
        })
        .map(|(window, _)| (*window).clone())
}


pub(super) fn column_insertion_at(workspace: &Workspace, space: &Space<Window>, x: f64) -> usize {
    let centers = workspace
        .columns
        .iter()
        .map(|column| {
            space
                .element_geometry(&column.windows[0])
                .map(|geometry| geometry.loc.x + geometry.size.w / 2)
                .unwrap_or(i32::MAX)
        })
        .collect::<Vec<_>>();
    insertion_index(&centers, x)
}

pub(super) fn insertion_index(centers: &[i32], x: f64) -> usize {
    centers
        .iter()
        .position(|center| x < f64::from(*center))
        .unwrap_or(centers.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quadrant_resize_edges_pick_nearest_corner() {
        let geometry = Rectangle::new((100, 200).into(), (400, 300).into());
        assert_eq!(
            quadrant_resize_edges((150.0, 250.0).into(), geometry),
            (Some(FloatingEdge::Start), Some(FloatingEdge::Start))
        );
        assert_eq!(
            quadrant_resize_edges((350.0, 250.0).into(), geometry),
            (Some(FloatingEdge::End), Some(FloatingEdge::Start))
        );
        assert_eq!(
            quadrant_resize_edges((150.0, 400.0).into(), geometry),
            (Some(FloatingEdge::Start), Some(FloatingEdge::End))
        );
        assert_eq!(
            quadrant_resize_edges((350.0, 400.0).into(), geometry),
            (Some(FloatingEdge::End), Some(FloatingEdge::End))
        );
    }

    #[test]
    fn unconstrained_margins_find_nearest_tiled_edges_from_interior() {
        let geometry = Rectangle::new((100, 100).into(), (400, 300).into());
        assert_eq!(
            column_edge(250.0, geometry, i32::MAX),
            Some((ColumnEdge::Left, 150.0))
        );
        assert_eq!(
            column_edge(350.0, geometry, i32::MAX),
            Some((ColumnEdge::Right, 150.0))
        );
        assert_eq!(row_boundary(200.0, geometry, 0, 2, i32::MAX), Some((0, 200.0)));
        assert_eq!(row_boundary(200.0, geometry, 1, 2, i32::MAX), Some((0, 100.0)));
        assert_eq!(row_boundary(200.0, geometry, 0, 1, i32::MAX), None);
    }
}

