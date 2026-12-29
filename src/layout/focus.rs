use super::*;

impl Rougarou {
    pub(crate) fn sync_focus(&mut self) {
        if self.session_locked() {
            // Nothing but the lock surface may hold the keyboard, not even
            // an exclusive layer surface. Popup grabs end with their focus.
            let focus = self.lock_keyboard_focus().map(KeyboardFocus::Surface);
            self.keyboard()
                .set_focus(self, focus, SERIAL_COUNTER.next_serial());
            return;
        }
        let active_output = self.scroller.focused_output.clone();
        let exclusive = self.exclusive_keyboard_surface();
        if exclusive.is_some() && self.leave_overview().is_some() {
            self.retarget_overview(true);
        }
        let overview = self.overview_active();
        let focused_surface = exclusive.map(KeyboardFocus::Surface).or_else(|| {
            if overview {
                return self.shelf_surface().map(KeyboardFocus::Surface);
            }
            if let Some(name) = &self.scroller.focused_scratchpad
                && let Some(focus) = self
                    .scroller
                    .scratchpads
                    .get(name)
                    .filter(|runtime| {
                        runtime.visible && runtime.output.as_deref() == active_output.as_deref()
                    })
                    .and_then(|runtime| runtime.window.as_ref())
                    .and_then(window_keyboard_focus)
            {
                return Some(focus);
            }
            self.scroller
                .monitors
                .iter()
                .find(|monitor| Some(monitor.name.as_str()) == active_output.as_deref())
                .and_then(|monitor| {
                    let workspace = monitor.active();
                    workspace
                        .fullscreen
                        .as_ref()
                        .and_then(window_keyboard_focus)
                        .or_else(|| workspace.focused_window().and_then(window_keyboard_focus))
                })
        });

        let next_activated = if overview {
            None
        } else if let Some(name) = &self.scroller.focused_scratchpad
            && let Some(window) = self
                .scroller
                .scratchpads
                .get(name)
                .filter(|runtime| {
                    runtime.visible && runtime.output.as_deref() == active_output.as_deref()
                })
                .and_then(|runtime| runtime.window.as_ref())
        {
            Some(window.clone())
        } else {
            self.scroller
                .monitors
                .iter()
                .find(|monitor| Some(monitor.name.as_str()) == active_output.as_deref())
                .and_then(|monitor| {
                    let workspace = monitor.active();
                    workspace
                        .fullscreen
                        .as_ref()
                        .or_else(|| workspace.focused_window())
                        .cloned()
                })
        };

        let set_and_configure = |window: &Window, active: bool| {
            window.set_activated(active);
            if let Some(surface) = window.toplevel()
                && surface.is_initial_configure_sent()
            {
                surface.send_pending_configure();
            }
        };
        if self.scroller.last_activated != next_activated {
            if let Some(previous) = self.scroller.last_activated.take() {
                set_and_configure(&previous, false);
            }
            if let Some(window) = &next_activated {
                set_and_configure(window, true);
            }
            self.scroller.last_activated = next_activated;
        } else if let Some(window) = &self.scroller.last_activated {
            // Re-assert on the active window in case it just finished its
            // initial configure and has a pending activated state.
            set_and_configure(window, true);
        }
        let keyboard = self.keyboard();
        // Reading the outgoing focus clones it, and `sync_focus` runs on layer
        // surface commits, so only pay for it when there is an inhibitor to
        // retarget. Smithay exposes no way to enumerate inhibitors, which is why
        // the previous focus has to be captured before it is replaced.
        let inhibiting = self.seat.keyboard_shortcuts_inhibited();
        let previous = inhibiting.then(|| keyboard.current_focus()).flatten();
        let current = inhibiting.then(|| focused_surface.clone()).flatten();
        keyboard.set_focus(self, focused_surface, SERIAL_COUNTER.next_serial());
        if inhibiting {
            self.retarget_shortcuts_inhibitors(previous.as_ref(), current.as_ref());
        }
        self.try_pending_paste();
    }

    /// A shortcuts inhibitor only holds while its surface has keyboard focus, so
    /// a background window cannot swallow every binding and trap the user.
    pub(super) fn retarget_shortcuts_inhibitors(
        &self,
        previous: Option<&KeyboardFocus>,
        current: Option<&KeyboardFocus>,
    ) {
        if previous == current {
            return;
        }
        if let Some(inhibitor) = previous
            .and_then(|focus| focus.wl_surface())
            .and_then(|surface| self.seat.keyboard_shortcuts_inhibitor_for_surface(&surface))
        {
            inhibitor.inactivate();
        }
        if let Some(inhibitor) = current
            .and_then(|focus| focus.wl_surface())
            .and_then(|surface| self.seat.keyboard_shortcuts_inhibitor_for_surface(&surface))
        {
            inhibitor.activate();
        }
    }

    /// Whether a panel or bar above the windows takes clicks at this place.
    pub(crate) fn shell_covers(&self, position: Point<f64, Logical>) -> bool {
        let Some(monitor) = self.monitor_at(position) else { return false };
        let Some(geometry) = monitor.space.output_geometry(&monitor.output) else { return false };
        let local = position - geometry.loc.to_f64();
        let layers = layer_map_for_output(&monitor.output);
        [Layer::Overlay, Layer::Top].into_iter().any(|level| {
            layers.layers_on(level).any(|layer| {
                layers.layer_geometry(layer).is_some_and(|place| {
                    let inside = local - place.loc.to_f64();
                    layer.surface_under(inside, WindowSurfaceType::ALL).is_some()
                })
            })
        })
    }

    /// Asks menus of the shell to close, because something else was clicked. The shell sees its own clicks itself.
    pub(crate) fn close_shell_menus(&self) {
        for monitor in &self.scroller.monitors {
            for layer in layer_map_for_output(&monitor.output).layers() {
                if layer.namespace() == "rougarou-menu" {
                    layer.layer_surface().send_close();
                }
            }
        }
    }

    pub(crate) fn has_exclusive_keyboard_layer(&self) -> bool {
        self.exclusive_keyboard_surface().is_some()
    }

    pub(super) fn exclusive_keyboard_surface(&self) -> Option<WlSurface> {
        let focused_output = self.scroller.focused_output.as_deref();
        self.scroller
            .monitors
            .iter()
            .filter(|monitor| Some(monitor.name.as_str()) == focused_output)
            .chain(
                self.scroller
                    .monitors
                    .iter()
                    .filter(|monitor| Some(monitor.name.as_str()) != focused_output),
            )
            .find_map(|monitor| {
                let layers = layer_map_for_output(&monitor.output);
                layers
                    .layers()
                    .rev()
                    .find(|surface| {
                        let state = surface.cached_state();
                        is_exclusive_keyboard_layer(state.layer, state.keyboard_interactivity)
                    })
                    .map(|surface| surface.wl_surface().clone())
            })
    }
}

pub(crate) fn is_exclusive_keyboard_layer(
    layer: Layer,
    interactivity: KeyboardInteractivity,
) -> bool {
    matches!(layer, Layer::Top | Layer::Overlay)
        && interactivity == KeyboardInteractivity::Exclusive
}

/// The keyboard focus target for a window. Prefers the `X11Surface`, because
/// that is the arm that moves the X server's input focus; see
/// [`crate::handlers::KeyboardFocus`].
pub(super) fn window_keyboard_focus(window: &Window) -> Option<KeyboardFocus> {
    if let Some(surface) = window.x11_surface() {
        return KeyboardFocus::x11(surface);
    }
    window
        .toplevel()
        .map(|surface| KeyboardFocus::Surface(surface.wl_surface().clone()))
}

