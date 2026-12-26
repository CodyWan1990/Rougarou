mod shaders;
use shaders::*;

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

use fontdue::{
    Font, FontSettings,
    layout::{CoordinateSystem, HorizontalAlign, Layout, LayoutSettings, TextStyle, VerticalAlign},
};

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, BlitFrame, Frame, FrameContext, Offscreen, Renderer, Texture, TextureFilter,
            element::{
                AsRenderElements, Element, Id, Kind, RenderElement,
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                solid::SolidColorRenderElement,
                surface::WaylandSurfaceRenderElement,
                utils::{
                    ConstrainAlign, ConstrainScaleBehavior, CropRenderElement, Relocate,
                    RelocateRenderElement, RescaleRenderElement,
                },
            },
            gles::{
                GlesError, GlesFrame, GlesPixelProgram, GlesRenderer, GlesTexProgram, GlesTexture,
                Uniform, UniformName, UniformType, element::PixelShaderElement,
            },
            utils::{CommitCounter, DamageSet, OpaqueRegions},
        },
    },
    desktop::{
        layer_map_for_output,
        space::{
            ConstrainBehavior, ConstrainReference, SpaceRenderElements, constrain_space_element,
            space_render_elements,
        },
    },
    output::{Output, OutputNoMode},
    utils::{
        Buffer, Logical, Physical, Point, Rectangle, Scale, Size, Transform, user_data::UserDataMap,
    },
    wayland::{
        background_effect::BackgroundEffectSurfaceCachedState,
        compositor::{RectangleKind, RegionAttributes, with_states},
        shell::wlr_layer::{KeyboardInteractivity, Layer},
    },
};

use crate::{
    config::AppearanceConfig,
    layout::{
        BAR_BUTTONS, BarKey, BarPart, WindowRenderState, is_exclusive_keyboard_layer,
        overview_screen_rect,
    },
    state::Rougarou,
};

const OVERVIEW_DIM: f32 = 0.7;
const OVERVIEW_CARD: [f32; 4] = [0.08, 0.08, 0.1, 1.0];
/// The card shadow, as fractions of a card's height. Keeping them relative is
/// what makes the shadow shrink with the card instead of swamping it.
const OVERVIEW_SHADOW_SPREAD: f64 = 0.03;
const OVERVIEW_SHADOW_OFFSET: f64 = 0.012;
const OVERVIEW_SHADOW_COLOR: [f32; 4] = [0.0, 0.0, 0.0, 0.45];
/// Logical pixels, held constant across zoom levels so the selection stays
/// legible however far the workspaces are shrunk.
const OVERVIEW_RING_WIDTH: i32 = 3;

/// Space elements as this compositor builds them.
type SpaceElements = SpaceRenderElements<GlesRenderer, WaylandSurfaceRenderElement<GlesRenderer>>;

smithay::backend::renderer::element::render_elements! {
    pub PawRenderElements<=GlesRenderer>;
    Space=SpaceElements,
    Window=WindowShaderElement,
    Blur=BlurElement,
    Shader=PixelShaderElement,
    Cursor=WaylandSurfaceRenderElement<GlesRenderer>,
    Memory=MemoryRenderBufferRenderElement<GlesRenderer>,
    Constrained=ConstrainedWindowElement,
    Cropped=CropRenderElement<SpaceElements>,
    Solid=SolidColorRenderElement,
}

type ConstrainedWindowElement = CropRenderElement<
    RelocateRenderElement<RescaleRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>>,
>;

/// Shrinks output-relative surface elements into a workspace card: scaled about
/// the output origin, moved onto the card, then clipped to `crop`. One uniform
/// transform for wallpaper and windows alike, which is why the preview keeps the
/// proportions of the real desktop.
/// Every render element a surface tree contributes, at full opacity.
///
/// The turbofish this saves - naming both the renderer and the element type -
/// was written out at five call sites, and is the same every time.
pub(crate) fn surface_elements<T>(
    source: &T,
    renderer: &mut GlesRenderer,
    location: Point<i32, Physical>,
    scale: Scale<f64>,
) -> Vec<WaylandSurfaceRenderElement<GlesRenderer>>
where
    T: AsRenderElements<GlesRenderer>,
    WaylandSurfaceRenderElement<GlesRenderer>: From<T::RenderElement>,
{
    source.render_elements(renderer, location, scale, 1.0)
}

/// What a locked output shows: its lock surface, over the black clear colour.
/// An output whose locker has not drawn yet - or whose locker crashed - is
/// left black.
fn lock_elements(
    renderer: &mut GlesRenderer,
    state: &Rougarou,
    output: &Output,
) -> Vec<PawRenderElements> {
    let Some(surface) = state.lock_surface_for(output) else {
        return Vec::new();
    };
    let scale = Scale::from(output.current_scale().fractional_scale());
    // `Cursor` is the variant that carries plain surface-tree elements.
    smithay::backend::renderer::element::surface::render_elements_from_surface_tree(
        renderer,
        surface.wl_surface(),
        (0, 0),
        scale,
        1.0,
        smithay::backend::renderer::element::Kind::Unspecified,
    )
    .into_iter()
    .map(PawRenderElements::Cursor)
    .collect()
}

fn zoomed(
    elements: impl IntoIterator<Item = WaylandSurfaceRenderElement<GlesRenderer>>,
    zoom: f64,
    card: Point<i32, Physical>,
    crop: Rectangle<i32, Physical>,
    scale: Scale<f64>,
) -> impl Iterator<Item = ConstrainedWindowElement> {
    elements.into_iter().filter_map(move |element| {
        let scaled = RescaleRenderElement::from_element(element, Point::default(), zoom);
        let moved = RelocateRenderElement::from_element(scaled, card, Relocate::Relative);
        CropRenderElement::from_element(moved, scale, crop)
    })
}

