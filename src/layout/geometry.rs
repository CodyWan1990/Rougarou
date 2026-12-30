use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn viewport_offset(
    current: i32,
    focused: Option<usize>,
    widths: &[i32],
    output_width: i32,
    gap: i32,
    center: bool,
    reveal: bool,
) -> i32 {
    let visible_width = output_width - gap * 2;
    let max_offset = widths
        .iter()
        .copied()
        .sum::<i32>()
        .saturating_sub(gap)
        .saturating_sub(visible_width)
        .max(0);
    let mut offset = current.clamp(0, max_offset);
    let Some(focused) = focused.filter(|index| *index < widths.len()) else {
        return offset;
    };
    let start = widths[..focused].iter().copied().sum::<i32>();
    let window_width = widths[focused] - gap;
    if center {
        return start - (visible_width - window_width) / 2;
    }
    if reveal {
        if start < offset {
            offset = start;
        } else if start + window_width > offset + visible_width {
            offset = start + window_width - visible_width;
        }
    }
    offset.clamp(0, max_offset)
}

/// The width of every column of a scrolling workspace, and the gap that fits
/// between them. Shared by the real layout and the overview preview so the two
/// cannot drift apart. With `lone_full_width`, a workspace holding a single
/// window gives it the whole width.
pub(super) fn column_widths<T>(
    columns: &[Column<T>],
    area: Size<i32, Logical>,
    default_width: f64,
    requested_gap: i32,
    lone_full_width: bool,
) -> (i32, Vec<i32>) {
    let lone = lone_full_width && is_lone_window(columns);
    let fractions = columns
        .iter()
        .map(|column| {
            if lone {
                1.0
            } else {
                column.width.unwrap_or(default_width)
            }
        })
        .collect::<Vec<_>>();
    let requested_width = fractions
        .iter()
        .map(|fraction| (f64::from(area.w) * fraction).round() as i32)
        .min()
        .unwrap_or(area.w);
    let gap = effective_gap(requested_gap, requested_width, area);
    let widths = fractions
        .iter()
        .map(|fraction| column_width(area.w, *fraction, gap))
        .collect();
    (gap, widths)
}

/// Where a workspace's preview should be scrolled to so that `column` lands on
/// its card.
///
/// The card is screen-sized, so this is the same question the real viewport
/// answers when you focus a column - and it is answered with the same
/// `viewport_offset`, so panning in the overview and focusing on the desktop can
/// never disagree. A strip that already fits clamps to `0`, which is what keeps
/// the preview equal to reality in the common case.
#[allow(clippy::too_many_arguments)]
pub(super) fn overview_pan_target<T>(
    columns: &[Column<T>],
    area: Size<i32, Logical>,
    column: Option<usize>,
    current: i32,
    default_width: f64,
    requested_gap: i32,
    lone_full_width: bool,
    center: bool,
) -> i32 {
    // No column means a floating window is selected. Those do not scroll with
    // the strip on the real desktop either, and they always sit inside the work
    // area, so leaving the pan alone keeps them in view.
    let Some(column) = column else {
        return current;
    };
    let (gap, widths) = column_widths(columns, area, default_width, requested_gap, lone_full_width);
    viewport_offset(current, Some(column), &widths, area.w, gap, center, true)
}

/// Where the tiled windows of a scrolling workspace sit, for a viewport scrolled
/// to `offset`.
pub(super) fn place_columns<T: Clone>(
    columns: &[Column<T>],
    area: Rectangle<i32, Logical>,
    widths: &[i32],
    gap: i32,
    offset: i32,
) -> Vec<(T, Rectangle<i32, Logical>)> {
    let mut column_x = area.loc.x + gap - offset;
    let mut placements = Vec::new();
    for (column, width) in columns.iter().zip(widths) {
        let rows = stacked_rows(
            area.loc.y,
            area.size.h,
            &column.row_weights,
            gap,
            MIN_ROW_HEIGHT,
        );
        placements.extend(column.windows.iter().zip(rows).map(|(window, row)| {
            (
                window.clone(),
                Rectangle::new(
                    (column_x, row.loc.y).into(),
                    (width - gap, row.size.h).into(),
                ),
            )
        }));
        column_x += width;
    }
    placements
}

