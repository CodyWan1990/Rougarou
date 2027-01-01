//! Scratchpads: windows kept off the layout and slid in on demand.
//!
//! Covers both the named scratchpads a config declares and the nine numbered
//! ones a user assigns at runtime, their remembered geometry, and the show,
//! hide and toggle paths.

use super::*;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};

/// How long an application gets to open the window of its scratchpad before
/// a panel says that none came.
const SCRATCHPAD_PATIENCE: Duration = Duration::from_secs(10);

/// How long a window that opens is still taken for the one a scratchpad started.
// shortcut: goes by app ID and time, so a window of the same app opened meanwhile can be taken; use activation tokens if that bites.
const SCRATCHPAD_CLAIM: Duration = Duration::from_secs(60);

/// Whether two versions of a scratchpad are shown at the same place.
fn same_place(a: &ScratchpadConfig, b: &ScratchpadConfig) -> bool {
    (a.edge, a.center, a.size, a.position, a.margin)
        == (b.edge, b.center, b.size, b.position, b.margin)
}

/// Whether `window` is a dialog of `owner`.
fn belongs_to(window: &Window, owner: &Window) -> bool {
    if let Some(parent) = window.toplevel().and_then(|surface| surface.parent()) {
        return window_surface(owner).as_ref() == Some(&parent);
    }
    window
        .x11_surface()
        .and_then(|surface| surface.is_transient_for())
        .is_some_and(|id| {
            owner
                .x11_surface()
                .is_some_and(|owner| owner.window_id() == id)
        })
}

impl Rougarou {
    pub fn initialize_scratchpads(&mut self) {
        let path = scratchpad_state_path();
        self.scroller.scratchpad_geometry = path
            .as_ref()
            .and_then(|path| match fs::read(path) {
                Ok(bytes) => Some(bytes),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => {
                    tracing::warn!(?error, ?path, "could not open scratchpad state");
                    None
                }
            })
            .and_then(|bytes| match serde_json::from_slice(&bytes) {
                Ok(state) => Some(state),
                Err(error) => {
                    tracing::warn!(?error, ?path, "could not read scratchpad state");
                    None
                }
            })
            .unwrap_or_default();
        self.scroller.scratchpad_state_path = path;
    }

    /// Starts the scratchpads that are to be ready before they are asked for.
    pub fn start_scratchpads(&mut self) {
        let configs = self.config.scratchpads.clone();
        for config in configs.iter().filter(|config| config.autostart) {
            self.launch_scratchpad(config, false);
        }
    }

    /// Follows the configured scratchpads; `old` are those before the change.
    pub fn reconcile_scratchpads(&mut self, old: &[ScratchpadConfig]) {
        // What was set last counts, not where the mouse left it before.
        let moved = self
            .config
            .scratchpads
            .iter()
            .filter(|new| {
                old.iter()
                    .any(|old| old.name == new.name && !same_place(old, new))
            })
            .map(|new| new.name.clone())
            .collect::<Vec<_>>();
        let mut forgotten = false;
        for name in &moved {
            forgotten |= self.scroller.scratchpad_geometry.remove(name).is_some();
        }
        if forgotten {
            self.save_scratchpad_geometry();
        }
        self.release_removed_scratchpads();
        for (name, id) in std::mem::take(&mut self.scroller.scratchpad_promises) {
            // One that did not come with this change is not coming.
            if self.config.scratchpads.iter().any(|pad| pad.name == name) {
                self.give_scratchpad(&name, id);
            }
        }
        self.ipc.touch();
    }

    /// Makes window `id` the window of the scratchpad `name`, which may still
    /// be on its way through the config.
    pub fn give_scratchpad(&mut self, name: &str, id: usize) {
        if !self.config.scratchpads.iter().any(|pad| pad.name == name) {
            self.scroller.scratchpad_promises.insert(name.into(), id);
            return;
        }
        if self.scratchpad_loaded(name) {
            return;
        }
        if let Some(window) = self.toplevel_window(id) {
            self.stash_window(&window, name);
        }
    }

    fn scratchpad_loaded(&self, name: &str) -> bool {
        self.scroller
            .scratchpads
            .get(name)
            .is_some_and(|runtime| runtime.window.is_some())
    }

