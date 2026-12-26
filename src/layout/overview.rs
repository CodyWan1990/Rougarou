//! The overview: every workspace as a live picture, and beside them the shelf
//! with the scratchpads.
//!
//! It is a transient view state on [`Scrollers`] rather than a mode the rest of
//! the compositor knows about: while it is open the layout underneath is
//! untouched, and closing it either confirms a selection or does nothing.
//!
//! The shelf itself is a layer surface of the shell, which has the icons, the
//! text and the list of applications for it. Here is where it goes, and when
//! the keyboard and the pointer are for it.

use super::*;

/// The layer surface the shell draws the shelf on.
const SHELF_NAMESPACE: &str = "rougarou-shelf";
/// How wide a shelf at a side is, and how tall one at the top or bottom.
const SHELF_SIZE: (i32, i32) = (340, 230);
/// The most of the screen it takes. With the widest cards, three quarters of
/// the screen, this leaves room for the gaps.
const SHELF_SHARE: f64 = 0.21;
const DRAGGED_WIDTH: f64 = 360.0;

fn shelf_rectangle(
    area: Rectangle<i32, Logical>,
    screen: Size<i32, Logical>,
    edge: ScratchpadEdge,
) -> Rectangle<i32, Logical> {
    let share = |side: i32| (f64::from(side) * SHELF_SHARE) as i32;
    let size: Size<i32, Logical> = match edge {
        ScratchpadEdge::Left | ScratchpadEdge::Right => {
            (SHELF_SIZE.0.min(share(screen.w)), area.size.h).into()
        }
        ScratchpadEdge::Top | ScratchpadEdge::Bottom => {
            (area.size.w, SHELF_SIZE.1.min(share(screen.h))).into()
        }
    };
    let size: Size<i32, Logical> = (
        size.w.clamp(1, area.size.w.max(1)),
        size.h.clamp(1, area.size.h.max(1)),
    )
        .into();
    let far = Point::from((area.size.w.max(1) - size.w, area.size.h.max(1) - size.h));
    let loc = match edge {
        ScratchpadEdge::Left | ScratchpadEdge::Top => area.loc,
        ScratchpadEdge::Right | ScratchpadEdge::Bottom => area.loc + far,
    };
    Rectangle::new(loc, size)
}

/// How far a card in the middle of the screen has to move to clear the shelf.
fn shelf_shift(
    shelf: Rectangle<i32, Logical>,
    edge: ScratchpadEdge,
    screen: Size<i32, Logical>,
    zoom: f64,
    gap: i32,
) -> Point<i32, Logical> {
    let card = |side: i32| (f64::from(side) * zoom).round() as i32;
    let (x, y) = (
        (screen.w - card(screen.w)) / 2,
        (screen.h - card(screen.h)) / 2,
    );
    match edge {
        ScratchpadEdge::Left => ((shelf.loc.x + shelf.size.w + gap - x).max(0), 0),
        ScratchpadEdge::Right => (-(screen.w - shelf.loc.x + gap - x).max(0), 0),
        ScratchpadEdge::Top => (0, (shelf.loc.y + shelf.size.h + gap - y).max(0)),
        ScratchpadEdge::Bottom => (0, -(screen.h - shelf.loc.y + gap - y).max(0)),
    }
    .into()
}

/// The next free workspace after those that show, or else any free one.
fn new_workspace(workspaces: &[Workspace], shown: &[usize]) -> Option<usize> {
    let free = |index: &usize| !shown.contains(index) && workspaces[*index].windows.is_empty();
    let after = shown.last().map_or(0, |last| last + 1);
    (after..workspaces.len())
        .find(free)
        .or_else(|| (0..after).find(free))
}

impl Rougarou {
    pub(crate) fn overview_active(&self) -> bool {
        self.scroller.overview.is_some()
    }

    /// Opens the overview with the shelf picked, or closes it when it is.
    pub fn toggle_scratchpad_overview(&mut self) {
        if self.overview_active() && self.scroller.shelf.focused {
            return self.close_overview();
        }
        if !self.overview_active() {
            self.toggle_overview();
        }
        self.focus_shelf(true);
    }

    /// The part of `output` the shelf takes, relative to it, and its side.
    ///
    /// The shelf is the shell's to draw. Without a shell there is none, and
    /// the workspaces have the screen to themselves.
    pub(crate) fn shelf_area(
        &self,
        output: &Output,
    ) -> Option<(Rectangle<i32, Logical>, ScratchpadEdge)> {
        let monitor = self.scroller.monitor_for(output)?;
        if self.scroller.shelf.home.as_deref() != Some(monitor.name.as_str())
            || !self.ipc.has_shelf()
        {
            return None;
        }
        let area = inset_rectangle(
            layer_map_for_output(output).non_exclusive_zone(),
            self.config.appearance.gaps,
        );
        let edge = self.config.overview.scratchpad_position.edge();
        Some((
            shelf_rectangle(area, self.output_geometry(output)?.size, edge),
            edge,
        ))
    }

