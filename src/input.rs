use smithay::{
    backend::input::{
        AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, InputBackend, InputEvent,
        InputTime, KeyState, KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent,
        PointerMotionEvent,
    },
    input::{
        SeatHandler,
        keyboard::{FilterResult, Keysym, ModifiersState, keysyms},
        pointer::{
            AxisFrame, ButtonEvent, CursorIcon, CursorImageStatus, Focus, GestureHoldBeginEvent,
            GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent,
            GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent,
            GestureSwipeUpdateEvent, GrabStartData, MotionEvent, PointerGrab, PointerInnerHandle,
            RelativeMotionEvent,
        },
    },
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Point, Rectangle, SERIAL_COUNTER},
    wayland::{
        keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitorSeat,
        pointer_constraints::{PointerConstraint, with_pointer_constraint},
        seat::WaylandFocus,
    },
};

use crate::{
    config::{Action, ScrollDirection},
    handlers::KeyboardFocus,
    layout::{MouseOperation, resize_cursor},
    state::Rougarou,
};

pub(crate) const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;

fn config_modifiers(modifiers: &ModifiersState) -> crate::config::ModifiersState {
    crate::config::ModifiersState {
        ctrl: modifiers.ctrl,
        alt: modifiers.alt,
        shift: modifiers.shift,
        logo: modifiers.logo,
        iso_level3_shift: modifiers.iso_level3_shift,
        iso_level5_shift: modifiers.iso_level5_shift,
    }
}

enum KeyAction {
    Compositor(Action),
    Console(i32),
    Overview(OverviewKey),
}

enum OverviewKey {
    Workspace(i32),
    Column(i32),
    Row(i32),
    Monitor(i32),
    Confirm,
    Cancel,
}

/// Ctrl+Alt+F1 to F12 switch to that console.
fn console_key(modifiers: &ModifiersState, keysym: Keysym) -> Option<i32> {
    let held = modifiers.ctrl && modifiers.alt && !modifiers.shift && !modifiers.logo;
    (held && (keysyms::KEY_F1..=keysyms::KEY_F12).contains(&keysym.raw()))
        .then(|| (keysym.raw() - keysyms::KEY_F1) as i32 + 1)
}

#[test]
fn consoles_need_ctrl_and_alt_alone() {
    let held = ModifiersState {
        ctrl: true,
        alt: true,
        ..Default::default()
    };
    assert_eq!(console_key(&held, Keysym::F3), Some(3));
    assert_eq!(console_key(&held, Keysym::F12), Some(12));
    assert_eq!(console_key(&held, Keysym::a), None);
    assert_eq!(
        console_key(
            &ModifiersState {
                alt: true,
                ..Default::default()
            },
            Keysym::F3
        ),
        None
    );
    assert_eq!(
        console_key(
            &ModifiersState {
                shift: true,
                ..held
            },
            Keysym::F3
        ),
        None
    );
}

/// The keys that move through the workspaces. Letters without Ctrl are left
/// alone, they search.
fn overview_key(modifiers: &ModifiersState, keysym: Keysym) -> Option<OverviewKey> {
    if modifiers.alt {
        return None;
    }
    if modifiers.ctrl {
        if modifiers.shift {
            return None;
        }
        return match keysym.raw() {
            keysyms::KEY_Left => Some(OverviewKey::Monitor(-1)),
            keysyms::KEY_Right => Some(OverviewKey::Monitor(1)),
            keysyms::KEY_h => Some(OverviewKey::Column(-1)),
            keysyms::KEY_l => Some(OverviewKey::Column(1)),
            keysyms::KEY_k => Some(OverviewKey::Workspace(-1)),
            keysyms::KEY_j => Some(OverviewKey::Workspace(1)),
            _ => None,
        };
    }
    if modifiers.shift {
        return matches!(keysym.raw(), keysyms::KEY_Tab | keysyms::KEY_ISO_Left_Tab)
            .then_some(OverviewKey::Row(-1));
    }
    match keysym.raw() {
        keysyms::KEY_Left => Some(OverviewKey::Column(-1)),
        keysyms::KEY_Right => Some(OverviewKey::Column(1)),
        keysyms::KEY_Up => Some(OverviewKey::Workspace(-1)),
        keysyms::KEY_Down => Some(OverviewKey::Workspace(1)),
        keysyms::KEY_Tab => Some(OverviewKey::Row(1)),
        keysyms::KEY_Return | keysyms::KEY_KP_Enter => Some(OverviewKey::Confirm),
        keysyms::KEY_Escape => Some(OverviewKey::Cancel),
        _ => None,
    }
}

