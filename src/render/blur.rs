use super::*;

#[derive(Debug, Clone)]
pub(super) struct BlurPrograms {
    pub(super) downsample: GlesTexProgram,
    pub(super) upsample: GlesTexProgram,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn blur_elements(
    appearance: &AppearanceConfig,
    blur_programs: Option<&BlurPrograms>,
    blur_commit: CommitCounter,
    state: &Rougarou,
    element: &SpaceRenderElements<GlesRenderer, WaylandSurfaceRenderElement<GlesRenderer>>,
    scale: Scale<f64>,
    output_bounds: Rectangle<i32, Physical>,
    window_state: Option<WindowRenderState>,
) -> Vec<BlurElement> {
    let is_window = matches!(element, SpaceRenderElements::Element(_));
    let (enabled, logical_radius) = if is_window {
        (
            appearance.window_blur_enabled(),
            appearance.effective_window_blur_radius(),
        )
    } else {
        (
            appearance.shell_blur_enabled(),
            appearance.effective_shell_blur_radius(),
        )
    };
    if !enabled {
        return Vec::new();
    }
    let Some(programs) = blur_programs else {
        return Vec::new();
    };
    let geometry = element.geometry(scale);
    let rectangles: Vec<Rectangle<i32, Physical>> =
        if let Some(region) = requested_blur_region(state, element.id()) {
            region_rectangles(
                &region,
                geometry.size.to_f64().to_logical(scale).to_i32_round(),
            )
            .into_iter()
            .map(|rectangle| {
                Rectangle::new(
                    geometry.loc + rectangle.loc.to_physical_precise_round(scale),
                    rectangle.size.to_physical_precise_round(scale),
                )
            })
            .collect()
        } else if is_window {
            let Some(WindowRenderState {
                client: window_geometry,
                ..
            }) = window_state
            else {
                return Vec::new();
            };
            let window_geometry = window_geometry.to_f64().to_physical(scale).to_i32_round();
            Rectangle::subtract_rects_many_in_place(
                vec![Rectangle::from_size(geometry.size)],
                element.opaque_regions(scale),
            )
            .into_iter()
            .map(|mut rectangle| {
                rectangle.loc += geometry.loc;
                rectangle
            })
            .filter_map(|rectangle| rectangle.intersection(window_geometry))
            .collect()
        } else {
            return Vec::new();
        };

    let radius = (logical_radius as f64 * scale.x).ceil() as i32;
    rectangles
        .into_iter()
        .enumerate()
        .filter_map(|(index, area)| {
            let area = area.intersection(output_bounds)?;
            Some(BlurElement {
                id: element.id().namespaced(index),
                commit: blur_commit,
                capture: padded_rectangle(area, radius, output_bounds)?,
                area,
                radius: radius as u32,
                programs: programs.clone(),
            })
        })
        .collect()
}

pub(super) fn compile_blur(renderer: &mut GlesRenderer) -> Option<BlurPrograms> {
    let uniforms = [
        UniformName::new("texel_size", UniformType::_2f),
        UniformName::new("offset", UniformType::_1f),
        UniformName::new("uv_max", UniformType::_2f),
    ];
    let result = (|| {
        Ok(BlurPrograms {
            downsample: renderer.compile_custom_texture_shader(downsample_shader(), &uniforms)?,
            upsample: renderer.compile_custom_texture_shader(upsample_shader(), &uniforms)?,
        })
    })();
    result
        .map_err(|error: GlesError| tracing::warn!(?error, "background blur unavailable"))
        .ok()
}

fn requested_blur_region(state: &Rougarou, id: &Id) -> Option<RegionAttributes> {
    if state.blur_surfaces.is_empty() {
        return None;
    }
    state.blur_surfaces.iter().find_map(|surface| {
        (Id::from_wayland_resource(surface) == *id).then(|| {
            with_states(surface, |states| {
                states
                    .cached_state
                    .get::<BackgroundEffectSurfaceCachedState>()
                    .current()
                    .blur_region
                    .clone()
            })
        })?
    })
}

pub(super) fn region_rectangles(
    region: &RegionAttributes,
    surface_size: smithay::utils::Size<i32, Logical>,
) -> Vec<Rectangle<i32, Logical>> {
    let bounds = Rectangle::from_size(surface_size);
    let mut rectangles = Vec::new();
    for (kind, rectangle) in &region.rects {
        let Some(rectangle) = rectangle.intersection(bounds) else {
            continue;
        };
        match kind {
            RectangleKind::Add => {
                let additions = Rectangle::subtract_rects_many_in_place(
                    vec![rectangle],
                    rectangles.iter().copied(),
                );
                rectangles.extend(additions);
            }
            RectangleKind::Subtract => {
                rectangles = Rectangle::subtract_rects_many_in_place(rectangles, [rectangle]);
            }
        }
    }
    rectangles
}

pub(super) fn padded_rectangle(
    area: Rectangle<i32, Physical>,
    padding: i32,
    bounds: Rectangle<i32, Physical>,
) -> Option<Rectangle<i32, Physical>> {
    Rectangle::new(
        (area.loc.x - padding, area.loc.y - padding).into(),
        (area.size.w + padding * 2, area.size.h + padding * 2).into(),
    )
    .intersection(bounds)
}

pub(super) fn blur_parameters(radius: u32) -> (usize, f32) {
    if radius == 0 {
        return (0, 0.0);
    }
    let levels = radius.div_ceil(16).clamp(1, 4) as usize;
    let offset = 0.5 + 1.5 * radius.saturating_sub(1).min(63) as f32 / 63.0;
    (levels, offset)
}

pub(super) fn pyramid_sizes(size: Size<i32, Buffer>, levels: usize) -> Vec<Size<i32, Buffer>> {
    let mut sizes = Vec::with_capacity(levels + 1);
    sizes.push(size);
    for _ in 0..levels {
        let previous = *sizes.last().unwrap();
        sizes.push(((previous.w / 2).max(1), (previous.h / 2).max(1)).into());
    }
    sizes
}

#[derive(Debug, Clone)]
pub struct BlurElement {
    id: Id,
    commit: CommitCounter,
    capture: Rectangle<i32, Physical>,
    area: Rectangle<i32, Physical>,
    radius: u32,
    programs: BlurPrograms,
}

#[derive(Default)]
struct BlurCache {
    textures: RefCell<Vec<GlesTexture>>,
    failed: Cell<bool>,
}

impl Element for BlurElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size((self.capture.size.w as f64, self.capture.size.h as f64).into())
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.capture
    }

    fn damage_since(
        &self,
        _scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        if commit == Some(self.commit) {
            DamageSet::default()
        } else {
            DamageSet::from_slice(&[Rectangle::from_size(self.capture.size)])
        }
    }

    fn is_framebuffer_effect(&self) -> bool {
        true
    }
}

