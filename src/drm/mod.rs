mod capture;
mod cursor;
mod output_config;
pub(crate) use capture::copy_to_shm;
use capture::*;
#[cfg(test)]
use output_config::*;

use std::{
    io,
    path::PathBuf,
    time::{Duration, Instant},
};

use smithay::{
    backend::{
        allocator::{
            Fourcc, Modifier,
            gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
        },
        drm::{
            DrmDevice, DrmDeviceFd, DrmDeviceNotifier, DrmEvent, DrmEventMetadata, DrmEventTime,
            DrmNode, VrrSupport,
            compositor::{FrameError, FrameFlags, PrimaryPlaneElement},
            exporter::gbm::GbmFramebufferExporter,
            output::{DrmOutput, DrmOutputManager, DrmOutputRenderElements},
        },
        egl::{EGLContext, EGLDisplay, context::ContextPriority},
        input::InputEvent,
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        renderer::{
            Bind, BufferType, ExportMem, ImportDma, ImportEgl, ImportMemWl, Offscreen, Renderer,
            Texture, buffer_type,
            damage::OutputDamageTracker,
            element::{
                Id, Kind, RenderElement,
                memory::MemoryRenderBufferRenderElement,
                solid::{SolidColorBuffer, SolidColorRenderElement},
                texture::TextureRenderElement,
                utils::{CropRenderElement, Relocate, RelocateRenderElement},
            },
            gles::{GlesRenderer, GlesTarget, GlesTexture},
        },
        session::{
            Event as SessionEvent, Session,
            libseat::{LibSeatSession, LibSeatSessionNotifier},
        },
        udev::{UdevBackend, UdevEvent, primary_gpu},
    },
    desktop::{layer_map_for_output, space::SurfaceTree, utils::OutputPresentationFeedback},
    input::pointer::{CursorIcon, CursorImageStatus, CursorImageSurfaceData},
    output::{Mode, Output, PhysicalProperties, Scale as OutputScale},
    reexports::{
        calloop::{
            EventLoop, LoopHandle,
            timer::{TimeoutAction, Timer},
        },
        drm::control::{Device as ControlDevice, Mode as DrmMode, ModeTypeFlags, connector, crtc},
        input::Libinput,
        rustix::fs::OFlags,
        wayland_protocols::wp::presentation_time::server::wp_presentation_feedback,
        wayland_server::{backend::GlobalId, protocol::wl_shm},
    },
    utils::{
        DeviceFd, IsAlive, Logical, Monotonic, Physical, Point, Rectangle, Scale, Size, Time,
        Transform,
    },
    wayland::{
        compositor,
        dmabuf::{DmabufFeedbackBuilder, get_dmabuf},
        drm_syncobj::{DrmSyncobjState, supports_syncobj_eventfd},
        presentation::Refresh,
        shm::{with_buffer_contents, with_buffer_contents_mut},
    },
};
use smithay_drm_extras::{display_info, drm_scanner::DrmScanner};
use tracing::{debug, error, info, trace, warn};

use crate::{
    config::{MonitorConfig, ThemeConfig, VrrPolicy},
    render::{Effects, PawRenderElements, clear_color},
    screencopy::CaptureTarget,
    state::Rougarou,
};

type Allocator = GbmAllocator<DrmDeviceFd>;
type Exporter = GbmFramebufferExporter<DrmDeviceFd>;
type FrameFeedback = OutputPresentationFeedback;
type KmsOutput = DrmOutput<Allocator, Exporter, FrameFeedback, DrmDeviceFd>;
type OutputManager = DrmOutputManager<Allocator, Exporter, FrameFeedback, DrmDeviceFd>;
type CaptureRenderElement = RelocateRenderElement<CropRenderElement<PawRenderElements>>;
type OutputPlacement = (Size<i32, Logical>, Option<Point<i32, Logical>>);