    /// How far the shelf pushes the cards on `output` aside.
    pub(super) fn shelf_shift(&self, output: &Output) -> Point<i32, Logical> {
        let size = self.output_geometry(output).map(|geometry| geometry.size);
        let (Some((shelf, edge)), Some(size)) = (self.shelf_area(output), size) else {
            return Point::default();
        };
        shelf_shift(
            shelf,
            edge,
            size,
            self.config.overview.zoom,
            self.config.appearance.gaps,
        )
    }

    /// What a panel has to know to draw the shelf.
    pub fn overview_ipc_state(&self) -> Option<crate::ipc::OverviewState> {
        self.scroller.overview.as_ref()?;
        let name = self.scroller.shelf.home.clone()?;
        let (area, edge) = self.shelf_area(&self.scroller.monitor(&name)?.output)?;
        let drag = self.scroller.shelf.drag.as_ref().filter(|drag| drag.moving);
        Some(crate::ipc::OverviewState {
            output: name,
            x: area.loc.x,
            y: area.loc.y,
            w: area.size.w,
            h: area.size.h,
            edge,
            focused: self.scroller.shelf.focused,
            dragging: drag.map(|drag| drag.window),
            over: drag.is_some_and(|drag| self.over_shelf(drag.at)),
        })
    }

    /// The surface of the shelf under the pointer, the only one that hears
    /// from it while the overview is open.
    pub(crate) fn shelf_surface_under(
        &self,
        position: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let monitor = self.monitor_at(position)?;
        let origin = monitor.space.output_geometry(&monitor.output)?.loc;
        let layers = layer_map_for_output(&monitor.output);
        layers
            .layers()
            .filter(|layer| layer.namespace() == SHELF_NAMESPACE)
            .find_map(|layer| {
                let at = layers.layer_geometry(layer)?.loc;
                layer
                    .surface_under(position - (origin + at).to_f64(), WindowSurfaceType::ALL)
                    .map(|(surface, offset)| (surface, (offset + at + origin).to_f64()))
            })
    }

    pub(super) fn shelf_surface(&self) -> Option<WlSurface> {
        let monitor = self
            .scroller
            .monitor(self.scroller.shelf.home.as_deref()?)?;
        let layers = layer_map_for_output(&monitor.output);
        layers
            .layers()
            .find(|layer| layer.namespace() == SHELF_NAMESPACE)
            .map(|layer| layer.wl_surface().clone())
    }

    /// Whether the arrow keys, Enter and Escape are for the shelf.
    pub(crate) fn shelf_has_keys(&self) -> bool {
        let shelf = &self.scroller.shelf;
        (shelf.focused || shelf.searching) && self.shelf_surface().is_some()
    }

    /// Whether typing goes to the shelf. `text` says that this key starts a
    /// search, so that an Enter right behind it already belongs to that.
    pub(crate) fn type_on_shelf(&mut self, text: bool) -> bool {
        let there = self.shelf_surface().is_some();
        self.scroller.shelf.searching |= text && there;
        there
    }

    pub(crate) fn focus_shelf(&mut self, focused: bool) {
        let focused = focused && self.overview_active() && self.ipc.has_shelf();
        if self.scroller.shelf.focused != focused {
            self.scroller.shelf.focused = focused;
            self.ipc.touch();
            crate::drm::redraw(self);
        }
    }

    /// What the shelf's search found: every window it goes for, and the one
    /// to show as picked.
    pub fn match_overview(&mut self, windows: Option<Vec<usize>>, selected: Option<usize>) {
        if !self.overview_active() {
            return;
        }
        self.scroller.shelf.searching = windows.is_some();
        self.scroller.shelf.on_window = selected.is_some();
        self.scroller.shelf.matches = windows.map(|windows| windows.into_iter().collect());
        if let Some((output, workspace)) = selected.and_then(|id| self.home_of(id))
            && let Some(monitor) = self.scroller.monitor(&output)
        {
            let near = self
                .scroller
                .overview
                .as_ref()
                .is_some_and(|now| now.output == output);
            let mut selection = OverviewSelection::new(monitor, workspace);
            selection.window = selected;
            self.scroller.overview = Some(selection);
            self.retarget_overview(near);
        }
        crate::drm::redraw(self);
    }

    /// Whether what is picked is on the shelf, so that no window shows as it.
    pub(crate) fn shelf_picked(&self) -> bool {
        let shelf = &self.scroller.shelf;
        self.shelf_has_keys()
            && if shelf.searching {
                !shelf.on_window
            } else {
                shelf.focused
            }
    }

    /// Whether any window may be dimmed at all.
    pub(crate) fn overview_dimming(&self) -> bool {
        self.scroller.shelf.matches.is_some() || self.scroller.shelf.drag.is_some()
    }

    pub(crate) fn overview_dims(&self, window: usize) -> bool {
        let shelf = &self.scroller.shelf;
        shelf
            .matches
            .as_ref()
            .is_some_and(|matches| !matches.contains(&window))
            || shelf
                .drag
                .as_ref()
                .is_some_and(|drag| drag.moving && drag.window == window)
    }

    /// The monitor and workspace window `id` is on.
    pub(super) fn home_of(&self, id: usize) -> Option<(String, usize)> {
        self.scroller.monitors.iter().find_map(|monitor| {
            let workspace = monitor
                .workspaces
                .iter()
                .position(|workspace| workspace.windows.iter().any(|window| window.id() == id))?;
            Some((monitor.name.clone(), workspace))
        })
    }

