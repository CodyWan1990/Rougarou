//! Touchscreens, drawing tablets and touchpad gestures.
//!
//! Apps that speak the touch or tablet protocol get the real events. Anything
//! else - title bars, the overview, Rougarou's own panels, older apps - gets a
//! pointer instead: the first finger or the pen's tip acts as the left button.

use smithay::{
    backend::input::{
        AbsolutePositionEvent, ButtonState, Device, DeviceCapability, Event, GestureBeginEvent,
        GestureEndEvent, GesturePinchUpdateEvent as _, GestureSwipeUpdateEvent as _, InputBackend,
        InputEvent, InputTime, ProximityState, TabletToolButtonEvent, TabletToolEvent,
        TabletToolProximityEvent, TabletToolTipEvent, TabletToolTipState, TouchEvent, TouchSlot,
    },
    input::{
        pointer::{
            GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent,
            GesturePinchEndEvent, GesturePinchUpdateEvent, GestureSwipeBeginEvent,
            GestureSwipeEndEvent, GestureSwipeUpdateEvent,
        },
        tablet::{
            TabletDescriptor, TabletSeatTrait,
            tool::{self, TabletToolHandle},
        },
        touch::{DownEvent, MotionEvent, UpEvent},
    },
    output::Output,
    reexports::wayland_server::{Client, Resource},
    utils::{Logical, Point, SERIAL_COUNTER},
};

use crate::{config::Action, input::BTN_LEFT, state::Rougarou};

const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;
const BTN_STYLUS: u32 = 0x14b;
const BTN_STYLUS2: u32 = 0x14c;

/// How far fingers travel, in pointer pixels, before a swipe counts.
const SWIPE: f64 = 80.0;

#[derive(Default)]
pub struct TouchState {
    /// The finger that stands in for the mouse.
    finger: Option<TouchSlot>,
    /// The pen's tip is down as the left mouse button.
    pen: bool,
    /// A swipe the desktop took: how many fingers, how far so far, and whether it already acted.
    swipe: Option<(u32, Point<f64, Logical>, bool)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Swipe {
    Column(i32),
    Workspace(i32),
    /// Open or close the overview.
    Overview(bool),
}

/// What a swipe that has come this far does. The desktop follows the fingers, so moving them left
/// brings in what is at the right.
fn swiped(fingers: u32, by: Point<f64, Logical>) -> Option<Swipe> {
    let (across, down) = (by.x.abs(), by.y.abs());
    if across.max(down) < SWIPE {
        return None;
    }
    let step = |by: f64| if by < 0.0 { 1 } else { -1 };
    match (fingers, across > down) {
        (3, true) => Some(Swipe::Column(step(by.x))),
        (3, false) => Some(Swipe::Workspace(step(by.y))),
        (_, false) => Some(Swipe::Overview(by.y < 0.0)),
        _ => None,
    }
}

fn axes<B: InputBackend>(event: &impl TabletToolEvent<B>) -> tool::AxisFrame {
    tool::AxisFrame {
        pressure: event.pressure_has_changed().then(|| event.pressure()),
        distance: event.distance_has_changed().then(|| event.distance()),
        tilt: event.tilt_has_changed().then(|| event.tilt()),
        rotation: event.rotation_has_changed().then(|| event.rotation()),
        slider: event.slider_has_changed().then(|| event.slider_position()),
        wheel: event
            .wheel_has_changed()
            .then(|| (event.wheel_delta(), event.wheel_delta_discrete())),
    }
}

impl Rougarou {
    fn output_named(&self, name: Option<&str>) -> Option<Output> {
        name.and_then(|name| self.iter_outputs().find(|o| o.name() == name))
            .cloned()
    }

    /// Where an absolute device points on the monitor it covers, whichever way that is turned.
    fn absolute<B: InputBackend>(
        &self,
        output: Option<Output>,
        event: &impl AbsolutePositionEvent<B>,
    ) -> Option<Point<f64, Logical>> {
        let output = output?;
        let area = self.output_geometry(&output)?;
        let transform = output.current_transform();
        let size = transform.invert().transform_size(area.size);
        Some(
            transform.transform_point_in(event.position_transformed(size), &size.to_f64())
                + area.loc.to_f64(),
        )
    }