struct ActiveOutput {
    connector: connector::Handle,
    crtc: crtc::Handle,
    output: Output,
    /// Missing for one that copies another, which no program needs to know.
    global: Option<GlobalId>,
    /// The connector it copies, with the picture that is on it.
    mirror: Option<Mirror>,
    profile: Option<(PathBuf, crate::color::Profile)>,
    kms: KmsOutput,
    dirty: bool,
    frame_pending: bool,
    repaint_scheduled: bool,
    /// A frame that drew nothing defers its frame callbacks to about when the
    /// next vblank would have been; see `defer_frame_callbacks`.
    frame_callbacks_deferred: bool,
    direct_scanout_active: bool,
    vrr_policy: VrrPolicy,
    vrr_support: VrrSupport,
    vrr_requested: Option<bool>,
    vrr_active: bool,
}

impl ActiveOutput {
    fn copy_again(&mut self) {
        if let Some(mirror) = &mut self.mirror {
            mirror.stale = true;
        }
    }
}

struct Mirror {
    source: String,
    texture: Option<GlesTexture>,
    /// The other monitor changed while this one was busy.
    stale: bool,
}

pub struct DirectBackend {
    handle: LoopHandle<'static, Rougarou>,
    session: LibSeatSession,
    node: DrmNode,
    // Declaration order is drop order: every field below borrows GPU resources
    // from `renderer`, so the renderer must be declared after all of them.
    manager: OutputManager,
    scanner: DrmScanner,
    outputs: Vec<ActiveOutput>,
    /// The monitors are switched off until there is input again.
    screens_off: bool,
    cursors: crate::cursor::CursorCache,
    capture_formats: Vec<(Fourcc, Vec<Modifier>)>,
    /// Reusable offscreen texture for SHM screencopy frames.
    capture_texture: Option<(Fourcc, Size<i32, smithay::utils::Buffer>, GlesTexture)>,
    effects: Effects,
    pub renderer: GlesRenderer,
}