    /// Focuses window `id`, on whatever workspace it is.
    pub fn go_to_window(&mut self, id: usize) {
        if let Some((output, workspace)) = self.home_of(id) {
            self.focus_output_by_name(&output);
            self.activate_workspace(&output, workspace);
        }
        self.focus_window_by_id(id);
    }

    fn over_shelf(&self, position: Point<f64, Logical>) -> bool {
        self.monitor_at(position).is_some_and(|monitor| {
            let origin = monitor
                .space
                .output_geometry(&monitor.output)
                .map(|geometry| geometry.loc);
            self.shelf_area(&monitor.output)
                .zip(origin)
                .is_some_and(|((area, _), origin)| {
                    area.to_f64().contains(position - origin.to_f64())
                })
        })
    }

    /// A button in the overview. True when it is the shelf's to handle.
    pub(crate) fn overview_button(
        &mut self,
        location: Point<f64, Logical>,
        left: bool,
        pressed: bool,
    ) -> bool {
        if pressed {
            if self.over_shelf(location) {
                self.focus_shelf(true);
                return true;
            }
            if left && let Some((output, workspace, window)) = self.overview_hit(location) {
                self.focus_shelf(false);
                match window {
                    Some(window) => {
                        self.scroller.shelf.drag = Some(OverviewDrag {
                            window,
                            start: location,
                            at: location,
                            moving: false,
                        })
                    }
                    None => self.go_to_workspace(&output, workspace, None),
                }
            }
            return false;
        }
        let Some(drag) = self.scroller.shelf.drag.take() else {
            return true;
        };
        self.ipc.touch();
        if !drag.moving {
            if let Some((output, workspace)) = self.home_of(drag.window) {
                self.go_to_workspace(&output, workspace, Some(drag.window));
            }
            return false;
        }
        if self.over_shelf(location) {
            self.stash_in_free_slot(drag.window);
        } else {
            // The card for a new workspace is only there during the drag.
            self.scroller.shelf.drag = Some(drag.clone());
            let target = self.overview_hit(location);
            self.scroller.shelf.drag = None;
            if let Some((output, workspace, _)) = target {
                self.move_window_to(drag.window, &output, workspace);
            }
        }
        // The window that was picked may be elsewhere now, its workspace empty.
        if let Some(now) = self.scroller.overview.clone()
            && let Some(monitor) = self.scroller.monitor(&now.output)
        {
            let there = self.overview_list(monitor).contains(&now.workspace);
            let workspace = if there {
                now.workspace
            } else {
                monitor.active_workspace
            };
            self.scroller.overview = Some(OverviewSelection::new(monitor, workspace));
            self.retarget_overview(true);
        }
        false
    }

    fn go_to_workspace(&mut self, output: &str, workspace: usize, window: Option<usize>) {
        self.focus_output_by_name(output);
        self.activate_workspace(output, workspace);
        if let Some(window) = window {
            self.focus_window_by_id(window);
        }
        self.close_overview();
    }

    /// The pointer moved in the overview. True while a window hangs on it.
    pub(crate) fn overview_motion(&mut self, location: Point<f64, Logical>) -> bool {
        let Some(drag) = &mut self.scroller.shelf.drag else {
            return false;
        };
        let (was, before) = (drag.moving, drag.at);
        let travel = location - drag.start;
        drag.moving |= travel.x.hypot(travel.y) >= super::drag::TITLE_DRAG_THRESHOLD;
        drag.at = location;
        let moving = drag.moving;
        if moving {
            if !was || self.over_shelf(before) != self.over_shelf(location) {
                self.ipc.touch();
            }
            crate::drm::redraw(self);
        }
        true
    }

    /// The window being dragged through the overview and where it hangs on `output`.
    pub(crate) fn overview_dragged(
        &self,
        output: &Output,
    ) -> Option<(Window, Rectangle<i32, Logical>)> {
        let drag = self
            .scroller
            .shelf
            .drag
            .as_ref()
            .filter(|drag| drag.moving)?;
        let monitor = self.monitor_at(drag.at)?;
        let origin = monitor
            .space
            .output_geometry(output)
            .filter(|_| monitor.output == *output)?
            .loc;
        let window = self.toplevel_window(drag.window)?;
        let size = window.geometry().size.to_f64();
        let zoom = self
            .config
            .overview
            .zoom
            .min(DRAGGED_WIDTH / size.w.max(1.0));
        let size: Size<i32, Logical> = size.upscale(zoom).to_i32_round();
        let at = (drag.at - origin.to_f64()).to_i32_round::<i32>();
        Some((
            window,
            Rectangle::new(at - Point::from((size.w / 2, size.h / 2)), size),
        ))
    }

    /// The card a dragged window would land on.
    pub(crate) fn overview_drop_card(&self, output: &Output) -> Option<usize> {
        let drag = self
            .scroller
            .shelf
            .drag
            .as_ref()
            .filter(|drag| drag.moving)?;
        if self.over_shelf(drag.at) {
            return None;
        }
        let monitor = self.monitor_at(drag.at)?;
        if monitor.output != *output {
            return None;
        }
        let strip = self.overview_strip(monitor, output)?;
        let local = drag.at - strip.geometry.loc.to_f64();
        strip
            .cards
            .into_iter()
            .find(|(_, card)| card.to_f64().contains(local))
            .map(|(workspace, _)| workspace)
    }

