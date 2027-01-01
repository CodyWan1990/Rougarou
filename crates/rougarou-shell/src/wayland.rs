use super::*;
use smithay_client_toolkit::{
    compositor::CompositorHandler,
    delegate_dispatch2, delegate_registry,
    output::OutputHandler,
    registry::ProvidesRegistryState,
    registry_handlers,
    seat::{
        Capability, SeatHandler,
        pointer::{AxisScroll, CursorIcon, PointerEvent, PointerEventKind, PointerHandler},
    },
    shell::wlr_layer::{LayerShellHandler, LayerSurfaceConfigure},
    shm::{ShmHandler, slot::Buffer},
};
use std::os::unix::fs::FileExt;
use wayland_client::{
    Dispatch, WEnum,
    protocol::{
        wl_keyboard, wl_output::Transform, wl_pointer::WlPointer, wl_seat::WlSeat,
        wl_surface::WlSurface,
    },
};

use smithay_client_toolkit::reexports::protocols::{
    ext::background_effect::v1::client::{
        ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1 as BlurManager,
        ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1 as Blur,
    },
    wp::{
        fractional_scale::v1::client::{
            wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1 as ScaleManager,
            wp_fractional_scale_v1::{self, WpFractionalScaleV1 as Scale},
        },
        viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
    },
};
use wayland_client::globals::GlobalList;

/// Optional protocols: exact fractional scaling and blur behind translucent surfaces.
pub struct Extras {
    scale: Option<(ScaleManager, WpViewporter)>,
    blur: Option<BlurManager>,
}

#[derive(Default)]
pub struct Extra {
    scale: Option<Scale>,
    pub viewport: Option<WpViewport>,
    pub blur: Option<Blur>,
}

impl Extra {
    /// Shows what was drawn into `buffer` on a surface of this logical size.
    pub fn present(
        &self,
        surface: &WlSurface,
        (w, h): (u32, u32),
        scale: f64,
        buffer: &Buffer,
    ) -> Result<()> {
        match &self.viewport {
            Some(viewport) => viewport.set_destination(w as i32, h as i32),
            None => surface.set_buffer_scale(scale.round().max(1.) as i32),
        }
        surface.damage_buffer(0, 0, buffer.stride() / 4, buffer.height());
        buffer.attach_to(surface)?;
        surface.commit();
        Ok(())
    }
}

impl Extras {
    pub fn new(globals: &GlobalList, qh: &QueueHandle<Shell>) -> Self {
        Self {
            scale: globals
                .bind(qh, 1..=1, ())
                .ok()
                .zip(globals.bind(qh, 1..=1, ()).ok()),
            blur: globals.bind(qh, 1..=1, ()).ok(),
        }
    }

    pub fn attach(&self, surface: &WlSurface, blur: bool, qh: &QueueHandle<Shell>) -> Extra {
        Extra {
            scale: self
                .scale
                .as_ref()
                .map(|(manager, _)| manager.get_fractional_scale(surface, qh, surface.clone())),
            viewport: self
                .scale
                .as_ref()
                .map(|(_, viewporter)| viewporter.get_viewport(surface, qh, ())),
            blur: self
                .blur
                .as_ref()
                .filter(|_| blur)
                .map(|manager| manager.get_background_effect(surface, qh, ())),
        }
    }
}

impl Drop for Extra {
    fn drop(&mut self) {
        if let Some(scale) = &self.scale {
            scale.destroy();
        }
        if let Some(viewport) = &self.viewport {
            viewport.destroy();
        }
        if let Some(blur) = &self.blur {
            blur.destroy();
        }
    }
}