/// Where a floating window sits inside `area`: where it is snapped, at its
/// manual override if it has one, else where it already was, else centred. It
/// keeps its own size; its `bar` comes out of the room above it.
pub(super) fn floating_rectangle(
    window: &Window,
    area: Rectangle<i32, Logical>,
    bar: i32,
    override_: Option<&ManualFloating>,
    current: Option<Point<i32, Logical>>,
    config: &Config,
) -> Rectangle<i32, Logical> {
    if let Some(snap) = override_.and_then(|override_| override_.snap) {
        return bar_client_rectangle(snap.rectangle(area, config), bar);
    }
    let area = bar_client_rectangle(area, bar);
    let size = override_
        .and_then(|override_| override_.size)
        .unwrap_or_else(|| floating_size(window));
    let location = override_
        .and_then(|override_| override_.location)
        .or(current)
        .map_or_else(
            || centered_rectangle(area, size).loc,
            |location| reachable_location(area, size, location),
        );
    Rectangle::new(location, size)
}

/// The gap a workspace's tiled windows keep: `appearance.gaps`, or none
/// around a lone tiled window under `appearance.smart_gaps`.
pub(super) fn workspace_gap(workspace: &Workspace, config: &Config) -> i32 {
    tiled_gap(
        workspace.tiled_count(),
        config.appearance.gaps,
        config.appearance.smart_gaps,
    )
}

/// Whether a scrolling workspace's only window should span the whole width.
pub(super) fn lone_full_width(config: &Config) -> bool {
    config.appearance.smart_gaps || config.layout.scrolling.lone_window_full_width
}

pub(super) fn is_lone_window<T>(columns: &[Column<T>]) -> bool {
    matches!(columns, [column] if column.windows.len() == 1)
}

pub(super) fn tiled_gap(tiled: usize, gaps: i32, smart_gaps: bool) -> i32 {
    if smart_gaps && tiled == 1 { 0 } else { gaps }
}

pub(super) fn effective_gap(
    requested: i32,
    column_width: i32,
    output_size: smithay::utils::Size<i32, Logical>,
) -> i32 {
    requested
        .min((column_width - 1).max(0))
        .min(((output_size.w - 1) / 2).max(0))
        .min(((output_size.h - 1) / 2).max(0))
}

/// Where each tiled window of a non-scrolling workspace goes, in order.
pub(super) fn layout_rectangles(
    workspace: &Workspace,
    area: Rectangle<i32, Logical>,
    count: usize,
    requested_gap: i32,
    config: &LayoutConfig,
) -> Vec<Rectangle<i32, Logical>> {
    layout_rectangles_with_cuts(workspace, area, count, requested_gap, config, None)
}

pub(super) fn layout_rectangles_with_cuts(
    workspace: &Workspace,
    area: Rectangle<i32, Logical>,
    count: usize,
    requested_gap: i32,
    config: &LayoutConfig,
    dwindle_vertical: Option<&mut Vec<bool>>,
) -> Vec<Rectangle<i32, Logical>> {
    if count == 0 {
        if let Some(out) = dwindle_vertical {
            out.clear();
        }
        return Vec::new();
    }
    let gap = effective_gap(requested_gap, area.size.w, area.size);
    let inner = inset_rectangle(area, gap);
    match workspace.layout {
        LayoutMode::Scrolling | LayoutMode::Floating => Vec::new(),
        LayoutMode::Monocle if config.monocle.gaps => vec![inner; count],
        LayoutMode::Monocle => vec![area; count],
        LayoutMode::MasterStack => {
            let master_count = workspace.effective_master_count(count, &config.master_stack);
            let weights = &workspace.master_weights;
            let frame = MasterFrame::new(inner, config.master_stack.position);
            let inner = frame.area();
            let rectangles = if master_count == count {
                weighted_rows(inner, count, gap, &weights[..count.min(weights.len())])
            } else {
                let ratio = workspace.master_ratio(&config.master_stack);
                let (master, stack) = split_rectangle(inner, true, ratio, gap);
                let mut rectangles = weighted_rows(
                    master,
                    master_count,
                    gap,
                    &weights[..master_count.min(weights.len())],
                );
                rectangles.extend(weighted_rows(
                    stack,
                    count - master_count,
                    gap,
                    weights.get(master_count..).unwrap_or_default(),
                ));
                rectangles
            };
            rectangles
                .into_iter()
                .map(|rectangle| frame.to_output(rectangle))
                .collect()
        }
        LayoutMode::Dwindle => {
            let cuts = dwindle_cuts(
                inner,
                count,
                gap,
                &workspace.dwindle_ratios,
                &config.dwindle,
            );
            if let Some(out) = dwindle_vertical {
                *out = cuts.iter().map(|cut| cut.vertical).collect();
            }
            let last = cuts.last().map_or(inner, |cut| cut.rest);
            cuts.iter()
                .map(|cut| cut.first)
                .chain(std::iter::once(last))
                .collect()
        }
    }
}

