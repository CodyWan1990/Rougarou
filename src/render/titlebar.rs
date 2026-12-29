use super::*;

/// What a bar looks like, as far as drawing it goes.
pub(super) struct BarLook<'a> {
    pub(super) titles: &'a [String],
    /// In the order of the titles; short or empty where there are none.
    pub(super) icons: &'a [Option<TitleIcon>],
    pub(super) active: usize,
    pub(super) focused: bool,
    pub(super) buttons: bool,
    pub(super) hovered: Option<BarPart>,
    pub(super) maximized: bool,
    /// Of the window with its bar, in physical pixels.
    pub(super) corner_radius: f32,
    pub(super) focus_color: [f32; 4],
    pub(super) bar_color: [f32; 4],
}

pub(super) fn to_bytes(color: [f32; 4]) -> [u8; 3] {
    let [r, g, b, _] = color.map(|channel| (channel.clamp(0.0, 1.0) * 255.0).round() as u8);
    [r, g, b]
}

pub(super) fn luminance(color: [u8; 3]) -> f32 {
    let [r, g, b] = color.map(f32::from);
    (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0
}

/// Dark text on a light bar, light text on a dark one.
pub(super) fn text_on(background: [u8; 3]) -> [u8; 3] {
    if luminance(background) > 0.55 {
        [20, 20, 24]
    } else {
        [255, 255, 255]
    }
}

/// `from` moved `amount` (0-1) of the way to `to`.
fn mix(from: [u8; 3], to: [u8; 3], amount: f32) -> [u8; 3] {
    std::array::from_fn(|channel| {
        let (from, to) = (f32::from(from[channel]), f32::from(to[channel]));
        (from + (to - from) * amount).round() as u8
    })
}

/// `color` partway towards `background`, for the text of what is not focused.
fn faded(color: [u8; 3], background: [u8; 3]) -> [u8; 3] {
    mix(color, background, 0.4)
}

/// The circle behind a hovered close button.
const CLOSE_HOVER: [u8; 3] = [0xE0, 0x48, 0x4D];

/// The line under a focused bar's active tab: the focus colour, unless it is
/// too close to the bar to see, when the text colour stands in.
pub(super) fn accent_on(accent: [u8; 3], background: [u8; 3]) -> [u8; 3] {
    if (luminance(accent) - luminance(background)).abs() < 0.25 {
        text_on(background)
    } else {
        accent
    }
}

/// How much of the focus colour a focused titlebar takes on.
const FOCUS_TINT: f32 = 0.12;

fn fill(
    pixels: &mut [u8],
    width: usize,
    xs: std::ops::Range<usize>,
    ys: std::ops::Range<usize>,
    color: [u8; 3],
) {
    for y in ys {
        for x in xs.clone() {
            let pixel = (y * width + x) * 4;
            pixels[pixel..pixel + 4].copy_from_slice(&[color[0], color[1], color[2], 255]);
        }
    }
}

fn rasterize_sdf(
    pixels: &mut [u8],
    width: usize,
    xs: std::ops::Range<usize>,
    ys: std::ops::Range<usize>,
    color: [u8; 3],
    mut coverage_at: impl FnMut(f32, f32) -> f32,
) {
    for y in ys {
        for x in xs.clone() {
            let coverage = coverage_at(x as f32 + 0.5, y as f32 + 0.5).clamp(0.0, 1.0);
            if coverage > 0.0 {
                blend(pixels, width, x, y, color, (coverage * 255.0) as u16);
            }
        }
    }
}

/// Lays `color` over one pixel at `coverage` (0-255).
fn blend(pixels: &mut [u8], width: usize, x: usize, y: usize, color: [u8; 3], coverage: u16) {
    let pixel = (y * width + x) * 4;
    for (channel, target) in pixels[pixel..pixel + 3].iter_mut().zip(color) {
        *channel = ((*channel as u16 * (255 - coverage) + target as u16 * coverage) / 255) as u8;
    }
}

pub(super) fn title_buffer(
    font: &Font,
    size: Size<i32, Physical>,
    scale: f32,
    look: &BarLook,
) -> MemoryRenderBuffer {
    MemoryRenderBuffer::from_slice(
        &title_pixels(font, size, scale, look),
        // The pixels are written R, G, B, A, which is Abgr8888 in DRM's
        // little-endian naming (Argb8888 would swap red and blue).
        Fourcc::Abgr8888,
        (size.w, size.h),
        1,
        Transform::Normal,
        None,
    )
}

/// A titlebar - or a tab group's bar - as pixels: each title in its share of
/// the width, then, on a titlebar, its buttons. The top corners are cut round.
pub(super) fn title_pixels(
    font: &Font,
    size: Size<i32, Physical>,
    scale: f32,
    look: &BarLook,
) -> Vec<u8> {
    let width = size.w as usize;
    let height = size.h as usize;
    let mut pixels = vec![0_u8; width * height * 4];
    let font_size = (14.0 * scale).min(size.h as f32 * 0.75);
    let padding = (8.0 * scale).round() as usize;
    let focus = to_bytes(look.focus_color);
    let plain = match to_bytes(look.bar_color) {
        color if look.buttons && look.focused => mix(color, focus, FOCUS_TINT),
        color => color,
    };
    let buttons_width =
        (crate::layout::bar_buttons_width(look.buttons, size.h) as usize).min(width);
    let titles_width = width - buttons_width;

    // A titlebar only takes a hint of the focus colour, leaving the ring to
    // frame the window; a bare tab bar fills its active tab.
    let ink = if look.focused {
        text_on(plain)
    } else {
        faded(text_on(plain), plain)
    };
    for (index, title) in look.titles.iter().enumerate() {
        let start = index * titles_width / look.titles.len();
        let end = (index + 1) * titles_width / look.titles.len();
        let active = index == look.active;
        let background = if active && !look.buttons {
            focus
        } else {
            plain
        };
        fill(&mut pixels, width, start..end, 0..height, background);
        let text = match (look.buttons, active) {
            (true, true) => ink,
            (true, false) => faded(text_on(plain), plain),
            (false, _) => text_on(background),
        };
        if look.buttons && active && look.titles.len() > 1 {
            let rule = (2.0 * scale).round().max(1.0) as usize;
            fill(
                &mut pixels,
                width,
                start..end,
                height.saturating_sub(rule)..height,
                if look.focused {
                    accent_on(focus, plain)
                } else {
                    ink
                },
            );
        }

        let icon = look.icons.get(index).and_then(Option::as_ref);
        // Too narrow a tab keeps its title instead.
        let icon = icon.filter(|icon| end - start >= icon.side * 3 + padding * 2);
        if let Some(icon) = icon {
            let strength = if look.focused && active { 1.0 } else { 0.6 };
            draw_icon(&mut pixels, width, height, start + padding, icon, strength);
        }
        let beside = start + icon.map_or(0, |icon| icon.side + padding);

        // A lone title sits in the middle of the window, unless it is so long
        // that it needs the room across from the buttons.
        let room = |start: usize| end.saturating_sub(start + padding * 2) as f32;
        let middle = beside.max(start + buttons_width);
        let start = if look.titles.len() == 1 && title_width(font, title, font_size) <= room(middle)
        {
            middle
        } else {
            beside
        };
        let available = room(start);
        let title = fitted_tab_title(font, title, font_size, available);
        let mut layout = Layout::new(CoordinateSystem::PositiveYDown);
        layout.reset(&LayoutSettings {
            // Centred by hand: given a width, a title that just fits wraps.
            x: (start + padding) as f32
                + ((available - title_width(font, &title, font_size)) / 2.0).max(0.0),
            y: 0.0,
            max_height: Some(height as f32),
            vertical_align: VerticalAlign::Middle,
            ..LayoutSettings::default()
        });
        layout.append(&[font], &TextStyle::new(&title, font_size, 0));
        for glyph in layout.glyphs() {
            let (_, coverage) = font.rasterize_config(glyph.key);
            for glyph_y in 0..glyph.height {
                let y = glyph.y.round() as i32 + glyph_y as i32;
                if y < 0 || y >= size.h {
                    continue;
                }
                for glyph_x in 0..glyph.width {
                    let alpha = coverage[glyph_y * glyph.width + glyph_x] as u16;
                    if alpha == 0 {
                        continue;
                    }
                    let x = glyph.x.round() as i32 + glyph_x as i32;
                    if x >= start as i32 && x < end as i32 {
                        blend(&mut pixels, width, x as usize, y as usize, text, alpha);
                    }
                }
            }
        }
    }

    if buttons_width > 0 {
        fill(&mut pixels, width, titles_width..width, 0..height, plain);
        let side = buttons_width / BAR_BUTTONS.len();
        for (index, part) in BAR_BUTTONS.into_iter().enumerate() {
            let left = titles_width + index * side;
            let mut ink = ink;
            if look.hovered == Some(part) {
                // Close hovers red, as a warning; the others just lift a little.
                let backdrop = if part == BarPart::Close {
                    ink = [255, 255, 255];
                    CLOSE_HOVER
                } else {
                    mix(plain, text_on(plain), 0.15)
                };
                draw_hover_circle(&mut pixels, width, left, side, height, scale, backdrop);
            }
            draw_button_icon(
                &mut pixels,
                width,
                left,
                side,
                height,
                scale,
                ink,
                part,
                look.maximized,
            );
        }
    }
    round_top_corners(&mut pixels, width, height, look.corner_radius);

    pixels
}

/// How large the icon in a bar of this height is, both in physical pixels.
pub(super) fn icon_side(height: i32) -> usize {
    (f64::from(height) * 0.64).round().max(1.0) as usize
}

/// Lays an icon over the bar, in the middle of its height.
fn draw_icon(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    left: usize,
    icon: &TitleIcon,
    strength: f32,
) {
    let top = height.saturating_sub(icon.side) / 2;
    for (y, row) in icon.pixels.chunks_exact(icon.side * 4).enumerate() {
        for (x, ink) in row.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (left + x, top + y);
            if x >= width || y >= height {
                continue;
            }
            let pixel = (y * width + x) * 4;
            let behind = 1.0 - f32::from(ink[3]) / 255.0 * strength;
            for (channel, ink) in pixels[pixel..pixel + 3].iter_mut().zip(ink) {
                *channel =
                    (f32::from(*channel) * behind + f32::from(*ink) * strength).round() as u8;
            }
        }
    }
}