pub fn init(
    event_loop: &mut EventLoop<'static, Rougarou>,
    state: &mut Rougarou,
) -> Result<(), Box<dyn std::error::Error>> {
    let clock = Instant::now();
    let mut attempt = 1;
    let (session, session_notifier, path, fd, device, drm_notifier) = loop {
        match take_seat(state.config.backend.drm_device.clone()) {
            Ok(taken) => break taken,
            Err(error) if attempt < SEAT_ATTEMPTS => {
                warn!(?error, attempt, "could not take the seat yet; retrying");
                std::thread::sleep(SEAT_RETRY);
                attempt += 1;
            }
            Err(error) => return Err(error),
        }
    };
    let node = DrmNode::from_path(&path)?;
    info!(device = %path.display(), "using DRM device");

    if supports_syncobj_eventfd(&fd) {
        state.drm_syncobj_state = Some(DrmSyncobjState::new::<Rougarou>(
            &state.display_handle,
            fd.clone(),
        ));
        info!("enabled linux-drm-syncobj explicit synchronization");
    }
    crate::phase(&clock, "drm device opened");
    let gbm = GbmDevice::new(fd)?;
    // SAFETY: `gbm` is a valid DRM/GBM device owned for the display lifetime.
    let display = unsafe { EGLDisplay::new(gbm.clone())? };
    let context = EGLContext::new_with_priority(&display, ContextPriority::High)?;
    // SAFETY: `context` was created from `display` and is exclusively owned by `renderer`.
    let mut renderer = unsafe { GlesRenderer::new(context)? };
    if let Err(error) = renderer.bind_wl_display(&state.display_handle) {
        warn!(?error, "legacy EGL Wayland buffer support unavailable");
    }
    crate::phase(&clock, "renderer created");
    state.shm_state.update_formats(renderer.shm_formats());
    let effects = Effects::new(&mut renderer, state.config.appearance);
    crate::phase(&clock, "effects compiled");
    if effects.blur_available() {
        state.enable_background_effects();
    }

    let formats = renderer
        .egl_context()
        .dmabuf_render_formats()
        .iter()
        .filter(|format| format.modifier != Modifier::Invalid || format.code == Fourcc::Argb8888)
        .copied()
        .collect::<Vec<_>>();
    let allocator = GbmAllocator::new(
        gbm.clone(),
        GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT,
    );
    let exporter = GbmFramebufferExporter::new(gbm.clone(), node.into());
    let manager = DrmOutputManager::new(
        device,
        allocator,
        exporter,
        Some(gbm.clone()),
        [Fourcc::Argb8888, Fourcc::Abgr8888],
        formats,
    );

    let cursors = crate::cursor::CursorCache::new(state.cursor_settings(&state.config.theme));
    let mut capture_formats = Vec::<(Fourcc, Vec<Modifier>)>::new();
    for format in renderer.egl_context().dmabuf_render_formats().iter() {
        if !matches!(format.code, Fourcc::Xrgb8888 | Fourcc::Argb8888) {
            continue;
        }
        if let Some((_, modifiers)) = capture_formats
            .iter_mut()
            .find(|(code, _)| *code == format.code)
        {
            modifiers.push(format.modifier);
        } else {
            capture_formats.push((format.code, vec![format.modifier]));
        }
    }
    let mut backend = DirectBackend {
        handle: event_loop.handle(),
        session: session.clone(),
        node,
        manager,
        scanner: DrmScanner::new(),
        outputs: Vec::new(),
        screens_off: false,
        cursors,
        capture_formats,
        capture_texture: None,
        effects,
        renderer,
    };
    backend.rescan(state)?;
    crate::phase(&clock, "outputs enabled");
    if backend.outputs.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no matching connected DRM connector",
        )
        .into());
    }

    let dmabuf_formats = backend.renderer.dmabuf_formats();
    let dmabuf_feedback = DmabufFeedbackBuilder::new(node.dev_id(), dmabuf_formats)
        .build()
        .map_err(io::Error::other)?;
    state
        .dmabuf_state
        .create_global_with_default_feedback::<Rougarou>(&state.display_handle, &dmabuf_feedback);
    state.direct = Some(backend);

    // A `LoopHandle` owns an `Rc` to the loop, and this callback is stored *in*
    // the loop: keeping a strong handle here would leak every event source,
    // including the libseat session that must be closed on exit.
    let render_handle = event_loop.handle().downgrade();
    event_loop
        .handle()
        .insert_source(drm_notifier, move |event, metadata, state| {
            let mut repaint = None;
            with_backend(state, |backend, state| match event {
                DrmEvent::VBlank(crtc) => {
                    if let Some(output) = backend
                        .outputs
                        .iter_mut()
                        .find(|output| output.crtc == crtc)
                    {
                        match output.kms.frame_submitted() {
                            Ok(Some(mut feedback)) => present_feedback(
                                &mut feedback,
                                &output.output,
                                output.vrr_active,
                                metadata.as_ref(),
                                state,
                            ),
                            Ok(None) => {}
                            Err(error) => warn!(?error, "failed to finish DRM frame"),
                        }
                        state.session_lock_frame_presented(&output.output);
                        output.frame_pending = false;
                        let needs_next = output.dirty
                            || state.animations_active_on(&output.output)
                            || output.mirror.as_ref().is_some_and(|m| m.stale);
                        if needs_next && !output.repaint_scheduled {
                            output.repaint_scheduled = true;
                            // The delay gathers commits into one frame on a fixed
                            // refresh. Under VRR the display waits for the next
                            // flip instead, so holding a game's frame back would
                            // only add latency and jitter.
                            let delay = if output.vrr_active {
                                Duration::ZERO
                            } else {
                                frame_duration(&output.output).mul_f64(0.6)
                            };
                            repaint = Some((crtc, delay));
                        }
                    }
                }
                DrmEvent::Error(error) => warn!(?error, "DRM event error"),
            });
            if let Some((crtc, delay)) = repaint {
                let scheduled = render_handle
                    .upgrade()
                    .is_some_and(|handle| schedule_repaint(&handle, crtc, delay));
                if !scheduled {
                    with_backend(state, |backend, _| {
                        if let Some(output) = backend
                            .outputs
                            .iter_mut()
                            .find(|output| output.crtc == crtc)
                        {
                            output.repaint_scheduled = false;
                        }
                    });
                }
            }
        })?;

    let udev = UdevBackend::new(session.seat())?;
    event_loop.handle().insert_source(udev, |event, _, state| {
        with_backend(state, |backend, state| match event {
            UdevEvent::Changed { device_id } if device_id == backend.node.dev_id() => {
                // A sleeping monitor may look unplugged, and one plugged in now
                // should not light up: this waits until the screens are on.
                if !backend.screens_off
                    && let Err(error) = backend.rescan(state)
                {
                    error!(?error, "failed to rescan DRM connectors");
                }
            }
            UdevEvent::Removed { device_id } if device_id == backend.node.dev_id() => {
                error!("DRM device was removed");
                state.begin_shutdown();
            }
            _ => {}
        });
    })?;

    event_loop
        .handle()
        .insert_source(Timer::from_duration(Duration::ZERO), |_, _, state| {
            with_backend(state, |backend, state| backend.render(state));
            TimeoutAction::Drop
        })?;

    // Everything the first frame needs is wired up, so draw it before opening
    // the input devices below - libseat opens those one logind round trip at a
    // time, and it is the longest stretch left in a login. Nothing sees input
    // any later for it: the event loop that delivers those events does not
    // start until `main` runs it either way, so the wait moves behind the
    // desktop instead of in front of it.
    event_loop.dispatch(Duration::ZERO, state)?;
    crate::phase(&clock, "first frame");

    let mut libinput =
        Libinput::new_with_udev::<LibinputSessionInterface<LibSeatSession>>(session.clone().into());
    libinput
        .udev_assign_seat(&session.seat())
        .map_err(|()| io::Error::other("failed to assign libinput seat"))?;
    event_loop.handle().insert_source(
        LibinputInputBackend::new(libinput.clone()),
        |event: InputEvent<LibinputInputBackend>, _, state| {
            state.process_input(event);
            redraw(state);
        },
    )?;

    event_loop
        .handle()
        .insert_source(session_notifier, move |event, _, state| {
            with_backend(state, |backend, state| match event {
                SessionEvent::PauseSession => {
                    info!("session paused");
                    state.suppressed_keys.clear();
                    libinput.suspend();
                    backend.manager.pause();
                }
                SessionEvent::ActivateSession => {
                    info!("session resumed");
                    backend.screens_off = false;
                    if let Err(error) = libinput.resume() {
                        error!(?error, "failed to resume libinput");
                    }
                    if let Err(error) = backend.manager.lock().activate(false) {
                        error!(?error, "failed to reactivate DRM");
                    }
                    for output in &mut backend.outputs {
                        output.kms.reset_buffers();
                        output.dirty = true;
                        output.frame_pending = false;
                        output.repaint_scheduled = false;
                        output.copy_again();
                    }
                    if let Err(error) = backend.rescan(state) {
                        error!(?error, "failed to rescan DRM connectors after resume");
                    }
                    state.redraw_needed = true;
                    // Whoever held the VT may have loaded its own gamma ramp.
                    for output in &backend.outputs {
                        let name = output.output.name();
                        let ramp = state.gamma.ramps().find(|r| r.0 == name).map(|r| r.1);
                        if (ramp.is_some() || output.profile.is_some())
                            && let Err(error) = backend.load_colors(output.crtc, ramp)
                        {
                            warn!(%error, output = %name, "could not reload the gamma ramp");
                        }
                    }
                }
            });
        })?;

    crate::phase(&clock, "input devices opened");
    Ok(())
}