/// Whether a key writes something, as opposed to a shortcut or a bare modifier.
fn types(modifiers: &ModifiersState, keysym: Keysym) -> bool {
    !modifiers.ctrl
        && !modifiers.alt
        && !modifiers.logo
        && keysym.key_char().is_some_and(|c| !c.is_control())
}

struct MouseGrab {
    start_data: GrabStartData<Rougarou>,
    operation: MouseOperation,
    location: Point<f64, Logical>,
}

impl PointerGrab<Rougarou> for MouseGrab {
    fn motion(
        &mut self,
        data: &mut Rougarou,
        handle: &mut PointerInnerHandle<'_, Rougarou>,
        _focus: Option<(WlSurface, Point<f64, Logical>)>,
        event: &MotionEvent,
    ) {
        handle.motion(data, None, event);
        self.location = event.location;
        // Smithay holds the pointer lock here. Rendering would read the cursor
        // position and deadlock; each backend redraws after input dispatch.
        data.update_mouse_operation(
            &mut self.operation,
            self.start_data.location,
            event.location,
        );
    }

    fn relative_motion(
        &mut self,
        data: &mut Rougarou,
        handle: &mut PointerInnerHandle<'_, Rougarou>,
        _focus: Option<(WlSurface, Point<f64, Logical>)>,
        event: &RelativeMotionEvent,
    ) {
        handle.relative_motion(data, None, event);
    }

    fn button(
        &mut self,
        data: &mut Rougarou,
        handle: &mut PointerInnerHandle<'_, Rougarou>,
        event: &ButtonEvent,
    ) {
        handle.button(data, event);
        if !handle.current_pressed().contains(&self.start_data.button) {
            handle.unset_grab(self, data, event.serial, event.time, true);
        }
    }

    fn axis(
        &mut self,
        data: &mut Rougarou,
        handle: &mut PointerInnerHandle<'_, Rougarou>,
        details: AxisFrame,
    ) {
        handle.axis(data, details);
    }

    fn frame(&mut self, data: &mut Rougarou, handle: &mut PointerInnerHandle<'_, Rougarou>) {
        handle.frame(data);
    }

    fn gesture_swipe_begin(
        &mut self,
        data: &mut Rougarou,
        handle: &mut PointerInnerHandle<'_, Rougarou>,
        event: &GestureSwipeBeginEvent,
    ) {
        handle.gesture_swipe_begin(data, event);
    }

    fn gesture_swipe_update(
        &mut self,
        data: &mut Rougarou,
        handle: &mut PointerInnerHandle<'_, Rougarou>,
        event: &GestureSwipeUpdateEvent,
    ) {
        handle.gesture_swipe_update(data, event);
    }

    fn gesture_swipe_end(
        &mut self,
        data: &mut Rougarou,
        handle: &mut PointerInnerHandle<'_, Rougarou>,
        event: &GestureSwipeEndEvent,
    ) {
        handle.gesture_swipe_end(data, event);
    }

    fn gesture_pinch_begin(
        &mut self,
        data: &mut Rougarou,
        handle: &mut PointerInnerHandle<'_, Rougarou>,
        event: &GesturePinchBeginEvent,
    ) {
        handle.gesture_pinch_begin(data, event);
    }

    fn gesture_pinch_update(
        &mut self,
        data: &mut Rougarou,
        handle: &mut PointerInnerHandle<'_, Rougarou>,
        event: &GesturePinchUpdateEvent,
    ) {
        handle.gesture_pinch_update(data, event);
    }

    fn gesture_pinch_end(
        &mut self,
        data: &mut Rougarou,
        handle: &mut PointerInnerHandle<'_, Rougarou>,
        event: &GesturePinchEndEvent,
    ) {
        handle.gesture_pinch_end(data, event);
    }

    fn gesture_hold_begin(
        &mut self,
        data: &mut Rougarou,
        handle: &mut PointerInnerHandle<'_, Rougarou>,
        event: &GestureHoldBeginEvent,
    ) {
        handle.gesture_hold_begin(data, event);
    }

    fn gesture_hold_end(
        &mut self,
        data: &mut Rougarou,
        handle: &mut PointerInnerHandle<'_, Rougarou>,
        event: &GestureHoldEndEvent,
    ) {
        handle.gesture_hold_end(data, event);
    }

    fn start_data(&self) -> &GrabStartData<Rougarou> {
        &self.start_data
    }

    fn unset(&mut self, data: &mut Rougarou) {
        // Runs on both normal button release and grab preemption (e.g. session
        // lock), while Smithay holds the pointer lock. Use the tracked motion
        // location instead of re-locking the pointer.
        data.finish_mouse_operation(&self.operation, self.location);
    }
}

