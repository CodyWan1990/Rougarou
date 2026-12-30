use std::ffi::{CString, c_char, c_void};
use std::path::Path;

type Ptr = *mut c_void;
#[link(name = "cairo")]
unsafe extern "C" {
    fn cairo_image_surface_create_for_data(
        data: *mut u8,
        format: i32,
        w: i32,
        h: i32,
        stride: i32,
    ) -> Ptr;
    fn cairo_image_surface_create(format: i32, width: i32, height: i32) -> Ptr;
    fn cairo_push_group(ctx: Ptr);
    fn cairo_pop_group_to_source(ctx: Ptr);
    fn cairo_save(ctx: Ptr);
    fn cairo_restore(ctx: Ptr);
    fn cairo_translate(ctx: Ptr, x: f64, y: f64);
    fn cairo_rotate(ctx: Ptr, angle: f64);
    fn cairo_paint_with_alpha(ctx: Ptr, alpha: f64);
    fn cairo_surface_destroy(s: Ptr);
    fn cairo_surface_write_to_png(s: Ptr, path: *const c_char) -> i32;
    fn cairo_surface_flush(s: Ptr);
    fn cairo_create(s: Ptr) -> Ptr;
    fn cairo_destroy(c: Ptr);
    fn cairo_set_source_rgba(c: Ptr, r: f64, g: f64, b: f64, a: f64);
    fn cairo_new_path(c: Ptr);
    fn cairo_new_sub_path(c: Ptr);
    fn cairo_arc(c: Ptr, x: f64, y: f64, r: f64, start: f64, end: f64);
    fn cairo_fill(c: Ptr);
    fn cairo_clip(c: Ptr);
    fn cairo_move_to(c: Ptr, x: f64, y: f64);
    fn cairo_line_to(c: Ptr, x: f64, y: f64);
    fn cairo_set_line_cap(c: Ptr, style: i32);
    fn cairo_set_line_join(c: Ptr, style: i32);
    fn cairo_set_line_width(c: Ptr, width: f64);
    fn cairo_stroke(c: Ptr);
    fn cairo_image_surface_create_from_png(path: *const c_char) -> Ptr;
    fn cairo_image_surface_get_data(image: Ptr) -> *const u32;
    fn cairo_image_surface_get_stride(image: Ptr) -> i32;
    fn cairo_image_surface_get_format(image: Ptr) -> i32;
    fn cairo_image_surface_get_width(s: Ptr) -> i32;
    fn cairo_image_surface_get_height(s: Ptr) -> i32;
    fn cairo_set_source_surface(c: Ptr, s: Ptr, x: f64, y: f64);
    fn cairo_scale(c: Ptr, x: f64, y: f64);
    fn cairo_get_matrix(c: Ptr, matrix: *mut [f64; 6]);
    fn cairo_paint(c: Ptr);
    fn cairo_mask_surface(c: Ptr, mask: Ptr, x: f64, y: f64);
    fn cairo_close_path(c: Ptr);
    fn cairo_curve_to(c: Ptr, x1: f64, y1: f64, x2: f64, y2: f64, x: f64, y: f64);
    fn cairo_pattern_create_linear(x0: f64, y0: f64, x1: f64, y1: f64) -> Ptr;
    fn cairo_pattern_add_color_stop_rgba(p: Ptr, at: f64, r: f64, g: f64, b: f64, a: f64);
    fn cairo_pattern_destroy(p: Ptr);
    fn cairo_pattern_create_for_surface(s: Ptr) -> Ptr;
    fn cairo_pattern_set_extend(p: Ptr, mode: i32);
    fn cairo_pattern_set_filter(p: Ptr, filter: i32);
    fn cairo_get_source(c: Ptr) -> Ptr;
    fn cairo_mask(c: Ptr, p: Ptr);
    fn cairo_set_source(c: Ptr, p: Ptr);
    fn cairo_surface_mark_dirty(s: Ptr);
    fn cairo_set_fill_rule(c: Ptr, rule: i32);
    fn cairo_font_options_create() -> Ptr;
    fn cairo_font_options_set_antialias(options: Ptr, mode: i32);
    fn cairo_font_options_destroy(options: Ptr);
}
#[link(name = "pangocairo-1.0")]
#[link(name = "pango-1.0")]
#[link(name = "gobject-2.0")]
unsafe extern "C" {
    fn pango_cairo_create_layout(c: Ptr) -> Ptr;
    fn pango_cairo_font_map_get_default() -> Ptr;
    fn pango_font_map_list_families(map: Ptr, families: *mut *mut Ptr, count: *mut i32);
    fn pango_font_family_get_name(family: Ptr) -> *const c_char;
    pub fn g_free(data: Ptr);
    fn pango_cairo_show_layout(c: Ptr, l: Ptr);
    fn pango_layout_set_text(l: Ptr, s: *const c_char, len: i32);
    fn pango_layout_set_height(l: Ptr, h: i32);
    fn pango_layout_set_width(l: Ptr, w: i32);
    fn pango_layout_set_alignment(l: Ptr, alignment: i32);
    fn pango_layout_set_ellipsize(l: Ptr, mode: i32);
    fn pango_layout_set_single_paragraph_mode(l: Ptr, on: i32);
    fn pango_font_description_free(f: Ptr);
    fn pango_layout_set_font_description(l: Ptr, f: Ptr);
    pub fn g_object_unref(o: Ptr);
    fn g_object_ref(o: Ptr) -> Ptr;
    fn pango_layout_copy(l: Ptr) -> Ptr;
    fn pango_layout_get_context(l: Ptr) -> Ptr;
    fn pango_layout_context_changed(l: Ptr);
    fn pango_layout_get_font_description(l: Ptr) -> Ptr;
    fn pango_context_load_font(context: Ptr, font: Ptr) -> Ptr;
    fn pango_font_get_hb_font(font: Ptr) -> Ptr;
    fn pango_cairo_context_set_font_options(context: Ptr, options: Ptr);
    fn pango_font_description_new() -> Ptr;
    fn pango_font_description_set_family(f: Ptr, family: *const c_char);
    fn pango_font_description_set_weight(f: Ptr, weight: i32);
    fn pango_font_description_set_absolute_size(f: Ptr, size: f64);
    fn pango_layout_get_extents(l: Ptr, ink: *mut Extents, logical: *mut Extents);
    fn pango_layout_set_wrap(l: Ptr, mode: i32);
    fn pango_layout_get_baseline(l: Ptr) -> i32;
    fn pango_layout_get_line_readonly(l: Ptr, line: i32) -> Ptr;
    fn pango_cairo_show_layout_line(c: Ptr, line: Ptr);
}

#[repr(C)]
#[derive(Default)]
struct Extents {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

/// Top-left, top-right, bottom-right, bottom-left.
pub type Radii = [f64; 4];
/// x, y, width, height.
pub type Rect = [f64; 4];

#[derive(Clone, Copy)]
pub struct Font<'a> {
    pub family: &'a str,
    pub size: f64,
    pub weight: i32,
}

/// One measured line of text. The box centres the cap height, as the original's labels do.
pub struct Line {
    layout: Ptr,
    baseline: f64,
    /// More than one line, drawn as a paragraph.
    wrapped: bool,
    pub w: f64,
    pub h: f64,
}

impl Line {
    /// Shortens the middle of a text that does not fit, not its end.
    pub fn middle(&self) -> Self {
        let own = self.own();
        unsafe {
            pango_layout_set_ellipsize(own.layout, 2);
        }
        own
    }

    /// The same text in a layout of its own: the kept ones are shared, so they must not change.
    fn own(&self) -> Self {
        Self {
            // SAFETY: a line always holds a live layout.
            layout: unsafe { pango_layout_copy(self.layout) },
            ..*self
        }
    }
}

impl Clone for Line {
    fn clone(&self) -> Self {
        Self {
            // SAFETY: a line always holds a live layout.
            layout: unsafe { g_object_ref(self.layout) },
            ..*self
        }
    }
}