/// How long to keep trying to take the seat before giving up.
///
/// SDDM hands the seat over asynchronously while its Wayland greeter is torn
/// down, and the first login after boot loses that race: the session exits
/// before it draws anything and the greeter comes straight back. Waiting it out
/// costs a second in the worst case and saves logging in twice. LightDM loses
/// it one step later: the GPU opens, but its X greeter still holds DRM master.
// ponytail: a fixed budget; make it adaptive only if a slower machine needs more.
const SEAT_ATTEMPTS: u32 = 10;
const SEAT_RETRY: Duration = Duration::from_millis(100);

type Seat = (
    LibSeatSession,
    LibSeatSessionNotifier,
    PathBuf,
    DrmDeviceFd,
    DrmDevice,
    DrmDeviceNotifier,
);

/// Take the seat, open the GPU and become its DRM master, as one unit.
///
/// Session and notifier are returned together on purpose: the notifier holds
/// the only strong reference to the seat, so a caller that retries has to drop
/// both to release it before trying again.
fn take_seat(configured: Option<PathBuf>) -> Result<Seat, Box<dyn std::error::Error>> {
    let (mut session, notifier) = LibSeatSession::new()?;
    let path = select_device(&session, configured)?;
    let fd = session.open(
        &path,
        OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
    )?;
    let fd = DrmDeviceFd::new(DeviceFd::from(fd));
    let (device, drm_notifier) = DrmDevice::new(fd.clone(), true)?;
    Ok((session, notifier, path, fd, device, drm_notifier))
}

