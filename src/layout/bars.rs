use super::*;

/// The bar above a window: its titlebar, or its tab group's bar, which is a
/// titlebar with a title per tab.
pub(crate) struct TitleBar {
    pub key: BarKey,
    pub root: Id,
    /// Output-local.
    pub geometry: Rectangle<i32, Logical>,
    pub titles: Vec<String>,
    /// The application of each title.
    pub app_ids: Vec<String>,
    pub active: usize,
    /// Drawn in the focus ring's colour, as the ring's top edge.
    pub focused: bool,
    /// The minimize, float/tile and close buttons, shown on titlebars but not
    /// on a bare tab bar.
    pub buttons: bool,
    /// The button under the pointer, if any.
    pub hovered: Option<BarPart>,
    /// Its window fills the screen, so the middle button puts it back.
    pub maximized: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum BarKey {
    TabGroup(usize),
    Window(usize),
}

/// Where on a bar a click lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BarPart {
    Title,
    Minimize,
    Float,
    Close,
}

/// A titlebar's buttons, left to right.
pub(crate) const BAR_BUTTONS: [BarPart; 3] = [BarPart::Minimize, BarPart::Float, BarPart::Close];

/// The button `offset` pixels into a titlebar's button area.
pub(super) fn bar_button_at(offset: f64, height: i32) -> BarPart {
    let index = (offset / f64::from(height.max(1))) as usize;
    BAR_BUTTONS[index.min(BAR_BUTTONS.len() - 1)]
}

/// The buttons at a titlebar's right end are squares as tall as the bar.
pub(crate) fn bar_buttons_width(buttons: bool, height: i32) -> i32 {
    if buttons {
        height * BAR_BUTTONS.len() as i32
    } else {
        0
    }
}


impl Rougarou {
    pub(crate) fn reconcile_tab_grouping(&mut self) {
        if self.config.layout.tab_grouping {
            return;
        }
        let mut changed = false;
        for workspace in self
            .scroller
            .monitors
            .iter_mut()
            .flat_map(|monitor| &mut monitor.workspaces)
        {
            changed |= workspace.dissolve_tab_groups();
        }
        if changed {
            self.sync_focus();
        }
    }


    /// Visits every bar source on `monitor`: tab groups, ungrouped windows, and
    /// any window dragged in from another monitor.
    pub(super) fn visit_bars<T>(
        &self,
        monitor: &Scroller,
        mut visit: impl FnMut(&Workspace, BarKey, &[Window], usize) -> std::ops::ControlFlow<T>,
    ) -> Option<T> {
        if let Some(value) = Self::visit_workspace_bars(monitor.active(), &mut visit) {
            return Some(value);
        }
        if let Some((window, home)) = self.dragged_from_elsewhere(monitor) {
            let flow = match home.tab_group_index(window) {
                Some(index) => {
                    let group = &home.tab_groups[index];
                    visit(
                        home,
                        BarKey::TabGroup(group.id),
                        &group.windows,
                        group.active,
                    )
                }
                None => visit(
                    home,
                    BarKey::Window(window.id()),
                    std::slice::from_ref(window),
                    0,
                ),
            };
            if let std::ops::ControlFlow::Break(value) = flow {
                return Some(value);
            }
        }
        None
    }

    fn visit_workspace_bars<T>(
        workspace: &Workspace,
        visit: &mut impl FnMut(&Workspace, BarKey, &[Window], usize) -> std::ops::ControlFlow<T>,
    ) -> Option<T> {
        for group in &workspace.tab_groups {
            if let std::ops::ControlFlow::Break(value) = visit(
                workspace,
                BarKey::TabGroup(group.id),
                &group.windows,
                group.active,
            ) {
                return Some(value);
            }
        }
        for window in &workspace.windows {
            if workspace.tab_group_index(window).is_none()
                && let std::ops::ControlFlow::Break(value) = visit(
                    workspace,
                    BarKey::Window(window.id()),
                    std::slice::from_ref(window),
                    0,
                )
            {
                return Some(value);
            }
        }
        None
    }