impl Dispatch<Scale, WlSurface> for Shell {
    fn event(
        state: &mut Self,
        _: &Scale,
        event: wp_fractional_scale_v1::Event,
        surface: &WlSurface,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let wp_fractional_scale_v1::Event::PreferredScale { scale } = event else {
            return;
        };
        state.rescale_surface(surface, f64::from(scale.max(1)) / 120., true);
    }
}
wayland_client::delegate_noop!(Shell: ignore ScaleManager);
wayland_client::delegate_noop!(Shell: ignore WpViewporter);
wayland_client::delegate_noop!(Shell: ignore WpViewport);
wayland_client::delegate_noop!(Shell: ignore BlurManager);
wayland_client::delegate_noop!(Shell: ignore Blur);

impl Shell {
    fn rescale_surface(&mut self, surface: &WlSurface, scale: f64, exact: bool) {
        self.lock_rescale(surface, scale, exact);
        if let Some(p) = self
            .popups
            .iter_mut()
            .find(|p| p.is(surface) && (exact || !p.has_viewport()))
        {
            p.rescale(scale);
        }
        if let Some(w) = self
            .preferences
            .as_mut()
            .filter(|w| w.window.wl_surface() == surface)
        {
            if exact || w.extra.viewport.is_none() {
                w.scale = scale;
            }
            w.dirty = true;
        }
        if let Some(s) = self
            .surfaces
            .iter_mut()
            .find(|s| s.layer.wl_surface() == surface)
        {
            if exact || s.extra.viewport.is_none() {
                s.scale = scale;
            }
            s.dirty = true;
        }
    }

    fn sync_panel_closed(&mut self) {
        if !self.surfaces.iter().any(|s| s.kind == Kind::Panel) {
            self.welcome_leave();
            self.panel = None;
            self.menu = None;
            self.capture.clear();
        }
    }
}