/// Everything the shape of a text depends on.
#[derive(PartialEq, Eq, Hash)]
struct Shaped {
    family: String,
    text: String,
    weight: i32,
    /// Lines at most, or none for a single one.
    rows: Option<i32>,
    /// Size, scale, width and the drawing matrix, which decides the hinting.
    numbers: [u64; 7],
}

impl Drop for Line {
    fn drop(&mut self) {
        unsafe { g_object_unref(self.layout) }
    }
}

/// Covers a rounded rectangle with whole-pixel boxes, for input and blur regions.
pub fn inside([x, y, w, h]: Rect, px: f64, py: f64) -> bool {
    px >= x && px < x + w && py >= y && py < y + h
}

pub fn rounded_rows([x, y, w, h]: Rect, radii: Radii) -> Vec<[i32; 4]> {
    let [tl, tr, br, bl] = radii.map(|r| r.min(w / 2.).min(h / 2.).max(0.));
    let inset = |r: f64, from: f64| {
        if from < r {
            r - (r * r - (r - from).powi(2)).sqrt()
        } else {
            0.
        }
    };
    let mut rows: Vec<[i32; 4]> = vec![];
    for row in 0..h.round() as i32 {
        let (top, bottom) = (f64::from(row) + 0.5, h - f64::from(row) - 0.5);
        let left = inset(tl, top).max(inset(bl, bottom)).round();
        let right = inset(tr, top).max(inset(br, bottom)).round();
        let next = [
            (x + left).round() as i32,
            y.round() as i32 + row,
            (w - left - right).round() as i32,
            1,
        ];
        match rows.last_mut() {
            Some(last) if last[0] == next[0] && last[2] == next[2] => last[3] += 1,
            _ => rows.push(next),
        }
    }
    rows
}

/// Signed distance to a rounded rectangle at the origin.
fn distance(x: f64, y: f64, w: f64, h: f64, r: Radii) -> f64 {
    let (cx, cy) = (x - w / 2., y - h / 2.);
    let r = match (cx < 0., cy < 0.) {
        (true, true) => r[0],
        (false, true) => r[1],
        (false, false) => r[2],
        _ => r[3],
    };
    let (qx, qy) = (cx.abs() - w / 2. + r, cy.abs() - h / 2. + r);
    qx.max(0.).hypot(qy.max(0.)) + qx.max(qy).min(0.) - r
}

struct Shadow {
    key: [u64; 10],
    w: i32,
    h: i32,
    stride: i32,
    pixels: Vec<u8>,
}
thread_local! {
    static SHADOWS: std::cell::RefCell<std::collections::VecDeque<Shadow>> = const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
}

#[repr(C)]
struct Viewport {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[link(name = "harfbuzz")]
unsafe extern "C" {
    fn hb_ot_metrics_get_position_with_fallback(font: Ptr, tag: u32, position: *mut i32);
}

#[link(name = "rsvg-2")]
unsafe extern "C" {
    fn rsvg_handle_new_from_file(path: *const c_char, error: *mut Ptr) -> Ptr;
    fn rsvg_handle_render_document(
        handle: Ptr,
        ctx: Ptr,
        viewport: *const Viewport,
        error: *mut Ptr,
    ) -> i32;
}

pub fn png_pixels(file: &std::ffi::CStr) -> Option<super::wallpaper::Image> {
    use std::os::unix::ffi::OsStrExt;
    if !super::wallpaper::png_header_valid(Path::new(std::ffi::OsStr::from_bytes(file.to_bytes())))
    {
        return None;
    }
    unsafe {
        let mut image = Icon(cairo_image_surface_create_from_png(file.as_ptr()));
        let (w, h) = (
            cairo_image_surface_get_width(image.0),
            cairo_image_surface_get_height(image.0),
        );
        if w > 0
            && h > 0
            && i64::from(w) * i64::from(h) <= 40_000_000
            && !matches!(cairo_image_surface_get_format(image.0), 0 | 1)
        {
            // Deeper formats, such as 16-bit colour, are reduced to the usual one.
            let plain = Icon(cairo_image_surface_create(0, w, h));
            let ctx = cairo_create(plain.0);
            cairo_set_source_surface(ctx, image.0, 0., 0.);
            cairo_paint(ctx);
            cairo_destroy(ctx);
            image = plain;
        }
        if w <= 0
            || h <= 0
            || i64::from(w) * i64::from(h) > 40_000_000
            || cairo_image_surface_get_stride(image.0) != 4 * w
        {
            return None;
        }
        cairo_surface_flush(image.0);
        let ptr = cairo_image_surface_get_data(image.0);
        if ptr.is_null() {
            return None;
        }
        let mut pixels = std::slice::from_raw_parts(ptr, (w * h) as usize).to_vec();
        if cairo_image_surface_get_format(image.0) == 1 {
            for p in &mut pixels {
                *p |= 0xff000000;
            }
        }
        Some(super::wallpaper::Image { pixels, w, h })
    }
}

pub struct Icon(Ptr);

impl Icon {
    pub fn from_image(image: &super::wallpaper::Image) -> Option<Self> {
        let (Ok(w), Ok(h)) = (usize::try_from(image.w), usize::try_from(image.h)) else {
            return None;
        };
        let expected = w.checked_mul(h)?;
        if expected == 0 || image.pixels.len() != expected {
            return None;
        }
        // SAFETY: dimensions are validated positive and checked against `image.pixels.len()`;
        // stride is verified to equal `image.w * 4` before copying.
        unsafe {
            let surface = Self(cairo_image_surface_create(0, image.w, image.h));
            let data = cairo_image_surface_get_data(surface.0).cast_mut();
            let stride = cairo_image_surface_get_stride(surface.0);
            if data.is_null() || stride != image.w.checked_mul(4)? {
                return None;
            }
            std::ptr::copy_nonoverlapping(image.pixels.as_ptr(), data.cast(), image.pixels.len());
            cairo_surface_mark_dirty(surface.0);
            Some(surface)
        }
    }

    pub fn size(&self) -> (i32, i32) {
        unsafe {
            (
                cairo_image_surface_get_width(self.0),
                cairo_image_surface_get_height(self.0),
            )
        }
    }