impl RenderElement<GlesRenderer> for BlurElement {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let Some(cache) = cache.and_then(|cache| cache.get::<BlurCache>()) else {
            return Ok(());
        };
        let textures = cache.textures.borrow();
        let Some(texture) = textures.first() else {
            return Ok(());
        };
        let local_area = Rectangle::new(self.area.loc - self.capture.loc, self.area.size);
        let clipped_damage: Vec<_> = damage
            .iter()
            .filter_map(|rectangle| rectangle.intersection(local_area))
            .map(|mut rectangle| {
                rectangle.loc -= local_area.loc;
                rectangle
            })
            .collect();
        if clipped_damage.is_empty() {
            return Ok(());
        }
        frame.render_texture_from_to(
            texture,
            Rectangle::new(
                (local_area.loc.x as f64, local_area.loc.y as f64).into(),
                (local_area.size.w as f64, local_area.size.h as f64).into(),
            ),
            Rectangle::new(dst.loc + local_area.loc, local_area.size),
            &clipped_damage,
            &[],
            Transform::Normal,
            1.0,
            None,
            &[],
        )
    }

    fn capture_framebuffer(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        cache: &UserDataMap,
    ) -> Result<(), GlesError> {
        let cache = cache.get_or_insert(BlurCache::default);
        if cache.failed.get() {
            return Ok(());
        }
        if let Err(error) = self.capture_and_blur(frame, dst, cache) {
            tracing::warn!(?error, "background blur disabled for a window");
            cache.textures.borrow_mut().clear();
            cache.failed.set(true);
        }
        Ok(())
    }
}

fn blur_bucket_size(size: Size<i32, Buffer>) -> Size<i32, Buffer> {
    const BUCKET: i32 = 64;
    let round = |n: i32| ((n.max(1) + BUCKET - 1) & !(BUCKET - 1)).max(BUCKET);
    (round(size.w), round(size.h)).into()
}

impl BlurElement {
    /// Blurs only inside `area`; `None` when nothing is left.
    pub(super) fn clipped(mut self, area: Rectangle<i32, Physical>) -> Option<Self> {
        self.area = self.area.intersection(area).filter(|left| !left.is_empty())?;
        Some(self)
    }