    /// Forgets a scratchpad and takes its window off the screen.
    fn take_scratchpad(&mut self, name: &str) -> Option<Window> {
        let runtime = self.scroller.scratchpads.remove(name);
        self.scroller.scratchpad_order.retain(|item| item != name);
        if self.scroller.focused_scratchpad.as_deref() == Some(name) {
            self.scroller.focused_scratchpad = None;
        }
        let window = runtime?.window?;
        self.scroller.animations.remove(&window.id());
        for monitor in &mut self.scroller.monitors {
            monitor.space.unmap_elem(&window);
        }
        Some(window)
    }

    /// Puts a window back among the ordinary ones.
    fn return_window(&mut self, window: Window) {
        match self.scroller.focused_mut() {
            Some(monitor) => monitor.active_mut().add(window, true),
            None => self.scroller.parked[0].add(window, true),
        }
    }

    fn release_removed_scratchpads(&mut self) {
        let removed = self
            .scroller
            .scratchpads
            .keys()
            .filter(|name| {
                numbered_scratchpad_index(name).is_none()
                    && !self
                        .config
                        .scratchpads
                        .iter()
                        .any(|config| config.name == **name)
            })
            .cloned()
            .collect::<Vec<_>>();
        let windows = removed
            .iter()
            .filter_map(|name| self.take_scratchpad(name))
            .collect::<Vec<_>>();
        if windows.is_empty() {
            return;
        }
        for window in windows {
            self.return_window(window);
        }
        self.relayout(true);
        self.sync_focus();
    }

    fn save_scratchpad_geometry(&self) {
        let Some(path) = &self.scroller.scratchpad_state_path else {
            return;
        };
        let result = serde_json::to_string_pretty(&self.scroller.scratchpad_geometry)
            .map_err(std::io::Error::other)
            .and_then(|text| crate::config::editor::write(path, &text));
        if let Err(error) = result {
            tracing::warn!(?error, ?path, "could not save scratchpad geometry");
        }
    }

    pub(super) fn scratchpad_rectangle(
        &self,
        name: &str,
        output: &str,
    ) -> Option<Rectangle<i32, Logical>> {
        let config = self
            .config
            .scratchpads
            .iter()
            .find(|scratchpad| scratchpad.name == name);
        if config.is_none() && numbered_scratchpad_index(name).is_none() {
            return None;
        }
        let monitor = self.scroller.monitor(output)?;
        let area = monitor.work_area()?;
        let saved = self
            .scroller
            .scratchpad_geometry
            .get(name)
            .and_then(|outputs| outputs.get(output));
        let rectangle = saved.map_or_else(
            || {
                config.map_or_else(
                    || {
                        scratchpad_rectangle_from_options(
                            [75.0, 60.0],
                            None,
                            ScratchpadEdge::Top,
                            false,
                            24,
                            area,
                        )
                    },
                    |config| configured_scratchpad_rectangle(config, area),
                )
            },
            |saved| {
                let size: Size<i32, Logical> = (
                    saved.size[0].max(1).min(area.size.w.max(1)),
                    saved.size[1].max(1).min(area.size.h.max(1)),
                )
                    .into();
                let location = area.loc + Point::from((saved.location[0], saved.location[1]));
                Rectangle::new(constrain_window(area, size, location), size)
            },
        );
        Some(rectangle)
    }

    fn scratchpad_edge(&self, name: &str) -> Option<ScratchpadEdge> {
        self.config
            .scratchpads
            .iter()
            .find(|scratchpad| scratchpad.name == name)
            .map(|scratchpad| scratchpad.edge)
            .or_else(|| numbered_scratchpad_index(name).map(|_| ScratchpadEdge::Top))
    }

    pub(super) fn remember_scratchpad_geometry(&mut self, name: &str) {
        let Some(runtime) = self.scroller.scratchpads.get(name) else {
            return;
        };
        let (Some(window), Some(output)) = (&runtime.window, &runtime.output) else {
            return;
        };
        let Some(monitor) = self.scroller.monitor(output) else {
            return;
        };
        let Some(area) = monitor.work_area() else {
            return;
        };
        let Some(geometry) = monitor.space.element_geometry(window) else {
            return;
        };
        self.scroller
            .scratchpad_geometry
            .entry(name.into())
            .or_default()
            .insert(
                output.clone(),
                SavedScratchpadGeometry {
                    location: [geometry.loc.x - area.loc.x, geometry.loc.y - area.loc.y],
                    size: [geometry.size.w, geometry.size.h],
                },
            );
        self.save_scratchpad_geometry();
    }