fn activate_pointer_constraint(
    pointer: &smithay::input::pointer::PointerHandle<Rougarou>,
    focused_keyboard: Option<&WlSurface>,
    location: Point<f64, Logical>,
    under: Option<(WlSurface, Point<f64, Logical>)>,
) {
    let Some((surface, surface_location)) = under else {
        return;
    };
    // Require keyboard focus on the owning toplevel so hovering an unfocused game
    // cannot trap the pointer, while still allowing constraints on subsurfaces.
    if focused_keyboard != Some(&crate::handlers::root_surface(&surface)) {
        return;
    }
    with_pointer_constraint(&surface, pointer, |constraint| {
        if let Some(constraint) = constraint.filter(|value| !value.is_active()) {
            let point = (location - surface_location).to_i32_round();
            if constraint
                .region()
                .is_none_or(|region| region.contains(point))
            {
                constraint.activate();
            }
        }
    });
}

/// A client holding the keyboard exclusively gets every key except the escape
/// hatch. Without `Quit` staying live a fullscreen game could leave the user
/// with no way out of the session.
fn binding_allowed(inhibited: bool, action: Action) -> bool {
    !inhibited || action == Action::Quit
}

/// The shortcuts programs paste with.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PasteKeys {
    CtrlV,
    CtrlShiftV,
    ShiftInsert,
}

impl PasteKeys {
    fn syms(self) -> &'static [Keysym] {
        match self {
            Self::CtrlV => &[Keysym::Control_L, Keysym::v],
            Self::CtrlShiftV => &[Keysym::Control_L, Keysym::Shift_L, Keysym::v],
            Self::ShiftInsert => &[Keysym::Shift_L, Keysym::Insert],
        }
    }
}

impl Rougarou {
    /// Whether the focused client asked for the keyboard to itself, either
    /// through `zwp_keyboard_shortcuts_inhibit_v1` or an XWayland grab.
    ///
    /// The inhibitor is looked up on the *currently focused* surface only, so a
    /// background window can never suppress a binding. Deliberately not keyed on
    /// `KeyboardHandle::is_grabbed`, which is also true for ordinary popup menu
    /// grabs - those must keep bindings working.
    pub(crate) fn keyboard_inhibited(&self) -> bool {
        if self
            .xwayland_keyboard_grab
            .as_ref()
            .is_some_and(Resource::is_alive)
        {
            return true;
        }
        // Cheap seat-wide check first: reading the focus clones it, and almost
        // no session ever has an inhibitor at all.
        if !self.seat.keyboard_shortcuts_inhibited() {
            return false;
        }
        self.seat
            .get_keyboard()
            .and_then(|keyboard| keyboard.current_focus())
            .and_then(|focus| {
                let surface = focus.wl_surface()?;
                self.seat.keyboard_shortcuts_inhibitor_for_surface(&surface)
            })
            .is_some_and(|inhibitor| inhibitor.is_active())
    }

    /// Send one motion event and close the frame.
    pub(crate) fn send_motion(
        &mut self,
        pointer: &smithay::input::pointer::PointerHandle<Self>,
        location: Point<f64, Logical>,
        under: Option<(WlSurface, Point<f64, Logical>)>,
        time: InputTime,
    ) {
        pointer.motion(
            self,
            under,
            &MotionEvent {
                location,
                serial: SERIAL_COUNTER.next_serial(),
                time,
            },
        );
        pointer.frame(self);
    }

    /// A motion plus everything that follows an unconstrained one: hover focus
    /// if the config asks for it, and activating whatever pointer constraint
    /// the surface now under the pointer declares. Neither applies during a
    /// grab - the grabbing client owns the pointer until it lets go.
    fn deliver_motion(
        &mut self,
        pointer: &smithay::input::pointer::PointerHandle<Self>,
        location: Point<f64, Logical>,
        under: Option<(WlSurface, Point<f64, Logical>)>,
        time: InputTime,
    ) {
        self.send_motion(pointer, location, under.clone(), time);
        let grabbed = pointer.is_grabbed();
        let on_border = !grabbed && self.hover_border(pointer, location);
        self.hover_bar_button(location, grabbed || on_border);
        if grabbed || on_border {
            return;
        }
        if self.config.input.focus_follows_mouse
            && let Some(window) = self.window_under(location)
        {
            self.focus_window_on_hover(&window);
        }
        let focused_keyboard = self.focused_keyboard_surface();
        activate_pointer_constraint(pointer, focused_keyboard.as_ref(), location, under);
    }