fn select_device(session: &LibSeatSession, configured: Option<PathBuf>) -> io::Result<PathBuf> {
    if let Some(path) = configured {
        return Ok(path);
    }
    primary_gpu(session.seat())?
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no DRM device found for this seat"))
}

/// Runs `f` once after `delay`, reporting whether it was armed.
fn schedule_crtc_timer(
    handle: &LoopHandle<'static, Rougarou>,
    delay: Duration,
    label: &'static str,
    f: impl FnOnce(&mut Rougarou) + 'static,
) -> bool {
    let mut f = Some(f);
    match handle.insert_source(Timer::from_duration(delay), move |_, _, state| {
        if let Some(f) = f.take() {
            f(state);
        }
        TimeoutAction::Drop
    }) {
        Ok(_) => true,
        Err(error) => {
            warn!(?error, "failed to {label}");
            false
        }
    }
}

/// Arms the next composition for `crtc`. The caller owns `repaint_scheduled` and
/// only this callback clears it, so an unreported failure would stop that output.
#[must_use]
fn schedule_repaint(
    handle: &LoopHandle<'static, Rougarou>,
    crtc: crtc::Handle,
    delay: Duration,
) -> bool {
    schedule_crtc_timer(handle, delay, "schedule DRM repaint", move |state| {
        with_backend(state, |backend, state| {
            if let Some(output) = backend.output_by_crtc_mut(crtc) {
                output.repaint_scheduled = false;
            }
            backend.render_output(state, crtc);
        });
    })
}

/// Send `crtc`'s frame callbacks about when the next vblank would have been.
///
/// A frame that drew nothing queues no flip, so nothing paces the callbacks.
/// Sent at once, an idle client would be redrawn as fast as input arrives.
fn defer_frame_callbacks(
    handle: &LoopHandle<'static, Rougarou>,
    crtc: crtc::Handle,
    delay: Duration,
) -> bool {
    schedule_crtc_timer(handle, delay, "defer frame callbacks", move |state| {
        if let Some(output) = with_backend(state, |backend, _| {
            let active = backend.output_by_crtc_mut(crtc)?;
            active.frame_callbacks_deferred = false;
            Some(active.output.clone())
        })
        .flatten()
        {
            state.send_frames(&output);
        }
    })
}

/// Run `f` with the backend moved out of `state`, so both are mutable at once.
/// `None` when nested, or when re-entered from within `f`.
fn with_backend<R>(
    state: &mut Rougarou,
    f: impl FnOnce(&mut DirectBackend, &mut Rougarou) -> R,
) -> Option<R> {
    thread_local! {
        static IN_BACKEND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    let Some(mut backend) = state.direct.take() else {
        if IN_BACKEND.with(std::cell::Cell::get) {
            warn!("re-entered DRM backend while already active; skipping nested backend call");
        } else {
            trace!("no DRM backend for this call (nested session)");
        }
        return None;
    };
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            IN_BACKEND.with(|flag| flag.set(false));
        }
    }
    IN_BACKEND.with(|flag| flag.set(true));
    let _reset = Reset;
    let result = f(&mut backend, state);
    state.direct = Some(backend);
    Some(result)
}

/// Entries per channel in `output`'s hardware gamma table, or `None` when it
/// cannot be set: nested, or a CRTC with no gamma table at all.
pub fn gamma_size(state: &mut Rougarou, output: &Output) -> Option<u32> {
    with_backend(state, |backend, _| {
        backend
            .outputs
            .iter()
            .find(|active| active.output == *output)
            .and_then(|active| backend.manager.device().get_crtc(active.crtc).ok())
            .map(|info| info.gamma_length())
            .filter(|length| *length > 0)
    })
    .flatten()
}