    /// [`Self::scratchpad_name_for_window`] without cloning the name, for the
    /// per-frame checks that only need to know.
    pub(super) fn is_scratchpad_window(&self, window: &Window) -> bool {
        self.scroller
            .scratchpads
            .values()
            .any(|runtime| runtime.window.as_ref() == Some(window))
    }

    pub(super) fn scratchpad_name_for_window(&self, window: &Window) -> Option<String> {
        self.scroller
            .scratchpads
            .iter()
            .find_map(|(name, runtime)| {
                (runtime.window.as_ref() == Some(window)).then(|| name.clone())
            })
    }

    /// The scratchpad that started this window. Other windows of the same app are left alone.
    fn matching_scratchpad(&self, window: &Window) -> Option<String> {
        let (_, app_id) = crate::screencopy::window_metadata(window);
        let now = self.start_time.elapsed();
        self.config
            .scratchpads
            .iter()
            .find(|scratchpad| {
                scratchpad.is(&app_id)
                    && self
                        .scroller
                        .scratchpads
                        .get(&scratchpad.name)
                        .is_some_and(|runtime| runtime.expects(window.id(), now))
            })
            .map(|scratchpad| scratchpad.name.clone())
    }

    pub(super) fn claim_scratchpad(&mut self, window: &Window) -> bool {
        let Some(name) = self.matching_scratchpad(window) else {
            return false;
        };
        if self.scratchpad_loaded(&name) {
            return false;
        }
        let output = self.scroller.focused_output.clone().or_else(|| {
            self.scroller
                .monitors
                .first()
                .map(|monitor| monitor.name.clone())
        });
        let runtime = self.scroller.scratchpads.entry(name.clone()).or_default();
        runtime.window = Some(window.clone());
        runtime.launching = None;
        runtime.output = output.clone();
        let show = std::mem::take(&mut runtime.show_on_map);
        if let Some(output) = output
            && let Some(rectangle) = self.scratchpad_rectangle(&name, &output)
        {
            configure_window(window, rectangle, false);
        }
        if show {
            self.show_scratchpad(&name);
        } else {
            self.sync_focus();
        }
        true
    }

    pub fn refresh_scratchpad_membership(&mut self, window: &Window) {
        if self.is_scratchpad_window(window) {
            return;
        }
        let Some(name) = self.matching_scratchpad(window) else {
            return;
        };
        if self.scratchpad_loaded(&name) {
            return;
        }
        for monitor in &mut self.scroller.monitors {
            if monitor
                .remove_where(|candidate| candidate == window)
                .is_some()
            {
                break;
            }
        }
        for workspace in &mut self.scroller.parked {
            workspace.remove_where(|candidate| candidate == window);
        }
        self.claim_scratchpad(window);
        self.relayout(true);
    }

    pub(super) fn toggle_scratchpad(&mut self, index: usize) {
        let Some(config) = self.config.scratchpads.get(index).cloned() else {
            return;
        };
        let loaded = self.scratchpad_loaded(&config.name);
        if loaded {
            let visible = self
                .scroller
                .scratchpads
                .get(&config.name)
                .is_some_and(|runtime| runtime.visible && !runtime.hiding);
            if visible {
                self.hide_scratchpad(&config.name);
            } else {
                self.show_scratchpad(&config.name);
            }
            return;
        }

        self.launch_scratchpad(&config, true);
    }

    fn launch_scratchpad(&mut self, config: &ScratchpadConfig, show: bool) {
        let now = self.start_time.elapsed();
        let newest = self.newest_toplevel();
        let runtime = self
            .scroller
            .scratchpads
            .entry(config.name.clone())
            .or_default();
        runtime.show_on_map = show;
        if runtime
            .launching
            .is_some_and(|started| now.saturating_sub(started) < Duration::from_secs(5))
        {
            return;
        }
        runtime.launching = Some(now);
        runtime.newest = newest;
        if let Err(error) = crate::spawn(&config.command, &self.cursor_settings(&self.config.theme))
        {
            if let Some(runtime) = self.scroller.scratchpads.get_mut(&config.name) {
                runtime.launching = None;
            }
            tracing::error!(?error, scratchpad = %config.name, "failed to launch scratchpad");
            return;
        }
        self.ipc.touch();
        // A panel hears once more when the window should have been there.
        let timer = Timer::from_duration(SCRATCHPAD_PATIENCE);
        if let Err(error) = self.loop_handle.insert_source(timer, |_, _, state| {
            state.ipc.touch();
            TimeoutAction::Drop
        }) {
            tracing::warn!(%error, "could not schedule scratchpad patience timer");
        }
    }