    pub(super) fn move_window_to(&mut self, id: usize, output: &str, workspace: usize) {
        let Some((from, old)) = self
            .home_of(id)
            .filter(|home| (home.0.as_str(), home.1) != (output, workspace))
        else {
            return;
        };
        let Some(window) = self.toplevel_window(id) else {
            return;
        };
        if self.scroller.monitor(output).is_none() || workspace >= WORKSPACE_COUNT {
            return;
        }
        let Some(monitor) = self.scroller.monitor_mut(&from) else {
            return;
        };
        let floating = !monitor.workspaces[old].tiles(&window);
        let fullscreen = monitor.workspaces[old].fullscreen.as_ref() == Some(&window);
        monitor.remove_where(|candidate| *candidate == window);
        if fullscreen {
            self.set_window_fullscreen(&window, None);
        }
        if let Some(monitor) = self.scroller.monitor_mut(output) {
            monitor.workspaces[workspace].add(window, floating);
        }
        self.relayout(true);
        self.sync_focus();
        self.sync_workspace_protocol();
    }

    /// The workspaces the overview shows on a monitor. While a window is being
    /// dragged there is a free one more at the end to drop it on.
    pub(super) fn overview_list(&self, monitor: &Scroller) -> Vec<usize> {
        let mut list = visible_workspaces(&monitor.workspaces, monitor.active_workspace);
        if self
            .scroller
            .shelf
            .drag
            .as_ref()
            .is_some_and(|drag| drag.moving)
        {
            list.extend(new_workspace(&monitor.workspaces, &list));
        }
        list
    }

    /// Whether `workspace` is only shown to drop a window on.
    pub(crate) fn is_new_workspace(&self, output: &Output, workspace: usize) -> bool {
        self.scroller.monitor_for(output).is_some_and(|monitor| {
            workspace != monitor.active_workspace
                && monitor.workspaces[workspace].windows.is_empty()
        })
    }

    /// Everything that is only true while the overview is open. Where the
    /// shelf was stays, for the cards slide back from beside it.
    pub(super) fn leave_overview(&mut self) -> Option<OverviewSelection> {
        let home = self.scroller.shelf.home.take();
        self.scroller.shelf = Shelf {
            home,
            ..Shelf::default()
        };
        self.ipc.touch();
        self.scroller.overview.take()
    }

    /// True while the overview owns input. The closing animation outlives this,
    /// so anything that only draws should ask `overview_visible` instead.
    pub(crate) fn overview_visible(&self) -> bool {
        self.scroller.overview.is_some() || self.overview_progress() > 0.0
    }

    /// How far open the overview is drawn right now, 0.0 to 1.0.
    pub(super) fn overview_progress(&self) -> f64 {
        self.scroller.overview_zoom.value(self.start_time.elapsed())
    }

    /// Points both overview tweens at whatever the state now says. Every path
    /// that opens, closes or moves the selection ends here, so the strip always
    /// slides instead of jumping. The scroll only animates within one monitor -
    /// hopping to another output has nothing to slide along.
    pub(super) fn retarget_overview(&mut self, animate_scroll: bool) {
        let now = self.start_time.elapsed();
        let duration = self.animation_duration();
        let open = self.scroller.overview.is_some();
        let target = self
            .scroller
            .overview
            .as_ref()
            .map(|selection| (selection.output.clone(), Some(selection.workspace)))
            .or_else(|| Some((self.scroller.focused_output.clone()?, None)));
        let center = target
            .and_then(|(output, workspace)| {
                let monitor = self.scroller.monitor(&output)?;
                let workspace = workspace.unwrap_or(monitor.active_workspace);
                let visible = self.overview_list(monitor);
                visible.iter().position(|candidate| *candidate == workspace)
            })
            .map_or(self.scroller.overview_scroll.to, |position| position as f64);
        let pan = self.overview_pan_for_selection();
        if let Some(selection) = self.scroller.overview.as_mut() {
            selection.pan = pan;
        }
        self.scroller
            .overview_zoom
            .retarget(if open { 1.0 } else { 0.0 }, now, duration);
        let scroll_duration = animate_scroll.then_some(duration).flatten();
        self.scroller
            .overview_scroll
            .retarget(center, now, scroll_duration);
        self.scroller
            .overview_pan
            .retarget(f64::from(pan), now, scroll_duration);
        crate::drm::redraw(self);
    }

    /// The preview offset the current selection asks for. Resolved separately
    /// from `retarget_overview` because it needs the work area, and that means
    /// reading the output geometry and layer map before anything takes a `&mut`.
    fn overview_pan_for_selection(&self) -> i32 {
        let Some(selection) = self.scroller.overview.as_ref() else {
            return self.scroller.overview_pan.to as i32;
        };
        let Some(monitor) = self.scroller.monitor(&selection.output) else {
            return selection.pan;
        };
        let Some(workspace) = monitor.workspaces.get(selection.workspace) else {
            return selection.pan;
        };
        if workspace.layout != LayoutMode::Scrolling || workspace.fullscreen.is_some() {
            return 0;
        }
        let Some(area) = monitor.work_area() else {
            return selection.pan;
        };
        overview_pan_target(
            &workspace.columns,
            area.size,
            selection
                .window
                .and_then(|window| workspace.column_of(window)),
            selection.pan,
            self.config.layout.scrolling.column_width,
            workspace_gap(workspace, &self.config),
            lone_full_width(&self.config),
            self.config.layout.scrolling.center_focused_column,
        )
    }