/// What a bar looks like, as far as drawing it goes.
struct BarLook<'a> {
    titles: &'a [String],
    active: usize,
    focused: bool,
    buttons: bool,
    hovered: Option<BarPart>,
    focus_color: [f32; 4],
    bar_color: [f32; 4],
}

fn to_bytes(color: [f32; 4]) -> [u8; 3] {
    let [r, g, b, _] = color.map(|channel| (channel.clamp(0.0, 1.0) * 255.0).round() as u8);
    [r, g, b]
}

fn luminance(color: [u8; 3]) -> f32 {
    let [r, g, b] = color.map(f32::from);
    (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0
}

/// Dark text on a light bar, light text on a dark one.
fn text_on(background: [u8; 3]) -> [u8; 3] {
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

/// The square behind a hovered close button.
const CLOSE_HOVER: [u8; 3] = [0xE0, 0x48, 0x4D];

/// The ink a focused titlebar draws in: the focus colour, unless it is too
/// close to the bar to read, when plain text stands in.
fn accent_on(accent: [u8; 3], background: [u8; 3]) -> [u8; 3] {
    if (luminance(accent) - luminance(background)).abs() < 0.25 {
        text_on(background)
    } else {
        accent
    }
}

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

fn title_buffer(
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
/// the width, then, on a titlebar, a float/tile square and a close cross.
fn title_pixels(font: &Font, size: Size<i32, Physical>, scale: f32, look: &BarLook) -> Vec<u8> {
    let width = size.w as usize;
    let height = size.h as usize;
    let mut pixels = vec![0_u8; width * height * 4];
    let font_size = (14.0 * scale).min(size.h as f32 * 0.75);
    let padding = (8.0 * scale).round() as usize;
    let focus = to_bytes(look.focus_color);
    let plain = to_bytes(look.bar_color);
    let buttons_width =
        (crate::layout::bar_buttons_width(look.buttons, size.h) as usize).min(width);
    let titles_width = width - buttons_width;

    // A titlebar keeps its own colour and marks the focus in its ink, leaving
    // the ring to frame the window; a bare tab bar fills its active tab.
    let ink = if look.focused {
        accent_on(focus, plain)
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
                ink,
            );
        }

        let available = end.saturating_sub(start + padding * 2) as f32;
        let title = fitted_tab_title(font, title, font_size, available);
        let mut layout = Layout::new(CoordinateSystem::PositiveYDown);
        layout.reset(&LayoutSettings {
            x: (start + padding) as f32,
            y: 0.0,
            max_width: Some(available),
            max_height: Some(height as f32),
            horizontal_align: HorizontalAlign::Center,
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
                draw_hover_square(&mut pixels, width, left, side, height, scale, backdrop);
            }
            draw_button_icon(&mut pixels, width, left, side, height, scale, ink, part);
        }
    }

    pixels
}

fn draw_hover_square(
    pixels: &mut [u8],
    width: usize,
    left: usize,
    side: usize,
    height: usize,
    scale: f32,
    color: [u8; 3],
) {
    let inset = 3.0 * scale;
    let radius = 4.0 * scale;
    let half_w = side as f32 / 2.0 - inset - radius;
    let half_h = height as f32 / 2.0 - inset - radius;
    let cx = left as f32 + side as f32 / 2.0;
    let cy = height as f32 / 2.0;
    rasterize_sdf(
        pixels,
        width,
        left..(left + side).min(width),
        0..height,
        color,
        |x, y| {
            let dx = (x - cx).abs() - half_w;
            let dy = (y - cy).abs() - half_h;
            0.5 - (dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius)
        },
    );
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

fn bundled_font() -> Font {
    Font::from_bytes(
        include_bytes!("../../assets/NotoSans-Regular.ttf") as &[u8],
        FontSettings::default(),
    )
    .expect("bundled Noto Sans must be a valid font")
}

/// The family titlebars ask fontconfig for: `titlebar_font`, else `font`
/// without its trailing point size.
fn titlebar_family(theme: &crate::config::ThemeConfig) -> Option<&str> {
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
fn system_font(family: &str) -> Option<Font> {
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

fn fitted_tab_title(font: &Font, title: &str, size: f32, available: f32) -> String {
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

/// What the output is wiped to before anything is drawn: black behind a
/// fullscreen window, the configured backdrop behind the overview's cards, and
/// otherwise the near-black that shows through gaps.
pub fn clear_color(state: &Rougarou, output: &Output) -> [f32; 4] {
    if state.session_locked() || state.renders_fullscreen(output) {
        [0.0, 0.0, 0.0, 1.0]
    } else if state.overview_visible() {
        state.config.overview.backdrop_color
    } else {
        [0.04, 0.04, 0.05, 1.0]
    }
}

struct OutputCache {
    shadows: HashMap<Id, PixelShaderElement>,
    unfocused_rings: HashMap<Id, PixelShaderElement>,
    tab_buffers: HashMap<BarKey, (BarCacheKey, MemoryRenderBuffer)>,
    overview_cards: [Id; crate::layout::WORKSPACE_COUNT],
    overview_shadows: [Option<(i32, PixelShaderElement)>; crate::layout::WORKSPACE_COUNT],
    overview_ring: Option<((i32, i32), PixelShaderElement)>,
    /// Apart from `overview_ring`, or the two would evict each other every frame.
    drop_ring: Option<((i32, i32), PixelShaderElement)>,
    new_workspace: Option<(Size<i32, Physical>, MemoryRenderBuffer)>,
    overview_dims: HashMap<usize, Id>,
}

impl Default for OutputCache {
    fn default() -> Self {
        Self {
            shadows: HashMap::new(),
            unfocused_rings: HashMap::new(),
            tab_buffers: HashMap::new(),
            overview_cards: std::array::from_fn(|_| Id::new()),
            overview_shadows: std::array::from_fn(|_| None),
            overview_ring: None,
            drop_ring: None,
            new_workspace: None,
            overview_dims: HashMap::new(),
        }
    }
}

#[derive(PartialEq, Eq)]
struct BarCacheKey {
    size: Size<i32, Physical>,
    scale: u64,
    active: usize,
    focused: bool,
    buttons: bool,
    hovered: Option<BarPart>,
    titles: Vec<String>,
    generation: usize,
}

/// Everything cached here is kept between frames so its id and commit counter
/// stay stable. A fresh element every frame, or a needless `update_uniforms`,
/// damages its area forever and the compositor never idles.
pub struct Effects {
    ring: Option<PixelShaderElement>,
    ring_program: Option<GlesPixelProgram>,
    shadow_program: Option<GlesPixelProgram>,
    outputs: HashMap<String, OutputCache>,
    blur_programs: Option<BlurPrograms>,
    blur_commit: CommitCounter,
    window_program: Option<GlesTexProgram>,
    /// Bumped on every appearance change so window elements take a fresh id and
    /// the damage tracker repaints them, even when nothing has moved.
    generation: usize,
    appearance: AppearanceConfig,
    snap_id: Id,
    snap_commit: CommitCounter,
    tab_font: Font,
    tab_font_family: Option<String>,
    /// A background lookup in flight, so `fc-match` never blocks rendering.
    tab_font_loading: Option<std::sync::mpsc::Receiver<(String, Option<Font>)>>,
}

impl Effects {
    pub fn new(renderer: &mut GlesRenderer, appearance: AppearanceConfig) -> Self {
        let blur_programs = appearance
            .blur_enabled()
            .then(|| compile_blur(renderer))
            .flatten();
        // Compiled up front: the overview needs both even when the desktop's own
        // ring and shadows are off.
        let ring_program = compile_ring(renderer);
        let shadow_program = compile_shadow(renderer);
        let window_program = window_effects(&appearance)
            .then(|| compile_window(renderer))
            .flatten();
        Self {
            ring: None,
            ring_program,
            shadow_program,
            outputs: HashMap::new(),
            blur_programs,
            blur_commit: CommitCounter::default(),
            window_program,
            generation: 0,
            appearance,
            snap_id: Id::new(),
            snap_commit: CommitCounter::default(),
            tab_font: bundled_font(),
            tab_font_family: None,
            tab_font_loading: None,
        }
    }

    pub fn blur_available(&self) -> bool {
        self.blur_programs.is_some()
    }

    pub fn remove_output(&mut self, name: &str) {
        self.outputs.remove(name);
    }

    pub fn output_elements(
        &mut self,
        renderer: &mut GlesRenderer,
        state: &mut Rougarou,
        output: &Output,
    ) -> Result<Vec<PawRenderElements>, OutputNoMode> {
        let appearance = state.config.appearance;
        if self.appearance != appearance {
            if self.appearance.blur_radius != appearance.blur_radius
                || self.appearance.window_blur != appearance.window_blur
                || self.appearance.window_blur_radius != appearance.window_blur_radius
                || self.appearance.shell_blur != appearance.shell_blur
                || self.appearance.shell_blur_radius != appearance.shell_blur_radius
            {
                self.blur_commit.increment();
            }
            if self.blur_programs.is_none() && appearance.blur_enabled() {
                self.blur_programs = compile_blur(renderer);
            }
            if self.window_program.is_none() && window_effects(&appearance) {
                self.window_program = compile_window(renderer);
            }
            if self.ring_program.is_none() && appearance.focus_ring_width > 0 {
                self.ring_program = compile_ring(renderer);
            }
            if self.shadow_program.is_none() && appearance.shadow_enabled() {
                self.shadow_program = compile_shadow(renderer);
            }
            for cache in self.outputs.values_mut() {
                cache.unfocused_rings.clear();
                cache.overview_ring = None;
                cache.drop_ring = None;
                cache.new_workspace = None;
                cache.overview_shadows = std::array::from_fn(|_| None);
                if appearance.shadow_enabled() {
                    for shadow in cache.shadows.values_mut() {
                        shadow.update_uniforms(shadow_uniforms(&appearance));
                    }
                } else {
                    cache.shadows.clear();
                }
            }
            self.generation = self.generation.wrapping_add(1);
            if let Some(ring) = &mut self.ring {
                ring.update_uniforms(ring_uniforms(&appearance, appearance.focus_ring_color));
            }
            self.appearance = appearance;
            if self.blur_programs.is_some() {
                state.enable_background_effects();
            }
        }
        if let Some(rx) = &self.tab_font_loading {
            match rx.try_recv() {
                Ok((loaded_family, font)) => {
                    if self.tab_font_family.as_deref() == Some(loaded_family.as_str()) {
                        self.tab_font = font.unwrap_or_else(bundled_font);
                        self.generation = self.generation.wrapping_add(1);
                    }
                    self.tab_font_loading = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.tab_font_loading = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        let family = titlebar_family(&state.config.theme);
        if family != self.tab_font_family.as_deref() {
            self.tab_font_family = family.map(str::to_owned);
            self.tab_font = bundled_font();
            self.generation = self.generation.wrapping_add(1);
            if let Some(requested) = family.map(str::to_owned) {
                let (tx, rx) = std::sync::mpsc::channel();
                self.tab_font_loading = Some(rx);
                std::thread::spawn(move || {
                    let font = system_font(&requested);
                    let _ = tx.send((requested, font));
                });
            } else {
                self.tab_font_loading = None;
            }
        }
        state.advance_animations();
        // Checked before anything else: while locked, nothing but the lock
        // surface may reach the screen - or a capture of it.
        if state.session_locked() {
            return Ok(lock_elements(renderer, state, output));
        }
        // Gated on visibility, not on input ownership: the closing animation
        // still has to be drawn after the overview has given focus back.
        if state.overview_visible() {
            return Ok(self.overview_elements(renderer, state, output));
        }
        let scale = Scale::from(output.current_scale().fractional_scale());
        if state.renders_fullscreen(output)
            && let Some(window) = state.fullscreen_window(output).cloned()
        {
            // A suspended output is unmapped from its space but still owns the
            // fullscreen window, so its geometry can be gone.
            let Some(output_size) = state.output_geometry(output).map(|geometry| geometry.size)
            else {
                return Ok(Vec::new());
            };
            let layers = layer_map_for_output(output);
            let mut elements = layers
                .layers()
                .filter(|surface| {
                    let state = surface.cached_state();
                    layer_visible_over_fullscreen(state.layer, state.keyboard_interactivity)
                })
                .flat_map(|layer| {
                    let location = layers
                        .layer_geometry(layer)
                        .map(|geometry| geometry.loc)
                        .unwrap_or_default()
                        .to_physical_precise_round(scale);
                    surface_elements(layer, renderer, location, scale)
                })
                .map(PawRenderElements::Cursor)
                .collect::<Vec<_>>();
            elements.extend(
                state
                    .x11_override_windows(output)
                    .into_iter()
                    .flat_map(|(window, location)| {
                        surface_elements(
                            &window,
                            renderer,
                            location.to_physical_precise_round(scale),
                            scale,
                        )
                    })
                    .map(PawRenderElements::Cursor),
            );
            elements.extend(
                constrain_space_element::<_, _, ConstrainedWindowElement, _, _>(
                    renderer,
                    &window,
                    (0, 0),
                    1.0,
                    scale,
                    Rectangle::from_size(output_size),
                    ConstrainBehavior {
                        reference: ConstrainReference::Geometry,
                        behavior: ConstrainScaleBehavior::Fit,
                        align: ConstrainAlign::CENTER,
                    },
                )
                .map(PawRenderElements::Constrained),
            );
            return Ok(elements);
        }

        let Some(space) = state.space_for_output(output) else {
            return Ok(Vec::new());
        };
        let space_elements = space_render_elements(renderer, [space], output, 1.0)?;
        let output_bounds = Rectangle::from_size(
            output
                .current_transform()
                .transform_size(output.current_mode().ok_or(OutputNoMode)?.size),
        );
        let mut elements = Vec::with_capacity(space_elements.len() * 2 + 8);
        if let Some(target) = state.snap_preview(output) {
            // Colours are premultiplied.
            let color = appearance.focus_ring_color.map(|channel| channel * 0.3);
            elements.push(PawRenderElements::Solid(SolidColorRenderElement::new(
                self.snap_id.clone(),
                target.to_physical_precise_round(scale),
                self.snap_commit,
                color,
                Kind::Unspecified,
            )));
        }
        let focused_state = state.focused_window_render_state(output);
        let focused_root = focused_state.as_ref().map(|(_, root)| root.clone());
        let mut focus_ring = self.focus_ring(state, output, focused_state.map(|(rect, _)| rect));
        let output_name = output.name();
        let mut tab_elements = self.title_elements(renderer, state, output, &output_name, scale);

        #[allow(clippy::mutable_key_type)]
        let window_states = state.window_render_states(output);
        let cache = self.outputs.entry(output_name).or_default();
        for element in space_elements {
            let window_state = window_states.get(element.id()).copied();
            let root_state = window_state.filter(|window| !window.subsurface);
            let blur = blur_elements(
                &self.appearance,
                self.blur_programs.as_ref(),
                self.blur_commit,
                state,
                &element,
                scale,
                output_bounds,
                root_state,
            );
            let shadow = root_state
                .filter(|_| self.appearance.shadow_enabled())
                .and_then(|w| {
                    cached_window_shader(
                        &mut cache.shadows,
                        element.id(),
                        self.shadow_program.as_ref()?,
                        shadow_area(w.frame, &self.appearance),
                        || shadow_uniforms(&self.appearance),
                    )
                });
            let focused = focused_root.as_ref().is_some_and(|id| id == element.id());
            let bordered =
                !focused && appearance.unfocused_borders && appearance.focus_ring_width > 0;
            let unfocused_ring = bordered.then_some(root_state).flatten().and_then(|w| {
                cached_window_shader(
                    &mut cache.unfocused_rings,
                    element.id(),
                    self.ring_program.as_ref()?,
                    ring_area(w.frame, appearance.focus_ring_width),
                    || ring_uniforms(&appearance, appearance.unfocused_border_color),
                )
            });
            let tab = tab_elements
                .iter()
                .position(|(root, _)| root == element.id())
                .map(|index| tab_elements.swap_remove(index).1);
            elements.extend(window_element(
                &self.appearance,
                self.window_program.as_ref(),
                self.generation,
                element,
                scale,
                window_state,
            ));
            elements.extend(tab.map(PawRenderElements::Memory));
            if focused {
                elements.extend(focus_ring.take().map(PawRenderElements::Shader));
            }
            elements.extend(unfocused_ring.map(PawRenderElements::Shader));
            elements.extend(blur.into_iter().map(PawRenderElements::Blur));
            // Last, so it draws first and everything else lands on top of it.
            elements.extend(shadow.map(PawRenderElements::Shader));
        }
        cache.shadows.retain(|id, _| {
            window_states
                .get(id)
                .is_some_and(|window| !window.subsurface)
        });
        cache
            .unfocused_rings
            .retain(|id, _| window_states.contains_key(id));
        Ok(elements)
    }

    /// The titlebars and tab bars on `output`, each paired with the window it sits on.
    fn title_elements(
        &mut self,
        renderer: &mut GlesRenderer,
        state: &Rougarou,
        output: &Output,
        output_name: &str,
        scale: Scale<f64>,
    ) -> Vec<(Id, MemoryRenderBufferRenderElement<GlesRenderer>)> {
        let bars = state.title_bars(output);
        if bars.is_empty() {
            if let Some(cache) = self.outputs.get_mut(output_name) {
                cache.tab_buffers.clear();
            }
            return Vec::new();
        }
        let per_output = &mut self
            .outputs
            .entry(output_name.to_owned())
            .or_default()
            .tab_buffers;
        per_output.retain(|id, _| bars.iter().any(|bar| bar.key == *id));
        bars.into_iter()
            .filter_map(|bar| {
                let size = bar.geometry.size.to_f64().to_physical(scale).to_i32_round();
                if size.w <= 0 || size.h <= 0 {
                    return None;
                }
                let key = BarCacheKey {
                    size,
                    scale: scale.x.to_bits(),
                    active: bar.active,
                    focused: bar.focused,
                    buttons: bar.buttons,
                    hovered: bar.hovered,
                    titles: bar.titles,
                    generation: self.generation,
                };
                let make = |key: &BarCacheKey| {
                    title_buffer(
                        &self.tab_font,
                        size,
                        scale.x as f32,
                        &BarLook {
                            titles: &key.titles,
                            active: key.active,
                            focused: key.focused,
                            buttons: key.buttons,
                            hovered: key.hovered,
                            focus_color: self.appearance.focus_ring_color,
                            bar_color: self.appearance.titlebar_color,
                        },
                    )
                };
                let buffer = match per_output.entry(bar.key) {
                    std::collections::hash_map::Entry::Occupied(mut occ) => {
                        if occ.get().0 != key {
                            let buf = make(&key);
                            *occ.get_mut() = (key, buf);
                        }
                        &occ.into_mut().1
                    }
                    std::collections::hash_map::Entry::Vacant(vac) => {
                        let buf = make(&key);
                        &vac.insert((key, buf)).1
                    }
                };
                let position = bar.geometry.loc.to_f64().to_physical(scale);
                MemoryRenderBufferRenderElement::from_buffer(
                    renderer,
                    position,
                    buffer,
                    None,
                    None,
                    None,
                    Kind::Unspecified,
                )
                .ok()
                .map(|element| (bar.root, element))
            })
            .collect()
    }

    /// The overview: every visible workspace drawn as a shrunken copy of the
    /// real output - its wallpaper, its windows, its layout - floating on the
    /// backdrop. There is one transform per card and everything inside goes
    /// through it, which is what keeps the previews honest.
    fn overview_elements(
        &mut self,
        renderer: &mut GlesRenderer,
        state: &Rougarou,
        output: &Output,
    ) -> Vec<PawRenderElements> {
        let scale = Scale::from(output.current_scale().fractional_scale());
        let Some(output_size) = state.output_geometry(output).map(|geometry| geometry.size) else {
            return Vec::new();
        };

        // Top and overlay stay at full size above the overview; background and
        // bottom shrink with the workspaces, so every card carries the
        // wallpaper the way the real desktop does.
        let layers = layer_map_for_output(output);
        let (above, below): (Vec<_>, Vec<_>) = layers
            .layers()
            .rev()
            .filter_map(|surface| {
                layers
                    .layer_geometry(surface)
                    .map(|geometry| (geometry.loc, surface.clone()))
            })
            .partition(|(_, surface)| matches!(surface.layer(), Layer::Top | Layer::Overlay));
        drop(layers);

        let mut elements = above
            .iter()
            .flat_map(|(location, surface)| {
                surface_elements(
                    surface,
                    renderer,
                    location.to_physical_precise_round(scale),
                    scale,
                )
            })
            .map(PawRenderElements::Cursor)
            .collect::<Vec<_>>();

        if let Some((window, area)) = state.overview_dragged(output) {
            let dragged = constrain_space_element::<_, _, ConstrainedWindowElement, _, _>(
                renderer,
                &window,
                area.loc,
                1.0,
                scale,
                area,
                ConstrainBehavior {
                    reference: ConstrainReference::Geometry,
                    behavior: ConstrainScaleBehavior::Fit,
                    align: ConstrainAlign::CENTER,
                },
            )
            .map(PawRenderElements::Constrained)
            .collect::<Vec<_>>();
            elements.splice(0..0, dragged);
        }
        let shelf_picked = state.shelf_picked();
        let drop_on = state.overview_drop_card(output);
        let backdrop = state.config.overview.backdrop_color;
        let output_name = output.name();

        let mut shadowed = Vec::new();
        let mut shadows = Vec::new();
        for workspace in state.overview_workspaces(output) {
            let card = workspace.card.to_f64().to_physical(scale).to_i32_round();
            // Windows may scroll out past their card's sides, exactly as they do
            // on the real desktop; the band stops them bleeding into the card
            // above or below.
            let band = Rectangle::new(
                (0, card.loc.y).into(),
                (
                    ((f64::from(output_size.w) * scale.x).round() as i32).max(1),
                    card.size.h,
                )
                    .into(),
            );

            if !shelf_picked
                && let Some(selected) = workspace.windows.iter().find(|preview| preview.selected)
            {
                let ring = self.overview_ring(
                    &output_name,
                    overview_screen_rect(selected.geometry, workspace.card, workspace.zoom),
                    workspace.zoom,
                );
                elements.extend(ring.map(PawRenderElements::Shader));
            }
            if drop_on == Some(workspace.workspace) {
                elements.extend(
                    self.drop_ring(&output_name, workspace.card)
                        .map(PawRenderElements::Shader),
                );
            }
            if state.is_new_workspace(output, workspace.workspace) {
                elements.extend(self.new_workspace_label(
                    &output_name,
                    renderer,
                    workspace.card,
                    scale,
                ));
            }

            for preview in &workspace.windows {
                let id = preview.window.id();
                if state.overview_dims(id) {
                    let area =
                        overview_screen_rect(preview.geometry, workspace.card, workspace.zoom)
                            .to_f64()
                            .to_physical(scale)
                            .to_i32_round();
                    if let Some(area) = area.intersection(band) {
                        let dim_id = self
                            .outputs
                            .entry(output_name.clone())
                            .or_default()
                            .overview_dims
                            .entry(id)
                            .or_insert_with(Id::new)
                            .clone();
                        elements.push(PawRenderElements::Solid(SolidColorRenderElement::new(
                            dim_id,
                            area,
                            CommitCounter::default(),
                            backdrop.map(|channel| channel * OVERVIEW_DIM),
                            Kind::Unspecified,
                        )));
                    }
                }
                // A window's surface can reach past its geometry - client-side
                // shadows do exactly that - so it renders from the bounding box
                // origin, the same correction `Space` makes when it maps one.
                let origin = preview.geometry.loc - preview.window.geometry().loc;
                elements.extend(
                    zoomed(
                        surface_elements(
                            &preview.window,
                            renderer,
                            origin.to_physical_precise_round(scale),
                            scale,
                        ),
                        workspace.zoom,
                        card.loc,
                        band,
                        scale,
                    )
                    .map(PawRenderElements::Constrained),
                );
            }

            for (location, surface) in &below {
                elements.extend(
                    zoomed(
                        surface_elements(
                            surface,
                            renderer,
                            location.to_physical_precise_round(scale),
                            scale,
                        ),
                        workspace.zoom,
                        card.loc,
                        card,
                        scale,
                    )
                    .map(PawRenderElements::Constrained),
                );
            }

            let card_id = self
                .outputs
                .entry(output_name.clone())
                .or_default()
                .overview_cards[workspace.workspace]
                .clone();
            elements.push(PawRenderElements::Solid(SolidColorRenderElement::new(
                card_id,
                card,
                CommitCounter::default(),
                OVERVIEW_CARD,
                Kind::Unspecified,
            )));
            // Collected rather than pushed: a shadow reaches past its own card,
            // and drawing them all last keeps one card's shadow from landing on
            // top of the next card's wallpaper.
            shadows.extend(
                self.overview_shadow(&output_name, workspace.workspace, workspace.card)
                    .map(PawRenderElements::Shader),
            );
            shadowed.push(workspace.workspace);
        }
        if let Some(cache) = self.outputs.get_mut(&output_name) {
            if !state.overview_dimming() {
                cache.overview_dims.clear();
            }
            // ponytail: linear lookup, bounded by the workspaces one output shows.
            for (workspace, shadow) in cache.overview_shadows.iter_mut().enumerate() {
                if !shadowed.contains(&workspace) {
                    *shadow = None;
                }
            }
        }
        elements.append(&mut shadows);
        elements
    }

    fn overview_ring(
        &mut self,
        output_name: &str,
        window: Rectangle<i32, Logical>,
        zoom: f64,
    ) -> Option<PixelShaderElement> {
        let radius = (f64::from(self.appearance.corner_radius) * zoom).round() as i32;
        let color = self.appearance.focus_ring_color;
        let program = self.ring_program.as_ref()?;
        let cache = self.outputs.entry(output_name.to_owned()).or_default();
        cached_ring(
            program,
            &mut cache.overview_ring,
            window,
            OVERVIEW_RING_WIDTH,
            radius,
            color,
        )
    }

    fn drop_ring(
        &mut self,
        output_name: &str,
        card: Rectangle<i32, Logical>,
    ) -> Option<PixelShaderElement> {
        let program = self.ring_program.as_ref()?;
        let cache = self.outputs.entry(output_name.to_owned()).or_default();
        cached_ring(
            program,
            &mut cache.drop_ring,
            card,
            OVERVIEW_RING_WIDTH,
            0,
            self.appearance.focus_ring_color,
        )
    }

    /// What it says on the empty card that shows while a window is dragged.
    fn new_workspace_label(
        &mut self,
        output_name: &str,
        renderer: &mut GlesRenderer,
        card: Rectangle<i32, Logical>,
        scale: Scale<f64>,
    ) -> Option<PawRenderElements> {
        let width = 160.min(card.size.w);
        let area = Rectangle::new(
            card.loc + Point::from(((card.size.w - width) / 2, card.size.h / 2 - 16)),
            (width, 32).into(),
        );
        let size = area.size.to_f64().to_physical(scale).to_i32_round();
        let appearance = self.appearance;
        let tab_font = &self.tab_font;
        let cache = self.outputs.entry(output_name.to_owned()).or_default();
        if cache
            .new_workspace
            .as_ref()
            .is_none_or(|(cached, _)| *cached != size)
        {
            let look = BarLook {
                titles: &["New workspace".into()],
                active: 0,
                focused: false,
                buttons: false,
                hovered: None,
                focus_color: appearance.focus_ring_color,
                bar_color: appearance.titlebar_color,
            };
            cache.new_workspace = Some((size, title_buffer(tab_font, size, scale.x as f32, &look)));
        }
        let (_, buffer) = cache.new_workspace.as_ref()?;
        let at = area.loc.to_f64().to_physical(scale);
        MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            at,
            buffer,
            None,
            None,
            None,
            Kind::Unspecified,
        )
        .ok()
        .map(PawRenderElements::Memory)
    }

    fn overview_shadow(
        &mut self,
        output_name: &str,
        workspace: usize,
        card: Rectangle<i32, Logical>,
    ) -> Option<PixelShaderElement> {
        if !self.appearance.overview_shadows {
            return None;
        }
        let spread = ((f64::from(card.size.h) * OVERVIEW_SHADOW_SPREAD).round() as i32).max(1);
        let offset = (f64::from(card.size.h) * OVERVIEW_SHADOW_OFFSET).round() as i32;
        let area = Rectangle::new(
            (card.loc.x - spread, card.loc.y - spread + offset).into(),
            card.size + (spread * 2, spread * 2).into(),
        );
        let program = self.shadow_program.as_ref()?;
        let cache = self.outputs.entry(output_name.to_owned()).or_default();
        Some(cached_shader(
            &mut cache.overview_shadows[workspace],
            card.size.h,
            program,
            area,
            || {
                vec![
                    Uniform::new("corner_radius", 0.0f32),
                    Uniform::new("spread", spread as f32),
                    Uniform::new("shadow_color", OVERVIEW_SHADOW_COLOR),
                    Uniform::new("window_offset", [0.0f32, offset as f32]),
                ]
            },
        ))
    }

    fn focus_ring(
        &mut self,
        state: &Rougarou,
        output: &Output,
        focused_window: Option<Rectangle<i32, Logical>>,
    ) -> Option<PixelShaderElement> {
        let appearance = self.appearance;
        let width = appearance.focus_ring_width;
        if width <= 0
            || state.has_exclusive_keyboard_layer()
            || state.focused_window_is_lone(output)
        {
            return None;
        }
        let mut window = focused_window?;
        window.loc -= state.output_geometry(output)?.loc;
        let area = ring_area(window, width);
        let program = self.ring_program.as_ref()?;
        let ring = self.ring.get_or_insert_with(|| {
            PixelShaderElement::new(
                program.clone(),
                area,
                None,
                1.0,
                ring_uniforms(&appearance, appearance.focus_ring_color),
                Kind::Unspecified,
            )
        });
        ring.resize(area, None);
        Some(ring.clone())
    }
}

fn cached_shader<K: PartialEq>(
    slot: &mut Option<(K, PixelShaderElement)>,
    key: K,
    program: &GlesPixelProgram,
    area: Rectangle<i32, Logical>,
    uniforms: impl FnOnce() -> Vec<Uniform<'static>>,
) -> PixelShaderElement {
    let elem = match slot {
        Some((cached, elem)) if *cached == key => elem,
        slot => {
            let elem = PixelShaderElement::new(
                program.clone(),
                area,
                None,
                1.0,
                uniforms(),
                Kind::Unspecified,
            );
            &mut slot.insert((key, elem)).1
        }
    };
    elem.resize(area, None);
    elem.clone()
}

#[allow(clippy::mutable_key_type)]
fn cached_window_shader(
    map: &mut HashMap<Id, PixelShaderElement>,
    id: &Id,
    program: &GlesPixelProgram,
    area: Rectangle<i32, Logical>,
    uniforms: impl FnOnce() -> Vec<Uniform<'static>>,
) -> Option<PixelShaderElement> {
    let elem = map.entry(id.clone()).or_insert_with(|| {
        PixelShaderElement::new(
            program.clone(),
            area,
            None,
            1.0,
            uniforms(),
            Kind::Unspecified,
        )
    });
    elem.resize(area, None);
    Some(elem.clone())
}

fn window_element(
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

#[allow(clippy::too_many_arguments)]
fn blur_elements(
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

fn layer_visible_over_fullscreen(layer: Layer, interactivity: KeyboardInteractivity) -> bool {
    layer == Layer::Overlay || is_exclusive_keyboard_layer(layer, interactivity)
}

fn compile_shadow(renderer: &mut GlesRenderer) -> Option<GlesPixelProgram> {
    let uniforms = [
        UniformName::new("corner_radius", UniformType::_1f),
        UniformName::new("spread", UniformType::_1f),
        UniformName::new("shadow_color", UniformType::_4f),
        UniformName::new("window_offset", UniformType::_2f),
    ];
    renderer
        .compile_custom_pixel_shader(shadow_shader(), &uniforms)
        .map_err(|error: GlesError| tracing::warn!(?error, "window shadow shader unavailable"))
        .ok()
}

#[derive(Debug, Clone)]
struct BlurPrograms {
    downsample: GlesTexProgram,
    upsample: GlesTexProgram,
}

/// True when a window needs the shader at all. Kept in one place so the "no
/// effects configured" path stays byte-identical to having no shader support.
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

fn window_effects(appearance: &AppearanceConfig) -> bool {
    appearance.corner_radius > 0 || appearance.window_opacity() < 1.0
}

/// Shader inputs placing `element` inside `window`; both are physical and
/// output-relative. Split out so the coordinate maths is testable without a GPU.
fn window_shader_geometry(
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

fn compile_window(renderer: &mut GlesRenderer) -> Option<GlesTexProgram> {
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
    id: Id,
    inner: SpaceElements,
    program: GlesTexProgram,
    elem_size: [f32; 2],
    geo_offset: [f32; 2],
    geo_size: [f32; 2],
    corner_radius: f32,
    opacity: f32,
    opaque_inset: Option<(Rectangle<i32, Physical>, i32)>,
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
        // Must be cleared even when the inner draw failed: the override outlives
        // this call and would otherwise leak onto every later element.
        frame.clear_tex_program_override();
        result
    }
}

fn compile_blur(renderer: &mut GlesRenderer) -> Option<BlurPrograms> {
    let uniforms = [
        UniformName::new("texel_size", UniformType::_2f),
        UniformName::new("offset", UniformType::_1f),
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

fn region_rectangles(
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

fn padded_rectangle(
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

fn blur_parameters(radius: u32) -> (usize, f32) {
    if radius == 0 {
        return (0, 0.0);
    }
    let levels = radius.div_ceil(16).clamp(1, 4) as usize;
    let offset = 0.5 + 1.5 * radius.saturating_sub(1).min(63) as f32 / 63.0;
    (levels, offset)
}

fn pyramid_sizes(size: Size<i32, Buffer>, levels: usize) -> Vec<Size<i32, Buffer>> {
    let mut sizes = Vec::with_capacity(levels + 1);
    sizes.push(size);
    for _ in 0..levels {
        let previous = *sizes.last().unwrap();
        sizes.push(((previous.w / 2).max(1), (previous.h / 2).max(1)).into());
    }
    sizes
}

fn cached_ring(
    program: &GlesPixelProgram,
    slot: &mut Option<((i32, i32), PixelShaderElement)>,
    window: Rectangle<i32, Logical>,
    width: i32,
    radius: i32,
    color: [f32; 4],
) -> Option<PixelShaderElement> {
    Some(cached_shader(
        slot,
        (width, radius),
        program,
        ring_area(window, width),
        || {
            vec![
                Uniform::new("corner_radius", radius as f32),
                Uniform::new("ring_width", width as f32),
                Uniform::new("ring_color", color),
            ]
        },
    ))
}

/// The window rectangle grown by the ring width on every side.
fn ring_area(window: Rectangle<i32, Logical>, width: i32) -> Rectangle<i32, Logical> {
    Rectangle::new(
        (window.loc.x - width, window.loc.y - width).into(),
        window.size + (width * 2, width * 2).into(),
    )
}

fn ring_uniforms(appearance: &AppearanceConfig, color: [f32; 4]) -> Vec<Uniform<'static>> {
    vec![
        Uniform::new("corner_radius", appearance.corner_radius as f32),
        Uniform::new("ring_width", appearance.focus_ring_width as f32),
        Uniform::new("ring_color", color),
    ]
}

/// The window rectangle grown by the shadow radius on every side, then moved by
/// the shadow offset. Everything the shader needs about where the window sits
/// follows from that, which is why the offset is not applied twice.
fn shadow_area(
    window: Rectangle<i32, Logical>,
    appearance: &AppearanceConfig,
) -> Rectangle<i32, Logical> {
    let radius = appearance.effective_shadow_radius();
    Rectangle::new(
        (
            window.loc.x - radius + appearance.shadow_offset_x,
            window.loc.y - radius + appearance.shadow_offset_y,
        )
            .into(),
        window.size + (radius * 2, radius * 2).into(),
    )
}

fn shadow_uniforms(appearance: &AppearanceConfig) -> Vec<Uniform<'static>> {
    vec![
        Uniform::new("corner_radius", appearance.corner_radius as f32),
        Uniform::new("spread", appearance.effective_shadow_radius() as f32),
        Uniform::new("shadow_color", appearance.shadow_color),
        Uniform::new(
            "window_offset",
            [
                appearance.shadow_offset_x as f32,
                appearance.shadow_offset_y as f32,
            ],
        ),
    ]
}

/// Blur rectangles namespace their base id by rectangle index, so window
/// elements namespace down from the top of the range and can never collide.
fn window_namespace(generation: usize) -> usize {
    usize::MAX - generation
}

fn compile_ring(renderer: &mut GlesRenderer) -> Option<GlesPixelProgram> {
    let uniforms = [
        UniformName::new("corner_radius", UniformType::_1f),
        UniformName::new("ring_width", UniformType::_1f),
        UniformName::new("ring_color", UniformType::_4f),
    ];
    renderer
        .compile_custom_pixel_shader(ring_shader(), &uniforms)
        .map_err(|error: GlesError| tracing::warn!(?error, "focus ring shader unavailable"))
        .ok()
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

impl BlurElement {
    fn capture_and_blur(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        dst: Rectangle<i32, Physical>,
        cache: &BlurCache,
    ) -> Result<(), GlesError> {
        let (levels, offset) = blur_parameters(self.radius);
        let buffer_size: Size<i32, Buffer> = (dst.size.w, dst.size.h).into();
        let sizes = pyramid_sizes(buffer_size, levels);
        let mut textures = cache.textures.borrow_mut();

        if textures.len() != sizes.len()
            || textures
                .iter()
                .zip(&sizes)
                .any(|(texture, size)| texture.size() != *size)
        {
            let mut renderer = frame.renderer();
            let mut replacements = Vec::with_capacity(sizes.len());
            for size in &sizes {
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
                &mut smaller[0],
                &self.programs.downsample,
                offset,
            )?;
        }
        for level in (1..textures.len()).rev() {
            let (larger, smaller) = textures.split_at_mut(level);
            render_blur_pass(
                renderer,
                &smaller[0],
                &mut larger[level - 1],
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
    destination: &mut GlesTexture,
    program: &GlesTexProgram,
    offset: f32,
) -> Result<(), GlesError> {
    let source_size = source.size();
    let destination_size = destination.size();
    let output_size: Size<i32, Physical> = (destination_size.w, destination_size.h).into();
    let area = Rectangle::from_size(output_size);
    let mut target = renderer.bind(destination)?;
    let mut frame = renderer.render(&mut target, output_size, Transform::Normal)?;
    frame.render_texture_from_to(
        source,
        Rectangle::from_size(source_size.to_f64()),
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
        ],
    )?;
    let _sync = frame.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests;