    /// Shows the resize pointer on the border of a window that can be dragged
    /// by it, and the usual one where no app has the pointer. Says whether it
    /// is on a border.
    fn hover_border(
        &mut self,
        pointer: &smithay::input::pointer::PointerHandle<Self>,
        location: Point<f64, Logical>,
    ) -> bool {
        let edges = self.resize_handle_at(location).map(|(_, edges)| edges);
        if edges.is_some() || pointer.current_focus().is_none() {
            self.show_cursor(edges.map(resize_cursor).unwrap_or_default());
        }
        edges.is_some()
    }

    fn show_cursor(&mut self, icon: CursorIcon) {
        let seat = self.seat.clone();
        self.cursor_image(&seat, CursorImageStatus::Named(icon));
    }

    /// Pass a button press or release on to the client and close the frame.
    fn forward_button(
        &mut self,
        pointer: &smithay::input::pointer::PointerHandle<Self>,
        button: u32,
        state: ButtonState,
        serial: smithay::utils::Serial,
        time: InputTime,
    ) {
        pointer.button(
            self,
            &ButtonEvent {
                button,
                state,
                serial,
                time,
            },
        );
        pointer.frame(self);
    }

    /// Take the pointer for a compositor-side drag - a move, a resize, a tab
    /// regroup. `focus` is the surface the grab started over, which the grab
    /// hands back to the client when it lets go.
    pub(crate) fn start_mouse_grab(
        &mut self,
        pointer: &smithay::input::pointer::PointerHandle<Self>,
        operation: MouseOperation,
        focus: Option<(WlSurface, Point<f64, Logical>)>,
        button: u32,
        location: Point<f64, Logical>,
        serial: smithay::utils::Serial,
    ) {
        let cursor = operation.cursor();
        pointer.set_grab(
            self,
            MouseGrab {
                start_data: GrabStartData {
                    focus,
                    button,
                    location,
                },
                operation,
                location,
            },
            serial,
            Focus::Clear,
        );
        // Taking the pointer from an app brings back the usual one.
        if let Some(icon) = cursor {
            self.show_cursor(icon);
        }
    }

    /// Presses paste keys once the panel that asked for it has given the
    /// keyboard back to a window. Gives up after a second.
    pub fn paste_soon(&mut self, keys: PasteKeys) {
        self.pending_paste = Some((keys, std::time::Instant::now() + std::time::Duration::from_secs(1)));
        self.try_pending_paste();
    }

    /// Fires a queued paste immediately if keyboard focus is now on a window.
    pub(crate) fn try_pending_paste(&mut self) {
        let Some((_, deadline)) = self.pending_paste else {
            return;
        };
        if self.session_locked() || std::time::Instant::now() >= deadline {
            self.pending_paste = None;
            return;
        }
        let window = match self.keyboard().current_focus() {
            Some(KeyboardFocus::X11 { .. }) => true,
            Some(KeyboardFocus::Surface(surface)) => {
                smithay::wayland::compositor::get_role(&surface)
                    == Some(smithay::wayland::shell::xdg::XDG_TOPLEVEL_ROLE)
            }
            None => false,
        };
        if window && let Some((keys, _)) = self.pending_paste.take() {
            self.press_together(keys.syms());
        }
    }

    /// Holds keys down in order and lets them go again, past every binding.
    fn press_together(&mut self, syms: &[Keysym]) {
        let keyboard = self.keyboard();
        let codes: Option<Vec<_>> = syms
            .iter()
            .map(|sym| keyboard.keycode_for_keysym(*sym))
            .collect();
        let Some(codes) = codes else {
            tracing::warn!("the keyboard layout has no keys to paste with");
            return;
        };
        let time = InputTime::from_millis(self.start_time.elapsed().as_millis() as u32);
        let down = codes.iter().map(|code| (*code, KeyState::Pressed));
        let up = codes.iter().rev().map(|code| (*code, KeyState::Released));
        for (code, key_state) in down.chain(up) {
            let serial = SERIAL_COUNTER.next_serial();
            keyboard.input::<(), _>(self, code, key_state, serial, time, |_, _, _| {
                FilterResult::Forward
            });
        }
    }

    /// Puts the pointer somewhere, as an absolute device does.
    pub(crate) fn pointer_to(&mut self, location: Point<f64, Logical>, time: InputTime) {
        let pointer = self.pointer();
        if self.overview_active() {
            let under = if self.overview_motion(location) {
                None
            } else {
                self.shelf_surface_under(location)
            };
            self.send_motion(&pointer, location, under, time);
            self.hover_border(&pointer, location);
            return;
        }
        self.focus_output_at(location);
        let under = self.surface_under(location);

        self.deliver_motion(&pointer, location, under, time);
    }