    pub(super) fn select_active_workspace(&mut self) {
        let Some(monitor) = self
            .scroller
            .focused_output
            .as_deref()
            .and_then(|output| self.scroller.monitor(output))
        else {
            return;
        };
        self.scroller.overview = Some(OverviewSelection::new(monitor, monitor.active_workspace));
        self.retarget_overview(true);
    }

    pub(crate) fn close_overview(&mut self) {
        if self.leave_overview().is_some() {
            self.sync_focus();
            self.retarget_overview(true);
        }
    }

    pub(super) fn toggle_overview(&mut self) {
        if self.overview_active() {
            self.close_overview();
            return;
        }
        if self.has_exclusive_keyboard_layer() {
            return;
        }
        let monitor = self
            .scroller
            .focused_output
            .as_deref()
            .and_then(|output| self.scroller.monitor(output))
            .or_else(|| self.scroller.monitors.first());
        let Some(monitor) = monitor else {
            return;
        };
        let selection = OverviewSelection::new(monitor, monitor.active_workspace);
        self.scroller.shelf = Shelf {
            home: Some(selection.output.clone()),
            ..Shelf::default()
        };
        self.scroller.overview = Some(selection);
        self.ipc.touch();
        self.sync_focus();
        self.retarget_overview(false);
    }

    pub(crate) fn move_overview_workspace(&mut self, delta: i32) {
        let Some(selection) = self.scroller.overview.clone() else {
            return;
        };
        let Some(monitor) = self.scroller.monitor(&selection.output) else {
            return;
        };
        let visible = self.overview_list(monitor);
        let end = if delta < 0 {
            visible.first()
        } else {
            visible.last()
        };
        if end == Some(&selection.workspace) && self.step_onto_shelf(&selection.output, (0, delta))
        {
            return;
        }
        let Some(workspace) = wrapped_selection(&visible, selection.workspace, delta) else {
            return;
        };
        let Some(monitor) = self.scroller.monitor(&selection.output) else {
            return;
        };
        self.scroller.overview = Some(OverviewSelection::new(monitor, workspace));
        self.retarget_overview(true);
    }

    /// Picks the shelf when it is on the side a key goes to.
    fn step_onto_shelf(&mut self, output: &str, step: (i32, i32)) -> bool {
        let Some(monitor) = self.scroller.monitor(output) else {
            return false;
        };
        let towards = match self.shelf_area(&monitor.output) {
            Some((_, ScratchpadEdge::Left)) => step.0 < 0,
            Some((_, ScratchpadEdge::Right)) => step.0 > 0,
            Some((_, ScratchpadEdge::Top)) => step.1 < 0,
            Some((_, ScratchpadEdge::Bottom)) => step.1 > 0,
            None => false,
        };
        if towards {
            self.focus_shelf(true);
        }
        towards
    }

    /// Returns whether there was a window to go to.
    fn move_overview_window(
        &mut self,
        neighbor: impl FnOnce(&Workspace, usize) -> Option<usize>,
    ) -> bool {
        let Some(selection) = self.scroller.overview.as_ref() else {
            return false;
        };
        let Some(window) = selection.window else {
            return false;
        };
        let Some(target) = self
            .scroller
            .monitor(&selection.output)
            .and_then(|monitor| monitor.workspaces.get(selection.workspace))
            .and_then(|workspace| neighbor(workspace, window))
        else {
            return false;
        };
        if let Some(selection) = self.scroller.overview.as_mut() {
            selection.window = Some(target);
        }
        self.retarget_overview(true);
        true
    }

    pub(crate) fn move_overview_column(&mut self, delta: i32) {
        let moved = self.move_overview_window(|workspace, window| {
            workspace.overview_column_neighbor(window, delta)
        });
        if !moved
            && let Some(output) = self
                .scroller
                .overview
                .as_ref()
                .map(|now| now.output.clone())
        {
            self.step_onto_shelf(&output, (delta, 0));
        }
    }

    pub(crate) fn move_overview_row(&mut self, delta: i32) {
        self.move_overview_window(|workspace, window| {
            workspace.overview_row_neighbor(window, delta)
        });
    }

    pub(crate) fn move_overview_monitor(&mut self, delta: i32) {
        let Some(selection) = self.scroller.overview.clone() else {
            return;
        };
        let direction = if delta < 0 {
            Direction::Left
        } else {
            Direction::Right
        };
        let geometries = self.output_geometries();
        let Some(output) = directional_neighbor(&selection.output, direction, &geometries) else {
            return;
        };
        let Some(monitor) = self.scroller.monitor(&output) else {
            return;
        };
        self.scroller.overview = Some(OverviewSelection::new(monitor, monitor.active_workspace));
        self.retarget_overview(false);
    }