fn draw_hover_circle(
    pixels: &mut [u8],
    width: usize,
    left: usize,
    side: usize,
    height: usize,
    scale: f32,
    color: [u8; 3],
) {
    let radius = side.min(height) as f32 / 2.0 - 3.0 * scale;
    let cx = left as f32 + side as f32 / 2.0;
    let cy = height as f32 / 2.0;
    rasterize_sdf(
        pixels,
        width,
        left..(left + side).min(width),
        0..height,
        color,
        |x, y| radius + 0.5 - (x - cx).hypot(y - cy),
    );
}

/// Cuts the same curve out of a bar as the window shader cuts out of a window.
/// The pixels are premultiplied, so all four channels fade.
fn round_top_corners(pixels: &mut [u8], width: usize, height: usize, radius: f32) {
    let radius = radius.min(width as f32 / 2.0);
    let reach = radius.ceil() as usize;
    for y in 0..reach.min(height) {
        for x in 0..reach.min(width) {
            let (dx, dy) = (radius - x as f32 - 0.5, radius - y as f32 - 0.5);
            if dx <= 0.0 || dy <= 0.0 {
                continue;
            }
            let outside = (dx.hypot(dy) - radius + 1.0).clamp(0.0, 1.0);
            let coverage = 1.0 - outside * outside * (3.0 - 2.0 * outside);
            for x in [x, width - 1 - x] {
                let pixel = (y * width + x) * 4;
                for channel in &mut pixels[pixel..pixel + 4] {
                    *channel = (f32::from(*channel) * coverage).round() as u8;
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_button_icon(
    pixels: &mut [u8],
    width: usize,
    left: usize,
    side: usize,
    height: usize,
    scale: f32,
    ink: [u8; 3],
    icon: BarPart,
    maximized: bool,
) {
    if icon == BarPart::Title {
        return;
    }
    let half = side.min(height) as f32 * 0.18;
    let stroke = (1.25 * scale).max(1.0);
    let cx = left as f32 + side as f32 / 2.0;
    let cy = height as f32 / 2.0;
    let pad = half + stroke + 1.0;
    let xs = ((cx - pad).floor().max(left as f32) as usize)
        ..((cx + pad).ceil() as usize).min(left + side).min(width);
    let ys = ((cy - pad).floor().max(0.0) as usize)..((cy + pad).ceil() as usize).min(height);
    rasterize_sdf(pixels, width, xs, ys, ink, |x, y| {
        let (dx, dy) = (x - cx, y - cy);
        let distance = match icon {
            BarPart::Minimize if dx.abs() <= half + stroke => dy.abs(),
            // Two windows, the back one peeking out behind the front one.
            BarPart::Float if maximized => {
                let square = half * 0.75;
                let shift = half - square;
                let front = (dx + shift).abs().max((dy - shift).abs()) - square;
                let back = (dx - shift).abs().max((dy + shift).abs()) - square;
                if front > stroke {
                    front.min(back.abs())
                } else {
                    front.abs()
                }
            }
            BarPart::Float if dx.abs().max(dy.abs()) <= half + stroke => {
                (dx.abs().max(dy.abs()) - half).abs()
            }
            BarPart::Close if dx.abs() <= half + stroke && dy.abs() <= half + stroke => {
                (dx - dy).abs().min((dx + dy).abs()) / std::f32::consts::SQRT_2
            }
            _ => return 0.0,
        };
        stroke / 2.0 + 0.5 - distance
    });
}

pub(super) fn bundled_font() -> Font {
    Font::from_bytes(
        include_bytes!("../../assets/NotoSans-Regular.ttf") as &[u8],
        FontSettings::default(),
    )
    .expect("bundled Noto Sans must be a valid font")
}

/// The family titlebars ask fontconfig for: `titlebar_font`, else `font`
/// without its trailing point size.
pub(super) fn titlebar_family(theme: &crate::config::ThemeConfig) -> Option<&str> {
    if let Some(family) = &theme.titlebar_font {
        return Some(family.trim());
    }
    let font = theme.font.as_deref()?.trim();
    let family = match font.rsplit_once(' ') {
        Some((family, size)) if size.parse::<f32>().is_ok() => family.trim_end(),
        _ => font,
    };
    (!family.is_empty()).then_some(family)
}

/// The file fontconfig picks for `family`, as a font. Runs once per change of
/// family, so shelling out to `fc-match` is cheaper than linking fontconfig.
pub(super) fn system_font(family: &str) -> Option<Font> {
    let output = std::process::Command::new("fc-match")
        .args(["--format=%{file}\n%{index}", family])
        .output()
        .inspect_err(|error| tracing::warn!(?error, "fc-match failed; using the bundled font"))
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let (file, index) = text.split_once('\n')?;
    let bytes = std::fs::read(file)
        .inspect_err(|error| tracing::warn!(?error, file, "could not read titlebar font"))
        .ok()?;
    Font::from_bytes(
        bytes,
        FontSettings {
            collection_index: index.trim().parse().unwrap_or(0),
            ..FontSettings::default()
        },
    )
    .inspect_err(|error| tracing::warn!(%error, file, "unusable titlebar font"))
    .ok()
}

fn title_width(font: &Font, title: &str, size: f32) -> f32 {
    title
        .chars()
        .map(|ch| font.metrics(ch, size).advance_width)
        .sum()
}

pub(super) fn fitted_tab_title(font: &Font, title: &str, size: f32, available: f32) -> String {
    let ellipsis = '…';
    let limit = (available - font.metrics(ellipsis, size).advance_width).max(0.0);
    let mut out = String::with_capacity(title.len());
    let mut used = 0.0;
    let mut cut = 0;
    for ch in title.chars() {
        let ch = if ch.is_control() { '\u{FFFD}' } else { ch };
        used += font.metrics(ch, size).advance_width;
        out.push(ch);
        if used <= limit {
            cut = out.len();
        }
        if used > available {
            out.truncate(cut);
            out.push(ellipsis);
            return out;
        }
    }
    out
}