    /// Slides away the scratchpads that only stay while they are used, now
    /// that `window` is. One of its own dialogs does not count as leaving.
    pub(super) fn hide_unfocused_scratchpads(&mut self, window: &Window) {
        let names = self
            .config
            .scratchpads
            .iter()
            .filter(|config| config.hide_on_focus_loss)
            .filter(|config| {
                self.scroller
                    .scratchpads
                    .get(&config.name)
                    .filter(|runtime| runtime.visible && !runtime.hiding)
                    .and_then(|runtime| runtime.window.as_ref())
                    .is_some_and(|pad| pad != window && !belongs_to(window, pad))
            })
            .map(|config| config.name.clone())
            .collect::<Vec<_>>();
        for name in names {
            self.hide_scratchpad(&name);
        }
    }

    pub(super) fn toggle_numbered_scratchpad(&mut self, index: usize) {
        if index >= NUMBERED_SCRATCHPAD_COUNT {
            return;
        }
        let name = numbered_scratchpad_name(index);
        let Some(runtime) = self.scroller.scratchpads.get(&name) else {
            return;
        };
        if runtime.visible && !runtime.hiding {
            self.hide_scratchpad(&name);
        } else {
            self.show_scratchpad(&name);
        }
    }

    pub(super) fn assign_numbered_scratchpad(&mut self, index: usize) {
        if index >= NUMBERED_SCRATCHPAD_COUNT {
            return;
        }
        let name = numbered_scratchpad_name(index);
        if self.scroller.focused_scratchpad.as_deref() == Some(&name) {
            self.release_numbered_scratchpad(&name);
            return;
        }
        if self.scratchpad_loaded(&name) {
            return;
        }
        let Some(window) = self
            .scroller
            .focused_mut()
            .and_then(|monitor| {
                monitor
                    .active()
                    .focused
                    .and_then(|focused| monitor.active().windows.get(focused))
            })
            .cloned()
        else {
            return;
        };
        self.stash_window(&window, &name);
    }

    /// Puts window `id` in the first slot that is free. False when none is.
    pub fn stash_in_free_slot(&mut self, id: usize) -> bool {
        let name = (0..NUMBERED_SCRATCHPAD_COUNT)
            .map(numbered_scratchpad_name)
            .find(|name| !self.scratchpad_loaded(name));
        let (Some(name), Some(window)) = (name, self.toplevel_window(id)) else {
            return false;
        };
        if self.is_scratchpad_window(&window) {
            return false;
        }
        self.stash_window(&window, &name);
        true
    }

    /// Takes a window from wherever it is and makes it the hidden window of
    /// the scratchpad `name`.
    fn stash_window(&mut self, window: &Window, name: &str) {
        if let Some(old) = self.scratchpad_name_for_window(window) {
            self.take_scratchpad(&old);
        } else if self
            .scroller
            .minimized
            .iter()
            .any(|item| item.window == *window)
        {
            self.scroller
                .minimized
                .retain(|item| item.window != *window);
            super::minimize::set_suspended(window, false);
        } else {
            let fullscreen = self
                .scroller
                .monitors
                .iter()
                .flat_map(|monitor| &monitor.workspaces)
                .any(|workspace| workspace.fullscreen.as_ref() == Some(window));
            for monitor in &mut self.scroller.monitors {
                monitor.remove_where(|candidate| candidate == window);
            }
            for workspace in &mut self.scroller.parked {
                workspace.remove_where(|candidate| candidate == window);
            }
            if fullscreen {
                self.set_window_fullscreen(window, None);
            }
        }
        self.scroller.animations.remove(&window.id());
        let output = self.scroller.focused_output.clone();
        self.scroller.scratchpads.insert(
            name.into(),
            ScratchpadRuntime {
                window: Some(window.clone()),
                output,
                ..Default::default()
            },
        );
        self.scroller.scratchpad_order.retain(|item| item != name);
        self.scroller.scratchpad_order.push(name.into());
        self.relayout(true);
        self.sync_focus();
        self.ipc.touch();
        crate::drm::redraw(self);
    }