    pub(crate) fn confirm_overview(&mut self) {
        let Some(selection) = self.leave_overview() else {
            return;
        };
        self.focus_output_by_name(&selection.output);
        self.activate_workspace(&selection.output, selection.workspace);
        if let Some(window) = selection.window {
            self.focus_window_by_id(window);
        }
        self.sync_focus();
        self.retarget_overview(true);
    }

    /// What sits under the pointer in the overview: the workspace, and the
    /// window inside it when the click landed on one.
    pub(crate) fn overview_hit(
        &self,
        position: Point<f64, Logical>,
    ) -> Option<(String, usize, Option<usize>)> {
        let monitor = self.monitor_at(position)?;
        let local = position - monitor.space.output_geometry(&monitor.output)?.loc.to_f64();
        let workspaces = self.overview_workspaces(&monitor.output);
        // Windows first: they sit on top of their card, and a click on one is
        // meant for that window rather than the workspace behind it.
        for workspace in &workspaces {
            for preview in &workspace.windows {
                if overview_screen_rect(preview.geometry, workspace.card, workspace.zoom)
                    .to_f64()
                    .contains(local)
                {
                    return Some((
                        monitor.name.clone(),
                        workspace.workspace,
                        Some(preview.window.id()),
                    ));
                }
            }
        }
        workspaces
            .iter()
            .find(|workspace| workspace.card.to_f64().contains(local))
            .map(|workspace| (monitor.name.clone(), workspace.workspace, None))
    }

    /// Wheel over the strip moves the selection, the same as `j`/`k` would. It
    /// deliberately does not switch workspace for real: that would relayout the
    /// desktop underneath a view whose whole job is to preview it.
    pub(crate) fn scroll_overview_at(&mut self, position: Point<f64, Logical>, delta: i32) {
        let Some(monitor) = self.monitor_at(position) else {
            return;
        };
        let name = monitor.name.clone();
        let visible = self.overview_list(monitor);
        let current = self
            .scroller
            .overview
            .as_ref()
            .filter(|selection| selection.output == name)
            .map_or(monitor.active_workspace, |selection| selection.workspace);
        let Some(target) = wrapped_selection(&visible, current, delta) else {
            return;
        };
        let Some(monitor) = self.scroller.monitor(&name) else {
            return;
        };
        self.scroller.overview = Some(OverviewSelection::new(monitor, target));
        self.retarget_overview(true);
    }
}