impl OutputHandler for Shell {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, o: WlOutput) {
        self.topo_rev = self.topo_rev.wrapping_add(1);
        self.lock_output(o.clone());
        self.desktop(o);
        self.update_light()
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {
        self.topo_rev = self.topo_rev.wrapping_add(1);
        self.redraw()
    }
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, o: WlOutput) {
        self.topo_rev = self.topo_rev.wrapping_add(1);
        self.unlock_output(&o);
        self.close_popups(0);
        self.capture_unplugged(&o);
        self.surfaces.retain(|s| s.output != o);
        self.update_light();
        self.sync_panel_closed();
    }
}
impl CompositorHandler for Shell {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &WlSurface,
        factor: i32,
    ) {
        self.rescale_surface(surface, f64::from(factor.max(1)), false);
    }
    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: Transform,
    ) {
    }
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &WlSurface, _: u32) {
        if let Some(s) = self
            .surfaces
            .iter_mut()
            .find(|s| s.layer.wl_surface() == surface)
        {
            s.dirty |= !std::mem::take(&mut s.waiting);
        } else if let Some(w) = &mut self.preferences
            && w.window.wl_surface() == surface
        {
            w.dirty = true;
        }
    }
    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: &WlOutput,
    ) {
    }
    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: &WlOutput,
    ) {
    }
}
impl LayerShellHandler for Shell {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, l: &LayerSurface) {
        self.close_popups(0);
        self.surfaces.retain(|s| &s.layer != l);
        if self.capture.shot.is_some() {
            self.close();
        }
        self.sync_panel_closed();
    }
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        l: &LayerSurface,
        c: LayerSurfaceConfigure,
        _: u32,
    ) {
        if let Some(s) = self.surfaces.iter_mut().find(|s| &s.layer == l) {
            if matches!(s.kind, Kind::Panel | Kind::Shelf | Kind::Toast | Kind::Osd) {
                s.entered.get_or_insert_with(Instant::now);
            }
            s.size = c.new_size;
            s.dirty = true;
            s.shown = None;
        }
    }
}
impl SeatHandler for Shell {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}
    fn new_capability(
        &mut self,
        _: &Connection,
        q: &QueueHandle<Self>,
        seat: WlSeat,
        cap: Capability,
    ) {
        match cap {
            Capability::Pointer if self.pointer.is_none() => {
                self.pointer = self
                    .seats
                    .get_pointer_with_theme::<Self, ()>(
                        q,
                        &seat,
                        self.shm.wl_shm(),
                        self.compositor.create_surface(q),
                        Default::default(),
                    )
                    .ok();
            }
            Capability::Keyboard if self.keyboard.is_none() => {
                self.keyboard = Some(seat.get_keyboard(q, ()))
            }
            _ => (),
        }
    }
    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: WlSeat,
        cap: Capability,
    ) {
        match cap {
            Capability::Pointer => self.pointer = None,
            Capability::Keyboard => {
                self.keys = None;
                if let Some(k) = self.keyboard.take() {
                    k.release()
                }
            }
            _ => (),
        }
    }
}
impl Dispatch<WlKeyboard, ()> for Shell {
    fn event(
        state: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wl_keyboard::Event;
        match event {
            Event::Keymap {
                fd,
                size,
                format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1),
            } if size <= 16 * 1024 * 1024 => {
                let mut bytes = vec![0; size as usize];
                state.keys = None;
                // The position in this file is shared with every program that got it, so it cannot be relied on.
                if std::fs::File::from(fd).read_exact_at(&mut bytes, 0).is_ok()
                    && let Ok(mut text) = String::from_utf8(bytes)
                {
                    if text.ends_with('\0') {
                        text.pop();
                    }
                    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
                    state.keys = xkb::Keymap::new_from_string(
                        &context,
                        text,
                        xkb::KEYMAP_FORMAT_TEXT_V1,
                        xkb::KEYMAP_COMPILE_NO_FLAGS,
                    )
                    .map(|k| xkb::State::new(&k));
                }
            }
            Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                if let Some(keys) = &mut state.keys {
                    keys.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, group);
                }
                state.redraw_lock();
                state.switcher_modifiers();
                state.picker_modifiers();
            }
            Event::Enter { ref surface, .. } | Event::Leave { ref surface, .. } => {
                if let Some(w) = &mut state.preferences
                    && w.window.wl_surface() == surface
                {
                    w.focused = matches!(event, Event::Enter { .. });
                    if !w.focused {
                        w.stop_recording();
                    }
                    w.dirty = true;
                }
            }
            Event::Key {
                key,
                serial,
                state: WEnum::Value(wl_keyboard::KeyState::Pressed),
                ..
            } => {
                state.serial = Some(serial);
                let Some(keys) = &state.keys else { return };
                let code = xkb::Keycode::new(key.saturating_add(8));
                let (key, text) = (keys.key_get_one_sym(code), keys.key_get_utf8(code));
                if state.lock.is_some() {
                    return state.lock_key(key, text);
                }
                if state.replying() {
                    state.reply_key(key, &text);
                } else if state.menu_open() {
                    state.popup_key(key);
                } else if state.preferences.as_ref().is_some_and(|w| w.focused) {
                    state.preference_key(key, text, code);
                } else if state.panel.is_some() {
                    state.key(key, text);
                } else if state.shelf_open() {
                    state.shelf_key(key, &text, code);
                }
            }
            _ => (),
        }
    }
}
pub(super) fn scroll_steps(remainder: &mut f64, axis: AxisScroll) -> isize {
    *remainder += if axis.value120 != 0 {
        f64::from(axis.value120) / 120.
    } else if axis.discrete != 0 {
        f64::from(axis.discrete)
    } else {
        axis.absolute / 90.
    };
    let steps = remainder.trunc() as isize;
    *remainder = if axis.stop { 0. } else { remainder.fract() };
    steps
}