    pub fn release_slot(&mut self, index: usize) {
        self.release_numbered_scratchpad(&numbered_scratchpad_name(index));
    }

    fn release_numbered_scratchpad(&mut self, name: &str) {
        let Some(window) = self.take_scratchpad(name) else {
            return;
        };
        self.return_window(window);
        self.relayout(true);
        self.sync_focus();
        self.ipc.touch();
    }

    pub fn show_scratchpad_by_name(&mut self, name: &str) {
        let Some(index) = self
            .config
            .scratchpads
            .iter()
            .position(|scratchpad| scratchpad.name == name)
        else {
            return;
        };
        if self.scratchpad_loaded(name) {
            self.show_scratchpad(name);
        } else {
            self.toggle_scratchpad(index);
        }
    }

    pub fn toggle_scratchpad_by_name(&mut self, name: &str) {
        if let Some(index) = self
            .config
            .scratchpads
            .iter()
            .position(|scratchpad| scratchpad.name == name)
        {
            self.toggle_scratchpad(index);
        }
    }

    /// Every scratchpad a panel may list. The identifiers are filled in by the
    /// IPC flush, which owns the toplevel list.
    pub fn scratchpad_ipc_state(&self) -> Vec<crate::ipc::ScratchpadState> {
        let now = self.start_time.elapsed();
        let state = |name: String, app_id: String, slot, runtime: Option<&ScratchpadRuntime>| {
            let window = runtime.and_then(|runtime| runtime.window.as_ref());
            let launched = runtime
                .and_then(|runtime| runtime.launching)
                .map(|started| now.saturating_sub(started));
            crate::ipc::ScratchpadState {
                name,
                app_id,
                slot,
                loaded: window.is_some(),
                visible: runtime.is_some_and(|runtime| runtime.visible && !runtime.hiding),
                output: runtime.and_then(|runtime| runtime.output.clone()),
                id: window.map(Window::id),
                identifier: String::new(),
                title: window
                    .map(|window| crate::screencopy::window_metadata(window).0)
                    .unwrap_or_default(),
                starting: launched.is_some_and(|since| since < SCRATCHPAD_PATIENCE),
                unmatched: launched.is_some_and(|since| since >= SCRATCHPAD_PATIENCE),
            }
        };
        let runtime = |name: &str| self.scroller.scratchpads.get(name);
        self.config
            .scratchpads
            .iter()
            .map(|config| {
                state(
                    config.name.clone(),
                    config.app_id.clone(),
                    None,
                    runtime(&config.name),
                )
            })
            .chain((0..NUMBERED_SCRATCHPAD_COUNT).filter_map(|index| {
                let runtime = runtime(&numbered_scratchpad_name(index))?;
                let (_, app_id) = crate::screencopy::window_metadata(runtime.window.as_ref()?);
                Some(state(
                    (index + 1).to_string(),
                    app_id,
                    Some(index),
                    Some(runtime),
                ))
            }))
            .collect()
    }