    fn touch_position<B: InputBackend>(
        &self,
        event: &impl AbsolutePositionEvent<B>,
    ) -> Option<Point<f64, Logical>> {
        let output = self
            .output_named(self.config.input.touch_monitor.as_deref())
            .or_else(|| {
                self.iter_outputs()
                    .find(|o| {
                        ["eDP", "LVDS", "DSI"]
                            .iter()
                            .any(|n| o.name().starts_with(n))
                    })
                    .cloned()
            })
            .or_else(|| self.default_output());
        self.absolute(output, event)
    }

    fn pen_position<B: InputBackend>(
        &self,
        event: &impl AbsolutePositionEvent<B>,
    ) -> Option<Point<f64, Logical>> {
        let output = self
            .output_named(self.config.input.tablet_monitor.as_deref())
            .or_else(|| self.default_output());
        self.absolute(output, event)
    }

    /// The app whose own surface is at a point, unless the desktop wants the press for itself.
    fn client_at(&self, location: Point<f64, Logical>) -> Option<Client> {
        if self.overview_active()
            || self.pointer().is_grabbed()
            || self.resize_handle_at(location).is_some()
            || self.title_bar_at(location).is_some()
        {
            return None;
        }
        self.surface_under(location)?.0.client()
    }

    fn touch_down(&mut self, slot: TouchSlot, location: Point<f64, Logical>, time: InputTime) {
        let native = self.seat.get_touch().filter(|touch| {
            self.client_at(location)
                .is_some_and(|client| touch.client_touch(&client).next().is_some())
        });
        let Some(touch) = native else {
            if self.touch.finger.is_none() {
                self.touch.finger = Some(slot);
                self.pointer_to(location, time);
                self.pointer_button(BTN_LEFT, ButtonState::Pressed, time);
            }
            return;
        };
        let serial = SERIAL_COUNTER.next_serial();
        self.focus_at(location, serial);
        let under = self.surface_under(location);
        touch.down(
            self,
            under,
            &DownEvent {
                slot,
                location,
                serial,
                time,
            },
        );
    }

    fn touch_up(&mut self, slot: TouchSlot, time: InputTime) {
        if self.touch.finger == Some(slot) {
            self.touch.finger = None;
            self.pointer_button(BTN_LEFT, ButtonState::Released, time);
        } else if let Some(touch) = self.seat.get_touch() {
            let serial = SERIAL_COUNTER.next_serial();
            touch.up(self, &UpEvent { slot, serial, time });
        }
    }

    /// Moves the pen, telling the app about it if it knows pens. Says whether it does.
    fn pen_to(
        &mut self,
        pen: Option<&TabletToolHandle<Self>>,
        location: Point<f64, Logical>,
        time: InputTime,
    ) -> bool {
        let pen = pen.filter(|pen| {
            !self.touch.pen
                && (pen.is_grabbed()
                    || self
                        .client_at(location)
                        .is_some_and(|client| pen.client_tools(&client).next().is_some()))
        });
        let Some(pen) = pen else {
            self.pointer_to(location, time);
            return false;
        };
        // The cursor goes along, but the app hears about one device only.
        self.focus_output_at(location);
        let pointer = self.pointer();
        self.send_motion(&pointer, location, None, time);
        let under = self.surface_under(location);
        let serial = SERIAL_COUNTER.next_serial();
        pen.motion(
            self,
            under,
            &tool::MotionEvent {
                location,
                serial,
                time,
            },
        );
        true
    }

    fn pen_tip(&mut self, pen: Option<TabletToolHandle<Self>>, down: bool, time: InputTime) {
        let location = self.pointer().current_location();
        let serial = SERIAL_COUNTER.next_serial();
        if !down && self.touch.pen {
            self.touch.pen = false;
            self.pointer_button(BTN_LEFT, ButtonState::Released, time);
            return;
        }
        let knows = |pen: &TabletToolHandle<Self>| {
            pen.is_grabbed()
                || self
                    .client_at(location)
                    .is_some_and(|client| pen.client_tools(&client).next().is_some())
        };
        match pen.filter(knows) {
            Some(pen) if down => {
                self.focus_at(location, serial);
                pen.down(self, &tool::DownEvent { serial, time });
                pen.frame(self, time);
            }
            Some(pen) => {
                pen.up(self, &tool::UpEvent { serial, time });
                pen.frame(self, time);
            }
            None if down => {
                self.touch.pen = true;
                self.pointer_button(BTN_LEFT, ButtonState::Pressed, time);
            }
            None => {}
        }
    }