#[test]
fn the_shelf_never_covers_the_card_in_the_middle() {
    use ScratchpadEdge::{Bottom, Left, Right, Top};
    for screen in [
        (1920, 1080),
        (3840, 2160),
        (1080, 1920),
        (1280, 720),
        (800, 600),
    ] {
        let screen: Size<i32, Logical> = screen.into();
        // As a bar leaves it, with the gap taken off.
        for (bar, gap) in [(0, 0), (36, 8), (36, 16)] {
            let area = Rectangle::new(
                (gap, bar + gap).into(),
                (screen.w - 2 * gap, screen.h - bar - 2 * gap).into(),
            );
            for (zoom, edge) in [0.2, 0.5, 0.75]
                .into_iter()
                .flat_map(|zoom| [Left, Right, Top, Bottom].map(|edge| (zoom, edge)))
            {
                let shelf = shelf_rectangle(area, screen, edge);
                assert!(area.contains_rect(shelf), "{screen:?} {edge:?} {shelf:?}");
                let shift = shelf_shift(shelf, edge, screen, zoom, gap);
                let card = overview_cards(screen, &[0], 0.0, 1.0, zoom, shift)[0].1;
                assert!(
                    !card.overlaps(shelf),
                    "{screen:?} {edge:?} {zoom} {card:?} {shelf:?}"
                );
                // Closed, it lines up with the desktop whatever the shelf does.
                assert_eq!(
                    overview_cards(screen, &[0], 0.0, 0.0, zoom, shift)[0].1,
                    Rectangle::from_size(screen)
                );
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct OverviewSelection {
    pub(super) output: String,
    pub(super) workspace: usize,
    pub(super) window: Option<usize>,
    /// Where the preview of this workspace is scrolled to, in workspace-logical
    /// pixels. It starts at the workspace's own offset and then follows the
    /// selection, so a column that scrolled off the card can still be reached.
    pub(super) pan: i32,
}

/// What the overview knows about the shelf the shell draws beside it.
#[derive(Default)]
pub(super) struct Shelf {
    /// The monitor the overview was opened on, where the shelf stays.
    pub(super) home: Option<String>,
    /// The arrow keys move on the shelf instead of between the workspaces.
    pub(super) focused: bool,
    /// Something is typed into its search.
    pub(super) searching: bool,
    /// The search is on a window, not on something on the shelf.
    pub(super) on_window: bool,
    /// The windows the search found. The others are dimmed.
    pub(super) matches: Option<HashSet<usize>>,
    /// The window held by the pointer.
    pub(super) drag: Option<OverviewDrag>,
}

#[derive(Clone)]
pub(super) struct OverviewDrag {
    pub(super) window: usize,
    pub(super) start: Point<f64, Logical>,
    pub(super) at: Point<f64, Logical>,
    /// It moved far enough to not be a click.
    pub(super) moving: bool,
}


/// A window as the overview shows it. `geometry` is where the window really
/// sits relative to the output, *unscaled* - the renderer applies the card's
/// zoom to the surface itself, so the preview is the live window rather than a
/// redrawn stand-in.
pub(crate) struct OverviewWindow {
    pub window: Window,
    pub geometry: Rectangle<i32, Logical>,
    pub selected: bool,
}

/// One workspace card in the strip. `card` is where it lands on the output and
/// `zoom` is the factor its contents shrink by; together they are the whole
/// transform, which is why nothing here is pre-scaled.
pub(crate) struct OverviewWorkspace {
    pub workspace: usize,
    pub card: Rectangle<i32, Logical>,
    pub zoom: f64,
    pub windows: Vec<OverviewWindow>,
}


pub(super) struct OverviewStrip {
    pub(super) geometry: Rectangle<i32, Logical>,
    pub(super) progress: f64,
    pub(super) cards: Vec<(usize, Rectangle<i32, Logical>)>,
}


impl OverviewSelection {
    /// Seeds the pan from the workspace's real offset, so opening the overview
    /// has no horizontal jump. Every workspace and monitor change builds a fresh
    /// selection, which is what resets the pan back to reality.
    pub(super) fn new(monitor: &Scroller, workspace: usize) -> Self {
        Self {
            output: monitor.name.clone(),
            workspace,
            window: monitor
                .workspaces
                .get(workspace)
                .and_then(Workspace::overview_window),
            pan: monitor
                .workspaces
                .get(workspace)
                .map_or(0, |workspace| workspace.offset),
        }
    }
}


impl Rougarou {
    pub(super) fn overview_strip(&self, monitor: &Scroller, output: &Output) -> Option<OverviewStrip> {
        let output_geometry = monitor.space.output_geometry(output)?;
        let visible = self.overview_list(monitor);
        let scrolling = match &self.scroller.overview {
            Some(selection) => selection.output == monitor.name,
            None => self.scroller.focused_output.as_deref() == Some(monitor.name.as_str()),
        };
        let center = if scrolling {
            self.scroller
                .overview_scroll
                .value(self.start_time.elapsed())
        } else {
            visible
                .iter()
                .position(|workspace| *workspace == monitor.active_workspace)
                .unwrap_or_default() as f64
        };
        let progress = self.overview_progress();
        let cards = overview_cards(
            output_geometry.size,
            &visible,
            center,
            progress,
            self.config.overview.zoom,
            self.shelf_shift(output),
        );
        Some(OverviewStrip {
            geometry: output_geometry,
            progress,
            cards,
        })
    }

    /// The workspace strip this output draws: one card per visible workspace,
    /// each carrying its windows at their real, unscaled positions plus the zoom
    /// the renderer should apply to them.
    pub(crate) fn overview_workspaces(&self, output: &Output) -> Vec<OverviewWorkspace> {
        let Some(monitor) = self.scroller.monitor_for(output) else {
            return Vec::new();
        };
        let Some(OverviewStrip {
            geometry: output_geometry,
            progress,
            cards,
        }) = self.overview_strip(monitor, output)
        else {
            return Vec::new();
        };
        let selection = self
            .scroller
            .overview
            .as_ref()
            .filter(|selection| selection.output == monitor.name);
        let zoom = overview_zoom(progress, self.config.overview.zoom);
        let pan = self
            .scroller
            .overview_pan
            .value(self.start_time.elapsed())
            .round() as i32;
        let area = work_area(
            output_geometry,
            layer_map_for_output(output).non_exclusive_zone(),
        );
        cards
            .into_iter()
            .map(|(index, card)| {
                let workspace = &monitor.workspaces[index];
                let selected = selection.filter(|selection| selection.workspace == index);
                let selected_window = selected.and_then(|selection| selection.window);
                // Only the workspace being navigated pans; the rest are not moving,
                // so they keep showing their real scroll position.
                let offset = match selected {
                    Some(_) => pan,
                    None => workspace.offset,
                };
                let windows = overview_window_placements(
                    workspace,
                    area,
                    output_geometry,
                    offset,
                    &self.config,
                    &self.scroller.manual_floating,
                )
                .into_iter()
                .filter_map(|(window, mut geometry)| {
                    // Placements are global; the renderer works output-local.
                    geometry.loc -= output_geometry.loc;
                    let selected = selected_window == Some(window.id());
                    // The selection is never culled. Panning should always have
                    // revealed it, and a selection you cannot see is the exact
                    // failure this pan exists to prevent.
                    (selected
                        || overview_screen_rect(geometry, card, zoom)
                            .overlaps(Rectangle::from_size(output_geometry.size)))
                    .then_some(OverviewWindow {
                        selected,
                        window,
                        geometry,
                    })
                })
                .collect();
                OverviewWorkspace {
                    workspace: index,
                    card,
                    zoom,
                    windows,
                }
            })
            .collect()
    }


    pub(super) fn overview_inactive_windows(&self, output: &Output) -> Vec<Window> {
        if !self.overview_visible() {
            return Vec::new();
        }
        let Some(monitor) = self.scroller.monitor_for(output) else {
            return Vec::new();
        };
        monitor
            .workspaces
            .iter()
            .enumerate()
            .filter(|(index, workspace)| {
                *index != monitor.active_workspace && !workspace.windows.is_empty()
            })
            .flat_map(|(_, workspace)| workspace.windows.iter().cloned())
            .collect()
    }

}

pub(super) fn visible_workspaces(workspaces: &[Workspace; WORKSPACE_COUNT], active: usize) -> Vec<usize> {
    visible_workspace_indices(
        workspaces
            .iter()
            .map(|workspace| !workspace.windows.is_empty()),
        active,
    )
}

pub(super) fn visible_workspace_indices(occupied: impl Iterator<Item = bool>, active: usize) -> Vec<usize> {
    occupied
        .enumerate()
        .filter_map(|(index, occupied)| (index == active || occupied).then_some(index))
        .collect()
}

pub(super) fn wrapped_selection(workspaces: &[usize], current: usize, delta: i32) -> Option<usize> {
    let current = workspaces
        .iter()
        .position(|workspace| *workspace == current)?;
    let target = wrapping_index(current, workspaces.len(), delta);
    workspaces.get(target).copied()
}

/// The workspace strip: one card per visible workspace, stacked down the output
/// and centred on `center`.
///
/// `progress` runs 0.0 (closed) to 1.0 (open) and drives both the shrink and
/// the gap, so at 0.0 the centred card is exactly the output rectangle and the
/// overview and the plain desktop line up pixel for pixel. That is what lets
/// the transition animate without a seam. `shift` makes room for the shelf.
pub(super) fn overview_cards(
    output: Size<i32, Logical>,
    workspaces: &[usize],
    center: f64,
    progress: f64,
    zoom: f64,
    shift: Point<i32, Logical>,
) -> Vec<(usize, Rectangle<i32, Logical>)> {
    let scale = overview_zoom(progress, zoom);
    let size: Size<i32, Logical> = (
        (f64::from(output.w) * scale).round().max(1.0) as i32,
        (f64::from(output.h) * scale).round().max(1.0) as i32,
    )
        .into();
    let gap = (f64::from(OVERVIEW_GAP) * progress).round() as i32;
    let step = size.h + gap;
    let aside = |shift: i32| (f64::from(shift) * progress).round() as i32;
    let x = (output.w - size.w) / 2 + aside(shift.x);
    let start_y =
        (output.h - size.h) / 2 + aside(shift.y) - (center * f64::from(step)).round() as i32;
    workspaces
        .iter()
        .enumerate()
        .map(|(position, workspace)| {
            (
                *workspace,
                Rectangle::new((x, start_y + position as i32 * step).into(), size),
            )
        })
        .collect()
}

/// How far workspace contents shrink at this point in the transition: 1.0 while
/// closed, the configured zoom once open.
pub(super) fn overview_zoom(progress: f64, zoom: f64) -> f64 {
    1.0 + (zoom - 1.0) * progress.clamp(0.0, 1.0)
}

/// Where a window that really sits at `geometry` lands inside its card.
pub(crate) fn overview_screen_rect(
    geometry: Rectangle<i32, Logical>,
    card: Rectangle<i32, Logical>,
    zoom: f64,
) -> Rectangle<i32, Logical> {
    let axis = |value: i32| (f64::from(value) * zoom).round() as i32;
    Rectangle::new(
        (
            card.loc.x + axis(geometry.loc.x),
            card.loc.y + axis(geometry.loc.y),
        )
            .into(),
        (axis(geometry.size.w).max(1), axis(geometry.size.h).max(1)).into(),
    )
}

/// Where every window of `workspace` sits, exactly as the real layout would
/// place it in `area`. The preview goes through the same helpers as
/// `relayout_with_animation`, so what the overview shows is what you get when
/// you switch to it.
pub(super) fn overview_window_placements(
    workspace: &Workspace,
    area: Rectangle<i32, Logical>,
    output: Rectangle<i32, Logical>,
    offset: i32,
    config: &Config,
    manual_floating: &HashMap<usize, ManualFloating>,
) -> Vec<(Window, Rectangle<i32, Logical>)> {
    if let Some(window) = &workspace.fullscreen {
        return vec![(window.clone(), output)];
    }

    let mut placements = tile_placements(workspace, area, offset, config);
    if let Some(maximized) = workspace.maximized(manual_floating) {
        placements.retain(|(window, _)| window == maximized);
        for (_, rectangle) in &mut placements {
            *rectangle = Snap::FULL.rectangle(area, config);
        }
    }

    let bar = bar_height(config);
    for (window, rectangle) in &mut placements {
        if has_bar(workspace, window, config) {
            *rectangle = bar_client_rectangle(*rectangle, bar);
        }
    }
    placements.extend(
        workspace
            .windows
            .iter()
            .filter(|window| workspace.is_floating(window))
            .map(|window| {
                let bar = if has_bar(workspace, window, config) {
                    bar
                } else {
                    0
                };
                let own = manual_floating.get(&window.id());
                (
                    window.clone(),
                    floating_rectangle(window, area, bar, own, None, config),
                )
            }),
    );
    placements
}