impl Shell {
    /// Runs what a mouse gesture is bound to on the bar widget under the pointer.
    fn gesture(&mut self, event: &PointerEvent, gesture: &str) {
        let Some(s) = self
            .surfaces
            .iter()
            .find(|s| s.layer.wl_surface() == &event.surface)
        else {
            return;
        };
        let (x, y) = (event.position.0 as i32, event.position.1 as i32);
        let name = output_name(&self.outputs, &s.output);
        let widget = s.hits.iter().find_map(|h| match &h.action {
            ui::Action::Widget(id) if h.contains(x, y) => Some(id),
            _ => None,
        });
        let command = match widget {
            Some(id) => bar::gesture(&self.settings, &name, id, gesture),
            None => bar::dead_zone(&self.settings, &name, gesture),
        };
        let output = s.output.clone();
        let Some(command) = command else { return };
        let [top, _, _, left] = self.place(Kind::Bar, &output).0.margin;
        self.click = Some((
            event.position.0 + f64::from(left),
            event.position.1 + f64::from(top),
        ));
        self.command(&command, Some(output));
        self.click = None;
    }
}

impl Shell {
    /// Pointer events on panels that draw their own controls.
    fn sheet_pointer(&mut self, event: &PointerEvent) -> bool {
        let Some(
            panel @ ("clipboard" | auth::PANEL | "session" | "windows" | "launcher" | "den" | "dmenu" | "bar"
            | "keyboard" | "looks" | "bars" | welcome::PANEL),
        ) = self.panel.as_deref()
        else {
            return false;
        };
        let (clip, windows, picker, launcher) = (
            panel == "clipboard",
            panel == "windows",
            picker::is(Some(panel)),
            matches!(panel, "launcher" | "den" | "dmenu" | "bar" | "keyboard"),
        );
        let Some(s) = self
            .surfaces
            .iter_mut()
            .find(|s| s.kind == Kind::Panel && s.layer.wl_surface() == &event.surface)
        else {
            return false;
        };
        let (x, y) = event.position;
        match event.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                let prev = s.pointer.and_then(|(px, py)| {
                    s.hits.iter().position(|h| h.contains(px as i32, py as i32))
                });
                let target = s.hits.iter().position(|h| h.contains(x as i32, y as i32));
                let entered = matches!(event.kind, PointerEventKind::Enter { .. });
                s.pointer = Some((x, y));
                s.dirty |= entered || prev != target;
                let follow = target
                    .filter(|_| panel == "den" && prev != target)
                    .map(|i| s.hits[i].action.clone())
                    .filter(|action| self.status.den.follows(action));
                self.hover(&event.surface, target);
                if let Some(action) = follow {
                    self.activate(action, None);
                }
            }
            PointerEventKind::Leave { .. } => {
                (s.pointer, s.dirty) = (None, true);
                self.hover(&event.surface, None);
            }
            PointerEventKind::Press { button: 0x111, .. } if launcher => {
                let app = s
                    .hits
                    .iter()
                    .find(|h| h.contains(x as i32, y as i32))
                    .and_then(|h| {
                        if let ui::Action::Launch(i) = h.action {
                            Some(i)
                        } else {
                            None
                        }
                    });
                if let Some(app) = app {
                    self.app_menu(app, (x, y));
                }
            }
            PointerEventKind::Axis { vertical, .. } if launcher => {
                self.launcher_scroll(scroll_pixels(vertical, 56.));
            }
            PointerEventKind::Axis { vertical, .. } if panel == welcome::PANEL => {
                self.welcome_scroll(scroll_pixels(vertical, 42.));
            }
            PointerEventKind::Axis { vertical, .. } if clip => {
                self.clip_scroll(x, scroll_pixels(vertical, 52.));
            }
            PointerEventKind::Axis {
                horizontal,
                vertical,
                ..
            } if windows || picker => {
                let axis = if vertical.absolute == 0. && vertical.value120 == 0 {
                    horizontal
                } else {
                    vertical
                };
                let steps = scroll_steps(&mut s.scroll, axis);
                if picker {
                    self.picker_go(steps);
                } else {
                    self.switcher_scroll(steps);
                }
            }
            PointerEventKind::Press { button: 0x110, .. } => {
                let action = s
                    .hits
                    .iter()
                    .find(|h| h.contains(x as i32, y as i32))
                    .map(|h| h.action.clone());
                match action {
                    // Closing a window leaves the switcher open.
                    Some(ui::Action::Command(command)) if windows => self.control.action(command),
                    Some(action) => self.activate(action, None),
                    None if windows || picker => self.close(),
                    None => (),
                }
            }
            _ => (),
        }
        true
    }
}

