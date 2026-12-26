use super::*;

/// The part of the work area a window in the floating layout is snapped to: on
/// each axis the first half, the second, or - `None` - all of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Snap {
    pub(super) x: Option<FloatingEdge>,
    pub(super) y: Option<FloatingEdge>,
}

/// How near a screen edge a dragged window has to be to snap, and how near
/// another window's edge to line up with it.
const SNAP_ZONE: f64 = 24.0;
const SNAP_PULL: i32 = 12;

impl Snap {
    pub(super) const FULL: Self = Self { x: None, y: None };

    pub(super) fn rectangle(
        self,
        area: Rectangle<i32, Logical>,
        config: &Config,
    ) -> Rectangle<i32, Logical> {
        let gap = tiled_gap(
            usize::from(self == Self::FULL),
            config.appearance.gaps,
            config.appearance.smart_gaps,
        );
        let gap = effective_gap(gap, area.size.w, area.size);
        let inner = inset_rectangle(area, gap);
        let axis = |start: i32, length: i32, side| {
            let half = ((length - gap) / 2).max(1);
            match side {
                None => (start, length),
                Some(FloatingEdge::Start) => (start, half),
                Some(FloatingEdge::End) => (start + length - half, half),
            }
        };
        let (x, w) = axis(inner.loc.x, inner.size.w, self.x);
        let (y, h) = axis(inner.loc.y, inner.size.h, self.y);
        Rectangle::new((x, y).into(), (w, h).into())
    }

    /// Where a window dropped with the pointer here snaps: a side takes half
    /// the screen, near a corner a quarter, and the top all of it. A bar on an
    /// edge counts as part of that edge.
    pub(super) fn at(
        output: Rectangle<i32, Logical>,
        area: Rectangle<i32, Logical>,
        pointer: Point<f64, Logical>,
    ) -> Option<Self> {
        let near = |position: f64, outer: (i32, i32), inner: (i32, i32)| {
            let (start, end) = (f64::from(outer.0), f64::from(outer.0 + outer.1));
            if position < (start + SNAP_ZONE).max(f64::from(inner.0)) {
                Some(FloatingEdge::Start)
            } else if position >= (end - SNAP_ZONE).min(f64::from(inner.0 + inner.1)) {
                Some(FloatingEdge::End)
            } else {
                None
            }
        };
        let x = near(
            pointer.x,
            (output.loc.x, output.size.w),
            (area.loc.x, area.size.w),
        );
        if x.is_some() {
            let down = (pointer.y - f64::from(area.loc.y)) / f64::from(area.size.h.max(1));
            let y = match down {
                _ if down < 0.25 => Some(FloatingEdge::Start),
                _ if down > 0.75 => Some(FloatingEdge::End),
                _ => None,
            };
            return Some(Self { x, y });
        }
        let y = near(
            pointer.y,
            (output.loc.y, output.size.h),
            (area.loc.y, area.size.h),
        );
        (y == Some(FloatingEdge::Start)).then_some(Self::FULL)
    }

    /// Where a snapped window, or a free one, goes from the keyboard.
    pub(super) fn step(now: Option<Self>, horizontal: bool, delta: i32) -> Option<Self> {
        use FloatingEdge::{End, Start};
        if horizontal {
            return Some(Self {
                x: Some(if delta < 0 { Start } else { End }),
                y: now.and_then(|snap| snap.y),
            });
        }
        match (now, delta < 0) {
            (None | Some(Self::FULL), true) => Some(Self::FULL),
            (None | Some(Self::FULL), false) => None,
            (Some(Self { x, y: None }), up) => Some(Self {
                x,
                y: Some(if up { Start } else { End }),
            }),
            (Some(Self { y: Some(Start), .. }), true) => Some(Self::FULL),
            (Some(Self { y: Some(End), .. }), false) => None,
            (Some(Self { x, .. }), _) => Some(Self { x, y: None }),
        }
    }
}

/// Pulls a dragged frame onto the nearest line within reach: `gap` away from
/// the edges of `area` and from other windows, or flush with their edges.
pub(super) fn magnetic_location(
    frame: Rectangle<i32, Logical>,
    area: Rectangle<i32, Logical>,
    others: &[Rectangle<i32, Logical>],
    gap: i32,
) -> Point<i32, Logical> {
    let axis = |start: i32,
                length: i32,
                area: (i32, i32),
                others: &mut dyn Iterator<Item = (i32, i32)>| {
        others
            .flat_map(|(other, size)| {
                [
                    other + size + gap,
                    other - gap - length,
                    other,
                    other + size - length,
                ]
            })
            .chain([area.0 + gap, area.0 + area.1 - gap - length])
            .min_by_key(|line| (line - start).abs())
            .filter(|line| (line - start).abs() <= SNAP_PULL)
            .unwrap_or(start)
    };
    let reach = gap + SNAP_PULL;
    // Only windows it would sit next to, not ones across the screen.
    let meets = |a: (i32, i32), b: (i32, i32)| a.0 < b.0 + b.1 + reach && b.0 < a.0 + a.1 + reach;
    let across = |r: &Rectangle<i32, Logical>| (r.loc.x, r.size.w);
    let down = |r: &Rectangle<i32, Logical>| (r.loc.y, r.size.h);
    let mut beside = others
        .iter()
        .filter(|o| meets(down(&frame), down(o)))
        .map(across);
    let mut above = others
        .iter()
        .filter(|o| meets(across(&frame), across(o)))
        .map(down);
    (
        axis(frame.loc.x, frame.size.w, across(&area), &mut beside),
        axis(frame.loc.y, frame.size.h, down(&area), &mut above),
    )
        .into()
}