    /// Every bar on `output`'s active workspace: one per tab group, and one per
    /// other window with a titlebar.
    pub(crate) fn title_bars(&self, output: &Output) -> Vec<TitleBar> {
        if self.overview_visible() {
            return Vec::new();
        }
        let Some(monitor) = self.scroller.monitor_for(output) else {
            return Vec::new();
        };
        let Some(output_location) = monitor
            .space
            .output_geometry(output)
            .map(|geometry| geometry.loc)
        else {
            return Vec::new();
        };
        let height = bar_height(&self.config);
        let buttons = self.config.appearance.titlebars;
        let focused = self.focused_window_render_state(output).map(|(_, id)| id);
        let hovered = self.scroller.hovered_bar_button;
        let title = |window: &Window| {
            let (title, app_id) = crate::screencopy::window_metadata(window);
            if title.is_empty() { app_id } else { title }
        };
        let mut bars = Vec::new();
        let mut visit = |workspace: &Workspace, key, windows: &[Window], active| {
            if let Some(shown) = windows.get(active)
                && has_bar(workspace, shown, &self.config)
                && let Some(surface) = window_surface(shown)
                && let Some(element_geo) = monitor.drawn_geometry(shown)
            {
                let root = Id::from_wayland_resource(&surface);
                let mut geometry = bar_outer_rectangle(element_geo, height);
                geometry.size.h = height;
                geometry.loc -= output_location;
                let hovered = hovered
                    .filter(|(id, _)| buttons && *id == shown.id())
                    .map(|(_, part)| part);
                bars.push(TitleBar {
                    key,
                    focused: focused.as_ref() == Some(&root),
                    root,
                    geometry,
                    titles: windows.iter().map(title).collect(),
                    app_ids: windows
                        .iter()
                        .map(|window| crate::screencopy::window_metadata(window).1)
                        .collect(),
                    active,
                    buttons,
                    hovered,
                    maximized: workspace.is_floating(shown) && self.scroller.fills_screen(shown),
                });
            }
            std::ops::ControlFlow::<()>::Continue(())
        };
        self.visit_bars(monitor, &mut visit);
        if let Some(slide) = &monitor.slide {
            Self::visit_workspace_bars(&monitor.workspaces[slide.from], &mut visit);
        }
        bars
    }


    /// The window and part of the bar under `position`, if a bar is there and
    /// nothing covers it.
    pub(crate) fn title_bar_at(&self, position: Point<f64, Logical>) -> Option<(Window, BarPart)> {
        if self.session_locked()
            || self.overview_visible()
            || (!self.config.layout.tab_grouping && !self.config.appearance.titlebars)
        {
            return None;
        }
        let monitor = self.monitor_at(position)?;
        // A fullscreen output draws no bars. Checking first also keeps every
        // pointer motion over a fullscreen game from building them all.
        if self.renders_fullscreen(&monitor.output) {
            return None;
        }
        let output_location = monitor.space.output_geometry(&monitor.output)?.loc;
        let local = position - output_location.to_f64();
        let layers = layer_map_for_output(&monitor.output);
        if layers.layer_under(Layer::Overlay, local).is_some()
            || layers.layer_under(Layer::Top, local).is_some()
        {
            return None;
        }
        drop(layers);
        self.uncovered_title_bar_at(position)
    }

    /// Bar hit testing used while `surface_under` already holds Smithay's
    /// per-output layer-map lock. This must not acquire that lock itself.
    pub(super) fn uncovered_title_bar_at(&self, position: Point<f64, Logical>) -> Option<(Window, BarPart)> {
        if self.overview_visible()
            || (!self.config.layout.tab_grouping && !self.config.appearance.titlebars)
        {
            return None;
        }
        let monitor = self.monitor_at(position)?;
        let height = bar_height(&self.config);
        let buttons = self.config.appearance.titlebars;
        // A bar is no part of its window's surface, so only its place in the
        // stack tells whether what else is here covers it or lies behind it.
        let stacked = |window: &Window| monitor.space.elements().position(|other| other == window);
        let covering = monitor
            .space
            .element_under(position)
            .and_then(|(window, _)| stacked(window));
        let mut topmost = None;

        self.visit_bars::<()>(monitor, |ws, _, windows, active| {
            let Some(shown) = windows.get(active) else {
                return std::ops::ControlFlow::Continue(());
            };
            if !has_bar(ws, shown, &self.config) {
                return std::ops::ControlFlow::Continue(());
            }
            let Some(element_geo) = monitor.space.element_geometry(shown) else {
                return std::ops::ControlFlow::Continue(());
            };
            let mut geometry = bar_outer_rectangle(element_geo, height);
            geometry.size.h = height;
            if !geometry.to_f64().contains(position) {
                return std::ops::ControlFlow::Continue(());
            }
            let level = stacked(shown);
            if level < covering || topmost.as_ref().is_some_and(|(above, _)| *above > level) {
                return std::ops::ControlFlow::Continue(());
            }
            let relative = (position.x - f64::from(geometry.loc.x)).max(0.0);
            let titles_width = geometry.size.w - bar_buttons_width(buttons, geometry.size.h);
            let hit = if relative >= f64::from(titles_width) {
                let part = bar_button_at(relative - f64::from(titles_width), geometry.size.h);
                Some((shown.clone(), part))
            } else {
                tab_index_at(relative, titles_width, windows.len())
                    .and_then(|index| windows.get(index))
                    .cloned()
                    .map(|window| (window, BarPart::Title))
            };
            topmost = Some((level, hit));
            std::ops::ControlFlow::Continue(())
        });
        topmost.and_then(|(_, hit)| hit)
    }