/// master_stack is laid out as if the master area were on the left, then
/// turned to `layout.master_stack.position`. Placement, drag-resizing and
/// directional focus all go through this one mapping, so the layout itself
/// only has to be right once.
#[derive(Clone, Copy)]
pub(super) struct MasterFrame {
    pub(super) area: Rectangle<i32, Logical>,
    pub(super) position: MasterPosition,
}

impl MasterFrame {
    pub(super) fn new(area: Rectangle<i32, Logical>, position: MasterPosition) -> Self {
        Self { area, position }
    }

    /// The area in the frame: the output's, turned on its side when the master
    /// area is above or below the stack.
    pub(super) fn area(self) -> Rectangle<i32, Logical> {
        Rectangle::new(self.area.loc, self.frame_size(self.area.size))
    }

    pub(super) fn frame_size(self, size: Size<i32, Logical>) -> Size<i32, Logical> {
        if self.position.transposed() {
            (size.h, size.w).into()
        } else {
            size
        }
    }

    pub(super) fn to_output(self, rectangle: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
        let frame_width = self.area().size.w;
        let mut x = rectangle.loc.x - self.area.loc.x;
        let mut y = rectangle.loc.y - self.area.loc.y;
        if self.position.mirrored() {
            x = frame_width - x - rectangle.size.w;
        }
        if self.position.transposed() {
            std::mem::swap(&mut x, &mut y);
        }
        Rectangle::new(
            (self.area.loc.x + x, self.area.loc.y + y).into(),
            self.frame_size(rectangle.size),
        )
    }

    pub(super) fn to_frame(self, rectangle: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
        let mut x = rectangle.loc.x - self.area.loc.x;
        let mut y = rectangle.loc.y - self.area.loc.y;
        let size = self.frame_size(rectangle.size);
        if self.position.transposed() {
            std::mem::swap(&mut x, &mut y);
        }
        if self.position.mirrored() {
            x = self.area().size.w - x - size.w;
        }
        Rectangle::new((self.area.loc.x + x, self.area.loc.y + y).into(), size)
    }

    pub(super) fn point_to_frame(self, point: Point<f64, Logical>) -> Point<f64, Logical> {
        let mut x = point.x - f64::from(self.area.loc.x);
        let mut y = point.y - f64::from(self.area.loc.y);
        if self.position.transposed() {
            std::mem::swap(&mut x, &mut y);
        }
        if self.position.mirrored() {
            x = f64::from(self.area().size.w) - x;
        }
        (
            f64::from(self.area.loc.x) + x,
            f64::from(self.area.loc.y) + y,
        )
            .into()
    }
}

/// One dwindle split: the window it makes room for, and what is left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct DwindleCut {
    pub(super) first: Rectangle<i32, Logical>,
    pub(super) rest: Rectangle<i32, Logical>,
    /// Side by side rather than one above the other.
    pub(super) vertical: bool,
    /// The length the split divides, for turning a drag into a ratio.
    length: i32,
}

/// Every split of a dwindle layout of `count` windows, in order. The one place
/// that decides which way a split cuts, for laying out, dragging and keyboard
/// resizing alike.
pub(super) fn dwindle_cuts(
    inner: Rectangle<i32, Logical>,
    count: usize,
    gap: i32,
    ratios: &[Option<f64>],
    config: &DwindleConfig,
) -> Vec<DwindleCut> {
    let mut remaining = inner;
    let mut cuts = Vec::with_capacity(count.saturating_sub(1));
    for index in 0..count.saturating_sub(1) {
        let vertical = match config.split {
            DwindleSplit::Alternate => index % 2 == 0,
            DwindleSplit::Longest => remaining.size.w >= remaining.size.h,
        };
        let ratio = ratios
            .get(index)
            .copied()
            .flatten()
            .unwrap_or(config.split_ratio);
        let (first, rest) = split_rectangle(remaining, vertical, ratio, gap);
        cuts.push(DwindleCut {
            first,
            rest,
            vertical,
            length: split_length(remaining, vertical, gap),
        });
        remaining = rest;
    }
    cuts
}