    fn swipe(&mut self, swipe: Swipe) {
        let overview = self.overview_active();
        match swipe {
            Swipe::Column(delta) if overview => self.move_overview_column(delta),
            Swipe::Column(delta) => self.run_action(if delta < 0 {
                Action::FocusLeft
            } else {
                Action::FocusRight
            }),
            Swipe::Workspace(delta) if overview => self.move_overview_workspace(delta),
            Swipe::Workspace(delta) => self.run_action(if delta < 0 {
                Action::PreviousWorkspace
            } else {
                Action::NextWorkspace
            }),
            Swipe::Overview(open) if open != overview => self.run_action(Action::ToggleOverview),
            Swipe::Overview(_) => {}
        }
    }

    pub(crate) fn process_touch<B: InputBackend>(&mut self, event: InputEvent<B>) {
        let serial = SERIAL_COUNTER.next_serial();
        let pointer = self.pointer();
        match event {
            InputEvent::DeviceAdded { device } => {
                if device.has_capability(DeviceCapability::TabletTool) {
                    self.seat
                        .tablet_seat()
                        .add_wp_tablet(&self.display_handle, &TabletDescriptor::from(&device));
                }
                if device.has_capability(DeviceCapability::Touch) && self.seat.get_touch().is_none()
                {
                    self.seat.add_touch();
                }
            }
            InputEvent::DeviceRemoved { device } => {
                if device.has_capability(DeviceCapability::TabletTool) {
                    let tablets = self.seat.tablet_seat();
                    tablets.remove_tablet(&TabletDescriptor::from(&device));
                    if tablets.count_tablets() == 0 {
                        tablets.clear_tools();
                    }
                }
            }

            InputEvent::TouchDown { event } => {
                if let Some(location) = self.touch_position(&event) {
                    self.touch_down(event.slot(), location, event.time());
                }
            }
            InputEvent::TouchMotion { event } => {
                let Some(location) = self.touch_position(&event) else {
                    return;
                };
                if self.touch.finger == Some(event.slot()) {
                    self.pointer_to(location, event.time());
                } else if let Some(touch) = self.seat.get_touch() {
                    let under = self.surface_under(location);
                    touch.motion(
                        self,
                        under,
                        &MotionEvent {
                            slot: event.slot(),
                            location,
                            time: event.time(),
                        },
                    );
                }
            }
            InputEvent::TouchUp { event } => self.touch_up(event.slot(), event.time()),
            InputEvent::TouchCancel { event } => {
                if let Some(slot) = self.touch.finger {
                    self.touch_up(slot, event.time());
                }
                if let Some(touch) = self.seat.get_touch() {
                    touch.cancel(self);
                }
            }
            InputEvent::TouchFrame { .. } => {
                if let Some(touch) = self.seat.get_touch() {
                    touch.frame(self);
                }
            }

            InputEvent::TabletToolProximity { event } => {
                let Some(location) = self.pen_position(&event) else {
                    return;
                };
                let time = event.time();
                let tablets = self.seat.tablet_seat();
                let descriptor = event.tool();
                let pen = tablets.get_tool(&descriptor).unwrap_or_else(|| {
                    let display = self.display_handle.clone();
                    tablets.add_wp_tool(self, &display, &descriptor)
                });
                if event.state() == ProximityState::Out {
                    if self.touch.pen {
                        self.pen_tip(None, false, time);
                    }
                    pen.proximity_out(self, &tool::ProximityOutEvent { serial, time });
                } else if let Some(tablet) =
                    tablets.get_tablet(&TabletDescriptor::from(&event.device()))
                {
                    let under = self.surface_under(location);
                    pen.proximity_in(
                        self,
                        under,
                        tablet,
                        &tool::ProximityInEvent {
                            location,
                            axis: Some(axes(&event)),
                            serial,
                            time,
                        },
                    );
                    self.pen_to(Some(&pen), location, time);
                }
                pen.frame(self, time);
            }
            InputEvent::TabletToolAxis { event } => {
                let Some(location) = self.pen_position(&event) else {
                    return;
                };
                let pen = self.seat.tablet_seat().get_tool(&event.tool());
                if self.pen_to(pen.as_ref(), location, event.time())
                    && let Some(pen) = pen
                {
                    pen.axis(self, axes(&event));
                    pen.frame(self, event.time());
                }
            }
            InputEvent::TabletToolTip { event } => {
                let pen = self.seat.tablet_seat().get_tool(&event.tool());
                let down = event.tip_state() == TabletToolTipState::Down;
                self.pen_tip(pen, down, event.time());
            }
            InputEvent::TabletToolButton { event } => {
                let (time, state) = (event.time(), event.button_state());
                let location = pointer.current_location();
                let pen = self
                    .seat
                    .tablet_seat()
                    .get_tool(&event.tool())
                    .filter(|pen| {
                        self.client_at(location)
                            .is_some_and(|client| pen.client_tools(&client).next().is_some())
                    });
                if let Some(pen) = pen {
                    pen.button(
                        self,
                        &tool::ButtonEvent {
                            serial,
                            button: event.button(),
                            state,
                            time,
                        },
                    );
                    pen.frame(self, time);
                } else {
                    let button = match event.button() {
                        BTN_STYLUS => BTN_RIGHT,
                        BTN_STYLUS2 => BTN_MIDDLE,
                        _ => return,
                    };
                    self.pointer_button(button, state, time);
                }
            }

            InputEvent::GestureSwipeBegin { event } => {
                if self.config.input.touchpad_gestures
                    && event.fingers() >= 3
                    && !self.session_locked()
                    && !self.keyboard_inhibited()
                {
                    self.touch.swipe = Some((event.fingers(), Point::default(), false));
                    return;
                }
                pointer.gesture_swipe_begin(
                    self,
                    &GestureSwipeBeginEvent {
                        serial,
                        time: event.time(),
                        fingers: event.fingers(),
                    },
                );
            }
            InputEvent::GestureSwipeUpdate { event } => {
                if let Some((fingers, by, done)) = &mut self.touch.swipe {
                    *by += event.delta();
                    if !*done && let Some(swipe) = swiped(*fingers, *by) {
                        *done = true;
                        self.swipe(swipe);
                    }
                    return;
                }
                pointer.gesture_swipe_update(
                    self,
                    &GestureSwipeUpdateEvent {
                        time: event.time(),
                        delta: event.delta(),
                    },
                );
            }
            InputEvent::GestureSwipeEnd { event } => {
                if self.touch.swipe.take().is_none() {
                    pointer.gesture_swipe_end(
                        self,
                        &GestureSwipeEndEvent {
                            serial,
                            time: event.time(),
                            cancelled: event.cancelled(),
                        },
                    );
                }
            }
            InputEvent::GesturePinchBegin { event } => pointer.gesture_pinch_begin(
                self,
                &GesturePinchBeginEvent {
                    serial,
                    time: event.time(),
                    fingers: event.fingers(),
                },
            ),
            InputEvent::GesturePinchUpdate { event } => pointer.gesture_pinch_update(
                self,
                &GesturePinchUpdateEvent {
                    time: event.time(),
                    delta: event.delta(),
                    scale: event.scale(),
                    rotation: event.rotation(),
                },
            ),
            InputEvent::GesturePinchEnd { event } => pointer.gesture_pinch_end(
                self,
                &GesturePinchEndEvent {
                    serial,
                    time: event.time(),
                    cancelled: event.cancelled(),
                },
            ),
            InputEvent::GestureHoldBegin { event } => pointer.gesture_hold_begin(
                self,
                &GestureHoldBeginEvent {
                    serial,
                    time: event.time(),
                    fingers: event.fingers(),
                },
            ),
            InputEvent::GestureHoldEnd { event } => pointer.gesture_hold_end(
                self,
                &GestureHoldEndEvent {
                    serial,
                    time: event.time(),
                    cancelled: event.cancelled(),
                },
            ),
            _ => {}
        }
    }
}

#[test]
fn swipes_need_distance_and_a_direction() {
    let go = |fingers, x: f64, y: f64| swiped(fingers, (x, y).into());
    assert_eq!(go(3, -50.0, 10.0), None);
    assert_eq!(go(3, -90.0, 10.0), Some(Swipe::Column(1)));
    assert_eq!(go(3, 90.0, 10.0), Some(Swipe::Column(-1)));
    assert_eq!(go(3, 5.0, -90.0), Some(Swipe::Workspace(1)));
    assert_eq!(go(4, 5.0, -90.0), Some(Swipe::Overview(true)));
    assert_eq!(go(4, 5.0, 90.0), Some(Swipe::Overview(false)));
    assert_eq!(go(4, 90.0, 5.0), None);
}
