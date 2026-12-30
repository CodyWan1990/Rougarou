use super::*;

pub(super) fn to_smithay_transform(transform: crate::config::Transform) -> Transform {
    match transform {
        crate::config::Transform::Normal => Transform::Normal,
        crate::config::Transform::_90 => Transform::_90,
        crate::config::Transform::_180 => Transform::_180,
        crate::config::Transform::_270 => Transform::_270,
        crate::config::Transform::Flipped => Transform::Flipped,
        crate::config::Transform::Flipped90 => Transform::Flipped90,
        crate::config::Transform::Flipped180 => Transform::Flipped180,
        crate::config::Transform::Flipped270 => Transform::Flipped270,
    }
}

pub(super) fn logical_output_size(mode: Mode, transform: Transform, scale: f64) -> Size<i32, Logical> {
    transform
        .transform_size(mode.size)
        .to_f64()
        .to_logical(scale)
        .to_i32_ceil()
}

impl DirectBackend {
    pub(super) fn apply_monitor_changes(
        &mut self,
        state: &mut Rougarou,
        monitors: &[MonitorConfig],
    ) -> Vec<String> {
        let mut errors = Vec::new();
        // `state.config` is still the config being replaced, so this compares
        // the old placement with the new one.
        let configured_position = |monitors: &[MonitorConfig], name: &str| {
            monitors
                .iter()
                .find(|monitor| monitor.connector == name)
                .and_then(|monitor| monitor.position)
        };
        let mut geometry_changed = self.outputs.iter().any(|active| {
            let name = active.output.name();
            configured_position(&state.config.monitors, &name)
                != configured_position(monitors, &name)
        });
        for active in &mut self.outputs {
            let Some(connector) = self
                .scanner
                .connectors()
                .values()
                .find(|connector| connector.handle() == active.connector)
            else {
                continue;
            };
            let name = active.output.name();
            let config = monitors.iter().find(|monitor| monitor.connector == name);
            let transform = config.map_or(Transform::Normal, |monitor| {
                to_smithay_transform(monitor.transform)
            });
            let scale = config.map_or(1.0, |monitor| monitor.scale);
            let current_mode = active.output.current_mode();
            let current_transform = active.output.current_transform();
            let current_scale = active.output.current_scale().fractional_scale();
            let mut applied_mode = None;

            match requested_mode(connector, config) {
                Ok(target) if current_mode != Some(Mode::from(target)) => {
                    let mode = Mode::from(target);
                    let empty =
                        DrmOutputRenderElements::<GlesRenderer, PawRenderElements>::default();
                    let previous = active
                        .kms
                        .with_compositor(|compositor| compositor.current_mode());
                    match active.kms.use_mode(target, &mut self.renderer, &empty) {
                        Ok(()) => applied_mode = Some(mode),
                        Err(error) => {
                            warn!(connector = %name, ?error, "could not apply monitor mode");
                            let changed = active
                                .kms
                                .with_compositor(|compositor| compositor.pending_mode())
                                != previous;
                            let rollback = changed
                                .then(|| active.kms.use_mode(previous, &mut self.renderer, &empty))
                                .and_then(Result::err);
                            if let Some(rollback) = rollback {
                                error!(connector = %name, ?rollback, "could not restore previous monitor mode");
                                errors.push(format!(
                                    "{name}: could not apply requested mode ({error}) or restore the previous mode ({rollback})"
                                ));
                            } else {
                                errors.push(format!(
                                    "{name}: could not apply requested mode: {error}"
                                ));
                            }
                        }
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    warn!(connector = %name, %error, "could not apply monitor mode");
                    errors.push(format!("{name}: {error}"));
                }
            }

            let transform_changed = transform != current_transform;
            let scale_changed = scale != current_scale;
            if applied_mode.is_none() && !transform_changed && !scale_changed {
                continue;
            }
            let old_size = current_mode
                .map(|mode| logical_output_size(mode, current_transform, current_scale));
            let new_size = applied_mode
                .or(current_mode)
                .map(|mode| logical_output_size(mode, transform, scale));
            geometry_changed |= old_size != new_size;
            active.output.change_current_state(
                applied_mode,
                transform_changed.then_some(transform),
                scale_changed.then_some(OutputScale::Fractional(scale)),
                None,
            );
            info!(connector = %name, mode = ?active.output.current_mode(), ?scale, ?transform, "changed monitor configuration");
        }

        for index in 0..self.outputs.len() {
            let name = self.outputs[index].output.name();
            let path = monitors
                .iter()
                .find(|monitor| monitor.connector == name)
                .and_then(|monitor| monitor.color_profile.as_ref());
            if let Err(error) = self.update_profile(state, index, path) {
                errors.push(format!("{name}: could not use the colour profile: {error}"));
            }
        }

        let copies = |monitors: &[MonitorConfig]| {
            monitors
                .iter()
                .filter_map(|m| Some((m.connector.clone(), m.copies()?.to_owned())))
                .collect::<Vec<_>>()
        };
        if copies(&state.config.monitors) != copies(monitors) {
            let old = std::mem::replace(&mut state.config.monitors, monitors.to_vec());
            if let Err(error) = self.rescan(state) {
                errors.push(format!("could not change which monitors are copied: {error}"));
            }
            state.config.monitors = old;
            geometry_changed = true;
        }

        if geometry_changed {
            self.reflow_automatic_outputs(state, monitors);
        }
        errors
    }

    /// Places every output again: the ones `monitors` positions where it says,
    /// the rest in the first free space from the left.
    pub(super) fn reflow_automatic_outputs(&self, state: &mut Rougarou, monitors: &[MonitorConfig]) {
        let specifications = self
            .outputs
            .iter()
            .filter(|active| active.mirror.is_none())
            .filter_map(|active| {
                let mode = active.output.current_mode()?;
                let name = active.output.name();
                let scale = active.output.current_scale().fractional_scale();
                let size = logical_output_size(mode, active.output.current_transform(), scale);
                let position = monitors
                    .iter()
                    .find(|monitor| monitor.connector == name)
                    .and_then(|monitor| monitor.position)
                    .map(|[x, y]| (x, y).into());
                Some((active.output.clone(), size, position))
            })
            .collect::<Vec<_>>();
        let positions = automatic_positions(
            &specifications
                .iter()
                .map(|(_, size, position)| (*size, *position))
                .collect::<Vec<_>>(),
        );
        for ((output, _, _), position) in specifications.into_iter().zip(positions) {
            state.reposition_output(&output, position);
        }

        let pointer = state.pointer();
        pointer.set_location(crate::input::constrain_pointer(
            pointer.current_location(),
            state.output_rects(),
        ));
        for output in &self.outputs {
            layer_map_for_output(&output.output).arrange();
        }
    }

    pub(super) fn rescan(&mut self, state: &mut Rougarou) -> Result<(), Box<dyn std::error::Error>> {
        if !self.manager.device().is_active() {
            return Ok(());
        }
        let scan = self.scanner.scan_connectors(self.manager.device())?;
        // A changed connector keeps its layout; a disconnected one hands it over.
        for (connectors, preserve_layout) in [(&scan.disconnected, false), (&scan.changed, true)] {
            let known = connectors
                .iter()
                .filter_map(|(connector, _)| {
                    self.outputs
                        .iter()
                        .any(|output| output.connector == connector.handle())
                        .then_some(connector.handle())
                })
                .collect::<Vec<_>>();
            for connector in known {
                self.disconnect(state, connector, preserve_layout);
            }
        }

        // Those that copied a monitor that is gone, or should do something else now, start over.
        for name in self.misplaced(state) {
            self.disconnect(state, name, false);
        }
        let mut connected = self.connect_missing(state);
        // What they copy may only have come up just now.
        let misplaced = self.misplaced(state);
        for name in &misplaced {
            self.disconnect(state, *name, false);
        }
        if !misplaced.is_empty() {
            connected |= self.connect_missing(state);
        }
        // `connect` places each output against the ones before it, so an
        // automatic monitor listed first takes the spot a later one is
        // configured for. Placing them all again, configured first, gives the
        // same layout a config reload would.
        if connected {
            let monitors = state.config.monitors.clone();
            self.reflow_automatic_outputs(state, &monitors);
        }
        Ok(())
    }

    /// The monitor that `name` is configured to copy, if it is there and shows something of its own.
    pub(super) fn source_for(&self, state: &Rougarou, name: &str) -> Option<String> {
        let source = state
            .config
            .monitors
            .iter()
            .find(|monitor| monitor.connector == name)?
            .copies()?;
        self.outputs
            .iter()
            .any(|o| o.output.name() == source && o.mirror.is_none())
            .then(|| source.to_owned())
    }

    /// Outputs that copy the wrong monitor, or should copy one and do not.
    pub(super) fn misplaced(&self, state: &Rougarou) -> Vec<connector::Handle> {
        self.outputs
            .iter()
            .filter(|o| {
                let now = o.mirror.as_ref().map(|m| m.source.clone());
                let name = o.output.name();
                // One that others copy keeps its own picture, whatever its own entry says.
                let copied = self
                    .outputs
                    .iter()
                    .any(|other| other.mirror.as_ref().is_some_and(|m| m.source == name));
                !copied && now != self.source_for(state, &name)
            })
            .map(|o| o.connector)
            .collect()
    }

    /// Turns on every connected monitor that is not on yet. Returns whether there were any.
    pub(super) fn connect_missing(&mut self, state: &mut Rougarou) -> bool {
        let legacy = state.config.backend.connector.as_deref();
        let mut candidates = self
            .scanner
            .connectors()
            .values()
            .filter(|connector| connector.state() == connector::State::Connected)
            .filter(|connector| {
                !self
                    .outputs
                    .iter()
                    .any(|output| output.connector == connector.handle())
            })
            .filter_map(|connector| {
                let name = connector_name(connector);
                let crtc = self.scanner.crtc_for_connector(&connector.handle())?;
                Some((name, connector.clone(), crtc))
            })
            .filter(|(name, _, _)| legacy.is_none_or(|wanted| wanted == name))
            .collect::<Vec<_>>();
        candidates.sort_by_key(|(name, _, _)| {
            (
                state
                    .config
                    .monitors
                    .iter()
                    .position(|monitor| monitor.connector == *name)
                    .unwrap_or(usize::MAX),
                name.clone(),
            )
        });
        let connected = !candidates.is_empty();
        for (_, connector, crtc) in candidates {
            if let Err(error) = self.connect(state, connector, crtc) {
                warn!(?error, "failed to enable connector");
            }
        }
        connected
    }

    pub(super) fn connect(
        &mut self,
        state: &mut Rougarou,
        connector: connector::Info,
        crtc: crtc::Handle,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let name = connector_name(&connector);
        let config = state
            .config
            .monitors
            .iter()
            .find(|monitor| monitor.connector == name)
            .cloned();
        let drm_mode = select_mode(&connector, config.as_ref())?;
        let mode = Mode::from(drm_mode);
        let preferred = preferred_mode(&connector).map_or(mode, Mode::from);
        let transform = config
            .as_ref()
            .map_or(Transform::Normal, |value| to_smithay_transform(value.transform));
        let scale = config.as_ref().map_or(1.0, |value| value.scale);
        let size = logical_output_size(mode, transform, scale);
        let configured: Option<Point<i32, Logical>> = config
            .as_ref()
            .and_then(|value| value.position)
            .map(|[x, y]| (x, y).into());
        let overlaps = |position| {
            state
                .output_rects()
                .any(|geometry| geometry.overlaps(Rectangle::new(position, size)))
        };
        let position = match configured {
            Some(position) if overlaps(position) => {
                warn!(connector = %name, ?position, "monitor placement overlaps; using automatic placement");
                automatic_position(state.output_rects(), size)
            }
            Some(position) => position,
            None => automatic_position(state.output_rects(), size),
        };
        let info = display_info::for_connector(self.manager.device(), connector.handle());
        let (width, height) = connector.size().unwrap_or((0, 0));
        let output = Output::new(
            name.clone(),
            PhysicalProperties {
                size: (width as i32, height as i32).into(),
                subpixel: connector.subpixel().into(),
                make: info
                    .as_ref()
                    .and_then(|value| value.make())
                    .unwrap_or_else(|| "Unknown".into()),
                model: info
                    .as_ref()
                    .and_then(|value| value.model())
                    .unwrap_or_else(|| "Unknown".into()),
                serial_number: info
                    .as_ref()
                    .and_then(|value| value.serial())
                    .unwrap_or_else(|| "Unknown".into()),
            },
        );
        for advertised in connector.modes() {
            output.add_mode(Mode::from(*advertised));
        }
        output.set_preferred(preferred);
        output.change_current_state(
            Some(mode),
            Some(transform),
            Some(OutputScale::Fractional(scale)),
            Some(position),
        );

        let empty = DrmOutputRenderElements::<GlesRenderer, PawRenderElements>::default();
        let kms = self.manager.lock().initialize_output(
            crtc,
            drm_mode,
            &[connector.handle()],
            &output,
            None,
            &mut self.renderer,
            &empty,
        )?;
        let vrr_policy = config
            .as_ref()
            .map_or(VrrPolicy::Automatic, |value| value.vrr);
        let vrr_support = kms
            .with_compositor(|compositor| compositor.vrr_supported(connector.handle()))
            .unwrap_or_else(|error| {
                warn!(connector = %name, ?error, "failed to query VRR support");
                VrrSupport::NotSupported
            });
        let mirror = self.source_for(state, &name);
        let global = mirror.is_none().then(|| {
            let global = output.create_global::<Rougarou>(&state.display_handle);
            state.output_added(&output, position);
            global
        });
        let copied = mirror.clone();
        self.outputs.push(ActiveOutput {
            connector: connector.handle(),
            crtc,
            output,
            global,
            mirror: mirror.map(|source| Mirror {
                source,
                texture: None,
                stale: true,
            }),
            profile: None,
            kms,
            dirty: true,
            frame_pending: false,
            repaint_scheduled: false,
            frame_callbacks_deferred: false,
            direct_scanout_active: false,
            vrr_policy,
            vrr_support,
            vrr_requested: None,
            vrr_active: false,
        });
        info!(connector = %name, size = ?mode.size, refresh = mode.refresh, ?position, ?scale, ?transform, ?vrr_policy, ?vrr_support, ?copied, "enabled output");
        let path = config.and_then(|config| config.color_profile);
        let index = self.outputs.len() - 1;
        if let Err(error) = self.update_profile(state, index, path.as_ref()) {
            warn!(connector = %name, %error, "could not use the colour profile");
        }
        Ok(())
    }

    /// Loads the monitor's colour profile and `ramp`, a night light's, into its colour tables.
    pub(super) fn load_colors(&self, crtc: crtc::Handle, ramp: Option<&[u16]>) -> Result<(), String> {
        let profile = self
            .outputs
            .iter()
            .find(|active| active.crtc == crtc)
            .and_then(|active| active.profile.as_ref())
            .map(|(_, profile)| profile);
        let device = self.manager.device();
        let size = || {
            let info = device.get_crtc(crtc).map_err(|error| error.to_string())?;
            Ok::<_, String>(info.gamma_length() as usize)
        };
        match (profile, ramp) {
            (Some(profile), ramp) if profile.has_shape() => {
                crate::color::apply(device, crtc, profile, ramp).inspect_err(|_| {
                    // Half a profile would look worse than none.
                    let _ = size().and_then(|size| {
                        self.load_gamma(crtc, &crate::gamma::linear_ramp(size))
                    });
                })
            }
            (Some(profile), ramp) => self.load_gamma(crtc, &profile.table(ramp, size()?)),
            (None, Some(ramp)) => self.load_gamma(crtc, ramp),
            (None, None) => self.load_gamma(crtc, &crate::gamma::linear_ramp(size()?)),
        }
    }

    /// Reads the profile a monitor is configured to use, if that is another than now.
    pub(super) fn update_profile(
        &mut self,
        state: &Rougarou,
        index: usize,
        path: Option<&PathBuf>,
    ) -> Result<(), String> {
        let path = path.filter(|path| !path.as_os_str().is_empty());
        let active = &mut self.outputs[index];
        if active.profile.as_ref().map(|p| &p.0) == path {
            return Ok(());
        }
        let loaded = path.map(|path| crate::color::Profile::load(path).map(|p| (path.clone(), p)));
        let (profile, result) = match loaded.transpose() {
            Ok(profile) => (profile, Ok(())),
            Err(error) => (None, Err(error)),
        };
        active.profile = profile;
        let (name, crtc) = (active.output.name(), active.crtc);
        let ramp = state.gamma.ramps().find(|r| r.0 == name).map(|r| r.1);
        self.load_colors(crtc, ramp)?;
        info!(connector = %name, ?path, "changed the colour profile");
        result
    }

    /// The legacy gamma ioctl: atomic drivers implement it with their own
    /// commit, so it needs nothing from the frame path.
    pub(super) fn load_gamma(&self, crtc: crtc::Handle, ramp: &[u16]) -> Result<(), String> {
        let size = ramp.len() / 3;
        let (red, rest) = ramp.split_at(size);
        let (green, blue) = rest.split_at(size);
        self.manager
            .device()
            .set_gamma(crtc, red, green, blue)
            .map_err(|error| error.to_string())
    }

    pub(super) fn disconnect(
        &mut self,
        state: &mut Rougarou,
        connector: connector::Handle,
        preserve_layout: bool,
    ) {
        let Some(index) = self
            .outputs
            .iter()
            .position(|output| output.connector == connector)
        else {
            return;
        };
        let mut active = self.outputs.remove(index);
        let Some(global) = active.global.take() else {
            info!(connector = %active.output.name(), "stopped copying a monitor");
            return;
        };
        state.screencopy_state.fail_output(&active.output);
        state.gamma_output_removed(&active.output);
        state.session_output_removed(&active.output);
        // Removing the `wl_output` global is not a close. A bar or wallpaper
        // that pinned this output by name would otherwise keep a surface
        // nothing will ever draw.
        for layer in layer_map_for_output(&active.output).layers() {
            layer.layer_surface().send_close();
        }
        let name = active.output.name();
        self.effects.remove_output(&name);
        if !preserve_layout {
            let destination = state.nearest_output(&name);
            state.output_removed(&name, destination.as_deref());
        } else {
            state.output_suspended(&name);
        }
        state
            .display_handle
            .remove_global::<Rougarou>(global);
        info!(connector = %name, "disabled output");
    }

}


/// Where a newly connected output of `size` goes, given everything already on
/// screen.
///
/// Defers to [`automatic_positions`] rather than carrying a second rule: this
/// used to place at the rightmost edge while a config reload gap-packed, so the
/// same monitor landed in two different spots depending on which path ran.
pub(super) fn automatic_position(
    existing: impl Iterator<Item = Rectangle<i32, Logical>>,
    size: Size<i32, Logical>,
) -> Point<i32, Logical> {
    let mut placements = existing
        .map(|geometry| (geometry.size, Some(geometry.loc)))
        .collect::<Vec<OutputPlacement>>();
    placements.push((size, None));
    automatic_positions(&placements)
        .last()
        .copied()
        .unwrap_or_default()
}

pub(super) fn automatic_positions(outputs: &[OutputPlacement]) -> Vec<Point<i32, Logical>> {
    let mut positions = vec![Point::default(); outputs.len()];
    // Configured positions first, in order. One that overlaps an earlier one
    // is placed automatically instead, as at startup, so two monitors never
    // share a spot.
    let mut occupied = Vec::new();
    let mut fixed = vec![false; outputs.len()];
    for (index, (size, position)) in outputs.iter().enumerate() {
        let Some(position) = *position else {
            continue;
        };
        let geometry = Rectangle::new(position, *size);
        if occupied
            .iter()
            .any(|placed: &Rectangle<i32, Logical>| placed.overlaps(geometry))
        {
            warn!(
                ?position,
                "monitor placement overlaps; using automatic placement"
            );
            continue;
        }
        positions[index] = position;
        fixed[index] = true;
        occupied.push(geometry);
    }

    for (index, (size, _)) in outputs.iter().enumerate() {
        if fixed[index] {
            continue;
        }
        let mut x = 0;
        loop {
            let proposed = Rectangle::new((x, 0).into(), *size);
            let Some(next_x) = occupied
                .iter()
                .filter(|geometry| geometry.overlaps(proposed))
                .map(|geometry| geometry.loc.x + geometry.size.w)
                .max()
            else {
                positions[index] = proposed.loc;
                occupied.push(proposed);
                break;
            };
            x = next_x;
        }
    }
    positions
}

pub(super) fn connector_name(connector: &connector::Info) -> String {
    format!(
        "{}-{}",
        connector.interface().as_str(),
        connector.interface_id()
    )
}

/// The connector's preferred mode, falling back to its first advertised one.
pub(super) fn preferred_mode(connector: &connector::Info) -> Option<DrmMode> {
    connector
        .modes()
        .iter()
        .find(|mode| mode.mode_type().contains(ModeTypeFlags::PREFERRED))
        .or_else(|| connector.modes().first())
        .copied()
}

pub(super) fn select_mode(
    connector: &connector::Info,
    config: Option<&MonitorConfig>,
) -> Result<DrmMode, io::Error> {
    let preferred = preferred_mode(connector)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "connector has no modes"))?;
    match requested_mode_with_preferred(connector, preferred, config) {
        Ok(mode) => Ok(mode),
        Err(error) => {
            warn!(connector = %connector_name(connector), %error, "requested mode unavailable; using preferred mode");
            Ok(preferred)
        }
    }
}