pub(super) fn inset_rectangle(
    rectangle: Rectangle<i32, Logical>,
    amount: i32,
) -> Rectangle<i32, Logical> {
    Rectangle::new(
        (rectangle.loc.x + amount, rectangle.loc.y + amount).into(),
        (rectangle.size.w - amount * 2, rectangle.size.h - amount * 2).into(),
    )
}

pub(super) fn split_length(
    rectangle: Rectangle<i32, Logical>,
    vertical: bool,
    requested_gap: i32,
) -> i32 {
    let length = if vertical {
        rectangle.size.w
    } else {
        rectangle.size.h
    };
    length - requested_gap.min((length - 2).max(0))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct DividerHit {
    pub(super) split: usize,
    pub(super) vertical: bool,
    pub(super) length: i32,
    pub(super) distance: f64,
}

pub(super) fn divider_distance(
    pointer: Point<f64, Logical>,
    first: Rectangle<i32, Logical>,
    rest: Rectangle<i32, Logical>,
    vertical: bool,
    margin: i32,
) -> Option<f64> {
    let (position, first_edge, rest_edge, cross, cross_start, cross_end) = if vertical {
        (
            pointer.x,
            first.loc.x + first.size.w,
            rest.loc.x,
            pointer.y,
            first.loc.y,
            first.loc.y + first.size.h,
        )
    } else {
        (
            pointer.y,
            first.loc.y + first.size.h,
            rest.loc.y,
            pointer.x,
            first.loc.x,
            first.loc.x + first.size.w,
        )
    };
    if cross < f64::from(cross_start) || cross >= f64::from(cross_end) {
        return None;
    }
    let distance = (position - f64::from(first_edge))
        .abs()
        .min((position - f64::from(rest_edge)).abs());
    (distance <= f64::from(margin)).then_some(distance)
}

#[cfg(test)]
pub(super) fn dwindle_divider_at(
    inner: Rectangle<i32, Logical>,
    count: usize,
    gap: i32,
    ratios: &[Option<f64>],
    pointer: Point<f64, Logical>,
    margin: i32,
) -> Option<DividerHit> {
    let cuts = dwindle_cuts(inner, count, gap, ratios, &DwindleConfig::default());
    let (vertical, horizontal) = dwindle_dividers_at(&cuts, pointer, margin);
    [vertical, horizontal]
        .into_iter()
        .flatten()
        .min_by(|left, right| left.distance.total_cmp(&right.distance))
}

pub(super) fn dwindle_dividers_at(
    cuts: &[DwindleCut],
    pointer: Point<f64, Logical>,
    margin: i32,
) -> (Option<DividerHit>, Option<DividerHit>) {
    let mut vertical_hit = None::<DividerHit>;
    let mut horizontal_hit = None::<DividerHit>;
    for (split, cut) in cuts.iter().enumerate() {
        let vertical = cut.vertical;
        if let Some(distance) = divider_distance(pointer, cut.first, cut.rest, vertical, margin) {
            let hit = DividerHit {
                split,
                vertical,
                length: cut.length,
                distance,
            };
            let closest = if vertical {
                &mut vertical_hit
            } else {
                &mut horizontal_hit
            };
            if closest.is_none_or(|current| distance < current.distance) {
                *closest = Some(hit);
            }
        }
    }
    (vertical_hit, horizontal_hit)
}

pub(super) fn split_rectangle(
    rectangle: Rectangle<i32, Logical>,
    vertical: bool,
    ratio: f64,
    requested_gap: i32,
) -> (Rectangle<i32, Logical>, Rectangle<i32, Logical>) {
    let length = if vertical {
        rectangle.size.w
    } else {
        rectangle.size.h
    };
    if length <= 1 {
        return (rectangle, rectangle);
    }
    let gap = requested_gap.min((length - 2).max(0));
    let available = length - gap;
    let first =
        ((f64::from(available) * ratio.clamp(0.1, 0.9)).round() as i32).clamp(1, available - 1);
    if vertical {
        (
            Rectangle::new(rectangle.loc, (first, rectangle.size.h).into()),
            Rectangle::new(
                (rectangle.loc.x + first + gap, rectangle.loc.y).into(),
                (available - first, rectangle.size.h).into(),
            ),
        )
    } else {
        (
            Rectangle::new(rectangle.loc, (rectangle.size.w, first).into()),
            Rectangle::new(
                (rectangle.loc.x, rectangle.loc.y + first + gap).into(),
                (rectangle.size.w, available - first).into(),
            ),
        )
    }
}

/// Split `available` pixels across `weights`, giving every row at least
/// `minimum` and handing the rounding remainder to the last one.
///
/// Shared by the two row layouts, which differ only in how many gaps they take
/// out first and what they wrap the heights in. Weights that do not add up to
/// anything positive - all zero, or a caller that never set them - fall back to
/// an even split rather than dividing by zero.
pub(super) fn distribute(available: i32, weights: &[f64], minimum: i32) -> Vec<i32> {
    let count = weights.len() as i32;
    if count == 0 {
        return Vec::new();
    }
    let distributable = available - minimum * count;
    let total = weights.iter().map(|weight| weight.max(0.0)).sum::<f64>();
    let equal = total <= 0.0;
    let total = if equal { f64::from(count) } else { total };
    let mut cumulative = 0.0;
    let mut distributed = 0;
    weights
        .iter()
        .enumerate()
        .map(|(row, weight)| {
            cumulative += if equal { 1.0 } else { weight.max(0.0) };
            let target = if row + 1 == weights.len() {
                distributable
            } else {
                (f64::from(distributable) * cumulative / total).round() as i32
            };
            let height = minimum + target - distributed;
            distributed = target;
            height
        })
        .collect()
}

fn build_rows(
    area: Rectangle<i32, Logical>,
    weights: &[f64],
    requested_gap: i32,
    outer_gaps: bool,
    requested_minimum: i32,
) -> Vec<Rectangle<i32, Logical>> {
    if weights.is_empty() {
        return Vec::new();
    }
    let count = weights.len() as i32;
    let gap_slots = if outer_gaps { count + 1 } else { count - 1 };
    let gap = if gap_slots == 0 {
        0
    } else {
        requested_gap.min(((area.size.h - count) / gap_slots).max(0))
    };
    let available = (area.size.h - gap * gap_slots).max(count);
    let minimum = requested_minimum.min(available / count).max(1);
    let mut y = area.loc.y + if outer_gaps { gap } else { 0 };
    distribute(available, weights, minimum)
        .into_iter()
        .map(|row_height| {
            let rectangle =
                Rectangle::new((area.loc.x, y).into(), (area.size.w, row_height).into());
            y += row_height + gap;
            rectangle
        })
        .collect()
}

pub(super) fn weighted_rows(
    rectangle: Rectangle<i32, Logical>,
    count: usize,
    requested_gap: i32,
    weights: &[f64],
) -> Vec<Rectangle<i32, Logical>> {
    let weights = (0..count)
        .map(|index| weights.get(index).copied().unwrap_or(1.0))
        .collect::<Vec<_>>();
    build_rows(rectangle, &weights, requested_gap, false, MIN_ROW_HEIGHT)
}

#[cfg(test)]
pub(super) fn column_dimensions(
    output_size: Size<i32, Logical>,
    width_fraction: f64,
    requested_gap: i32,
) -> (i32, i32, Size<i32, Logical>) {
    let requested_width =
        ((output_size.w as f64 * width_fraction).round() as i32).clamp(1, output_size.w.max(1));
    let gap = effective_gap(requested_gap, requested_width, output_size);
    let column_width = column_width(output_size.w, width_fraction, gap);
    let window_size = (column_width - gap, output_size.h - gap * 2).into();
    (column_width, gap, window_size)
}

pub(super) fn column_width(output_width: i32, fraction: f64, gap: i32) -> i32 {
    let max = (output_width - gap).max(gap + 1);
    (((output_width - gap) as f64 * fraction).round() as i32).clamp(gap + 1, max)
}

/// Rows stacked down an output, with a gap above the first and below the last
/// as well as between them. Only y and height are filled in; the caller places
/// x and width.
pub(super) fn stacked_rows(
    output_y: i32,
    output_height: i32,
    weights: &[f64],
    requested_gap: i32,
    requested_minimum: i32,
) -> Vec<Rectangle<i32, Logical>> {
    build_rows(
        Rectangle::new((0, output_y).into(), (0, output_height).into()),
        weights,
        requested_gap,
        true,
        requested_minimum,
    )
}
