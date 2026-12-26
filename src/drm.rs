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

fn to_smithay_transform(transform: crate::config::Transform) -> Transform {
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

fn logical_output_size(mode: Mode, transform: Transform, scale: f64) -> Size<i32, Logical> {
    transform
        .transform_size(mode.size)
        .to_f64()
        .to_logical(scale)
        .to_i32_ceil()
}

struct CaptureScene {
    size: Size<i32, Physical>,
    scale: Scale<f64>,
    elements: Vec<CaptureRenderElement>,
    clear: [f32; 4],
}

/// How many times to retry a render fence before declaring the GPU wedged.
const SYNC_WAIT_ATTEMPTS: u32 = 8;

fn render_capture_frame<E>(
    renderer: &mut GlesRenderer,
    framebuffer: &mut GlesTarget<'_>,
    size: Size<i32, Physical>,
    scale: Scale<f64>,
    elements: &[E],
    clear: [f32; 4],
) -> Result<(), Box<dyn std::error::Error>>
where
    E: RenderElement<GlesRenderer>,
{
    let mut tracker = OutputDamageTracker::new(size, scale, Transform::Normal);
    tracker
        .render_output(renderer, framebuffer, 0, elements, clear)?
        .sync
        .wait()?;
    Ok(())
}

/// Whether `height` rows of `row_bytes` each, laid out at `offset` with `stride`
/// between them, land inside a mapping of `length` bytes.
///
/// Split out of [`copy_to_shm`] because it is the bounds check standing in front
/// of the one raw pointer write in Rougarou driven by values a client chose, and it
/// cannot be exercised through `copy_to_shm` itself without a live `WlBuffer`.
/// Every step is checked rather than wrapping: `stride * height` is exactly the
/// product a hostile descriptor would pick to overflow.
fn shm_fits(offset: usize, stride: usize, length: usize, row_bytes: usize, height: usize) -> bool {
    if stride < row_bytes {
        return false;
    }
    // The last row starts `stride` from each of its predecessors and is
    // `row_bytes` long; rows before it cannot reach further.
    offset
        .checked_add(stride.saturating_mul(height.saturating_sub(1)))
        .and_then(|last_row| last_row.checked_add(row_bytes))
        .is_some_and(|required| required <= length)
}

pub(crate) fn copy_to_shm(
    buffer: &smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer,
    pixels: &[u8],
    size: Size<i32, Physical>,
) -> Result<(), Box<dyn std::error::Error>> {
    let row_bytes = usize::try_from(size.w)?
        .checked_mul(4)
        .ok_or("screenshot width overflow")?;
    let height = usize::try_from(size.h)?;
    let total_bytes = row_bytes
        .checked_mul(height)
        .ok_or("screenshot byte size overflow")?;
    if pixels.len() < total_bytes {
        return Err("renderer returned a short screenshot".into());
    }
    let copied = with_buffer_contents_mut(buffer, |pointer, length, data| {
        if !matches!(
            data.format,
            wl_shm::Format::Xrgb8888 | wl_shm::Format::Argb8888
        ) {
            return false;
        }
        let Ok(offset) = usize::try_from(data.offset) else {
            return false;
        };
        let Ok(stride) = usize::try_from(data.stride) else {
            return false;
        };
        if data.width != size.w
            || data.height != size.h
            || !shm_fits(offset, stride, length, row_bytes, height)
        {
            return false;
        }
        for row in 0..height {
            // SAFETY: `shm_fits` verified `offset + row * stride + row_bytes <= length`
            // and `pixels.len() >= height * row_bytes`. The pool can be concurrently
            // mapped by the client, so copy bytes directly instead of creating a Rust
            // reference to shared memory.
            unsafe {
                std::ptr::copy_nonoverlapping(
                    pixels.as_ptr().add(row * row_bytes),
                    pointer.add(offset + row * stride),
                    row_bytes,
                );
            }
        }
        true
    })?;
    if !copied {
        return Err("screenshot SHM buffer is invalid or too small".into());
    }
    Ok(())
}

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
    let Some(mut backend) = state.direct.take() else {
        trace!("no DRM backend for this call; nested session, or re-entered from within one");
        return None;
    };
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

    fn apply_monitor_changes(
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
    fn reflow_automatic_outputs(&self, state: &mut Rougarou, monitors: &[MonitorConfig]) {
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

    fn rescan(&mut self, state: &mut Rougarou) -> Result<(), Box<dyn std::error::Error>> {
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
    fn source_for(&self, state: &Rougarou, name: &str) -> Option<String> {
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
    fn misplaced(&self, state: &Rougarou) -> Vec<connector::Handle> {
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
    fn connect_missing(&mut self, state: &mut Rougarou) -> bool {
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

    fn connect(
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
    fn load_colors(&self, crtc: crtc::Handle, ramp: Option<&[u16]>) -> Result<(), String> {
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
    fn update_profile(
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
    fn load_gamma(&self, crtc: crtc::Handle, ramp: &[u16]) -> Result<(), String> {
        let size = ramp.len() / 3;
        let (red, rest) = ramp.split_at(size);
        let (green, blue) = rest.split_at(size);
        self.manager
            .device()
            .set_gamma(crtc, red, green, blue)
            .map_err(|error| error.to_string())
    }

    fn disconnect(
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
                    let feedback = state.take_presentation_feedback(&active.output, &frame.states);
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

    /// Draws the monitors that copy `source` again, or has them do so once they can.
    fn source_changed(&mut self, state: &mut Rougarou, source: &Output) {
        let name = source.name();
        for index in 0..self.outputs.len() {
            if let Some(mirror) = &mut self.outputs[index].mirror
                && mirror.source == name
            {
                mirror.stale = true;
                self.render_output_at(state, index);
            }
        }
    }

    /// Shows a picture of another monitor, as large as it fits.
    fn render_mirror(&mut self, state: &mut Rougarou, index: usize) -> Result<(), Box<dyn std::error::Error>> {
        let Some(mirror) = self.outputs[index].mirror.as_ref().filter(|m| m.stale) else {
            return Ok(());
        };
        if self.screens_off {
            return Ok(());
        }
        let source = self
            .outputs
            .iter()
            .find(|o| o.output.name() == mirror.source)
            .map(|o| o.output.clone())
            .ok_or("the copied monitor is gone")?;
        let scene = self.capture_scene(state, &CaptureTarget::Output(source.downgrade()), true)?;
        let size: Size<i32, smithay::utils::Buffer> = (scene.size.w, scene.size.h).into();
        let kept = self.outputs[index].mirror.as_mut().and_then(|m| m.texture.take());
        let mut texture = match kept.filter(|t| t.size() == size) {
            Some(texture) => texture,
            None => Offscreen::<GlesTexture>::create_buffer(&mut self.renderer, Fourcc::Abgr8888, size)?,
        };
        {
            let mut framebuffer = self.renderer.bind(&mut texture)?;
            render_capture_frame(
                &mut self.renderer,
                &mut framebuffer,
                scene.size,
                scene.scale,
                &scene.elements,
                scene.clear,
            )?;
        }

        let active = &mut self.outputs[index];
        let mode = active.output.current_mode().ok_or("no mode")?;
        let screen = active.output.current_transform().transform_size(mode.size);
        let scale = active.output.current_scale().fractional_scale();
        let (at, fitted) = fit(scene.size, screen);
        let elements = [TextureRenderElement::from_static_texture(
            // New each time, as all of it may have changed.
            Id::new(),
            self.renderer.context_id(),
            at.to_f64(),
            texture.clone(),
            1,
            Transform::Normal,
            None,
            None,
            Some(fitted.to_f64().to_logical(scale).to_i32_round()),
            None,
            Kind::Unspecified,
        )];
        if let Some(mirror) = &mut active.mirror {
            mirror.texture = Some(texture);
            mirror.stale = false;
        }
        let frame = active.kms.render_frame(
            &mut self.renderer,
            &elements,
            [0., 0., 0., 1.],
            FrameFlags::empty(),
        )?;
        if frame.is_empty {
            return Ok(());
        }
        if frame.needs_sync()
            && let PrimaryPlaneElement::Swapchain(element) = &frame.primary_element
            && !(0..SYNC_WAIT_ATTEMPTS).any(|_| element.sync.wait().is_ok())
        {
            return Err("the render fence never signalled".into());
        }
        active
            .kms
            .queue_frame(OutputPresentationFeedback::new(&active.output))?;
        active.frame_pending = true;
        Ok(())
    }

    fn capture_output(&mut self, state: &mut Rougarou, output: &Output) {
        let mut captures = state.screencopy_state.take_for_output(output);
        // A window capture renders from the window's own bounding box, not from
        // the output being composited, so whichever output reaches here first
        // can serve it. Waiting for a fixed index only added latency, and
        // stalled entirely whenever that output had a frame already pending.
        captures.extend(state.screencopy_state.take_window_captures());
        for capture in captures {
            if let Err(error) = self.render_capture(state, capture) {
                warn!(?error, "failed to capture image");
            }
        }
        if !state.screencopy_state.has_sessions() {
            self.capture_texture = None;
        }
    }

    fn output_by_crtc_mut(&mut self, crtc: crtc::Handle) -> Option<&mut ActiveOutput> {
        self.outputs.iter_mut().find(|output| output.crtc == crtc)
    }

    fn render_capture(
        &mut self,
        state: &mut Rougarou,
        capture: crate::screencopy::PendingCapture,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let result = self.render_capture_into(state, &capture);
        capture.complete(
            result.as_ref().ok().copied(),
            Duration::from(state.clock.now()),
        );
        result.map(|_| ())
    }

    fn render_capture_into(
        &mut self,
        state: &mut Rougarou,
        capture: &crate::screencopy::PendingCapture,
    ) -> Result<Size<i32, Physical>, Box<dyn std::error::Error>> {
        let scene = self.capture_scene(state, &capture.target, capture.draw_cursor)?;
        let size = scene.size;
        let buffer = capture.frame.buffer();
        match buffer_type(&buffer) {
            Some(BufferType::Dma) => {
                let mut dmabuf = get_dmabuf(&buffer)?.clone();
                let mut framebuffer = self.renderer.bind(&mut dmabuf)?;
                render_capture_frame(
                    &mut self.renderer,
                    &mut framebuffer,
                    scene.size,
                    scene.scale,
                    &scene.elements,
                    scene.clear,
                )?;
            }
            Some(BufferType::Shm) => {
                let data = with_buffer_contents(&buffer, |_, _, data| data)?;
                let format = match data.format {
                    wl_shm::Format::Xrgb8888 => Fourcc::Xrgb8888,
                    wl_shm::Format::Argb8888 => Fourcc::Argb8888,
                    _ => return Err("unsupported screenshot SHM format".into()),
                };
                let buf_size: Size<i32, smithay::utils::Buffer> =
                    (scene.size.w, scene.size.h).into();
                let needs_alloc = !matches!(
                    &self.capture_texture,
                    Some((fmt, sz, _)) if *fmt == format && *sz == buf_size
                );
                if needs_alloc {
                    let texture = Offscreen::<GlesTexture>::create_buffer(
                        &mut self.renderer,
                        format,
                        buf_size,
                    )?;
                    self.capture_texture = Some((format, buf_size, texture));
                }
                let (_, _, texture) = self
                    .capture_texture
                    .as_mut()
                    .ok_or("capture texture unavailable")?;
                let mut framebuffer = self.renderer.bind(texture)?;
                render_capture_frame(
                    &mut self.renderer,
                    &mut framebuffer,
                    scene.size,
                    scene.scale,
                    &scene.elements,
                    scene.clear,
                )?;
                let mapping = self.renderer.copy_framebuffer(
                    &framebuffer,
                    Rectangle::from_size((scene.size.w, scene.size.h).into()),
                    format,
                )?;
                let pixels = self.renderer.map_texture(&mapping)?;
                copy_to_shm(&buffer, pixels, scene.size)?;
            }
            _ => return Err("unsupported screenshot buffer".into()),
        }
        Ok(size)
    }

    fn capture_scene(
        &mut self,
        state: &mut Rougarou,
        target: &CaptureTarget,
        mut draw_cursor: bool,
    ) -> Result<CaptureScene, Box<dyn std::error::Error>> {
        let (target_output, scale, crop, mut elements, clear) = match target {
            CaptureTarget::Output(target) => {
                let output = target.upgrade().ok_or("capture output disappeared")?;
                let geometry = state
                    .output_geometry(&output)
                    .ok_or("capture output disappeared")?;
                let scale = Scale::from(output.current_scale().fractional_scale());
                let crop = Rectangle::from_size(geometry.size)
                    .to_f64()
                    .to_physical(scale)
                    .to_i32_round();
                let elements = self
                    .effects
                    .output_elements(&mut self.renderer, state, &output)?;
                let clear = clear_color(state, &output);
                (output, scale, crop, elements, clear)
            }
            CaptureTarget::Window(_) if state.session_locked() => {
                // Output capture shows the lock screen; a window has no
                // locked view, so it is not captured at all.
                return Err("windows cannot be captured while the session is locked".into());
            }
            CaptureTarget::Window(target) => {
                let window = target.upgrade().ok_or("capture window disappeared")?;
                let output = state
                    .capture_output_for_window(&window)
                    .ok_or("capture window is not on an output")?;
                let output_geometry = state
                    .output_geometry(&output)
                    .ok_or("capture output disappeared")?;
                // A hidden window is nowhere on the output. Where it would be
                // cancels out of the picture, so any place does.
                let mapped = state.capture_window_location(&window);
                draw_cursor &= mapped.is_some();
                let window_location = mapped.unwrap_or(output_geometry.loc);
                let scale = Scale::from(output.current_scale().fractional_scale());
                let bbox = window.bbox_with_popups();
                let crop =
                    Rectangle::new(window_location + bbox.loc - output_geometry.loc, bbox.size)
                        .to_f64()
                        .to_physical(scale)
                        .to_i32_round();
                let location = (window_location - output_geometry.loc)
                    .to_f64()
                    .to_physical(scale)
                    .to_i32_round();
                let elements =
                    crate::render::surface_elements(&window, &mut self.renderer, location, scale)
                        .into_iter()
                        .map(PawRenderElements::Cursor)
                        .collect();
                (output, scale, crop, elements, [0.0, 0.0, 0.0, 0.0])
            }
        };
        if draw_cursor {
            Self::add_cursor(
                &mut self.renderer,
                &self.cursors.current,
                &self.cursors.fallback,
                state,
                &target_output,
                &mut elements,
            );
        }
        let elements = elements
            .into_iter()
            .filter_map(|element| CropRenderElement::from_element(element, scale, crop))
            .map(|element| {
                RelocateRenderElement::from_element(
                    element,
                    (-crop.loc.x, -crop.loc.y),
                    Relocate::Relative,
                )
            })
            .collect();
        Ok(CaptureScene {
            size: crop.size,
            scale,
            elements,
            clear,
        })
    }

    fn add_cursor(
        renderer: &mut GlesRenderer,
        cursor: &Option<crate::cursor::Cursor>,
        fallback: &SolidColorBuffer,
        state: &mut Rougarou,
        output: &Output,
        elements: &mut Vec<PawRenderElements>,
    ) {
        let Some(geometry) = state.output_geometry(output) else {
            return;
        };
        let location = state.pointer().current_location();
        if !geometry.to_f64().contains(location) || state.cursor_status == CursorImageStatus::Hidden
        {
            return;
        }
        let scale = Scale::from(output.current_scale().fractional_scale());
        let local = location - geometry.loc.to_f64();

        if let CursorImageStatus::Surface(surface) = &state.cursor_status
            && surface.alive()
        {
            let hotspot = compositor::with_states(surface, |states| {
                states
                    .data_map
                    .get::<CursorImageSurfaceData>()
                    .and_then(|attributes| attributes.lock().ok().map(|value| value.hotspot))
                    .unwrap_or_default()
            });
            let position = (local - hotspot.to_f64()).to_physical(scale).to_i32_round();
            let cursor = crate::render::surface_elements(
                &SurfaceTree::from_surface(surface),
                renderer,
                position,
                scale,
            );
            elements.splice(0..0, cursor.into_iter().map(PawRenderElements::Cursor));
            return;
        }

        if let Some(cursor) = cursor {
            let position = (local - cursor.hotspot.to_f64()).to_physical(scale);
            if let Ok(element) = MemoryRenderBufferRenderElement::from_buffer(
                renderer,
                position,
                &cursor.buffer,
                None,
                None,
                None,
                Kind::Cursor,
            ) {
                elements.insert(0, PawRenderElements::Memory(element));
                return;
            }
        }

        let position: Point<i32, smithay::utils::Physical> =
            local.to_physical(scale).to_i32_round();
        elements.insert(
            0,
            PawRenderElements::Solid(SolidColorRenderElement::from_buffer(
                fallback,
                position,
                scale,
                1.0,
                Kind::Cursor,
            )),
        );
    }
}

/// Where a picture goes on a screen, and how large, to be seen whole.
fn fit(
    picture: Size<i32, Physical>,
    screen: Size<i32, Physical>,
) -> (Point<i32, Physical>, Size<i32, Physical>) {
    let factor = (f64::from(screen.w) / f64::from(picture.w.max(1)))
        .min(f64::from(screen.h) / f64::from(picture.h.max(1)));
    let size: Size<i32, Physical> = picture.to_f64().upscale(factor).to_i32_round();
    (
        ((screen.w - size.w) / 2, (screen.h - size.h) / 2).into(),
        size,
    )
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

/// Where a newly connected output of `size` goes, given everything already on
/// screen.
///
/// Defers to [`automatic_positions`] rather than carrying a second rule: this
/// used to place at the rightmost edge while a config reload gap-packed, so the
/// same monitor landed in two different spots depending on which path ran.
fn automatic_position(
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

fn automatic_positions(outputs: &[OutputPlacement]) -> Vec<Point<i32, Logical>> {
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

fn connector_name(connector: &connector::Info) -> String {
    format!(
        "{}-{}",
        connector.interface().as_str(),
        connector.interface_id()
    )
}

/// The connector's preferred mode, falling back to its first advertised one.
fn preferred_mode(connector: &connector::Info) -> Option<DrmMode> {
    connector
        .modes()
        .iter()
        .find(|mode| mode.mode_type().contains(ModeTypeFlags::PREFERRED))
        .or_else(|| connector.modes().first())
        .copied()
}

fn select_mode(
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

fn requested_mode(
    connector: &connector::Info,
    config: Option<&MonitorConfig>,
) -> Result<DrmMode, io::Error> {
    let preferred = preferred_mode(connector)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "connector has no modes"))?;
    requested_mode_with_preferred(connector, preferred, config)
}

fn requested_mode_with_preferred(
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

fn best_mode_iter(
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
fn best_mode(
    modes: &[((u16, u16), i32)],
    target_size: (u16, u16),
    target_refresh: i32,
) -> Option<usize> {
    best_mode_iter(modes.iter().copied(), target_size, target_refresh)
}

fn refresh_matches(actual: i32, requested: i32) -> bool {
    (actual - requested).abs() <= 500
}

#[cfg(test)]
mod tests {
    // Guards the only raw pointer write in Rougarou driven by client-chosen values.
    #[test]
    fn shm_bounds_reject_a_buffer_that_does_not_fit() {
        // 4 rows of 100 bytes, tightly packed, exactly filling the mapping.
        assert!(shm_fits(0, 100, 400, 100, 4));
        // Padded rows: the last one ends at 3 * 128 + 100.
        assert!(shm_fits(0, 128, 484, 100, 4));
        assert!(!shm_fits(0, 128, 483, 100, 4));

        // A stride narrower than a row would have each row overwrite the last.
        assert!(!shm_fits(0, 99, 4096, 100, 4));

        // The offset counts against the mapping.
        assert!(shm_fits(96, 100, 496, 100, 4));
        assert!(!shm_fits(96, 100, 400, 100, 4));

        // Values picked to wrap: unchecked, `stride * height` is 0 and the
        // whole copy would look like it fits in nothing at all.
        assert!(!shm_fits(0, usize::MAX / 2, usize::MAX, 100, 4));
        assert!(!shm_fits(usize::MAX, 100, usize::MAX, 100, 4));
    }

    use super::*;

    #[test]
    fn a_copied_monitor_is_seen_whole() {
        let place = |a: (i32, i32), b: (i32, i32)| {
            let (at, size) = fit(a.into(), b.into());
            (at.x, at.y, size.w, size.h)
        };
        assert_eq!(place((3440, 1440), (1920, 1080)), (0, 138, 1920, 804));
        assert_eq!(place((1280, 720), (2560, 1440)), (0, 0, 2560, 1440));
        assert_eq!(place((1080, 1920), (1920, 1080)), (656, 0, 608, 1080));
    }

    #[test]
    fn selects_closest_monitor_mode() {
        let modes = [
            ((2560, 1440), 120_000),
            ((2560, 1440), 199_999),
            ((1920, 1080), 240_000),
        ];
        assert_eq!(best_mode(&modes, (2560, 1440), 200_000), Some(1));
        assert_eq!(best_mode(&modes, (3840, 2160), 120_000), None);
        assert!(refresh_matches(199_999, 200_000));
        assert!(refresh_matches(199_500, 200_000));
        assert!(!refresh_matches(199_000, 200_000));
    }

    #[test]
    fn a_new_output_lands_in_the_same_gap_a_reload_would_pack_it_into() {
        // Hot-plug and config-reload used to run different algorithms: this
        // placed at the rightmost edge, `automatic_positions` gap-packed. A
        // 1920-wide hole at x=0 has to swallow a 1920-wide monitor either way.
        let existing = [Rectangle::new(
            (1920, 0).into(),
            Size::<i32, Logical>::from((2560, 1440)),
        )];
        assert_eq!(
            automatic_position(existing.into_iter(), (1920, 1080).into()),
            Point::<i32, Logical>::from((0, 0))
        );
        assert_eq!(
            automatic_position(existing.into_iter(), (3840, 2160).into()),
            Point::<i32, Logical>::from((4480, 0))
        );
        assert_eq!(
            automatic_position(std::iter::empty(), (1920, 1080).into()),
            Point::<i32, Logical>::from((0, 0))
        );
    }

    #[test]
    fn packs_automatic_outputs_around_fixed_positions() {
        let outputs = [
            ((1920, 1080).into(), None),
            ((2560, 1440).into(), Some((2560, 0).into())),
            ((1920, 1080).into(), None),
        ];

        assert_eq!(
            automatic_positions(&outputs),
            [(0, 0).into(), (2560, 0).into(), (5120, 0).into()]
        );
    }

    #[test]
    fn an_overlapping_configured_position_is_placed_automatically() {
        // DP-1 moved to the left while DP-2 still claims x = 0.
        let outputs = [
            ((2560, 1440).into(), Some((0, 0).into())),
            ((2560, 1440).into(), Some((0, 0).into())),
        ];
        assert_eq!(
            automatic_positions(&outputs),
            [(0, 0).into(), (2560, 0).into()]
        );
    }
}