    /// Focuses what a press landed on.
    pub(crate) fn focus_at(
        &mut self,
        location: Point<f64, Logical>,
        serial: smithay::utils::Serial,
    ) {
        self.focus_output_at(location);
        if let Some(window) = self.window_under(location) {
            self.focus_window(&window);
        } else if let Some(surface) = self.keyboard_layer_under(location) {
            self.keyboard()
                .set_focus(self, Some(KeyboardFocus::Surface(surface)), serial);
        }
    }

    /// A button going down or up, from a mouse or from a touch or pen standing in for one.
    pub(crate) fn pointer_button(&mut self, button: u32, state: ButtonState, time: InputTime) {
        let pointer = self.pointer();
        let serial = SERIAL_COUNTER.next_serial();
        let location = pointer.current_location();

        if self.overview_active() {
            let pressed = state == ButtonState::Pressed;
            if self.overview_button(location, button == BTN_LEFT, pressed) {
                self.forward_button(&pointer, button, state, serial, time);
            }
            return;
        }

        if state == ButtonState::Pressed && !pointer.is_grabbed() {
            let modifiers = self.keyboard().modifier_state();
            let handle = self.resize_handle_at(location);
            let title_bar = self.title_bar_at(location);
            let window_at_pointer = || {
                title_bar
                    .as_ref()
                    .map(|(window, _)| window.clone())
                    .or_else(|| self.window_under(location))
            };

            if (handle.is_some() || window_at_pointer().is_some()) && !self.shell_covers(location) {
                self.close_shell_menus();
            }

            if self
                .config
                .tab_group_drag(&config_modifiers(&modifiers), button)
                && let Some(window) = window_at_pointer()
            {
                self.focus_output_at(location);
                self.focus_window(&window);
                if let Some(operation) = self.begin_tab_group_drag(window, location) {
                    self.start_mouse_grab(&pointer, operation, None, button, location, serial);
                    self.forward_button(&pointer, button, state, serial, time);
                    return;
                }
            }

            if button == BTN_LEFT
                && let Some((window, edges)) = handle
            {
                self.focus_output_at(location);
                self.focus_window(&window);
                if let Some(operation) = self.resize_operation(&window, edges) {
                    self.start_mouse_grab(&pointer, operation, None, BTN_LEFT, location, serial);
                    self.forward_button(&pointer, button, state, serial, time);
                }
                return;
            }

            if button == BTN_LEFT
                && let Some((window, part)) = title_bar
            {
                self.focus_output_at(location);
                self.focus_window(&window);
                if let Some(operation) = self.press_title_bar(window, part, time.millis()) {
                    self.start_mouse_grab(&pointer, operation, None, BTN_LEFT, location, serial);
                    self.forward_button(&pointer, button, state, serial, time);
                }
                return;
            }

            if self.config.input.super_right_click_resize
                && button == BTN_RIGHT
                && modifiers.logo
                && let Some(window) = self
                    .title_bar_at(location)
                    .map(|(window, _)| window)
                    .or_else(|| self.window_under(location))
            {
                self.focus_output_at(location);
                self.focus_window(&window);
                if let Some(operation) = self.begin_mouse_resize(window, location) {
                    let focus = self.surface_under(location);
                    self.start_mouse_grab(&pointer, operation, focus, BTN_RIGHT, location, serial);
                    self.forward_button(&pointer, button, state, serial, time);
                    return;
                }
            }

            if button == BTN_RIGHT
                && let Some((window, _)) = self.title_bar_at(location)
            {
                self.focus_output_at(location);
                self.focus_window(&window);
                self.open_window_menu(&window, location);
                return;
            }

            if button == BTN_LEFT
                && modifiers.logo
                && let Some(window) = self.window_under(location)
            {
                self.focus_output_at(location);
                self.focus_window(&window);
                if let Some(operation) = self.begin_mouse_operation(window, location) {
                    let focus = self.surface_under(location);
                    self.start_mouse_grab(&pointer, operation, focus, BTN_LEFT, location, serial);
                    self.forward_button(&pointer, button, state, serial, time);
                    return;
                }
            }

            self.focus_at(location, serial);
        }

        self.forward_button(&pointer, button, state, serial, time);
    }

