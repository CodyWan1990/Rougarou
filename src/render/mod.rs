mod blur;
mod clip;
mod icons;
mod shaders;
mod titlebar;
mod window;
use blur::*;
use clip::ClippedElement;
use icons::TitleIcon;
pub(crate) use icons::TitleIcons;
use shaders::*;
use titlebar::*;
use window::*;

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

use fontdue::{
    Font, FontSettings,
    layout::{CoordinateSystem, Layout, LayoutSettings, TextStyle, VerticalAlign},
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
    Clipped=ClippedElement,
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

/// What `space_render_elements` gives, but with the windows where a slide between
/// workspaces has them instead of where their space does.
fn sliding_elements(
    renderer: &mut GlesRenderer,
    output: &Output,
    windows: &[(smithay::desktop::Window, Point<i32, Logical>)],
    scale: Scale<f64>,
) -> Vec<SpaceElements> {
    let layers = layer_map_for_output(output);
    let (above, below): (Vec<_>, Vec<_>) = layers
        .layers()
        .rev()
        .filter_map(|surface| Some((surface, layers.layer_geometry(surface)?.loc)))
        .partition(|(surface, _)| matches!(surface.layer(), Layer::Top | Layer::Overlay));
    let mut elements = Vec::new();
    for (surface, at) in above {
        let at = at.to_physical_precise_round(scale);
        elements.extend(
            surface_elements(surface, renderer, at, scale)
                .into_iter()
                .map(SpaceElements::Surface),
        );
    }
    for (window, at) in windows {
        let at = at.to_physical_precise_round(scale);
        elements.extend(
            surface_elements(window, renderer, at, scale)
                .into_iter()
                .map(|element| SpaceElements::Element(element.into())),
        );
    }
    for (surface, at) in below {
        let at = at.to_physical_precise_round(scale);
        elements.extend(
            surface_elements(surface, renderer, at, scale)
                .into_iter()
                .map(SpaceElements::Surface),
        );
    }
    elements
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
    maximized: bool,
    titles: Vec<String>,
    icons: Vec<Option<TitleIcon>>,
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
    /// The namespace of windows drawn through the corner/opacity shader in the last frame.
    pub fn window_namespace(&self) -> usize {
        window_namespace(self.generation)
    }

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
        let space_elements = match state.sliding_windows(output) {
            Some(windows) => sliding_elements(renderer, output, &windows, scale),
            None => space_render_elements(renderer, [space], output, 1.0)?,
        };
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
        let (mut tab_elements, icons) =
            self.title_elements(renderer, state, output, &output_name, scale);
        state.load_title_icons(icons);

        #[allow(clippy::mutable_key_type)]
        let window_states = state.window_render_states(output);
        let cache = self.outputs.entry(output_name).or_default();
        for element in space_elements {
            let window_state = window_states.get(element.id()).copied();
            let root_state = window_state.filter(|window| !window.subsurface);
            let first = elements.len();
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
            // Above its window: some apps paint a little past their own edges.
            elements.extend(tab.map(PawRenderElements::Memory));
            elements.extend(window_element(
                &self.appearance,
                self.window_program.as_ref(),
                self.generation,
                element,
                scale,
                window_state,
            ));
            if focused {
                elements.extend(focus_ring.take().map(PawRenderElements::Shader));
            }
            elements.extend(unfocused_ring.map(PawRenderElements::Shader));
            elements.extend(blur.into_iter().map(PawRenderElements::Blur));
            // Last, so it draws first and everything else lands on top of it.
            elements.extend(shadow.map(PawRenderElements::Shader));
            if let Some(screen) = window_state.and_then(|window| window.clip) {
                let screen = screen.to_f64().to_physical(scale).to_i32_round();
                let sliding = elements.split_off(first);
                elements.extend(sliding.into_iter().filter_map(|element| match element {
                    PawRenderElements::Blur(blur) => {
                        blur.clipped(screen).map(PawRenderElements::Blur)
                    }
                    element => ClippedElement::new(element, screen, scale)
                        .map(PawRenderElements::Clipped),
                }));
            }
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

    /// The titlebars and tab bars on `output`, each paired with the window it sits on,
    /// and the icons they show.
    #[allow(clippy::type_complexity)]
    fn title_elements(
        &mut self,
        renderer: &mut GlesRenderer,
        state: &Rougarou,
        output: &Output,
        output_name: &str,
        scale: Scale<f64>,
    ) -> (
        Vec<(Id, MemoryRenderBufferRenderElement<GlesRenderer>)>,
        Vec<(String, usize)>,
    ) {
        let bars = state.title_bars(output);
        if bars.is_empty() {
            if let Some(cache) = self.outputs.get_mut(output_name) {
                cache.tab_buffers.clear();
            }
            return Default::default();
        }
        let per_output = &mut self
            .outputs
            .entry(output_name.to_owned())
            .or_default()
            .tab_buffers;
        per_output.retain(|id, _| bars.iter().any(|bar| bar.key == *id));
        let mut wanted = Vec::new();
        let elements = bars
            .into_iter()
            .filter_map(|bar| {
                let size = bar.geometry.size.to_f64().to_physical(scale).to_i32_round();
                if size.w <= 0 || size.h <= 0 {
                    return None;
                }
                let side = titlebar::icon_side(size.h);
                let icons = bar
                    .app_ids
                    .iter()
                    .map(|app_id| state.title_icons.get(app_id, side))
                    .collect();
                wanted.extend(bar.app_ids.into_iter().map(|app_id| (app_id, side)));
                let key = BarCacheKey {
                    size,
                    scale: scale.x.to_bits(),
                    active: bar.active,
                    focused: bar.focused,
                    buttons: bar.buttons,
                    hovered: bar.hovered,
                    maximized: bar.maximized,
                    titles: bar.titles,
                    icons,
                    generation: self.generation,
                };
                let make = |key: &BarCacheKey| {
                    title_buffer(
                        &self.tab_font,
                        size,
                        scale.x as f32,
                        &BarLook {
                            titles: &key.titles,
                            icons: &key.icons,
                            active: key.active,
                            focused: key.focused,
                            buttons: key.buttons,
                            hovered: key.hovered,
                            maximized: key.maximized,
                            corner_radius: self.appearance.corner_radius as f32 * scale.x as f32,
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
            .collect();
        (elements, wanted)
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
                icons: &[],
                active: 0,
                focused: false,
                buttons: false,
                hovered: None,
                maximized: false,
                corner_radius: 0.0,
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

#[cfg(test)]
mod tests;