    pub(super) fn show_scratchpad(&mut self, name: &str) {
        let Some(window) = self
            .scroller
            .scratchpads
            .get(name)
            .and_then(|runtime| runtime.window.clone())
        else {
            return;
        };
        let Some(output) = self.scroller.focused_output.clone() else {
            return;
        };
        let Some(rectangle) = self.scratchpad_rectangle(name, &output) else {
            return;
        };
        let Some(edge) = self.scratchpad_edge(name) else {
            return;
        };
        let previous_focus = self.scroller.focused_mut().and_then(|monitor| {
            monitor
                .active()
                .focused
                .and_then(|index| monitor.active().windows.get(index))
                .map(|window| window.id())
        });
        for monitor in &mut self.scroller.monitors {
            if monitor.name != output {
                monitor.space.unmap_elem(&window);
            }
        }
        let Some(monitor_index) = self.scroller.monitor_index(&output) else {
            return;
        };
        let current = {
            let monitor = &self.scroller.monitors[monitor_index];
            let Some(area) = monitor.work_area() else {
                return;
            };
            monitor
                .space
                .element_location(&window)
                .unwrap_or_else(|| hidden_scratchpad_location(edge, area, rectangle))
        };
        configure_window(&window, rectangle, false);
        let duration = self.animation_duration();
        let position = start_motion(
            &mut self.scroller.animations,
            window.id(),
            Some(current),
            rectangle.loc,
            self.start_time.elapsed(),
            duration,
        );
        let monitor = &mut self.scroller.monitors[monitor_index];
        monitor.space.map_element(window.clone(), position, true);
        monitor.space.raise_element(&window, false);

        let Some(runtime) = self.scroller.scratchpads.get_mut(name) else {
            return;
        };
        runtime.visible = true;
        runtime.hiding = false;
        runtime.output = Some(output);
        runtime.previous_focus = previous_focus;
        self.scroller.focused_scratchpad = Some(name.into());
        self.hide_unfocused_scratchpads(&window);
        self.scroller.scratchpad_order.retain(|item| item != name);
        self.scroller.scratchpad_order.push(name.into());
        self.sync_focus();
        self.ipc.touch();
        crate::drm::redraw(self);
    }

    pub fn hide_scratchpad(&mut self, name: &str) {
        let Some(runtime) = self.scroller.scratchpads.get(name) else {
            return;
        };
        let (Some(window), Some(output)) = (runtime.window.clone(), runtime.output.clone()) else {
            return;
        };
        let previous_focus = runtime.previous_focus;
        let Some(monitor_index) = self.scroller.monitor_index(&output) else {
            if let Some(runtime) = self.scroller.scratchpads.get_mut(name) {
                runtime.visible = false;
                runtime.hiding = false;
                runtime.output = None;
            }
            if self.scroller.focused_scratchpad.as_deref() == Some(name) {
                self.scroller.focused_scratchpad = None;
            }
            self.ipc.touch();
            return;
        };
        let Some(rectangle) = self.scratchpad_rectangle(name, &output) else {
            return;
        };
        let Some(edge) = self.scratchpad_edge(name) else {
            return;
        };
        let (area, current) = {
            let monitor = &self.scroller.monitors[monitor_index];
            let Some(area) = monitor.work_area() else {
                return;
            };
            (
                area,
                monitor
                    .space
                    .element_location(&window)
                    .unwrap_or(rectangle.loc),
            )
        };
        let hidden = hidden_scratchpad_location(edge, area, rectangle);
        let duration = self.animation_duration();
        let position = start_motion(
            &mut self.scroller.animations,
            window.id(),
            Some(current),
            hidden,
            self.start_time.elapsed(),
            duration,
        );
        let monitor = &mut self.scroller.monitors[monitor_index];
        monitor.space.map_element(window.clone(), position, true);
        if duration.is_none() {
            monitor.space.unmap_elem(&window);
        }
        let Some(runtime) = self.scroller.scratchpads.get_mut(name) else {
            return;
        };
        runtime.hiding = duration.is_some();
        runtime.visible = duration.is_some();
        if self.scroller.focused_scratchpad.as_deref() == Some(name) {
            self.scroller.focused_scratchpad = None;
            if let Some(id) = previous_focus {
                self.focus_window_by_id(id);
            } else {
                self.sync_focus();
            }
        }
        self.ipc.touch();
        crate::drm::redraw(self);
    }

    pub fn reset_scratchpad(&mut self, name: &str) {
        self.scroller.scratchpad_geometry.remove(name);
        self.save_scratchpad_geometry();
        if self
            .scroller
            .scratchpads
            .get(name)
            .is_some_and(|runtime| runtime.visible)
        {
            self.show_scratchpad(name);
        }
    }
}

