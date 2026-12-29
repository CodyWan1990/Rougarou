use super::*;

pub(super) fn window_element(
    appearance: &AppearanceConfig,
    window_program: Option<&GlesTexProgram>,
    generation: usize,
    element: SpaceElements,
    scale: Scale<f64>,
    window_state: Option<WindowRenderState>,
) -> Option<PawRenderElements> {
    let radius = appearance.corner_radius as f64 * scale.x;
    if !matches!(element, SpaceElements::Element(_)) {
        return Some(PawRenderElements::Space(element));
    }
    let Some(WindowRenderState {
        client: window,
        frame,
        opacity,
        ..
    }) = window_state
    else {
        return Some(PawRenderElements::Space(element));
    };
    let window = window.to_f64().to_physical(scale).to_i32_round();
    let program = window_effects(appearance)
        .then(|| window_program.cloned())
        .flatten();
    let Some(program) = program else {
        return cropped_to_window(element, scale, window);
    };
    // Rounded as one with its bar, so the window stays square where they meet.
    let window = frame.to_f64().to_physical(scale).to_i32_round();
    let (elem_size, geo_offset, geo_size) = window_shader_geometry(window, element.geometry(scale));
    Some(PawRenderElements::Window(WindowShaderElement {
        id: element.id().namespaced(window_namespace(generation)),
        inner: element,
        program,
        elem_size,
        geo_offset,
        geo_size,
        corner_radius: radius as f32,
        opacity,
        opaque_inset: (opacity >= 1.0).then_some((window, radius.ceil() as i32)),
    }))
}

/// Cut a window's surface down to its geometry when nothing else will. Without
/// rounded corners or transparency the window shader is skipped, and clients
/// that paint past their geometry - Chromium draws a frame line there - would
/// cover the focus ring. `None` for a surface wholly outside its window.
fn cropped_to_window(
    element: SpaceElements,
    scale: Scale<f64>,
    window: Rectangle<i32, Physical>,
) -> Option<PawRenderElements> {
    if window.contains_rect(element.geometry(scale)) {
        return Some(PawRenderElements::Space(element));
    }
    CropRenderElement::from_element(element, scale, window).map(PawRenderElements::Cropped)
}

/// True when a window needs the shader at all. Kept in one place so the "no
/// effects configured" path stays byte-identical to having no shader support.
pub(super) fn window_effects(appearance: &AppearanceConfig) -> bool {
    appearance.corner_radius > 0 || appearance.window_opacity() < 1.0
}

/// Shader inputs placing `element` inside `window`; both are physical and
/// output-relative. Split out so the coordinate maths is testable without a GPU.
pub(super) fn window_shader_geometry(
    window: Rectangle<i32, Physical>,
    element: Rectangle<i32, Physical>,
) -> ([f32; 2], [f32; 2], [f32; 2]) {
    let offset = element.loc - window.loc;
    (
        [element.size.w as f32, element.size.h as f32],
        [offset.x as f32, offset.y as f32],
        [window.size.w as f32, window.size.h as f32],
    )
}

pub(super) fn compile_window(renderer: &mut GlesRenderer) -> Option<GlesTexProgram> {
    let uniforms = [
        UniformName::new("elem_size", UniformType::_2f),
        UniformName::new("geo_offset", UniformType::_2f),
        UniformName::new("geo_size", UniformType::_2f),
        UniformName::new("corner_radius", UniformType::_1f),
        UniformName::new("opacity", UniformType::_1f),
    ];
    renderer
        .compile_custom_texture_shader(window_shader(), &uniforms)
        .map_err(|error: GlesError| {
            tracing::warn!(?error, "rounded corners and window opacity unavailable")
        })
        .ok()
}

/// A window drawn through the corner/opacity shader. Stores `Copy` uniform values
/// inline so undamaged frames do zero heap allocation.
#[derive(Debug)]
pub struct WindowShaderElement {
    pub(super) id: Id,
    pub(super) inner: SpaceElements,
    pub(super) program: GlesTexProgram,
    pub(super) elem_size: [f32; 2],
    pub(super) geo_offset: [f32; 2],
    pub(super) geo_size: [f32; 2],
    pub(super) corner_radius: f32,
    pub(super) opacity: f32,
    pub(super) opaque_inset: Option<(Rectangle<i32, Physical>, i32)>,
}

impl Element for WindowShaderElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.inner.current_commit()
    }

    fn location(&self, scale: Scale<f64>) -> smithay::utils::Point<i32, Physical> {
        self.inner.location(scale)
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.inner.src()
    }

    fn transform(&self) -> Transform {
        self.inner.transform()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.inner.geometry(scale)
    }

    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        self.inner.damage_since(scale, commit)
    }

    /// Includes the shader's opacity, though the shader is what applies it:
    /// the damage tracker redraws an element whose alpha changed, and without
    /// this a fade would only advance when the client happened to commit.
    fn alpha(&self) -> f32 {
        self.inner.alpha() * self.opacity
    }

    fn kind(&self) -> Kind {
        self.inner.kind()
    }

    /// Rounded corners cut holes in the window, so only the cross formed by the
    /// horizontal and vertical strips inside the corner arcs may still be
    /// treated as opaque. A translucent window reports nothing, which is also
    /// what makes blur show through it.
    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        let Some((window, inset)) = self.opaque_inset else {
            return OpaqueRegions::default();
        };
        let origin = self.geometry(scale).loc;
        // The shader blends the outermost pixel of every edge into what is behind it.
        let window: Rectangle<i32, Physical> = Rectangle::new(
            (window.loc.x + 1, window.loc.y + 1).into(),
            ((window.size.w - 2).max(0), (window.size.h - 2).max(0)).into(),
        );
        let horizontal = Rectangle::new(
            (window.loc.x - origin.x, window.loc.y + inset - origin.y).into(),
            (window.size.w, (window.size.h - inset * 2).max(0)).into(),
        );
        let vertical = Rectangle::new(
            (window.loc.x + inset - origin.x, window.loc.y - origin.y).into(),
            ((window.size.w - inset * 2).max(0), window.size.h).into(),
        );
        let mut out = Vec::new();
        for region in self.inner.opaque_regions(scale) {
            if let Some(hit) = region.intersection(horizontal) {
                out.push(hit);
            }
            if let Some(hit) = region.intersection(vertical) {
                out.push(hit);
            }
        }
        OpaqueRegions::from_slice(&out)
    }
}

impl RenderElement<GlesRenderer> for WindowShaderElement {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        frame.override_default_tex_program(
            self.program.clone(),
            vec![
                Uniform::new("elem_size", self.elem_size),
                Uniform::new("geo_offset", self.geo_offset),
                Uniform::new("geo_size", self.geo_size),
                Uniform::new("corner_radius", self.corner_radius),
                Uniform::new("opacity", self.opacity),
            ],
        );
        let result = self
            .inner
            .draw(frame, src, dst, damage, opaque_regions, cache);
        // Always clear, even on error: the override lives on the frame beyond
        // this call and would otherwise leak onto every later element.
        frame.clear_tex_program_override();
        result
    }
}
