use super::*;


pub(super) struct CaptureScene {
    size: Size<i32, Physical>,
    scale: Scale<f64>,
    elements: Vec<CaptureRenderElement>,
    clear: [f32; 4],
}

/// How many times to retry a render fence before declaring the GPU wedged.
pub(super) const SYNC_WAIT_ATTEMPTS: u32 = 8;

pub(super) fn render_capture_frame<E>(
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
pub(super) fn shm_fits(offset: usize, stride: usize, length: usize, row_bytes: usize, height: usize) -> bool {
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

impl DirectBackend {
    /// Draws the monitors that copy `source` again, or has them do so once they can.
    pub(super) fn source_changed(&mut self, state: &mut Rougarou, source: &Output) {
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
    pub(super) fn render_mirror(&mut self, state: &mut Rougarou, index: usize) -> Result<(), Box<dyn std::error::Error>> {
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

    pub(super) fn capture_output(&mut self, state: &mut Rougarou, output: &Output) {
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

    pub(super) fn render_capture(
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

    pub(super) fn render_capture_into(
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

    pub(super) fn capture_scene(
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
}

/// Where a picture goes on a screen, and how large, to be seen whole.
pub(super) fn fit(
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