    pub fn process_input<I: InputBackend>(&mut self, event: InputEvent<I>) {
        self.note_user_activity();
        match event {
            InputEvent::Keyboard { event, .. } => {
                let serial = SERIAL_COUNTER.next_serial();
                let time = event.time();
                let key_state = event.state();
                // While locked only `quit` runs, as under a shortcuts inhibitor, and only if it ends at a login screen.
                let inhibited = self.keyboard_inhibited() || self.session_locked();
                let keycode = event.key_code();
                let action = self.keyboard().input::<Option<_>, _>(
                    self,
                    keycode,
                    key_state,
                    serial,
                    time,
                    |state, modifiers, handle| {
                        let Some(keysym) = handle.raw_latin_sym_or_raw_current_sym() else {
                            return FilterResult::Forward;
                        };

                        if key_state == KeyState::Pressed {
                            // The way out when the desktop is stuck, so
                            // neither a lock nor an inhibitor stops it.
                            if state.direct.is_some()
                                && let Some(vt) = console_key(modifiers, keysym)
                            {
                                if !state.suppressed_keys.contains(&keycode) {
                                    state.suppressed_keys.push(keycode);
                                }
                                return FilterResult::Intercept(Some(KeyAction::Console(vt)));
                            }
                            let locked = state.session_locked();
                            let overview = !locked && state.overview_active();
                            // An open overview claims its navigation keys first,
                            // then everything else falls through to the normal
                            // bindings - so the key that opened it closes it.
                            // The shelf has them once it is picked or searched.
                            let action = if overview && !state.shelf_has_keys() {
                                overview_key(modifiers, keysym).map(KeyAction::Overview)
                            } else {
                                None
                            }
                            .or_else(|| {
                                state
                                    .config
                                    .action(&config_modifiers(modifiers), keysym)
                                    .filter(|action| binding_allowed(inhibited, *action))
                                    // From a console it would skip the password.
                                    .filter(|_| !locked || crate::shell::lock::ends_at_login())
                                    .map(KeyAction::Compositor)
                            });
                            let shelf = overview
                                && action.is_none()
                                && state.type_on_shelf(types(modifiers, keysym));
                            if overview && !shelf || action.is_some() {
                                if !state.suppressed_keys.contains(&keycode) {
                                    state.suppressed_keys.push(keycode);
                                }
                                FilterResult::Intercept(action)
                            } else {
                                FilterResult::Forward
                            }
                        } else if let Some(index) = state
                            .suppressed_keys
                            .iter()
                            .position(|item| *item == keycode)
                        {
                            state.suppressed_keys.remove(index);
                            FilterResult::Intercept(None)
                        } else {
                            FilterResult::Forward
                        }
                    },
                );
                self.note_keyboard_layout();

                if let Some(action) = action.flatten() {
                    match action {
                        KeyAction::Compositor(action) => self.run_action(action),
                        KeyAction::Console(vt) => {
                            tracing::info!(vt, "switching virtual terminal");
                            if let Some(direct) = &mut self.direct {
                                direct.change_vt(vt);
                            }
                        }
                        KeyAction::Overview(OverviewKey::Workspace(delta)) => {
                            self.move_overview_workspace(delta)
                        }
                        KeyAction::Overview(OverviewKey::Column(delta)) => {
                            self.move_overview_column(delta)
                        }
                        KeyAction::Overview(OverviewKey::Row(delta)) => {
                            self.move_overview_row(delta)
                        }
                        KeyAction::Overview(OverviewKey::Monitor(delta)) => {
                            self.move_overview_monitor(delta)
                        }
                        KeyAction::Overview(OverviewKey::Confirm) => self.confirm_overview(),
                        KeyAction::Overview(OverviewKey::Cancel) => self.close_overview(),
                    }
                }
            }
            InputEvent::PointerMotion { event, .. } => {
                if self.output_rects().next().is_none() {
                    return;
                }
                let pointer = self.pointer();
                let current = pointer.current_location();
                if self.overview_active() {
                    let location = constrain_pointer(current + event.delta(), self.output_rects());
                    pointer.relative_motion(
                        self,
                        None,
                        &RelativeMotionEvent {
                            delta: event.delta(),
                            delta_unaccel: event.delta_unaccel(),
                            time: event.time(),
                        },
                    );
                    let under = if self.overview_motion(location) {
                        None
                    } else {
                        self.shelf_surface_under(location)
                    };
                    self.send_motion(&pointer, location, under, event.time());
                    self.hover_border(&pointer, location);
                    return;
                }
                let under = self.surface_under(current);
                let focused_keyboard = self.focused_keyboard_surface();
                let mut locked = false;
                let mut is_confined = false;
                let mut confined = None;
                if let Some((surface, surface_location)) = &under {
                    let has_keyboard =
                        focused_keyboard.as_ref() == Some(&crate::handlers::root_surface(surface));
                    with_pointer_constraint(surface, &pointer, |constraint| {
                        let Some(constraint) = constraint.filter(|value| value.is_active()) else {
                            return;
                        };
                        if !has_keyboard {
                            constraint.deactivate();
                            return;
                        }
                        if !constraint.region().is_none_or(|region| {
                            region.contains((current - *surface_location).to_i32_round())
                        }) {
                            return;
                        }
                        match &*constraint {
                            PointerConstraint::Locked(_) => locked = true,
                            PointerConstraint::Confined(value) => {
                                is_confined = true;
                                confined = value.region().cloned();
                            }
                        }
                    });
                }
                pointer.relative_motion(
                    self,
                    under.clone(),
                    &RelativeMotionEvent {
                        delta: event.delta(),
                        delta_unaccel: event.delta_unaccel(),
                        time: event.time(),
                    },
                );
                if locked {
                    pointer.frame(self);
                    return;
                }

                let mut delta =
                    constrain_pointer(current + event.delta(), self.output_rects()) - current;
                if let (Some(region), Some((_, surface_location))) = (&confined, &under) {
                    if !region.contains(
                        (current + Point::new(delta.x, 0.0) - *surface_location).to_i32_round(),
                    ) {
                        delta.x = 0.0;
                    }
                    if !region.contains(
                        (current + Point::new(0.0, delta.y) - *surface_location).to_i32_round(),
                    ) {
                        delta.y = 0.0;
                    }
                }
                let location = current + delta;
                let new_under = self.surface_under(location);
                if is_confined
                    && under.as_ref().map(|(surface, _)| surface)
                        != new_under.as_ref().map(|(surface, _)| surface)
                {
                    pointer.frame(self);
                    return;
                }
                self.focus_output_at(location);
                self.deliver_motion(&pointer, location, new_under, event.time());
            }
            InputEvent::PointerMotionAbsolute { event, .. } => {
                let Some(geometry) = self.focused_output_geometry() else {
                    return;
                };
                let location = event.position_transformed(geometry.size) + geometry.loc.to_f64();
                self.pointer_to(location, event.time());
            }
            InputEvent::PointerButton { event, .. } => {
                self.pointer_button(event.button_code(), event.state(), event.time());
            }
            InputEvent::PointerAxis { event, .. } => {
                let source = event.source();
                let location = self.pointer().current_location();
                if self.overview_active() && self.shelf_surface_under(location).is_none() {
                    let amount = event.amount_v120(Axis::Vertical).unwrap_or_default();
                    if source == AxisSource::Wheel && amount != 0.0 {
                        let delta = if amount < 0.0 { -1 } else { 1 };
                        self.scroll_overview_at(location, delta);
                    }
                    return;
                }
                // Wheel bindings are modifier shortcuts too, so an inhibiting client (a shortcut
                // recorder, a VM) gets the wheel the same way it gets keys.
                if source == AxisSource::Wheel
                    && !self.session_locked()
                    && !self.overview_active()
                    && !self.keyboard_inhibited()
                    && let Some(amount) = event.amount_v120(Axis::Vertical)
                    && amount != 0.0
                {
                    let direction = if amount < 0.0 {
                        ScrollDirection::Up
                    } else {
                        ScrollDirection::Down
                    };
                    let modifiers = self.keyboard().modifier_state();
                    if let Some(action) = self
                        .config
                        .wheel_action(&config_modifiers(&modifiers), direction)
                    {
                        if self.pending_wheel_action != Some(action) {
                            self.wheel_v120_remainder = 0.0;
                            self.pending_wheel_action = Some(action);
                        }
                        let detents = wheel_detents(&mut self.wheel_v120_remainder, amount);
                        for _ in 0..detents {
                            self.run_action(action);
                        }
                        return;
                    }
                    self.wheel_v120_remainder = 0.0;
                    self.pending_wheel_action = None;
                }
                let mut frame = AxisFrame::new(event.time()).source(source);

                for axis in [Axis::Horizontal, Axis::Vertical] {
                    let amount = event
                        .amount(axis)
                        .unwrap_or_else(|| event.amount_v120(axis).unwrap_or(0.0) * 15.0 / 120.0);
                    if amount != 0.0 {
                        frame = frame.value(axis, amount);
                        if let Some(discrete) = event.amount_v120(axis) {
                            frame = frame.v120(axis, discrete as i32);
                        }
                    } else if source == AxisSource::Finger && event.amount(axis) == Some(0.0) {
                        frame = frame.stop(axis);
                    }
                }

                let pointer = self.pointer();
                pointer.axis(self, frame);
                pointer.frame(self);
            }
            event => self.process_touch(event),
        }
    }
}