/// Load `ramp` - red, green and blue back to back - into `output`'s gamma
/// table; `None` restores the linear ramp.
pub fn set_gamma(
    state: &mut Rougarou,
    output: &Output,
    ramp: Option<&[u16]>,
) -> Result<(), String> {
    with_backend(state, |backend, _| {
        let crtc = backend
            .outputs
            .iter()
            .find(|active| active.output == *output)
            .map(|active| active.crtc)
            .ok_or_else(|| "the output is not driven by DRM".to_string())?;
        backend.load_colors(crtc, ramp)
    })
    .unwrap_or_else(|| Err("no hardware gamma on this backend".to_string()))
}

/// Switches every monitor off, or on again. Windows stay where they are, and
/// any input switches them on.
pub fn power_screens(state: &mut Rougarou, on: bool) {
    with_backend(state, |backend, state| {
        if backend.screens_off != on {
            return;
        }
        info!(on, "switching the screens");
        backend.screens_off = !on;
        if on {
            if let Err(error) = backend.rescan(state) {
                error!(?error, "failed to rescan DRM connectors");
            }
            backend.render(state);
            return;
        }
        for active in &mut backend.outputs {
            if let Err(error) = active.kms.with_compositor(|compositor| compositor.clear()) {
                warn!(?error, output = %active.output.name(), "failed to switch a screen off");
            }
            // The frame it was showing went with it, and may never report back.
            active.frame_pending = false;
            active.copy_again();
        }
        // For a lock that waits for its first frame.
        backend.render(state);
    });
}

pub fn redraw(state: &mut Rougarou) {
    if crate::state::shutting_down() {
        return;
    }
    state.redraw_needed = true;
}

/// Flushes any pending redraw request once per event-loop iteration.
pub fn flush_redraw(state: &mut Rougarou) {
    if !std::mem::take(&mut state.redraw_needed) || crate::state::shutting_down() {
        return;
    }
    if state.direct.is_some() {
        with_backend(state, |backend, state| backend.render(state));
    } else if let Some(trigger) = &state.nested_redraw {
        trigger();
    }
}

/// The configured theme changed; reload whatever shape is currently showing.
pub fn reload_cursor(state: &mut Rougarou, theme: &ThemeConfig) -> Result<(), String> {
    let settings = state.cursor_settings(theme);
    let icon = match state.cursor_status {
        CursorImageStatus::Named(icon) => icon,
        _ => CursorIcon::Default,
    };
    with_backend(state, |backend, _| backend.cursors.select(&settings, icon)).unwrap_or(Ok(()))
}

/// A client asked for a named shape.
pub fn select_cursor_icon(state: &mut Rougarou, icon: CursorIcon) {
    if let Some(Err(error)) = with_backend(state, |backend, state| {
        backend.cursors.select_matching(
            &state.cursor_defaults,
            state.config.theme.cursor_theme.as_deref(),
            state.config.theme.cursor_size,
            icon,
        )
    }) {
        warn!(%error, %icon, "could not load requested cursor shape");
    }
}

pub fn apply_monitor_changes(state: &mut Rougarou, monitors: &[MonitorConfig]) -> Vec<String> {
    let errors = with_backend(state, |backend, state| {
        backend.apply_monitor_changes(state, monitors)
    })
    .unwrap_or_default();
    state.configure_lock_surfaces();
    errors
}

/// One refresh interval; `refresh` is in mHz.
///
/// `Mode::refresh` is a plain integer computation over the DRM mode with no
/// lower bound, and `Duration::from_secs_f64` panics on a non-finite value -
/// so a mode reporting zero must fall through to the default, not divide.
pub(crate) fn frame_duration(output: &Output) -> Duration {
    output
        .current_mode()
        .filter(|mode| mode.refresh > 0)
        .map_or(Duration::from_millis(16), |mode| {
            Duration::from_secs_f64(1_000.0 / f64::from(mode.refresh))
        })
}