pub(super) fn requested_mode(
    connector: &connector::Info,
    config: Option<&MonitorConfig>,
) -> Result<DrmMode, io::Error> {
    let preferred = preferred_mode(connector)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "connector has no modes"))?;
    requested_mode_with_preferred(connector, preferred, config)
}

pub(super) fn requested_mode_with_preferred(
    connector: &connector::Info,
    preferred: DrmMode,
    config: Option<&MonitorConfig>,
) -> Result<DrmMode, io::Error> {
    let Some(config) = config else {
        return Ok(preferred);
    };
    if config.resolution.is_none() && config.refresh.is_none() {
        return Ok(preferred);
    }

    let target_size = config
        .resolution
        .map(|[width, height]| (width, height))
        .unwrap_or_else(|| preferred.size());
    let preferred_refresh = Mode::from(preferred).refresh;
    let target_refresh = config
        .refresh
        .map(|refresh| (refresh * 1000.0).round() as i32)
        .unwrap_or(preferred_refresh);
    let selected = best_mode_iter(
        connector
            .modes()
            .iter()
            .map(|mode| (mode.size(), Mode::from(*mode).refresh)),
        target_size,
        target_refresh,
    )
    .map(|index| connector.modes()[index]);
    let Some(selected) = selected else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "requested resolution {}x{} is unavailable",
                target_size.0, target_size.1
            ),
        ));
    };
    if config.refresh.is_some() && !refresh_matches(Mode::from(selected).refresh, target_refresh) {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "requested refresh {:.3} Hz is unavailable at {}x{}",
                target_refresh as f64 / 1000.0,
                target_size.0,
                target_size.1
            ),
        ))
    } else {
        Ok(selected)
    }
}

pub(super) fn best_mode_iter(
    modes: impl IntoIterator<Item = ((u16, u16), i32)>,
    target_size: (u16, u16),
    target_refresh: i32,
) -> Option<usize> {
    modes
        .into_iter()
        .enumerate()
        .filter(|(_, (size, _))| *size == target_size)
        .min_by_key(|(_, (_, refresh))| (*refresh - target_refresh).abs())
        .map(|(index, _)| index)
}

#[cfg(test)]
pub(super) fn best_mode(
    modes: &[((u16, u16), i32)],
    target_size: (u16, u16),
    target_refresh: i32,
) -> Option<usize> {
    best_mode_iter(modes.iter().copied(), target_size, target_refresh)
}

pub(super) fn refresh_matches(actual: i32, requested: i32) -> bool {
    (actual - requested).abs() <= 500
}