    fn capture_and_blur(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        dst: Rectangle<i32, Physical>,
        cache: &BlurCache,
    ) -> Result<(), GlesError> {
        let (levels, offset) = blur_parameters(self.radius);
        let buffer_size: Size<i32, Buffer> = (dst.size.w, dst.size.h).into();
        let active_sizes = pyramid_sizes(buffer_size, levels);
        let mut textures = cache.textures.borrow_mut();

        // Allocate FBOs in 64px buckets and only shrink once oversized by >2x so
        // interactive window resizes do not churn GPU textures every pixel.
        let needs_realloc = textures.len() != active_sizes.len()
            || textures
                .iter()
                .zip(&active_sizes)
                .any(|(texture, need)| texture.size().w < need.w || texture.size().h < need.h)
            || textures.first().is_some_and(|base| {
                base.size().w > active_sizes[0].w.saturating_mul(2).max(128)
                    || base.size().h > active_sizes[0].h.saturating_mul(2).max(128)
            });
        if needs_realloc {
            let alloc_sizes = pyramid_sizes(blur_bucket_size(buffer_size), levels);
            let mut renderer = frame.renderer();
            let mut replacements = Vec::with_capacity(alloc_sizes.len());
            for size in &alloc_sizes {
                replacements.push(renderer.as_mut().create_buffer(Fourcc::Abgr8888, *size)?);
            }
            *textures = replacements;
        }

        let mut target = {
            let mut renderer = frame.renderer();
            renderer.as_mut().bind(&mut textures[0])?
        };
        let _sync = frame.blit_to(
            &mut target,
            dst,
            Rectangle::from_size(dst.size),
            TextureFilter::Linear,
        )?;
        drop(target);

        let mut guard = frame.renderer();
        let renderer = guard.as_mut();
        for level in 1..textures.len() {
            let (larger, smaller) = textures.split_at_mut(level);
            render_blur_pass(
                renderer,
                &larger[level - 1],
                active_sizes[level - 1],
                &mut smaller[0],
                active_sizes[level],
                &self.programs.downsample,
                offset,
            )?;
        }
        for level in (1..textures.len()).rev() {
            let (larger, smaller) = textures.split_at_mut(level);
            render_blur_pass(
                renderer,
                &smaller[0],
                active_sizes[level],
                &mut larger[level - 1],
                active_sizes[level - 1],
                &self.programs.upsample,
                offset,
            )?;
        }
        Ok(())
    }
}

fn render_blur_pass(
    renderer: &mut GlesRenderer,
    source: &GlesTexture,
    active_source: Size<i32, Buffer>,
    destination: &mut GlesTexture,
    active_destination: Size<i32, Buffer>,
    program: &GlesTexProgram,
    offset: f32,
) -> Result<(), GlesError> {
    let source_size = source.size();
    let output_size: Size<i32, Physical> = (active_destination.w, active_destination.h).into();
    let area = Rectangle::from_size(output_size);
    let mut target = renderer.bind(destination)?;
    let mut frame = renderer.render(&mut target, output_size, Transform::Normal)?;
    let uv_max = (
        (active_source.w as f32 - 0.5).max(0.0) / source_size.w as f32,
        (active_source.h as f32 - 0.5).max(0.0) / source_size.h as f32,
    );
    frame.render_texture_from_to(
        source,
        Rectangle::from_size(active_source.to_f64()),
        area,
        &[area],
        &[],
        Transform::Normal,
        1.0,
        Some(program),
        &[
            Uniform::new(
                "texel_size",
                (1.0 / source_size.w as f32, 1.0 / source_size.h as f32),
            ),
            Uniform::new("offset", offset),
            Uniform::new("uv_max", uv_max),
        ],
    )?;
    let _sync = frame.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_buckets_round_up_to_64px_and_cover_pyramid() {
        for (w, h) in [(1, 1), (64, 64), (65, 127), (1920, 1080), (3840, 2160)] {
            let need: Size<i32, Buffer> = (w, h).into();
            let bucket = blur_bucket_size(need);
            assert_eq!(bucket.w % 64, 0);
            assert_eq!(bucket.h % 64, 0);
            assert!(bucket.w >= w && bucket.h >= h);
            let active = pyramid_sizes(need, 4);
            let alloc = pyramid_sizes(bucket, 4);
            for (a, b) in active.iter().zip(&alloc) {
                assert!(b.w >= a.w && b.h >= a.h, "{b:?} < {a:?}");
            }
        }
    }
}