    pub fn load(path: &Path) -> Option<Self> {
        if !path.is_file() {
            return None;
        }
        let file = CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
        // Rasterize each visible SVG once, at double the largest standard dock size.
        unsafe {
            let surface = match path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
            {
                "png" => {
                    if !super::wallpaper::png_header_valid(path) {
                        return None;
                    }
                    Self(cairo_image_surface_create_from_png(file.as_ptr()))
                }
                "svg" => {
                    let handle = rsvg_handle_new_from_file(file.as_ptr(), std::ptr::null_mut());
                    if handle.is_null() {
                        return None;
                    }
                    let image = Self(cairo_image_surface_create(0, 96, 96));
                    let ctx = cairo_create(image.0);
                    let viewport = Viewport {
                        x: 0.,
                        y: 0.,
                        width: 96.,
                        height: 96.,
                    };
                    let ok =
                        rsvg_handle_render_document(handle, ctx, &viewport, std::ptr::null_mut());
                    cairo_destroy(ctx);
                    g_object_unref(handle);
                    if ok == 0 {
                        return None;
                    }
                    image
                }
                _ => Self::from_image(&super::wallpaper::Image::load(path)?)?,
            };
            (cairo_image_surface_get_width(surface.0) > 0
                && cairo_image_surface_get_height(surface.0) > 0)
                .then_some(surface)
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        unsafe { cairo_surface_destroy(self.0) }
    }
}

/// Runs `draw` with a decoded image file, keeping recent ones until they change on disk.
pub fn with_image<R>(path: &Path, draw: impl FnOnce(&Icon) -> R) -> Option<R> {
    struct Entry {
        path: std::path::PathBuf,
        modified: Option<std::time::SystemTime>,
        checked: std::time::Instant,
        bytes: usize,
        icon: Option<Icon>,
    }
    const MAX_ENTRIES: usize = 64;
    const MAX_BYTES: usize = 32 * 1024 * 1024;
    const STAT_TTL: std::time::Duration = std::time::Duration::from_secs(1);
    thread_local! { static IMAGES: std::cell::RefCell<Vec<Entry>> = const { std::cell::RefCell::new(vec![]) }; }
    let now = std::time::Instant::now();
    IMAGES.with_borrow_mut(|cache| {
        if let Some(pos) = cache.iter().position(|e| e.path == path) {
            let fresh = now.saturating_duration_since(cache[pos].checked) < STAT_TTL;
            let same = fresh || {
                let modified = path.metadata().and_then(|m| m.modified()).ok();
                cache[pos].checked = now;
                cache[pos].modified == modified
            };
            if same {
                let entry = cache.remove(pos);
                cache.push(entry);
                return cache.last()?.icon.as_ref().map(draw);
            }
            cache.remove(pos);
        }
        let modified = path.metadata().and_then(|m| m.modified()).ok();
        let icon = Icon::load(path);
        let bytes = icon
            .as_ref()
            .map_or(0, |i| {
                let (w, h) = i.size();
                (w.max(0) as usize) * (h.max(0) as usize) * 4
            });
        cache.push(Entry {
            path: path.into(),
            modified,
            checked: now,
            bytes,
            icon,
        });
        let mut total: usize = cache.iter().map(|e| e.bytes).sum();
        while cache.len() > 1 && (cache.len() > MAX_ENTRIES || total > MAX_BYTES) {
            total = total.saturating_sub(cache.remove(0).bytes);
        }
        cache.last()?.icon.as_ref().map(draw)
    })
}

/// What is painted outside a picture. An enlarged one needs its edge continued to be solid up to the end.
#[derive(Clone, Copy)]
pub enum Beyond {
    Nothing = 0,
    Repeat = 1,
    Edge = 3,
}

pub struct Canvas {
    ctx: Ptr,
    surface: Ptr,
    pub scale: f64,
    pub w: i32,
    pub h: i32,
    /// Whether this pass only finds out how much room things take.
    pub measuring: std::cell::Cell<bool>,
    /// Set before a password is shown as typed, so its shaped text is not kept.
    pub private: std::cell::Cell<bool>,
    /// The bar style that highlights are drawn in here.
    pub skin: std::cell::Cell<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    Select,
    Pen,
    Arrow,
    Rectangle,
    Marker,
}

impl Tool {
    /// Whether it follows the pointer, instead of joining two points.
    pub fn free(self) -> bool {
        matches!(self, Tool::Pen | Tool::Marker)
    }
}

/// Something drawn on a screenshot. It has at least one point.
#[derive(Clone, Debug)]
pub struct Shape {
    pub tool: Tool,
    pub color: u32,
    pub points: Vec<(f64, f64)>,
}

fn ink(ctx: Ptr, shapes: &[Shape]) {
    const HEAD: f64 = 16.;
    for Shape {
        tool,
        color,
        points,
    } in shapes
    {
        let (Some(&(ax, ay)), Some(&(bx, by))) = (points.first(), points.last()) else {
            continue;
        };
        let channel = |shift: u32| f64::from(color >> shift & 255) / 255.;
        unsafe {
            cairo_save(ctx);
            cairo_set_line_cap(ctx, 1);
            cairo_set_line_join(ctx, 1);
            cairo_set_line_width(ctx, if *tool == Tool::Marker { 18. } else { 3. });
            cairo_set_source_rgba(
                ctx,
                channel(16),
                channel(8),
                channel(0),
                if *tool == Tool::Marker { 0.35 } else { 1. },
            );
            cairo_new_path(ctx);
            match tool {
                Tool::Rectangle => {
                    for (x, y) in [(ax, ay), (bx, ay), (bx, by), (ax, by)] {
                        cairo_line_to(ctx, x, y);
                    }
                    cairo_close_path(ctx);
                    cairo_stroke(ctx);
                }
                Tool::Arrow => {
                    let angle = (by - ay).atan2(bx - ax);
                    let back = |length: f64, turn: f64| {
                        (
                            bx - length * (angle + turn).cos(),
                            by - length * (angle + turn).sin(),
                        )
                    };
                    let neck = back(HEAD * 0.8, 0.);
                    cairo_move_to(ctx, ax, ay);
                    cairo_line_to(ctx, neck.0, neck.1);
                    cairo_stroke(ctx);
                    for (x, y) in [(bx, by), back(HEAD, -0.45), back(HEAD, 0.45)] {
                        cairo_line_to(ctx, x, y);
                    }
                    cairo_close_path(ctx);
                    cairo_fill(ctx);
                }
                _ => {
                    cairo_move_to(ctx, ax, ay);
                    for &(x, y) in points {
                        cairo_line_to(ctx, x, y);
                    }
                    cairo_stroke(ctx);
                }
            }
            cairo_restore(ctx);
        }
    }
}

pub fn ink_crop(
    image: &mut super::wallpaper::Image,
    offset: (i32, i32),
    scale: (f64, f64),
    shapes: &[Shape],
) {
    if shapes.is_empty() {
        return;
    }
    assert!(
        image.w > 0 && image.h > 0 && image.pixels.len() == image.w as usize * image.h as usize
    );
    unsafe {
        let surface = cairo_image_surface_create_for_data(
            image.pixels.as_mut_ptr().cast(),
            0,
            image.w,
            image.h,
            image.w * 4,
        );
        let ctx = cairo_create(surface);
        cairo_translate(ctx, -f64::from(offset.0), -f64::from(offset.1));
        cairo_scale(ctx, scale.0, scale.1);
        ink(ctx, shapes);
        cairo_destroy(ctx);
        cairo_surface_flush(surface);
        cairo_surface_destroy(surface);
    }
}

/// The font families installed.
pub fn families() -> Vec<String> {
    let mut names = vec!["sans-serif".to_string()];
    // SAFETY: `pango_font_map_list_families` allocates an array of `count` family pointers freed with `g_free`.
    unsafe {
        let (mut list, mut count) = (std::ptr::null_mut(), 0);
        pango_font_map_list_families(pango_cairo_font_map_get_default(), &mut list, &mut count);
        if !list.is_null() && count > 0 {
            for i in 0..count as usize {
                let family = *list.add(i);
                if family.is_null() {
                    continue;
                }
                let raw = pango_font_family_get_name(family);
                if !raw.is_null() {
                    names.push(std::ffi::CStr::from_ptr(raw).to_string_lossy().into_owned());
                }
            }
        }
        if !list.is_null() {
            g_free(list.cast());
        }
    }
    names[1..].sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

impl Canvas {
    pub fn ink(&self, shapes: &[Shape]) {
        ink(self.ctx, shapes);
    }

    // Keep the Wayland buffer borrowed until Cairo has released its last reference.
    pub fn paint(
        data: &mut [u8],
        w: i32,
        h: i32,
        scale: impl Into<f64>,
        draw: impl FnOnce(&mut Self),
    ) {
        let scale = scale.into();
        assert!(w > 0 && h > 0 && scale > 0. && data.len() >= w as usize * h as usize * 4);
        data.fill(0);
        unsafe {
            let surface = cairo_image_surface_create_for_data(data.as_mut_ptr(), 0, w, h, w * 4);
            let ctx = cairo_create(surface);
            cairo_scale(ctx, scale, scale);
            let mut canvas = Self {
                ctx,
                surface,
                scale,
                w: (w as f64 / scale).round() as i32,
                h: (h as f64 / scale).round() as i32,
                measuring: false.into(),
                private: false.into(),
                skin: "none".into(),
            };
            draw(&mut canvas);
        }
    }
    fn color(&self, color: u32) {
        let channel = |shift: u32| ((color >> shift) & 255) as f64 / 255.;
        unsafe { cairo_set_source_rgba(self.ctx, channel(16), channel(8), channel(0), channel(24)) }
    }
    fn outline(&self, [x, y, w, h]: Rect, r: Radii) {
        let q = std::f64::consts::FRAC_PI_2;
        let [tl, tr, br, bl] = r.map(|r| r.min(w / 2.).min(h / 2.).max(0.));
        unsafe {
            // Otherwise a second outline would be joined to the first.
            cairo_new_sub_path(self.ctx);
            for (i, (cx, cy, r)) in [
                (x + w - tr, y + tr, tr),
                (x + w - br, y + h - br, br),
                (x + bl, y + h - bl, bl),
                (x + tl, y + tl, tl),
            ]
            .into_iter()
            .enumerate()
            {
                cairo_arc(self.ctx, cx, cy, r, (i as f64 - 1.) * q, i as f64 * q);
            }
            cairo_close_path(self.ctx);
        }
    }

    pub fn fill(&self, rect: Rect, radii: Radii, color: u32) {
        if color >> 24 == 0 || rect[2] <= 0. || rect[3] <= 0. {
            return;
        }
        self.color(color);
        unsafe {
            cairo_new_path(self.ctx);
        }
        self.outline(rect, radii);
        unsafe {
            cairo_fill(self.ctx);
        }
    }

    /// A panel growing out of a bar on `edge`: its corners there curve outwards to meet the bar.
    pub fn attached(&self, [x, y, w, h]: Rect, r: f64, edge: super::look::Edge, color: u32) {
        use super::look::Edge;
        let (along, away) = if edge.vertical() { (h, w) } else { (w, h) };
        let r = r.min(along / 2.).min(away / 2.).max(0.);
        // `u` runs along the bar and `v` away from it.
        let at = |u: f64, v: f64| match edge {
            Edge::Top => (x + u, y + v),
            Edge::Bottom => (x + u, y + h - v),
            Edge::Left => (x + v, y + u),
            Edge::Right => (x + w - v, y + u),
        };
        let k = r * 0.5523;
        self.color(color);
        unsafe {
            cairo_new_path(self.ctx);
            let line = |u, v| {
                let (x, y) = at(u, v);
                cairo_line_to(self.ctx, x, y);
            };
            let curve = |a: (f64, f64), b: (f64, f64), to: (f64, f64)| {
                let (a, b, to) = (at(a.0, a.1), at(b.0, b.1), at(to.0, to.1));
                cairo_curve_to(self.ctx, a.0, a.1, b.0, b.1, to.0, to.1);
            };
            line(-r, 0.);
            curve((k - r, 0.), (0., r - k), (0., r));
            line(0., away - r);
            curve((0., away - r + k), (r - k, away), (r, away));
            line(along - r, away);
            curve(
                (along - r + k, away),
                (along, away - r + k),
                (along, away - r),
            );
            line(along, r);
            curve((along, r - k), (along + r - k, 0.), (along + r, 0.));
            cairo_close_path(self.ctx);
            cairo_fill(self.ctx);
        }
    }

    /// Fills a rectangle with colours at positions 0 to 1, left to right or top to bottom.
    pub fn gradient(&self, rect: Rect, radii: Radii, down: bool, stops: &[(f64, u32)]) {
        let [x, y, w, h] = rect;
        if w <= 0. || h <= 0. {
            return;
        }
        unsafe {
            let pattern = cairo_pattern_create_linear(
                x,
                y,
                if down { x } else { x + w },
                if down { y + h } else { y },
            );
            for &(at, color) in stops {
                let channel = |shift: u32| f64::from((color >> shift) & 255) / 255.;
                cairo_pattern_add_color_stop_rgba(
                    pattern,
                    at,
                    channel(16),
                    channel(8),
                    channel(0),
                    channel(24),
                );
            }
            cairo_set_source(self.ctx, pattern);
            cairo_new_path(self.ctx);
            self.outline(rect, radii);
            cairo_fill(self.ctx);
            cairo_pattern_destroy(pattern);
        }
    }

    /// Part of a circle's outline, from the top clockwise. `r` is its outer radius.
    pub fn ring(&self, x: f64, y: f64, r: f64, width: f64, part: f64, color: u32) {
        let from = -std::f64::consts::FRAC_PI_2;
        self.color(color);
        unsafe {
            cairo_new_path(self.ctx);
            cairo_set_line_cap(self.ctx, 0);
            cairo_set_line_width(self.ctx, width);
            cairo_arc(
                self.ctx,
                x,
                y,
                r - width / 2.,
                from,
                from + std::f64::consts::TAU * part.clamp(0., 1.),
            );
            cairo_stroke(self.ctx);
        }
    }

    /// A line through `points`, with a fill fading out towards `base`.
    pub fn plot(&self, points: &[(f64, f64)], base: f64, width: f64, color: u32) {
        let (Some(first), Some(last)) = (points.first(), points.last()) else {
            return;
        };
        let top = points.iter().fold(base, |top, p| top.min(p.1));
        unsafe {
            cairo_save(self.ctx);
            cairo_new_path(self.ctx);
            cairo_move_to(self.ctx, first.0, base);
            for p in points {
                cairo_line_to(self.ctx, p.0, p.1);
            }
            cairo_line_to(self.ctx, last.0, base);
            cairo_close_path(self.ctx);
            cairo_clip(self.ctx);
            self.gradient(
                [first.0, top, last.0 - first.0, base - top],
                [0.; 4],
                true,
                &[
                    (0., super::style::alpha(color, 0.15)),
                    (1., super::style::alpha(color, 0.)),
                ],
            );
            cairo_restore(self.ctx);
            self.color(color);
            cairo_set_line_width(self.ctx, width);
            cairo_set_line_join(self.ctx, 1);
            cairo_new_path(self.ctx);
            for p in points {
                cairo_line_to(self.ctx, p.0, p.1);
            }
            cairo_stroke(self.ctx);
        }
    }

    /// An outline drawn inside the shape.
    pub fn border(&self, rect: Rect, radii: Radii, width: f64, color: u32) {
        let [x, y, w, h] = rect;
        if width <= 0. || color >> 24 == 0 || w <= 0. || h <= 0. {
            return;
        }
        self.color(color);
        unsafe {
            cairo_new_path(self.ctx);
        }
        self.outline(rect, radii);
        if w > 2. * width && h > 2. * width {
            self.outline(
                [x + width, y + width, w - 2. * width, h - 2. * width],
                radii.map(|r| r - width),
            );
        }
        unsafe {
            cairo_set_fill_rule(self.ctx, 1);
            cairo_fill(self.ctx);
            cairo_set_fill_rule(self.ctx, 0);
        }
    }

    /// A soft shadow around the shape and never underneath it, so translucent surfaces stay clean.
    pub fn shadow(
        &self,
        [x, y, w, h]: Rect,
        radii: Radii,
        size: f64,
        offset: (f64, f64),
        color: u32,
    ) {
        if size <= 0. || color >> 24 == 0 || w <= 0. || h <= 0. {
            return;
        }
        let s = self.scale;
        let pad = size + 2.;
        let key = [
            w, h, radii[0], radii[1], radii[2], radii[3], size, offset.0, offset.1, s,
        ]
        .map(f64::to_bits);
        SHADOWS.with_borrow_mut(|cache| {
            if let Some(pos) = cache.iter().position(|entry| entry.key == key) {
                if pos > 0
                    && let Some(item) = cache.remove(pos)
                {
                    cache.push_front(item);
                }
            } else {
                let (pw, ph) = (
                    ((w + 2. * pad) * s).ceil() as i32,
                    ((h + 2. * pad) * s).ceil() as i32,
                );
                // Cairo requires A8 row stride to be a multiple of 4 bytes.
                let stride = (pw + 3) & !3;
                let mut pixels = vec![0u8; stride as usize * ph as usize];
                let step = |from: f64, to: f64, v: f64| {
                    let t = ((v - from) / (to - from)).clamp(0., 1.);
                    t * t * (3. - 2. * t)
                };
                for row in 0..ph as usize {
                    let py = (row as f64 + 0.5) / s - pad;
                    let base = row * stride as usize;
                    for col in 0..pw as usize {
                        // Local to the shifted shape; the shape itself sits at -offset.
                        let px = (col as f64 + 0.5) / s - pad;
                        let hole = step(
                            -0.85,
                            0.85,
                            distance(px + offset.0, py + offset.1, w, h, radii),
                        );
                        if hole > 0. {
                            let cover = 1. - step(-size, size, distance(px, py, w, h, radii));
                            pixels[base + col] = (cover * hole * 255.).round() as u8;
                        }
                    }
                }
                cache.push_front(Shadow {
                    key,
                    w: pw,
                    h: ph,
                    stride,
                    pixels,
                });
                const MAX_SHADOW_BYTES: usize = 16 * 1024 * 1024;
                let mut total: usize = cache.iter().map(|e| e.pixels.len()).sum();
                while cache.len() > 1 && (cache.len() > 32 || total > MAX_SHADOW_BYTES) {
                    if let Some(dropped) = cache.pop_back() {
                        total = total.saturating_sub(dropped.pixels.len());
                    }
                }
            }
            let Some(entry) = cache.front_mut() else {
                return;
            };
            // SAFETY: the A8 mask borrows the cached bytes only until it is destroyed below.
            unsafe {
                const CAIRO_FORMAT_A8: i32 = 2;
                let mask = cairo_image_surface_create_for_data(
                    entry.pixels.as_mut_ptr(),
                    CAIRO_FORMAT_A8,
                    entry.w,
                    entry.h,
                    entry.stride,
                );
                cairo_save(self.ctx);
                cairo_scale(self.ctx, 1. / s, 1. / s);
                self.color(color);
                cairo_mask_surface(
                    self.ctx,
                    mask,
                    ((x + offset.0 - pad) * s).round(),
                    ((y + offset.1 - pad) * s).round(),
                );
                cairo_restore(self.ctx);
                cairo_surface_destroy(mask);
            }
        });
    }

    fn layout(&self, font: Font, text: &str, max: Option<f64>) -> Ptr {
        let family = CString::new(font.family).unwrap_or_default();
        // Laid out in device pixels, so hinting matches what gets painted at any scale.
        unsafe {
            cairo_save(self.ctx);
            cairo_scale(self.ctx, 1. / self.scale, 1. / self.scale);
            let layout = pango_cairo_create_layout(self.ctx);
            let options = cairo_font_options_create();
            cairo_font_options_set_antialias(options, 2);
            pango_cairo_context_set_font_options(pango_layout_get_context(layout), options);
            cairo_font_options_destroy(options);
            pango_layout_context_changed(layout);
            let desc = pango_font_description_new();
            pango_font_description_set_family(desc, family.as_ptr());
            pango_font_description_set_weight(desc, font.weight);
            pango_font_description_set_absolute_size(
                desc,
                (font.size * self.scale).max(1.) * 1024.,
            );
            pango_layout_set_font_description(layout, desc);
            pango_font_description_free(desc);
            pango_layout_set_single_paragraph_mode(layout, 1);
            if let Some(max) = max {
                pango_layout_set_width(layout, (max.max(0.) * self.scale * 1024.) as i32);
                pango_layout_set_ellipsize(layout, 3);
            }
            pango_layout_set_text(
                layout,
                text.as_ptr().cast(),
                i32::try_from(text.len()).unwrap_or(i32::MAX),
            );
            cairo_restore(self.ctx);
            layout
        }
    }

    /// How far a layout's font may draw above and below the baseline, in Pango units.
    fn reach(layout: Ptr) -> Option<(f64, f64)> {
        // SAFETY: the description belongs to the layout, and the HarfBuzz font to the loaded one.
        unsafe {
            let desc = pango_layout_get_font_description(layout);
            if desc.is_null() {
                return None;
            }
            let loaded = pango_context_load_font(pango_layout_get_context(layout), desc);
            if loaded.is_null() {
                return None;
            }
            let shape = pango_font_get_hb_font(loaded);
            if shape.is_null() {
                g_object_unref(loaded);
                return None;
            }
            let (mut up, mut down) = (0, 0);
            hb_ot_metrics_get_position_with_fallback(shape, u32::from_be_bytes(*b"hcla"), &mut up);
            hb_ot_metrics_get_position_with_fallback(
                shape,
                u32::from_be_bytes(*b"hcld"),
                &mut down,
            );
            g_object_unref(loaded);
            Some((f64::from(up.abs()), f64::from(down.abs())))
        }
    }

    /// Cached per-font metrics: `(cap_ink_h, reach_up_down)` in Pango units.
    fn font_metrics(&self, font: Font) -> (i32, Option<(f64, f64)>) {
        type Key = (String, u64, i32, u64);
        type Val = (i32, Option<(f64, f64)>);
        thread_local! { static METRICS: std::cell::RefCell<std::collections::HashMap<Key, Val>> = std::cell::RefCell::new(std::collections::HashMap::new()); }
        let key = (
            font.family.to_owned(),
            font.size.to_bits(),
            font.weight,
            self.scale.to_bits(),
        );
        METRICS.with_borrow_mut(|cache| {
            if let Some(&val) = cache.get(&key) {
                return val;
            }
            let cap = self.layout(font, "H", None);
            let mut ink = Extents::default();
            let reach = Self::reach(cap);
            // SAFETY: `cap` is a valid PangoLayout created above.
            unsafe {
                pango_layout_get_extents(cap, &mut ink, std::ptr::null_mut());
                g_object_unref(cap);
            }
            let val = (ink.h, reach);
            if cache.len() >= 128 {
                cache.clear();
            }
            cache.insert(key, val);
            val
        })
    }

    /// The height a font reserves for a line, whatever the text.
    pub fn height(&self, font: Font) -> f64 {
        let (_, reach) = self.font_metrics(font);
        reach
            .map_or(font.size * 1.32, |(up, down)| {
                (up + down) / 1024. / self.scale
            })
            .round()
    }

    /// Shaping a text costs far more than drawing it, and most texts are the same every frame.
    fn shaped(
        &self,
        font: Font,
        text: &str,
        (max, rows): (Option<f64>, Option<i32>),
        measure: impl FnOnce() -> Line,
    ) -> Line {
        if self.private.get() {
            return measure();
        }
        thread_local! { static LINES: std::cell::RefCell<std::collections::HashMap<Shaped, Line>> = std::cell::RefCell::default(); }
        let mut matrix = [0.; 6];
        // SAFETY: cairo_matrix_t is six doubles: xx, yx, xy, yy, x0, y0.
        unsafe { cairo_get_matrix(self.ctx, &mut matrix) };
        let [xx, yx, xy, yy, ..] = matrix;
        let key = Shaped {
            family: font.family.into(),
            text: text.into(),
            weight: font.weight,
            rows,
            numbers: [font.size, self.scale, max.unwrap_or(-1.), xx, yx, xy, yy].map(f64::to_bits),
        };
        if let Some(line) = LINES.with_borrow(|lines| lines.get(&key).cloned()) {
            return line;
        }
        let line = measure();
        LINES.with_borrow_mut(|lines| {
            if lines.len() >= 1024 {
                lines.clear();
            }
            lines.insert(key, line.clone());
        });
        line
    }

    /// Measures a single line, ellipsized to `max` when given.
    pub fn line(&self, font: Font, text: &str, max: Option<f64>) -> Line {
        let max = max.map(|max| max.max(0.));
        self.shaped(font, text, (max, None), || self.measure(font, text, max))
    }

    fn measure(&self, font: Font, text: &str, max: Option<f64>) -> Line {
        let (cap_ink_h, reach) = self.font_metrics(font);
        let mut logical = Extents::default();
        let unit = 1024. * self.scale;
        let layout = self.layout(font, text, max);
        unsafe {
            pango_layout_get_extents(layout, std::ptr::null_mut(), &mut logical);
        }
        let above = f64::from(unsafe { pango_layout_get_baseline(layout) } - logical.y);
        let below = f64::from(logical.h) - above;
        let (up, down) = reach.unwrap_or_default();
        let h = ((above.max(up) + below.max(down)) / unit).round();
        Line {
            layout,
            w: (f64::from(logical.w) / unit).ceil(),
            h,
            baseline: (h + f64::from(cap_ink_h) / unit) / 2.,
            wrapped: false,
        }
    }

    /// Measures text wrapped to `width`, keeping at most `rows` lines.
    pub fn block(&self, font: Font, text: &str, width: f64, rows: i32) -> Line {
        let width = width.max(0.);
        self.shaped(font, text, (Some(width), Some(rows)), || {
            self.measure_block(font, text, width, rows)
        })
    }

    fn measure_block(&self, font: Font, text: &str, width: f64, rows: i32) -> Line {
        let one = self.line(font, "H", None);
        let layout = self.layout(font, text, Some(width));
        let mut logical = Extents::default();
        unsafe {
            pango_layout_set_single_paragraph_mode(layout, 0);
            pango_layout_set_wrap(layout, 2);
            pango_layout_set_height(layout, -rows);
            pango_layout_get_extents(layout, std::ptr::null_mut(), &mut logical);
            let unit = 1024. * self.scale;
            // Shifted so the first line sits where a single line would.
            let baseline = one.baseline - f64::from(pango_layout_get_baseline(layout)) / unit;
            Line {
                layout,
                w: (f64::from(logical.w) / unit).ceil(),
                h: (f64::from(logical.h) / unit).round().max(one.h),
                baseline,
                wrapped: true,
            }
        }
    }

    /// A block with each of its lines centred in `width`.
    pub fn centred(&self, block: &Line, x: f64, y: f64, width: f64, color: u32) {
        let block = block.own();
        unsafe {
            pango_layout_set_alignment(block.layout, 1);
            pango_layout_set_width(block.layout, (width * self.scale * 1024.) as i32);
        }
        self.write(&block, x, y, color);
    }

    pub fn write(&self, line: &Line, x: f64, y: f64, color: u32) {
        self.color(color);
        unsafe {
            cairo_save(self.ctx);
            cairo_scale(self.ctx, 1. / self.scale, 1. / self.scale);
            cairo_move_to(
                self.ctx,
                (x * self.scale).round(),
                ((y + line.baseline) * self.scale).round(),
            );
            if line.wrapped {
                pango_cairo_show_layout(self.ctx, line.layout);
            } else {
                let first = pango_layout_get_line_readonly(line.layout, 0);
                if !first.is_null() {
                    pango_cairo_show_layout_line(self.ctx, first);
                }
            }
            cairo_restore(self.ctx);
        }
    }

    pub fn clip(&self, rect: Rect, radii: Radii, draw: impl FnOnce()) {
        unsafe {
            cairo_save(self.ctx);
            cairo_new_path(self.ctx);
            self.outline(rect, radii);
            cairo_clip(self.ctx);
        }
        draw();
        unsafe {
            cairo_restore(self.ctx);
        }
    }

    /// Draws a Tabler glyph with its ink centred on a point.
    pub fn glyph(&self, ch: char, size: f64, x: f64, y: f64, color: u32) -> bool {
        struct CachedGlyph {
            key: (char, u32),
            w: i32,
            h: i32,
            stride: i32,
            pixels: Vec<u8>,
        }
        static FONT: std::sync::OnceLock<Option<fontdue::Font>> = std::sync::OnceLock::new();
        thread_local! { static GLYPHS: std::cell::RefCell<std::collections::VecDeque<CachedGlyph>> = const { std::cell::RefCell::new(std::collections::VecDeque::new()) }; }
        let Some(font) = FONT.get_or_init(|| {
            let bytes = std::fs::read(super::settings::asset("fonts/rougarou-tabler.ttf")).ok()?;
            fontdue::Font::from_bytes(bytes, Default::default()).ok()
        }) else {
            return false;
        };
        let px_size = (size * self.scale) as f32;
        let key = (ch, px_size.to_bits());
        GLYPHS.with_borrow_mut(|cache| {
            if let Some(pos) = cache.iter().position(|g| g.key == key) {
                if pos > 0
                    && let Some(item) = cache.remove(pos)
                {
                    cache.push_front(item);
                }
            } else {
                if font.lookup_glyph_index(ch) == 0 {
                    return false;
                }
                let (metrics, coverage) = font.rasterize(ch, px_size);
                let (w, h) = (metrics.width as i32, metrics.height as i32);
                if w == 0 || h == 0 {
                    return false;
                }
                let stride = (w + 3) & !3;
                let pixels = if stride == w {
                    coverage
                } else {
                    let mut aligned = vec![0u8; stride as usize * h as usize];
                    for row in 0..h as usize {
                        let src = row * w as usize;
                        let dst = row * stride as usize;
                        aligned[dst..dst + w as usize].copy_from_slice(&coverage[src..src + w as usize]);
                    }
                    aligned
                };
                cache.push_front(CachedGlyph {
                    key,
                    w,
                    h,
                    stride,
                    pixels,
                });
                cache.truncate(256);
            }
            let Some(entry) = cache.front_mut() else {
                return false;
            };
            // SAFETY: Cairo reads the aligned A8 alpha mask synchronously into our image buffer.
            unsafe {
                const CAIRO_FORMAT_A8: i32 = 2;
                let mask = cairo_image_surface_create_for_data(
                    entry.pixels.as_mut_ptr(),
                    CAIRO_FORMAT_A8,
                    entry.w,
                    entry.h,
                    entry.stride,
                );
                cairo_save(self.ctx);
                cairo_scale(self.ctx, 1. / self.scale, 1. / self.scale);
                self.color(color);
                cairo_mask_surface(
                    self.ctx,
                    mask,
                    (x * self.scale - f64::from(entry.w) / 2.).round(),
                    (y * self.scale - f64::from(entry.h) / 2.).round(),
                );
                cairo_restore(self.ctx);
                cairo_surface_destroy(mask);
            }
            true
        })
    }

    /// Draws an icon's shape in one colour, for symbolic icons.
    pub fn tinted(&self, icon: &Icon, x: f64, y: f64, size: f64, color: u32) {
        let (w, h) = icon.size();
        let scale = size / f64::from(w.max(h).max(1));
        unsafe {
            cairo_save(self.ctx);
            cairo_translate(
                self.ctx,
                x + (size - f64::from(w) * scale) / 2.,
                y + (size - f64::from(h) * scale) / 2.,
            );
            cairo_scale(self.ctx, scale, scale);
            self.color(color);
            cairo_mask_surface(self.ctx, icon.0, 0., 0.);
            cairo_restore(self.ctx);
        }
    }

    pub fn picture(&self, icon: &Icon, x: f64, y: f64, size: f64, opacity: f64) {
        // SAFETY: `icon.0` is a valid Cairo image surface.
        unsafe {
            let w = cairo_image_surface_get_width(icon.0) as f64;
            let h = cairo_image_surface_get_height(icon.0) as f64;
            let scale = size / w.max(h).max(1.);
            cairo_save(self.ctx);
            cairo_translate(
                self.ctx,
                x + (size - w * scale) / 2.,
                y + (size - h * scale) / 2.,
            );
            cairo_scale(self.ctx, scale, scale);
            cairo_set_source_surface(self.ctx, icon.0, 0., 0.);
            cairo_paint_with_alpha(self.ctx, opacity);
            cairo_restore(self.ctx);
        }
    }
    /// Fills the width of `rect` with a picture that moves: far quicker to shrink than `picture`, and a little rougher.
    pub fn glide(&self, icon: &Icon, [x, y, w, _]: Rect) {
        const BILINEAR: i32 = 4;
        let scale = w / f64::from(icon.size().0.max(1));
        // SAFETY: `icon.0` is a valid Cairo image surface, and the source is the pattern just made for it.
        unsafe {
            cairo_save(self.ctx);
            cairo_translate(self.ctx, x, y);
            cairo_scale(self.ctx, scale, scale);
            cairo_set_source_surface(self.ctx, icon.0, 0., 0.);
            cairo_pattern_set_filter(cairo_get_source(self.ctx), BILINEAR);
            cairo_paint(self.ctx);
            cairo_restore(self.ctx);
        }
    }

    /// The whole picture as large as fits in `rect`, centred.
    pub fn fitted(&self, icon: &Icon, [x, y, w, h]: Rect) {
        let (iw, ih) = icon.size();
        let (iw, ih) = (f64::from(iw.max(1)), f64::from(ih.max(1)));
        let size = (w / iw).min(h / ih) * iw.max(ih);
        self.picture(icon, x + (w - size) / 2., y + (h - size) / 2., size, 1.);
    }

    /// Draws turned by `angle`, around a point.
    pub fn turned(&self, x: f64, y: f64, angle: f64, draw: impl FnOnce()) {
        // SAFETY: `self.ctx` is a valid Cairo context.
        unsafe {
            cairo_save(self.ctx);
            cairo_translate(self.ctx, x, y);
            cairo_rotate(self.ctx, angle);
            cairo_translate(self.ctx, -x, -y);
        }
        draw();
        unsafe { cairo_restore(self.ctx) }
    }

    /// Draws at `factor` of the size, around a point.
    pub fn scaled(&self, x: f64, y: f64, factor: f64, draw: impl FnOnce()) {
        unsafe {
            cairo_save(self.ctx);
            cairo_translate(self.ctx, x, y);
            cairo_scale(self.ctx, factor, factor);
            cairo_translate(self.ctx, -x, -y);
        }
        draw();
        unsafe {
            cairo_restore(self.ctx);
        }
    }

    pub fn shift(&self, x: f64, y: f64, draw: impl FnOnce()) {
        unsafe {
            cairo_save(self.ctx);
            cairo_translate(self.ctx, x, y);
        }
        draw();
        unsafe {
            cairo_restore(self.ctx);
        }
    }

    pub fn transition(&self, opacity: f64, draw: impl FnOnce()) {
        if opacity >= 1. {
            draw();
            return;
        }
        unsafe {
            cairo_push_group(self.ctx);
        }
        draw();
        unsafe {
            cairo_pop_group_to_source(self.ctx);
            cairo_paint_with_alpha(self.ctx, opacity);
        }
    }

    /// The black a rounded screen corner leaves, clockwise from the top left.
    pub fn corner(&self, corner: u8, size: f64) {
        let (right, low) = (matches!(corner, 1 | 2), matches!(corner, 2 | 3));
        let at = |x: f64, y: f64| {
            (
                if right { x } else { size - x },
                if low { y } else { size - y },
            )
        };
        self.color(0xff000000);
        unsafe {
            cairo_new_path(self.ctx);
            let (x, y) = at(size, size);
            cairo_move_to(self.ctx, x, y);
            // A curve flatter than a circle: x⁴ + y⁴ = 1.
            for i in 0..=64 {
                let (sin, cos) = (f64::from(i) / 64. * std::f64::consts::FRAC_PI_2).sin_cos();
                let (x, y) = at(size * cos.max(0.).sqrt(), size * sin.sqrt());
                cairo_line_to(self.ctx, x, y);
            }
            cairo_fill(self.ctx);
        }
    }

    /// Shows what `draw` paints where a mask of `mw` by `mh` lets it through, stretched over `size`.
    pub fn masked(
        &self,
        mask: &mut [u8],
        (mw, mh): (i32, i32),
        size: (f64, f64),
        draw: impl FnOnce(),
    ) {
        const A8: i32 = 2;
        const PAD: i32 = 3;
        let (Ok(w), Ok(h)) = (usize::try_from(mw), usize::try_from(mh)) else {
            return;
        };
        if w == 0 || h == 0 || mw % 4 != 0 || w.checked_mul(h).is_none_or(|n| mask.len() < n) {
            return;
        }
        // SAFETY: `self.ctx` is valid; `mask` is checked to hold at least `mw * mh` bytes and stays borrowed until `cairo_surface_destroy`.
        unsafe {
            cairo_push_group(self.ctx);
        }
        draw();
        unsafe {
            cairo_pop_group_to_source(self.ctx);
            let surface = cairo_image_surface_create_for_data(mask.as_mut_ptr(), A8, mw, mh, mw);
            let pattern = cairo_pattern_create_for_surface(surface);
            cairo_pattern_set_extend(pattern, PAD);
            cairo_save(self.ctx);
            cairo_scale(self.ctx, size.0 / f64::from(mw), size.1 / f64::from(mh));
            cairo_mask(self.ctx, pattern);
            cairo_restore(self.ctx);
            cairo_pattern_destroy(pattern);
            cairo_surface_destroy(surface);
        }
    }

    pub fn background(&self, image: &super::wallpaper::Image, alpha: f64) {
        self.image_area(image, 0, 0, self.w, self.h, alpha);
    }

    /// Covers an area with a picture, cutting off what does not fit.
    pub fn image_area(
        &self,
        image: &super::wallpaper::Image,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        alpha: f64,
    ) {
        let [sx, sy, dx, dy] = super::wallpaper::fitted(
            super::look::Fill::Crop,
            (image.w.into(), image.h.into()),
            (width.into(), height.into()),
            None,
        );
        self.paint_image(
            image,
            [sx, sy, dx + f64::from(x), dy + f64::from(y)],
            Beyond::Edge,
            alpha,
        );
    }

    /// A picture at a scale across and down, with its corner at a point.
    pub fn paint_image(
        &self,
        image: &super::wallpaper::Image,
        [sx, sy, x, y]: [f64; 4],
        beyond: Beyond,
        alpha: f64,
    ) {
        let (Ok(w), Ok(h)) = (usize::try_from(image.w), usize::try_from(image.h)) else {
            return;
        };
        if w == 0 || h == 0 || w.checked_mul(h).is_none_or(|n| image.pixels.len() < n) {
            return;
        }
        let Some(stride) = image.w.checked_mul(4) else {
            return;
        };
        // SAFETY: `image.pixels` is verified to cover `w * h` u32s and is read-only as a Cairo source until `cairo_surface_destroy`.
        unsafe {
            let surface = cairo_image_surface_create_for_data(
                image.pixels.as_ptr().cast_mut().cast(),
                0,
                image.w,
                image.h,
                stride,
            );
            cairo_save(self.ctx);
            cairo_translate(self.ctx, x, y);
            cairo_scale(self.ctx, sx, sy);
            cairo_set_source_surface(self.ctx, surface, 0., 0.);
            cairo_pattern_set_extend(cairo_get_source(self.ctx), beyond as i32);
            cairo_paint_with_alpha(self.ctx, alpha);
            cairo_restore(self.ctx);
            cairo_surface_destroy(surface);
        }
    }
}
impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            cairo_destroy(self.ctx);
            cairo_surface_flush(self.surface);
            cairo_surface_destroy(self.surface);
        }
    }
}