    /// Light up the titlebar button under `position`. Nothing lights up while
    /// a drag holds the pointer.
    pub(crate) fn hover_bar_button(&mut self, position: Point<f64, Logical>, grabbed: bool) {
        self.scroller.hovered_bar_button = if grabbed {
            None
        } else {
            self.title_bar_at(position)
                .filter(|(_, part)| *part != BarPart::Title)
                .map(|(window, part)| (window.id(), part))
        };
    }

    /// A right click on a bar, its window already focused.
    pub(crate) fn open_window_menu(&mut self, window: &Window, position: Point<f64, Logical>) {
        let Some(monitor) = self.monitor_showing(window) else {
            return;
        };
        let Some(screen) = monitor.space.output_geometry(&monitor.output) else {
            return;
        };
        let workspace = monitor.active();
        let local = position - screen.loc.to_f64();
        let floats = workspace.is_floating(window);
        let own = self.scroller.manual_floating.get(&window.id());
        let menu = crate::ipc::WindowMenu {
            kind: "window-menu",
            id: window.id(),
            output: monitor.name.clone(),
            x: local.x,
            y: local.y,
            maximized: if floats {
                self.scroller.fills_screen(window)
            } else {
                own.is_some_and(|own| own.maximized)
            },
            floating: (workspace.layout != LayoutMode::Floating).then_some(floats),
        };
        self.ipc.open_window_menu(&menu);
    }

    pub(crate) fn focused_window_id(&self) -> Option<usize> {
        let monitor = self
            .scroller
            .monitor(self.scroller.focused_output.as_deref()?)?;
        monitor.active().focused_window().map(Window::id)
    }

    /// The window whose title is under `position`: a tab of a group, or a
    /// window's own titlebar.
    pub(crate) fn tab_at(&self, position: Point<f64, Logical>) -> Option<Window> {
        self.title_bar_at(position)
            .filter(|(_, part)| *part == BarPart::Title)
            .map(|(window, _)| window)
    }

    /// The window a bar under `position` belongs to - for a tab group, the tab
    /// on show.
    pub(super) fn bar_window_at(&self, position: Point<f64, Logical>) -> Option<Window> {
        let (member, _) = self.title_bar_at(position)?;
        let monitor = self.monitor_at(position)?;
        let Some(group) = monitor.active().tab_group_index(&member) else {
            return Some(member);
        };
        let tab_group = &monitor.active().tab_groups[group];
        tab_group.windows.get(tab_group.active).cloned()
    }

}

/// How tall the bar above a window is: the titlebar height while titlebars are
/// on, else a tab group's fixed one.
pub(super) fn bar_height(config: &Config) -> i32 {
    if config.appearance.titlebars {
        config.appearance.titlebar_height
    } else {
        TAB_BAR_HEIGHT
    }
}

/// Whether a bar sits above `window`: its tab group's, or its own titlebar.
/// Never on a fullscreen window, and never on a scratchpad, which the
/// workspace does not lay out.
pub(super) fn has_bar(workspace: &Workspace, window: &Window, config: &Config) -> bool {
    workspace.windows.contains(window)
        && workspace.fullscreen.as_ref() != Some(window)
        && (workspace.tab_group_index(window).is_some()
            || (config.appearance.titlebars && crate::decoration::has_titlebar(window)))
}

/// The window's own part of a tile whose top `height` pixels are its bar.
pub(super) fn bar_client_rectangle(
    mut outer: Rectangle<i32, Logical>,
    height: i32,
) -> Rectangle<i32, Logical> {
    let height = height.min((outer.size.h - 1).max(0));
    outer.loc.y += height;
    outer.size.h -= height;
    outer
}

/// A window plus the bar above it.
pub(super) fn bar_outer_rectangle(
    mut client: Rectangle<i32, Logical>,
    height: i32,
) -> Rectangle<i32, Logical> {
    client.loc.y -= height;
    client.size.h += height;
    client
}

pub(super) fn tab_index_at(position: f64, width: i32, count: usize) -> Option<usize> {
    (count > 0).then(|| {
        ((position.max(0.0) * count as f64 / f64::from(width.max(1))) as usize).min(count - 1)
    })
}