impl PointerHandler for Shell {
    fn pointer_frame(
        &mut self,
        conn: &Connection,
        _: &QueueHandle<Self>,
        pointer: &WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            if self.lock.is_some() {
                self.lock_pointer(conn, event);
                continue;
            }
            if self.shot_pointer(conn, event) {
                continue;
            }
            if self.popup_pointer(event) {
                if let (PointerEventKind::Enter { .. }, Some(p)) = (&event.kind, &self.pointer) {
                    let _ = p.set_cursor(conn, CursorIcon::Default);
                }
                continue;
            }
            if self.desk_pointer(event) || self.shelf_pointer(event) || self.sheet_pointer(event) || self.center_pointer(event)
            {
                if let (PointerEventKind::Enter { .. }, Some(p)) = (&event.kind, &self.pointer) {
                    let _ = p.set_cursor(conn, CursorIcon::Default);
                }
                continue;
            }
            if self
                .preferences
                .as_ref()
                .is_some_and(|w| w.window.wl_surface() == &event.surface)
            {
                self.preference_pointer(conn, pointer, event);
                continue;
            }
            let Some(s) = self
                .surfaces
                .iter_mut()
                .find(|s| s.layer.wl_surface() == &event.surface)
            else {
                continue;
            };
            let (x, y) = event.position;
            if s.kind == Kind::Toast {
                let prev = s.pointer.and_then(|(px, py)| {
                    s.hits.iter().position(|h| h.contains(px as i32, py as i32))
                });
                let next = (!matches!(event.kind, PointerEventKind::Leave { .. })).then_some((x, y));
                let target = next.and_then(|(nx, ny)| {
                    s.hits.iter().position(|h| h.contains(nx as i32, ny as i32))
                });
                s.pointer = next;
                s.dirty |= !matches!(event.kind, PointerEventKind::Motion { .. }) || prev != target;
            }
            let hit = s.hits.iter().find(|h| h.contains(x as i32, y as i32));
            match event.kind {
                PointerEventKind::Press { button: 0x111, .. } if s.kind == Kind::Toast => {
                    // Whatever is under the pointer, the card it belongs to goes.
                    if let Some(ui::Action::Invoke(key, _) | ui::Action::Dismiss(key)) =
                        hit.map(|h| h.action.clone())
                    {
                        self.dismiss_toast(key, 2);
                    }
                }
                PointerEventKind::Leave { .. } if matches!(s.kind, Kind::Hot(_)) => {
                    self.corner = None
                }
                PointerEventKind::Leave { .. } if matches!(s.kind, Kind::Bar | Kind::Dock) => {
                    s.hovered = false;
                    s.drag = None;
                    s.left = Some(Instant::now());
                    s.pointer = None;
                    s.dirty = true;
                    self.update_bars();
                    self.hover(&event.surface, None);
                }
                PointerEventKind::Enter { .. } => {
                    if let Kind::Hot(i) = s.kind {
                        self.corner = Some((i, s.output.clone(), Instant::now()));
                    }
                    if matches!(s.kind, Kind::Bar | Kind::Dock) {
                        s.hovered = true;
                        s.left = None;
                        s.pointer = Some((x, y));
                        s.dirty = true;
                        self.update_bars();
                    }
                    if let Some(p) = &self.pointer {
                        let _ = p.set_cursor(conn, CursorIcon::Default);
                    }
                }
                PointerEventKind::Motion { .. }
                    if s.drag.as_mut().is_some_and(|d| {
                        d.moved |= (x - d.start.0).hypot(y - d.start.1) >= 8.;
                        d.moved
                    }) =>
                {
                    s.pointer = Some((x, y));
                    s.dirty = true;
                    self.hover(&event.surface, None);
                }
                PointerEventKind::Motion { .. } if matches!(s.kind, Kind::Bar | Kind::Dock) => {
                    let at = |p: Option<(f64, f64)>| {
                        p.and_then(|(x, y)| {
                            s.hits.iter().position(|h| h.contains(x as i32, y as i32))
                        })
                    };
                    // Magnified dock icons follow every movement; unmagnified docks and bars only change between targets.
                    let magnified = s.kind == Kind::Dock && {
                        let name = output_name(&self.outputs, &s.output);
                        let cfg = self.settings.docks.get(&name);
                        cfg.magnification && cfg.magnification_scale > 1.
                    };
                    let moved = magnified || at(s.pointer) != at(Some((x, y)));
                    s.pointer = Some((x, y));
                    s.dirty |= moved;
                    let target = at(s.pointer);
                    self.hover(&event.surface, target);
                }
                PointerEventKind::Axis {
                    vertical,
                    horizontal,
                    ..
                } if s.kind == Kind::Bar => {
                    let steps = [
                        (scroll_steps(&mut s.scroll, vertical), ["scroll_up", "scroll_down"]),
                        (scroll_steps(&mut s.sideways, horizontal), ["scroll_left", "scroll_right"]),
                    ];
                    for (steps, names) in steps {
                        for _ in 0..steps.unsigned_abs().min(5) {
                            self.gesture(event, names[usize::from(steps > 0)]);
                        }
                    }
                }
                PointerEventKind::Press {
                    button: button @ (0x110 | 0x111),
                    serial,
                    ..
                } if s.kind == Kind::Bar
                    && let Some(ui::Hit {
                        action: ui::Action::Tray(id),
                        ..
                    }) = hit =>
                {
                    let id = id.clone();
                    self.serial = Some(serial);
                    self.close_popups(0);
                    if button == 0x111 && self.tray.find(&id).is_some_and(tray::Item::has_menu) {
                        self.tray_at = Some((event.surface.clone(), (x, y)));
                        self.tray.open(&id, 0);
                    } else {
                        self.tray.press(&id, button == 0x111, (x as i32, y as i32));
                    }
                }
                PointerEventKind::Press {
                    button: button @ 0x110..=0x112,
                    serial,
                    ..
                } if let Some(ui::Hit {
                    action: ui::Action::Task(task),
                    ..
                }) = hit
                    && match button {
                        0x110 => true,
                        // Commands of the user's own come first.
                        0x111 => {
                            let name = output_name(&self.outputs, &s.output);
                            bar::gesture(&self.settings, &name, &task.widget, "right").is_none()
                        }
                        _ => !task.middle.is_empty(),
                    } =>
                {
                    let task = task.clone();
                    self.serial = Some(serial);
                    self.hover(&event.surface, None);
                    self.press_task(&event.surface, (x, y), button, &task);
                }
                PointerEventKind::Press {
                    button: 0x111,
                    serial,
                    ..
                } if s.kind == Kind::Dock
                    || hit.is_some_and(|h| matches!(h.action, ui::Action::Dock(_))) =>
                {
                    s.drag = None;
                    self.serial = Some(serial);
                    let index = match hit.map(|h| &h.action) {
                        Some(ui::Action::Dock(i)) => *i,
                        _ => match s.hits.iter().position(|h| h.contains(x as i32, y as i32)) {
                            Some(i) => i,
                            None => continue,
                        },
                    };
                    let docked = s.kind == Kind::Dock;
                    let output = s.output.clone();
                    let name = output_name(&self.outputs, &output);
                    let windows = ui::windows(&self.snapshot);
                    let items = dock::items(&self.settings, &self.apps, windows, &name);
                    if let Some(item) = items.get(index) {
                        let rows = dock::menu(item, &self.settings, &self.apps, Some(&name));
                        let (cell, gap) = if docked {
                            (self.settings.docks.get(&name).icon_size, 28.)
                        } else {
                            (style::GLYPH, style::SPACE_MD)
                        };
                        self.open_menu(&event.surface, (x, y), cell, gap, 240., rows, None);
                    }
                }
                PointerEventKind::Press { button, serial, .. }
                    if s.kind == Kind::Bar
                        && (button != 0x110
                            || hit.is_some_and(|h| matches!(h.action, ui::Action::Widget(_)))) =>
                {
                    self.serial = Some(serial);
                    self.hover(&event.surface, None);
                    self.gesture(
                        event,
                        match button {
                            0x110 => "left",
                            0x111 => "right",
                            0x112 => "middle",
                            0x113 | 0x116 => "back",
                            0x114 | 0x115 => "forward",
                            _ => continue,
                        },
                    );
                }
                PointerEventKind::Press {
                    button: 0x110,
                    serial,
                    ..
                } => {
                    self.serial = Some(serial);
                    let item = s.hits.iter().position(|h| h.contains(x as i32, y as i32));
                    if let Some(item) = item.filter(|_| s.kind == Kind::Dock)
                        && let name = output_name(&self.outputs, &s.output)
                        && item < dock::pinned(&self.settings, &self.apps, &name)
                    {
                        // The release tells a click from a drag.
                        s.drag = Some(dock::Drag {
                            item,
                            start: (x, y),
                            moved: false,
                        });
                    } else if let Some(hit) = hit {
                        let action = hit.action.clone();
                        let output = s.output.clone();
                        self.activate(action, Some(output));
                    } else if s.kind != Kind::Panel {
                        self.close();
                    }
                }
                PointerEventKind::Release { button: 0x110, .. } => {
                    let Some(drag) = s.drag.take() else { continue };
                    s.dirty = true;
                    if !drag.moved {
                        if let Some(hit) = s.hits.get(drag.item) {
                            let (action, output) = (hit.action.clone(), s.output.clone());
                            self.activate(action, Some(output));
                        }
                        continue;
                    }
                    let Some((place, ..)) = s.place else { continue };
                    let name = output_name(&self.outputs, &s.output);
                    let cfg = self.settings.docks.get(&name);
                    let count = dock::pinned(&self.settings, &self.apps, &name);
                    let body = place.body(s.size.0.into(), s.size.1.into());
                    let to = dock::target(cfg, body, (x, y), count);
                    if to != drag.item {
                        let pins = dock::move_pin(&cfg.pinned, &self.apps, drag.item, to);
                        self.save_pins(&name, pins);
                    }
                }
                _ => (),
            }
        }
    }
}

#[test]
fn wheel_tracks_fractional_steps_without_double_counting() {
    let mut delta = 0.;
    let half = AxisScroll {
        value120: 60,
        absolute: 15.,
        ..Default::default()
    };
    assert_eq!(scroll_steps(&mut delta, half), 0);
    assert_eq!(scroll_steps(&mut delta, half), 1);
    assert_eq!(
        scroll_steps(
            &mut delta,
            AxisScroll {
                discrete: -1,
                ..Default::default()
            }
        ),
        -1
    );
    assert_eq!(
        scroll_steps(
            &mut delta,
            AxisScroll {
                absolute: -91.,
                ..Default::default()
            }
        ),
        -1
    );
}

/// Converts a Wayland vertical wheel axis event into logical pixels.
pub fn scroll_pixels(vertical: AxisScroll, step: f64) -> f64 {
    if vertical.value120 != 0 {
        f64::from(vertical.value120) / 120. * step
    } else {
        vertical.absolute
    }
}

impl ShmHandler for Shell {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}
impl ProvidesRegistryState for Shell {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}
delegate_dispatch2!(Shell);
delegate_registry!(Shell);