fn present_feedback(
    feedback: &mut OutputPresentationFeedback,
    output: &Output,
    vrr_active: bool,
    metadata: Option<&DrmEventMetadata>,
    state: &Rougarou,
) {
    let frame_duration = frame_duration(output);
    let hw_time: Option<Time<Monotonic>> = metadata.and_then(|metadata| match metadata.time {
        DrmEventTime::Monotonic(time) if !time.is_zero() => Some(time.into()),
        _ => None,
    });
    let timestamp = hw_time.unwrap_or_else(|| state.clock.now());
    let sequence = metadata.map_or(0, |metadata| metadata.sequence as u64);
    let mut flags = wp_presentation_feedback::Kind::Vsync;
    if hw_time.is_some() {
        flags |=
            wp_presentation_feedback::Kind::HwClock | wp_presentation_feedback::Kind::HwCompletion;
    }
    let refresh = if vrr_active {
        Refresh::variable(frame_duration)
    } else {
        Refresh::fixed(frame_duration)
    };
    feedback.presented(timestamp, refresh, sequence, flags);
}

fn update_vrr(output: &mut ActiveOutput, fullscreen: bool) {
    if output.vrr_support == VrrSupport::NotSupported {
        output.vrr_requested = Some(false);
        output.vrr_active = false;
        return;
    }
    let requested = output.vrr_policy.enabled(fullscreen);
    if output.vrr_requested == Some(requested) {
        return;
    }
    output.vrr_requested = Some(requested);

    let result = output
        .kms
        .with_compositor(|compositor| compositor.use_vrr(requested));
    output.vrr_active = output
        .kms
        .with_compositor(|compositor| compositor.vrr_enabled());
    match result {
        Ok(()) => info!(
            output = %output.output.name(),
            vrr = output.vrr_active,
            "VRR state changed"
        ),
        Err(error) => warn!(
            output = %output.output.name(),
            requested,
            ?error,
            "failed to change VRR state"
        ),
    }
}

impl DirectBackend {
    /// Hands the screen to another console.
    pub fn change_vt(&mut self, vt: i32) {
        if let Err(error) = self.session.change_vt(vt) {
            tracing::warn!(?error, vt, "could not switch consoles");
        }
    }

    pub(crate) fn render_node(&self) -> DrmNode {
        self.node
    }

    pub(crate) fn capture_formats(&self) -> Vec<(Fourcc, Vec<Modifier>)> {
        self.capture_formats.clone()
    }

    /// Hand the GPU back in the state the previous session left it in.
    ///
    /// Dropping the outputs clears each surface, and the device-wide reset
    /// disables any connector or plane left over, so the next compositor does
    /// not inherit a conflicting atomic state.
    pub fn shutdown(mut self) {
        self.outputs.clear();
        if let Err(error) = self.manager.device_mut().reset_state() {
            warn!(?error, "could not reset the DRM device on shutdown");
        }
    }

    fn render(&mut self, state: &mut Rougarou) {
        for index in 0..self.outputs.len() {
            self.render_output_at(state, index);
        }
    }

    fn render_output(&mut self, state: &mut Rougarou, crtc: crtc::Handle) {
        if let Some(index) = self.outputs.iter().position(|output| output.crtc == crtc) {
            self.render_output_at(state, index);
        }
    }

