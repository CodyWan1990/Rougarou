use super::*;

/// Keep a surface's `wp_fractional_scale_v1` preferred scale aligned with its
/// current primary scanout output, matching what it is actually drawn at.
pub(super) fn refresh_fractional_scale(surface: &WlSurface, states: &SurfaceData) {
    if let Some(primary) = surface_primary_scanout_output(surface, states) {
        with_fractional_scale(states, |fractional| {
            fractional.set_preferred_scale(primary.current_scale().fractional_scale());
        });
    }
}

impl Rougarou {
    fn unblock_surfaces(
        &mut self,
        output: &Output,
        mut ready: impl FnMut(&WlSurface, &smithay::wayland::compositor::SurfaceData) -> bool,
    ) {
        let mut clients = Vec::<Client>::new();
        let mut collect =
            |surface: &WlSurface, states: &smithay::wayland::compositor::SurfaceData| {
                if !ready(surface, states) {
                    return;
                }
                if let Some(client) = surface.client()
                    && !clients.iter().any(|known| known.id() == client.id())
                {
                    clients.push(client);
                }
            };
        for window in self.windows_on(output) {
            window.with_surfaces(&mut collect);
        }
        let layers = layer_map_for_output(output);
        for layer in layers.layers() {
            layer.with_surfaces(&mut collect);
        }
        drop(layers);

        let display_handle = self.display_handle.clone();
        for client in clients {
            self.client_compositor_state(&client)
                .blocker_cleared(self, &display_handle);
        }
    }

    pub fn pre_repaint(&mut self, output: &Output, frame_target: Time<Monotonic>) {
        self.unblock_surfaces(output, |_, states| {
            let Some(commit_timer) = states.data_map.get::<CommitTimerBarrierStateUserData>()
            else {
                return false;
            };
            commit_timer
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .signal_until(frame_target);
            true
        });
    }

    pub fn send_frames(&mut self, output: &Output) {
        let time = self.start_time.elapsed();
        // A surface hears from the output it was last presented on, every
        // frame. One that was not presented anywhere - a column scrolled off
        // screen - still hears now and then, so it keeps running, but it can no
        // longer spin its client at whatever rate this output is redrawn.
        let throttle = Some(HIDDEN_SURFACE_FRAME_INTERVAL);
        let mut clients = Vec::<Client>::new();
        let mut unblock_fifo =
            |surface: &WlSurface, states: &smithay::wayland::compositor::SurfaceData| {
                if surface_primary_scanout_output(surface, states)
                    .is_some_and(|primary| primary != *output)
                {
                    return;
                }
                let Some(barrier) = states
                    .cached_state
                    .get::<FifoBarrierCachedState>()
                    .current()
                    .barrier
                    .take()
                else {
                    return;
                };
                barrier.signal();
                if let Some(client) = surface.client()
                    && !clients.iter().any(|known| known.id() == client.id())
                {
                    clients.push(client);
                }
            };
        for window in self.windows_on(output) {
            window.send_frame(output, time, throttle, surface_primary_scanout_output);
            window.with_surfaces(&mut unblock_fifo);
        }
        let layers = layer_map_for_output(output);
        for layer in layers.layers() {
            layer.send_frame(output, time, throttle, surface_primary_scanout_output);
            layer.with_surfaces(&mut unblock_fifo);
        }
        drop(layers);
        self.send_lock_frames(output, time);

        let display_handle = self.display_handle.clone();
        for client in clients {
            self.client_compositor_state(&client)
                .blocker_cleared(self, &display_handle);
        }
    }

    /// `window_namespace` is what [`Effects::window_namespace`](crate::render::Effects::window_namespace)
    /// gave for the frame.
    pub fn take_presentation_feedback(
        &self,
        output: &Output,
        states: &RenderElementStates,
        window_namespace: usize,
    ) -> OutputPresentationFeedback {
        let mut feedback = OutputPresentationFeedback::new(output);
        // A window drawn through the corner/opacity shader goes by another id. Looked up by its
        // own it counts as hidden, and gets one frame callback a second.
        let namespace = |surface: &WlSurface| {
            states
                .element_render_state(surface)
                .is_none()
                .then_some(window_namespace)
        };
        let update = |surface: &WlSurface, data: &smithay::wayland::compositor::SurfaceData| {
            update_surface_primary_scanout_output(
                surface,
                output,
                data,
                namespace(surface),
                states,
                default_primary_scanout_output_compare,
            );
            refresh_fractional_scale(surface, data);
        };
        let flags = |surface: &WlSurface, _: &smithay::wayland::compositor::SurfaceData| {
            surface_presentation_feedback_flags_from_states(surface, namespace(surface), states)
        };
        for window in self.windows_on(output) {
            window.with_surfaces(update);
            window.take_presentation_feedback(&mut feedback, surface_primary_scanout_output, flags);
        }
        for layer in layer_map_for_output(output).layers() {
            layer.with_surfaces(update);
            layer.take_presentation_feedback(&mut feedback, surface_primary_scanout_output, flags);
        }
        // A window dragged to another monitor leaves this space, so the loops
        // above never see it again and it keeps naming this output as its
        // primary. The new monitor then loses the refresh-rate tie-break to
        // the stale claim whenever it is the slower one, and the window gets
        // only the hidden-surface trickle of frame callbacks. Drop the claim
        // here so the monitor that shows it now can take it.
        for monitor in &self.scroller.monitors {
            if monitor.output == *output {
                continue;
            }
            for window in monitor.space.elements() {
                window.with_surfaces(|surface, data| {
                    if surface_primary_scanout_output(surface, data).as_ref() == Some(output) {
                        update_surface_primary_scanout_output(
                            surface,
                            output,
                            data,
                            namespace(surface),
                            states,
                            default_primary_scanout_output_compare,
                        );
                    }
                });
            }
        }
        feedback
    }

    pub fn finish_frame(&mut self) {
        for monitor in &mut self.scroller.monitors {
            monitor.space.refresh();
        }
        self.popups.cleanup();
        // Pruned here rather than while collecting elements: the fullscreen path
        // returns before that, and a game can stay fullscreen for hours.
        self.blur_surfaces.retain(Resource::is_alive);
    }
}
