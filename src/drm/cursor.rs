use super::*;

impl DirectBackend {

    pub(super) fn add_cursor(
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