pub fn save_preview(path: &Path, w: i32, h: i32, rgba: &[u8]) -> std::io::Result<()> {
    save_rgb(path, w, h, &mut preview_pixels(w, h, rgba)?)
}

pub fn preview_pixels(w: i32, h: i32, rgba: &[u8]) -> std::io::Result<Vec<u32>> {
    use std::io;

    let Some(stride) = w.checked_mul(4).filter(|&n| n > 0) else {
        return Err(io::Error::other("invalid preview width"));
    };
    if h <= 0 || (stride as usize).checked_mul(h as usize) != Some(rgba.len()) {
        return Err(io::Error::other("invalid preview buffer"));
    }
    // GL returns bottom-up RGBA, Cairo RGB24 uses native-endian 0xffRRGGBB.
    let mut pixels = Vec::with_capacity(rgba.len() / 4);
    for row in rgba.rchunks_exact(stride as usize) {
        pixels.extend(
            row.as_chunks::<4>()
                .0
                .iter()
                .map(|p| u32::from_be_bytes([255, p[0], p[1], p[2]])),
        );
    }
    Ok(pixels)
}

pub(super) fn save_rgb(path: &Path, w: i32, h: i32, pixels: &mut [u32]) -> std::io::Result<()> {
    use std::{fs::OpenOptions, os::unix::fs::OpenOptionsExt};
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    write_png(&file, w, h, pixels)
}