#[test]
fn only_a_new_place_forgets_where_the_mouse_left_it() {
    let old = ScratchpadConfig {
        name: "notes".into(),
        command: vec!["notes".into()],
        app_id: "Notes".into(),
        edge: ScratchpadEdge::Top,
        center: false,
        size: [50.0, 50.0],
        position: None,
        margin: 20,
        autostart: false,
        hide_on_focus_loss: false,
    };
    assert!(old.is("notes") && !old.is("notes2"));
    let renamed = ScratchpadConfig {
        command: vec!["other".into()],
        autostart: true,
        ..old.clone()
    };
    assert!(same_place(&old, &renamed));
    assert!(!same_place(
        &old,
        &ScratchpadConfig {
            size: [50.0, 60.0],
            ..old.clone()
        }
    ));
    assert!(!same_place(
        &old,
        &ScratchpadConfig {
            edge: ScratchpadEdge::Left,
            ..old.clone()
        }
    ));
    assert!(!same_place(
        &old,
        &ScratchpadConfig {
            center: true,
            ..old.clone()
        }
    ));
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct SavedScratchpadGeometry {
    pub(super) location: [i32; 2],
    pub(super) size: [i32; 2],
}

#[derive(Default)]
pub(super) struct ScratchpadRuntime {
    pub(super) window: Option<Window>,
    pub(super) visible: bool,
    pub(super) hiding: bool,
    pub(super) show_on_map: bool,
    pub(super) output: Option<String>,
    pub(super) previous_focus: Option<usize>,
    pub(super) launching: Option<Duration>,
    /// The newest window there was at that time.
    newest: Option<usize>,
}

impl ScratchpadRuntime {
    /// Whether window `id` can be the one that was started for this scratchpad.
    fn expects(&self, id: usize, now: Duration) -> bool {
        self.window.is_none()
            && Some(id) > self.newest
            && self
                .launching
                .is_some_and(|started| now.saturating_sub(started) < SCRATCHPAD_CLAIM)
    }
}

#[test]
fn a_scratchpad_takes_only_the_window_it_started() {
    let at = Duration::from_secs;
    // Never started: the app was opened the usual way.
    assert!(!ScratchpadRuntime::default().expects(5, at(1)));
    let started = ScratchpadRuntime {
        launching: Some(at(10)),
        newest: Some(4),
        ..Default::default()
    };
    assert!(started.expects(5, at(12)));
    assert!(!started.expects(4, at(12)), "it was open before");
    assert!(!started.expects(5, at(71)), "too late to be the one");
}


pub(super) fn scratchpad_state_path() -> Option<PathBuf> {
    crate::dirs::base(&["XDG_STATE_HOME"], ".local/state")
        .map(|root| root.join("rougarou/scratchpads.json"))
}

pub(super) fn configured_scratchpad_rectangle(
    config: &ScratchpadConfig,
    area: Rectangle<i32, Logical>,
) -> Rectangle<i32, Logical> {
    scratchpad_rectangle_from_options(
        config.size,
        config.position,
        config.edge,
        config.center,
        config.margin,
        area,
    )
}

pub(crate) fn scratchpad_rectangle_from_options(
    percent: [f64; 2],
    position: Option<[f64; 2]>,
    edge: ScratchpadEdge,
    center: bool,
    margin: i32,
    area: Rectangle<i32, Logical>,
) -> Rectangle<i32, Logical> {
    let rect = rougarou_config::geometry::scratchpad_rectangle_from_options(
        percent,
        position,
        edge,
        center,
        margin,
        rougarou_config::geometry::Rect::new(area.loc.x, area.loc.y, area.size.w, area.size.h),
    );
    Rectangle::new((rect.x, rect.y).into(), (rect.w, rect.h).into())
}

pub(super) fn numbered_scratchpad_name(index: usize) -> String {
    format!("{NUMBERED_SCRATCHPAD_PREFIX}{index}")
}

pub(super) fn numbered_scratchpad_index(name: &str) -> Option<usize> {
    name.strip_prefix(NUMBERED_SCRATCHPAD_PREFIX)?
        .parse::<usize>()
        .ok()
        .filter(|index| *index < NUMBERED_SCRATCHPAD_COUNT)
}

pub(super) fn hidden_scratchpad_location(
    edge: ScratchpadEdge,
    area: Rectangle<i32, Logical>,
    rectangle: Rectangle<i32, Logical>,
) -> Point<i32, Logical> {
    match edge {
        ScratchpadEdge::Top => (rectangle.loc.x, area.loc.y - rectangle.size.h),
        ScratchpadEdge::Bottom => (rectangle.loc.x, area.loc.y + area.size.h),
        ScratchpadEdge::Left => (area.loc.x - rectangle.size.w, rectangle.loc.y),
        ScratchpadEdge::Right => (area.loc.x + area.size.w, rectangle.loc.y),
    }
    .into()
}

