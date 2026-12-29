use super::*;

/// Part of a window that slides with its workspace, painted only where that
/// workspace's screen is. Columns scrolled out of view would otherwise reach
/// into the workspace beside it.
pub struct ClippedElement {
    inner: Box<PawRenderElements>,
    whole: Rectangle<i32, Physical>,
    shown: Rectangle<i32, Physical>,
}

impl ClippedElement {
    /// `None` when nothing of `inner` is inside `area`.
    pub(super) fn new(
        inner: PawRenderElements,
        area: Rectangle<i32, Physical>,
        scale: Scale<f64>,
    ) -> Option<Self> {
        let whole = inner.geometry(scale);
        let shown = whole.intersection(area).filter(|shown| !shown.is_empty())?;
        Some(Self {
            inner: Box::new(inner),
            whole,
            shown,
        })
    }

    /// Rectangles relative to the whole element, as relative to what is shown.
    fn cut(
        &self,
        rectangles: impl IntoIterator<Item = Rectangle<i32, Physical>>,
    ) -> Vec<Rectangle<i32, Physical>> {
        let shown = Rectangle::new(self.shown.loc - self.whole.loc, self.shown.size);
        moved(
            rectangles.into_iter().filter_map(|r| r.intersection(shown)),
            Point::default() - shown.loc,
        )
    }
}

fn moved(
    rectangles: impl IntoIterator<Item = Rectangle<i32, Physical>>,
    by: Point<i32, Physical>,
) -> Vec<Rectangle<i32, Physical>> {
    rectangles
        .into_iter()
        .map(|r| Rectangle::new(r.loc + by, r.size))
        .collect()
}

impl Element for ClippedElement {
    fn id(&self) -> &Id {
        self.inner.id()
    }

    fn current_commit(&self) -> CommitCounter {
        self.inner.current_commit()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.inner.src()
    }

    fn transform(&self) -> Transform {
        self.inner.transform()
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.shown
    }

    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        DamageSet::from_slice(&self.cut(self.inner.damage_since(scale, commit)))
    }

    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        OpaqueRegions::from_slice(&self.cut(self.inner.opaque_regions(scale)))
    }

    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }

    fn kind(&self) -> Kind {
        self.inner.kind()
    }
}

impl RenderElement<GlesRenderer> for ClippedElement {
    /// Draws the whole element at its own size, but only the damage in view.
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        _dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let by = self.shown.loc - self.whole.loc;
        let damage = moved(damage.iter().copied(), by);
        let opaque = moved(opaque_regions.iter().copied(), by);
        self.inner
            .draw(frame, src, self.whole, &damage, &opaque, cache)
    }
}