/// The pixels as the contents of a PNG file.
pub(super) fn png(w: i32, h: i32, pixels: &mut [u32]) -> std::io::Result<Vec<u8>> {
    use std::{
        io::{Error, Read, Seek},
        os::fd::FromRawFd,
    };
    // SAFETY: the new descriptor is owned by nothing else.
    let mut mem = unsafe {
        let fd = libc::memfd_create(c"rougarou-png".as_ptr(), libc::MFD_CLOEXEC);
        if fd < 0 {
            return Err(Error::last_os_error());
        }
        std::fs::File::from_raw_fd(fd)
    };
    write_png(&mem, w, h, pixels)?;
    mem.rewind()?;
    let mut bytes = vec![];
    mem.read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub(super) fn write_png(
    file: &std::fs::File,
    w: i32,
    h: i32,
    pixels: &mut [u32],
) -> std::io::Result<()> {
    use std::{io, os::fd::AsRawFd};
    let stride = w
        .checked_mul(4)
        .filter(|&n| n > 0)
        .ok_or_else(|| io::Error::other("invalid width"))?;
    if h <= 0 || w as u64 * h as u64 != pixels.len() as u64 {
        return Err(io::Error::other("invalid pixel count"));
    }
    let fd = CString::new(format!("/proc/self/fd/{}", file.as_raw_fd()))?;
    // SAFETY: the checked, aligned pixel buffer and open file outlive the Cairo surface.
    let status = unsafe {
        let surface =
            cairo_image_surface_create_for_data(pixels.as_mut_ptr().cast(), 1, w, h, stride);
        let status = cairo_surface_write_to_png(surface, fd.as_ptr());
        cairo_surface_destroy(surface);
        status
    };
    if status != 0 {
        return Err(io::Error::other(format!("PNG encoding failed ({status})")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shown_passwords_are_not_kept() {
        let font = Font {
            family: "sans",
            size: 14.,
            weight: 400,
        };
        Canvas::paint(&mut [0; 40 * 20 * 4], 40, 20, 1., |c| {
            let kept = c.line(font, "same", None);
            assert_eq!(c.line(font, "same", None).layout, kept.layout);
            c.private.set(true);
            assert_ne!(c.line(font, "same", None).layout, kept.layout);
        });
    }

    #[test]
    fn drawing_a_button_after_text_preserves_the_gap() {
        for scale in [1, 2] {
            let width = 180 * scale;
            let height = 60 * scale;
            let mut pixels = vec![0; (width * height * 4) as usize];
            Canvas::paint(&mut pixels, width, height, scale, |c| {
                c.fill([10., 9., 70., 42.], [10.; 4], 0xffb3ccff);
                c.write(
                    &c.line(
                        Font {
                            family: "Sans",
                            size: 14.,
                            weight: 600,
                        },
                        "Apps",
                        Some(54.),
                    ),
                    20.,
                    21.,
                    0xff14243a,
                );
                c.fill([88., 9., 84., 42.], [10.; 4], 0xff30354b);
            });
            let gap = (80 * scale * 4) as usize..(88 * scale * 4) as usize;
            for row in pixels.chunks_exact((width * 4) as usize) {
                assert!(row[gap.clone()].iter().all(|&b| b == 0), "scale {scale}");
            }
        }
    }

    #[test]
    fn preview_png_preserves_orientation_and_existing_files() {
        let dir = crate::dirs::Tree::new("preview");
        let path = dir.join("a.png");
        let rgba = [0, 0, 255, 255, 255, 0, 0, 255];
        assert_eq!(
            preview_pixels(1, 2, &rgba).unwrap(),
            [0xffff0000, 0xff0000ff]
        );
        assert!(save_preview(&path, 2, 2, &rgba).is_err());
        save_preview(&path, 1, 2, &rgba).unwrap();
        assert_eq!(
            save_preview(&path, 1, 2, &rgba).unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        let decoded = super::super::wallpaper::Image::load(&path).unwrap();
        assert_eq!(
            (decoded.w, decoded.h, decoded.pixels),
            (1, 2, vec![0xffff0000, 0xff0000ff])
        );
    }

    #[test]
    fn deep_pngs_decode_like_ordinary_ones() {
        // One orange pixel in 16-bit colour.
        let data = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x10\x02\0\0\0";
        assert!(
            super::super::wallpaper::Image::from_bytes(data).is_none(),
            "a cut-off file is refused"
        );
        let deep = super::super::wallpaper::Image::from_bytes(&[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            16, 2, 0, 0, 0, 192, 231, 143, 157, 0, 0, 0, 15, 73, 68, 65, 84, 120, 156, 99, 248,
            255, 191, 129, 129, 129, 1, 0, 12, 252, 2, 127, 163, 119, 148, 204, 0, 0, 0, 0, 73, 69,
            78, 68, 174, 66, 96, 130,
        ])
        .unwrap();
        assert_eq!(
            (
                deep.w,
                deep.h,
                deep.pixels[0] >> 24,
                deep.pixels[0] >> 16 & 255
            ),
            (1, 1, 255, 255)
        );
    }
    #[test]
    fn borders_keep_one_width_all_the_way_round() {
        let mut data = [0u8; 20 * 10 * 4];
        Canvas::paint(&mut data, 20, 10, 1, |c| {
            c.border([2., 2., 16., 6.], [0.; 4], 2., 0xffffffff)
        });
        let on = |x: usize, y: usize| data[(y * 20 + x) * 4 + 3];
        assert!((2..18).all(|x| [2, 3, 6, 7].iter().all(|y| on(x, *y) == 255)));
        assert!((4..16).all(|x| on(x, 4) == 0 && on(x, 5) == 0));
    }
    #[test]
    fn renders_into_shared_memory() {
        let mut pixels = vec![0; 240 * 60 * 4];
        Canvas::paint(&mut pixels, 240, 60, 2, |c| {
            c.fill([0., 0., 120., 30.], [8.; 4], 0xff123456);
            c.write(
                &c.line(
                    Font {
                        family: "Sans",
                        size: 14.,
                        weight: 600,
                    },
                    "PAW  12:34",
                    Some(100.),
                ),
                10.,
                4.,
                0xffffffff,
            );
        });
        assert_eq!(&pixels[..4], &[0; 4]);
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .contains(&0xff123456u32.to_ne_bytes())
        );
        assert!(pixels.as_chunks::<4>().0.contains(&[255; 4]));
    }
}

#[test]
fn captures_encode_as_png() {
    let bytes = png(3, 2, &mut [0xff112233; 6]).unwrap();
    assert_eq!(
        (&bytes[..8], &bytes[16..24]),
        (&b"\x89PNG\r\n\x1a\n"[..], &[0, 0, 0, 3, 0, 0, 0, 2][..])
    );
    assert!(png(3, 3, &mut [0; 6]).is_err());
}
