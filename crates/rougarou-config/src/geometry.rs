use crate::config::ScratchpadEdge;

const MIN_ROW_HEIGHT: i32 = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn from_size(w: i32, h: i32) -> Self {
        Self { x: 0, y: 0, w, h }
    }
}

pub fn constrain_origin(area: Rect, w: i32, h: i32, x: i32, y: i32) -> (i32, i32) {
    let max_x = area.x + (area.w - w).max(0);
    let max_y = area.y + (area.h - h).max(0);
    (x.clamp(area.x, max_x), y.clamp(area.y, max_y))
}

pub fn scratchpad_rectangle_from_options(
    percent: [f64; 2],
    position: Option<[f64; 2]>,
    edge: ScratchpadEdge,
    center: bool,
    margin: i32,
    area: Rect,
) -> Rect {
    let w = ((f64::from(area.w) * percent[0] / 100.0)
        .round()
        .max(f64::from(MIN_ROW_HEIGHT)) as i32)
        .min(area.w.max(1));
    let h = ((f64::from(area.h) * percent[1] / 100.0)
        .round()
        .max(f64::from(MIN_ROW_HEIGHT)) as i32)
        .min(area.h.max(1));
    let (x, y) = if center {
        (area.x + (area.w - w) / 2, area.y + (area.h - h) / 2)
    } else if let Some([px, py]) = position {
        (
            area.x + (f64::from(area.w) * px / 100.0).round() as i32,
            area.y + (f64::from(area.h) * py / 100.0).round() as i32,
        )
    } else {
        match edge {
            ScratchpadEdge::Top => (area.x + (area.w - w) / 2, area.y + margin),
            ScratchpadEdge::Bottom => (area.x + (area.w - w) / 2, area.y + area.h - h - margin),
            ScratchpadEdge::Left => (area.x + margin, area.y + (area.h - h) / 2),
            ScratchpadEdge::Right => (area.x + area.w - w - margin, area.y + (area.h - h) / 2),
        }
    };
    let (x, y) = constrain_origin(area, w, h, x, y);
    Rect::new(x, y, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centered_scratchpad_ignores_edge_margin_and_position() {
        let area = Rect::new(100, 50, 1000, 800);
        let centered = scratchpad_rectangle_from_options(
            [50.0, 50.0],
            Some([10.0, 10.0]),
            ScratchpadEdge::Top,
            true,
            40,
            area,
        );
        assert_eq!(centered, Rect::new(350, 250, 500, 400));

        let anchored = scratchpad_rectangle_from_options(
            [50.0, 50.0],
            None,
            ScratchpadEdge::Top,
            false,
            40,
            area,
        );
        assert_eq!(anchored, Rect::new(350, 90, 500, 400));
    }
}