fn wheel_detents(remainder: &mut f64, amount_v120: f64) -> u32 {
    if *remainder != 0.0 && remainder.signum() != amount_v120.signum() {
        *remainder = 0.0;
    }
    *remainder += amount_v120;
    let detents = (remainder.abs() / 120.0).floor() as u32;
    *remainder -= remainder.signum() * f64::from(detents) * 120.0;
    detents
}

pub(crate) fn constrain_pointer(
    point: Point<f64, Logical>,
    geometries: impl Iterator<Item = Rectangle<i32, Logical>>,
) -> Point<f64, Logical> {
    let mut best: Option<(f64, Point<f64, Logical>)> = None;
    for geometry in geometries {
        if geometry.size.w <= 0 || geometry.size.h <= 0 {
            continue;
        }
        if geometry.to_f64().contains(point) {
            return point;
        }
        let min = geometry.loc.to_f64();
        let max = (geometry.loc + geometry.size).to_f64();
        let candidate: Point<f64, Logical> = (
            point.x.clamp(min.x, max.x - 1.0),
            point.y.clamp(min.y, max.y - 1.0),
        )
            .into();
        let dx = candidate.x - point.x;
        let dy = candidate.y - point.y;
        let dist_sq = dx * dx + dy * dy;
        if best.is_none_or(|(best_dist, _)| dist_sq < best_dist) {
            best = Some((dist_sq, candidate));
        }
    }
    best.map_or(point, |(_, candidate)| candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_stays_inside_output() {
        let geometries = [
            Rectangle::new((10, 20).into(), (100, 50).into()),
            Rectangle::new((110, 20).into(), (100, 50).into()),
        ];
        assert_eq!(
            constrain_pointer((-5.0, 500.0).into(), geometries.into_iter()),
            (10.0, 69.0).into()
        );
        assert_eq!(
            constrain_pointer((110.0, 30.0).into(), geometries.into_iter()),
            (110.0, 30.0).into()
        );
    }

    #[test]
    fn overview_maps_navigation_keys_and_modifiers() {
        let none = ModifiersState::default();
        let ctrl = ModifiersState { ctrl: true, ..none };
        let shift = ModifiersState {
            shift: true,
            ..none
        };
        let logo = ModifiersState { logo: true, ..none };
        let alt = ModifiersState { alt: true, ..none };
        let key = |held: &ModifiersState, key: u32| overview_key(held, key.into());
        assert!(matches!(
            key(&none, keysyms::KEY_Left),
            Some(OverviewKey::Column(-1))
        ));
        assert!(matches!(
            key(&none, keysyms::KEY_Tab),
            Some(OverviewKey::Row(1))
        ));
        assert!(matches!(
            key(&shift, keysyms::KEY_ISO_Left_Tab),
            Some(OverviewKey::Row(-1))
        ));
        assert!(matches!(
            key(&none, keysyms::KEY_Return),
            Some(OverviewKey::Confirm)
        ));
        assert!(matches!(
            key(&logo, keysyms::KEY_Down),
            Some(OverviewKey::Workspace(1))
        ));
        assert!(matches!(
            key(&ctrl, keysyms::KEY_Right),
            Some(OverviewKey::Monitor(1))
        ));
        assert!(matches!(
            key(&ctrl, keysyms::KEY_l),
            Some(OverviewKey::Column(1))
        ));
        assert!(matches!(
            key(&ctrl, keysyms::KEY_j),
            Some(OverviewKey::Workspace(1))
        ));
        assert!(key(&alt, keysyms::KEY_Left).is_none());
        // A letter searches, a shortcut does not.
        assert!(key(&none, keysyms::KEY_j).is_none());
        assert!(types(&none, keysyms::KEY_j.into()) && types(&shift, keysyms::KEY_J.into()));
        assert!(!types(&ctrl, keysyms::KEY_j.into()) && !types(&logo, keysyms::KEY_j.into()));
        assert!(
            !types(&none, keysyms::KEY_F5.into()) && !types(&none, keysyms::KEY_BackSpace.into())
        );
    }

    #[test]
    fn wheel_input_accumulates_complete_detents() {
        let mut remainder = 0.0;
        assert_eq!(wheel_detents(&mut remainder, 40.0), 0);
        assert_eq!(wheel_detents(&mut remainder, 80.0), 1);
        assert_eq!(remainder, 0.0);
        assert_eq!(wheel_detents(&mut remainder, -240.0), 2);
        assert_eq!(remainder, 0.0);

        assert_eq!(wheel_detents(&mut remainder, 60.0), 0);
        assert_eq!(wheel_detents(&mut remainder, -120.0), 1);
        assert_eq!(remainder, 0.0);
    }

    #[test]
    fn constrain_pointer_ignores_empty_output_rects() {
        let empty = Rectangle::new((0, 0).into(), (0, 0).into());
        let valid = Rectangle::new((100, 0).into(), (800, 600).into());
        assert_eq!(
            constrain_pointer((50.0, 50.0).into(), [empty].into_iter()),
            Point::from((50.0, 50.0))
        );
        assert_eq!(
            constrain_pointer((50.0, 50.0).into(), [empty, valid].into_iter()),
            Point::from((100.0, 50.0))
        );
    }
}
