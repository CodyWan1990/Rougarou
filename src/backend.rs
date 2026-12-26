use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{ExportMem, damage::OutputDamageTracker},
        winit::{self, WinitEvent},
    },
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::{
        calloop::{
            EventLoop,
            timer::{TimeoutAction, Timer},
        },
        wayland_protocols::wp::presentation_time::server::wp_presentation_feedback,
    },
    utils::{Rectangle, Transform},
    wayland::presentation::Refresh,
};

use crate::{
    render::{Effects, clear_color},
    state::Rougarou,
};

/// Asks for one frame after `delay`, unless one is already on its way.
fn redraw_later(state: &Rougarou, armed: &Rc<Cell<bool>>, delay: Duration) {
    if armed.replace(true) {
        return;
    }
    let done = armed.clone();
    let source = state
        .loop_handle
        .insert_source(Timer::from_duration(delay), move |_, _, state| {
            done.set(false);
            crate::drm::redraw(state);
            TimeoutAction::Drop
        });
    if source.is_err() {
        armed.set(false);
    }
}

pub fn init(
    event_loop: &mut EventLoop<'static, Rougarou>,
    state: &mut Rougarou,
    capture_preview: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let (mut backend, source) = winit::init()?;
    let mode = Mode {
        size: backend.window_size(),
        refresh: 60_000,
    };
    let output = Output::new(
        "rougarou".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Rougarou".into(),
            model: "Nested".into(),
            serial_number: "Unknown".into(),
        },
    );

    output.create_global::<Rougarou>(&state.display_handle);
    output.change_current_state(
        Some(mode),
        Some(Transform::Flipped180),
        // For checking fractional layouts without the hardware.
        std::env::var("ROUGAROU_NESTED_SCALE")
            .ok()
            .and_then(|s| s.parse().ok())
            .filter(|s| (0.5..=4.0).contains(s))
            .map(smithay::output::Scale::Fractional),
        Some((0, 0).into()),
    );
    output.set_preferred(mode);
    state.output_added(&output, (0, 0).into());

    let mut damage_tracker = OutputDamageTracker::from_output(&output);
    let mut effects = {
        let (renderer, _framebuffer) = backend.bind()?;
        Effects::new(renderer, state.config.appearance)
    };
    if effects.blur_available() {
        state.enable_background_effects();
    }

    let backend = Rc::new(RefCell::new(backend));
    let redraw_backend = backend.clone();
    state.nested_redraw = Some(Box::new(move || {
        if let Ok(backend) = redraw_backend.try_borrow() {
            backend.window().request_redraw();
        }
    }));
    state.redraw_needed = true;

    let mut sequence = 0;
    let mut capture_armed = false;
    let capture_ready = Rc::new(Cell::new(false));
    let timer_armed = Rc::new(Cell::new(false));
    let mut last_frame = Instant::now();
    let loop_handle = event_loop.handle();
    event_loop
        .handle()
        .insert_source(source, move |event, _, state| match event {
            WinitEvent::Resized { size, .. } => {
                output.change_current_state(
                    Some(Mode {
                        size,
                        refresh: 60_000,
                    }),
                    None,
                    None,
                    None,
                );
                smithay::desktop::layer_map_for_output(&output).arrange();
                state.relayout(true);
                state.configure_lock_surfaces();
                crate::drm::redraw(state);
            }
            WinitEvent::Input(event) => {
                state.process_input(event);
                crate::drm::redraw(state);
            }
            WinitEvent::Redraw => {
                let frame_duration = crate::drm::frame_duration(&output);
                // There is no vblank here to keep a busy client to the refresh rate.
                let early = frame_duration.saturating_sub(last_frame.elapsed());
                if !early.is_zero() {
                    redraw_later(state, &timer_armed, early);
                    return;
                }
                last_frame = Instant::now();
                let mut backend = backend.borrow_mut();
                let frame_target = state.clock.now() + frame_duration;
                state.pre_repaint(&output, frame_target);
                let window_size = backend.window_size();
                if capture_preview && !capture_armed {
                    capture_armed = true;
                    let ready = capture_ready.clone();
                    let _ = loop_handle.insert_source(
                        Timer::from_duration(Duration::from_secs(5)),
                        move |_, _, state| {
                            ready.set(true);
                            crate::drm::redraw(state);
                            TimeoutAction::Drop
                        },
                    );
                }
                // Skip the frame rather than the session. The DRM path already
                // warns and returns on a failed frame; this one used to panic,
                // which turns one bad frame into a lost nested session.
                let mut requests = state.screencopy_state.take_for_output(&output);
                let save_preview = capture_ready.replace(false);
                let need_readback = save_preview || !requests.is_empty();
                let mut capture = None;
                let mut rendered_damage = None;
                let feedback = (|| {
                    let age = if need_readback {
                        0
                    } else {
                        backend.buffer_age().unwrap_or(0)
                    };
                    let (renderer, mut framebuffer) = backend
                        .bind()
                        .map_err(|error| tracing::warn!(?error, "failed to bind the window"))
                        .ok()?;
                    let elements = effects
                        .output_elements(renderer, state, &output)
                        .map_err(|error| {
                            tracing::warn!(?error, "failed to collect render elements")
                        })
                        .ok()?;
                    let result = damage_tracker
                        .render_output(
                            renderer,
                            &mut framebuffer,
                            age,
                            &elements,
                            clear_color(state, &output),
                        )
                        .map_err(|error| tracing::warn!(?error, "failed to render frame"))
                        .ok()?;
                    rendered_damage = result.damage.cloned();
                    if need_readback {
                        let rect = Rectangle::from_size((window_size.w, window_size.h).into());
                        capture =
                            Some(renderer.copy_framebuffer(&framebuffer, rect, Fourcc::Abgr8888));
                    }
                    Some(state.take_presentation_feedback(
                        &output,
                        &result.states,
                        effects.window_namespace(),
                    ))
                })();
                if rendered_damage.is_some() || need_readback {
                    let submit_damage = rendered_damage.as_deref();
                    if let Err(error) = backend.submit(submit_damage) {
                        tracing::warn!(?error, "failed to submit frame");
                    } else {
                        // The nested window has no vblank to wait for: a submitted
                        // frame is as presented as it gets.
                        state.session_lock_frame_queued(&output);
                        state.session_lock_frame_presented(&output);
                    }
                    sequence += 1;
                    if let Some(mut feedback) = feedback {
                        feedback.presented(
                            state.clock.now(),
                            Refresh::fixed(frame_duration),
                            sequence,
                            wp_presentation_feedback::Kind::Vsync,
                        );
                    }
                } else {
                    state.session_lock_frame_queued(&output);
                    state.session_lock_frame_presented(&output);
                }

                state.send_frames(&output);
                state.finish_frame();

                if state.animations_active_on(&output) {
                    redraw_later(state, &timer_armed, frame_duration);
                }

                // Smithay maps pixels with no EGL surface current, so submit the window first.
                if let Some(mapping) = capture {
                    let deliver = || -> Result<(), Box<dyn std::error::Error>> {
                        let mapping = mapping?;
                        let pixels = backend.renderer().map_texture(&mapping)?;
                        let size = window_size;
                        if !requests.is_empty() {
                            let frame = crate::shell::draw::preview_pixels(size.w, size.h, pixels)?;
                            // SAFETY: `frame` is a contiguous `Vec<u32>` with no padding; reinterpreting as native-endian bytes avoids a full-screen copy.
                            let bytes = unsafe {
                                std::slice::from_raw_parts(
                                    frame.as_ptr().cast::<u8>(),
                                    std::mem::size_of_val(frame.as_slice()),
                                )
                            };
                            let now = std::time::Duration::from(state.clock.now());
                            for request in requests.drain(..) {
                                let ok =
                                    crate::drm::copy_to_shm(&request.frame.buffer(), bytes, size)
                                        .ok()
                                        .map(|()| size);
                                request.complete(ok, now);
                            }
                        }
                        if save_preview {
                            let path = std::env::current_dir()?
                                .join(format!("rougarou-preview-{}.png", std::process::id()));
                            crate::shell::draw::save_preview(&path, size.w, size.h, pixels)?;
                            eprintln!("Saved nested preview to {}", path.display());
                        }
                        Ok(())
                    };
                    if let Err(error) = deliver() {
                        eprintln!("Could not capture nested preview: {error}");
                    }
                }
                for request in requests {
                    request
                        .frame
                        .fail(smithay::wayland::image_copy_capture::CaptureFailureReason::Unknown);
                }
            }
            WinitEvent::CloseRequested => state.begin_shutdown(),
            _ => {}
        })?;

    Ok(())
}