    fn render_output_at(&mut self, state: &mut Rougarou, index: usize) {
        if self.outputs[index].frame_pending || self.outputs[index].repaint_scheduled {
            self.outputs[index].dirty = true;
            return;
        }
        self.outputs[index].dirty = false;
        if self.outputs[index].mirror.is_some() {
            if let Err(error) = self.render_mirror(state, index) {
                warn!(%error, "failed to copy a monitor");
            }
            return;
        }
        let crtc = self.outputs[index].crtc;
        let output = self.outputs[index].output.clone();
        self.capture_output(state, &output);
        if self.screens_off {
            // A dark screen shows nothing the lock has to cover.
            state.session_lock_frame_queued(&output);
            state.session_lock_frame_presented(&output);
            let active = &mut self.outputs[index];
            if !active.frame_callbacks_deferred {
                active.frame_callbacks_deferred =
                    defer_frame_callbacks(&self.handle, crtc, Duration::from_secs(1));
            }
            return;
        }
        let fullscreen = state.renders_fullscreen(&output);
        update_vrr(&mut self.outputs[index], fullscreen);
        let frame_target = state.clock.now() + frame_duration(&output);
        state.pre_repaint(&output, frame_target);
        let active = &mut self.outputs[index];
        let direct_scanout = state.config.backend.direct_scanout;
        let mut elements =
            match self
                .effects
                .output_elements(&mut self.renderer, state, &active.output)
            {
                Ok(elements) => elements,
                Err(error) => {
                    warn!(?error, "failed to collect render elements");
                    return;
                }
            };
        Self::add_cursor(
            &mut self.renderer,
            &self.cursors.current,
            &self.cursors.fallback,
            state,
            &active.output,
            &mut elements,
        );
        let mut retry = false;
        let mut queued = false;
        match active.kms.render_frame(
            &mut self.renderer,
            &elements,
            clear_color(state, &output),
            frame_flags(fullscreen, direct_scanout),
        ) {
            Ok(frame) if !frame.is_empty => {
                let scanout_active =
                    matches!(&frame.primary_element, PrimaryPlaneElement::Element(_));
                // KMS cannot wait on this render fence, so finish it before
                // submitting the buffer. A fence that keeps failing means the
                // GPU is wedged; give up rather than spin the event loop
                // forever with no input and no way out.
                let synced = if frame.needs_sync()
                    && let PrimaryPlaneElement::Swapchain(element) = &frame.primary_element
                {
                    (0..SYNC_WAIT_ATTEMPTS).any(|_| element.sync.wait().is_ok())
                } else {
                    true
                };
                if synced {
                    let feedback = state.take_presentation_feedback(
                        &active.output,
                        &frame.states,
                        self.effects.window_namespace(),
                    );
                    if let Err(error) = active.kms.queue_frame(feedback) {
                        warn!(?error, "failed to queue DRM frame");
                    } else {
                        active.frame_pending = true;
                        queued = true;
                        state.session_lock_frame_queued(&active.output);
                        if active.direct_scanout_active != scanout_active {
                            active.direct_scanout_active = scanout_active;
                            debug!(output = %active.output.name(), direct_scanout = scanout_active, "DRM presentation path changed");
                        }
                    }
                } else {
                    // Submitting now would scan out whatever the GPU had got to.
                    // Drop the frame and come back for it.
                    warn!("render fence never signalled; skipping the frame");
                    retry = true;
                }
            }
            Ok(_)
            | Err(smithay::backend::drm::compositor::RenderFrameError::PrepareFrame(
                FrameError::EmptyFrame,
            )) => {}
            Err(error) => warn!(?error, "failed to render DRM frame"),
        }
        if queued {
            state.send_frames(&active.output);
            self.source_changed(state, &output);
        } else if !active.frame_callbacks_deferred {
            active.frame_callbacks_deferred =
                defer_frame_callbacks(&self.handle, crtc, frame_duration(&active.output));
            if !active.frame_callbacks_deferred {
                state.send_frames(&active.output);
            }
        }
        state.finish_frame();

        // A frame that produced no damage queues nothing, so the vblank chain
        // stops. Mid-animation that would strand a window short of its target,
        // and a frame skipped over a stuck fence would never be retried.
        let active = &mut self.outputs[index];
        if (state.animations_active_on(&active.output) || retry)
            && !active.frame_pending
            && !active.repaint_scheduled
        {
            let delay = frame_duration(&active.output).mul_f64(0.6);
            let crtc = active.crtc;
            active.repaint_scheduled = schedule_repaint(&self.handle, crtc, delay);
        }
    }


    fn output_by_crtc_mut(&mut self, crtc: crtc::Handle) -> Option<&mut ActiveOutput> {
        self.outputs.iter_mut().find(|output| output.crtc == crtc)
    }
}

fn frame_flags(fullscreen: bool, direct_scanout: bool) -> FrameFlags {
    if !direct_scanout {
        FrameFlags::empty()
    } else if fullscreen {
        FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT
    } else {
        // Windows stay composited. Promoted to overlay planes, a window flips
        // between plane and composition as its damage and the layers above it
        // change, and each flip flickers.
        FrameFlags::ALLOW_CURSOR_PLANE_SCANOUT
    }
}

#[cfg(test)]
mod tests;
