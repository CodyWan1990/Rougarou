use super::*;
use draw::{Beyond, g_object_unref};
use look::Fill;
use std::{
    ffi::{CString, c_char, c_void},
    path::{Path, PathBuf},
    sync::Arc,
    thread::JoinHandle,
};

type Ptr = *mut c_void;
#[link(name = "gdk_pixbuf-2.0")]
#[link(name = "gio-2.0")]
unsafe extern "C" {
    fn gdk_pixbuf_get_file_info(file: *const c_char, w: *mut i32, h: *mut i32) -> Ptr;
    fn gdk_pixbuf_new_from_file(file: *const c_char, error: *mut Ptr) -> Ptr;
    fn g_memory_input_stream_new_from_data(data: *const c_void, len: isize, destroy: Ptr) -> Ptr;
    fn gdk_pixbuf_new_from_stream(stream: Ptr, cancel: Ptr, error: *mut Ptr) -> Ptr;
    fn gdk_pixbuf_apply_embedded_orientation(image: Ptr) -> Ptr;
    fn gdk_pixbuf_get_width(image: Ptr) -> i32;
    fn gdk_pixbuf_get_height(image: Ptr) -> i32;
    fn gdk_pixbuf_get_rowstride(image: Ptr) -> i32;
    fn gdk_pixbuf_get_n_channels(image: Ptr) -> i32;
    fn gdk_pixbuf_read_pixels(image: Ptr) -> *const u8;
}

pub struct Image {
    pub pixels: Vec<u32>,
    pub w: i32,
    pub h: i32,
}

pub(crate) fn valid(w: i32, h: i32) -> bool {
    w > 0 && h > 0 && w <= 32767 && h <= 32767 && i64::from(w) * i64::from(h) <= 40_000_000
}

/// Checks a PNG file's 24-byte header before handing it to Cairo, so a crafted
/// IHDR cannot trigger a multi-gigabyte decompression allocation.
pub(crate) fn png_header_valid(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut header = [0u8; 24];
    if file.read_exact(&mut header).is_err() {
        return false;
    }
    if !header.starts_with(b"\x89PNG\r\n\x1a\n") || &header[12..16] != b"IHDR" {
        return false;
    }
    let Ok(w) = i32::try_from(u32::from_be_bytes([header[16], header[17], header[18], header[19]])) else {
        return false;
    };
    let Ok(h) = i32::try_from(u32::from_be_bytes([header[20], header[21], header[22], header[23]])) else {
        return false;
    };
    valid(w, h)
}

impl Image {
    /// Decodes an image held in memory.
    pub fn from_bytes(data: &[u8]) -> Option<Self> {
        use std::{
            io::Write,
            os::fd::{AsRawFd, FromRawFd},
        };
        // Sizes are only checked up front for files, so the header is read from an unnamed one.
        let (mut w, mut h) = (0, 0);
        unsafe {
            let fd = libc::memfd_create(c"paw-image".as_ptr(), libc::MFD_CLOEXEC);
            if fd < 0 {
                return None;
            }
            let mut file = std::fs::File::from_raw_fd(fd);
            file.write_all(data).ok()?;
            let path = CString::new(format!("/proc/self/fd/{}", file.as_raw_fd())).ok()?;
            // Cairo reads the usual clipboard format itself, without starting a loader process.
            if data.starts_with(b"\x89PNG") {
                let side =
                    |at: usize| Some(i32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
                return if valid(side(16)?, side(20)?) {
                    draw::png_pixels(&path)
                } else {
                    None
                };
            }
            if gdk_pixbuf_get_file_info(path.as_ptr(), &mut w, &mut h).is_null() || !valid(w, h) {
                return None;
            }
            // The stream borrows `data`, and ends before this returns.
            let stream = g_memory_input_stream_new_from_data(
                data.as_ptr().cast(),
                data.len() as isize,
                std::ptr::null_mut(),
            );
            let raw =
                gdk_pixbuf_new_from_stream(stream, std::ptr::null_mut(), std::ptr::null_mut());
            g_object_unref(stream);
            Self::from_pixbuf(raw)
        }
    }

    pub fn load(path: &Path) -> Option<Self> {
        let file = CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        {
            return draw::png_pixels(&file);
        }
        let mut w = 0;
        let mut h = 0;
        unsafe {
            if gdk_pixbuf_get_file_info(file.as_ptr(), &mut w, &mut h).is_null() || !valid(w, h) {
                return None;
            }
            Self::from_pixbuf(gdk_pixbuf_new_from_file(
                file.as_ptr(),
                std::ptr::null_mut(),
            ))
        }
    }

    /// Takes over a decoded pixbuf, which may be null.
    unsafe fn from_pixbuf(raw: Ptr) -> Option<Self> {
        unsafe {
            if raw.is_null() {
                return None;
            }
            let image = gdk_pixbuf_apply_embedded_orientation(raw);
            g_object_unref(raw);
            if image.is_null() {
                return None;
            }
            let (w, h) = (gdk_pixbuf_get_width(image), gdk_pixbuf_get_height(image));
            let stride = gdk_pixbuf_get_rowstride(image);
            let count = gdk_pixbuf_get_n_channels(image);
            let data = gdk_pixbuf_read_pixels(image);
            if !valid(w, h) || !matches!(count, 3 | 4) || stride < w * count || data.is_null() {
                g_object_unref(image);
                return None;
            }
            let mut pixels = Vec::with_capacity((w * h) as usize);
            for y in 0..h {
                let row = std::slice::from_raw_parts(
                    data.add(y as usize * stride as usize),
                    (w * count) as usize,
                );
                for pixel in row.chunks_exact(count as usize) {
                    let a = pixel.get(3).copied().unwrap_or(255);
                    let premul = |v: u8| ((u16::from(v) * u16::from(a) + 127) / 255) as u8;
                    pixels.push(u32::from_be_bytes([
                        a,
                        premul(pixel[0]),
                        premul(pixel[1]),
                        premul(pixel[2]),
                    ]));
                }
            }
            g_object_unref(image);
            Some(Self { pixels, w, h })
        }
    }
}

/// The pixels an output needs a picture to have.
pub fn room(info: &smithay_client_toolkit::output::OutputInfo) -> (i32, i32) {
    use wayland_client::protocol::wl_output::Transform;
    let (w, h) = info
        .modes
        .iter()
        .find(|m| m.current)
        .map_or((0, 0), |m| m.dimensions);
    if matches!(
        info.transform,
        Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270
    ) {
        (h, w)
    } else {
        (w, h)
    }
}

/// Shrinks a picture that has more pixels than any output shows of it.
fn reduce(image: Image, room: (i32, i32)) -> Image {
    let scale =
        (f64::from(room.0) / f64::from(image.w)).max(f64::from(room.1) / f64::from(image.h));
    resize(&image, scale).unwrap_or(image)
}

impl Image {
    /// Box-downsamples an ARGB `Image` by integer factor `by`, averaging all channels.
    pub fn downsample(self, by: usize) -> Self {
        let (iw, ih) = (self.w.max(1) as usize, self.h.max(1) as usize);
        let by = by.min(iw).min(ih);
        if by <= 1 {
            return self;
        }
        let (w, h) = ((iw / by).max(1), (ih / by).max(1));
        let block = (by as u64) * (by as u64);
        let mut pixels = Vec::with_capacity(w * h);
        for y in 0..h {
            let y0 = y * by;
            for x in 0..w {
                let x0 = x * by;
                let mut sum = [0u64; 4];
                for dy in 0..by {
                    let row = (y0 + dy) * iw + x0;
                    for dx in 0..by {
                        let b = self.pixels[row + dx].to_be_bytes();
                        for i in 0..4 {
                            sum[i] += u64::from(b[i]);
                        }
                    }
                }
                pixels.push(u32::from_be_bytes(sum.map(|s| (s / block) as u8)));
            }
        }
        Self {
            pixels,
            w: w as i32,
            h: h as i32,
        }
    }
}

/// The whole picture made small enough for a box, unless it is already.
pub fn shrink(image: &Image, w: f64, h: f64) -> Option<Image> {
    resize(image, (w / f64::from(image.w)).min(h / f64::from(image.h)))
}

fn resize(image: &Image, scale: f64) -> Option<Image> {
    if scale >= 1. {
        return None;
    }
    let (w, h) = (
        (f64::from(image.w) * scale).round().max(1.) as i32,
        (f64::from(image.h) * scale).round().max(1.) as i32,
    );
    let mut bytes = vec![0; w as usize * h as usize * 4];
    Canvas::paint(&mut bytes, w, h, 1, |c| c.background(image, 1.));
    Some(Image {
        pixels: bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| u32::from_ne_bytes(*p))
            .collect(),
        w,
        h,
    })
}

/// A picture's scale across and down and where its corner goes. `span` is a screen's place on the whole desktop and the desktop's size.
pub fn fitted(
    fill: Fill,
    (iw, ih): (f64, f64),
    (w, h): (f64, f64),
    span: Option<[f64; 4]>,
) -> [f64; 4] {
    let middle = |sx: f64, sy: f64, w: f64, h: f64| {
        [
            sx,
            sy,
            ((w - iw * sx) / 2.).round(),
            ((h - ih * sy) / 2.).round(),
        ]
    };
    match (fill, span) {
        (Fill::Center, _) => middle(1., 1., w, h),
        (Fill::Repeat, _) => [1., 1., 0., 0.],
        (Fill::Stretch, _) => [w / iw, h / ih, 0., 0.],
        (Fill::Fit, _) => {
            let s = (w / iw).min(h / ih);
            middle(s, s, w, h)
        }
        (Fill::Span, Some([x, y, all, high])) => {
            let s = (all / iw).max(high / ih);
            let [_, _, dx, dy] = middle(s, s, all, high);
            [s, s, dx - x, dy - y]
        }
        _ => {
            let s = (w / iw).max(h / ih);
            middle(s, s, w, h)
        }
    }
}

/// How one picture gives way to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effect {
    Fade,
    Zoom,
    Wipe(u8),
    Disc([f64; 2]),
    Stripes(f64, f64),
    Honeycomb(f64, [f64; 2]),
}

fn between(from: f64, to: f64) -> f64 {
    use std::hash::{BuildHasher, RandomState};
    from + (to - from) * (RandomState::new().hash_one(0) as f64 / u64::MAX as f64)
}

/// 0 below `edge - soft`, 1 above `edge + soft`, and smooth in between.
fn step(edge: f64, soft: f64, x: f64) -> f64 {
    let t = ((x - edge + soft) / (2. * soft)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Effect {
    /// One of those allowed, with its details left to chance.
    pub fn pick(names: &[String]) -> Option<Self> {
        let known: Vec<_> = names
            .iter()
            .filter(|n| {
                ["fade", "zoom", "wipe", "disc", "stripes", "honeycomb"].contains(&n.as_str())
            })
            .collect();
        let spot = || [between(0.2, 0.8), between(0.2, 0.8)];
        Some(
            match known
                .get(between(0., known.len() as f64) as usize)?
                .as_str()
            {
                "wipe" => Self::Wipe(between(0., 4.) as u8),
                "disc" => Self::Disc(spot()),
                "stripes" => {
                    Self::Stripes(between(4., 24.).round(), between(0., 360.).to_radians())
                }
                "honeycomb" => Self::Honeycomb(between(0.02, 0.06), spot()),
                "zoom" => Self::Zoom,
                _ => Self::Fade,
            },
        )
    }

    /// Fills a `wide x high` A8 transition mask without recomputing trig/corner bounds per pixel.
    fn fill_mask(self, smooth: f64, aspect: f64, part: f64, wide: i32, high: i32) -> Vec<u8> {
        let soft = |most: f64| 0.001 + (most - 0.001) * smooth * smooth;
        let ring_most = |[cx, cy]: [f64; 2], more: f64| {
            let far = |x: f64, y: f64| (x - cx * aspect).hypot(y - cy);
            [(0., 0.), (aspect, 0.), (0., 1.), (aspect, 1.)]
                .into_iter()
                .map(|(x, y)| far(x, y))
                .fold(more, |a, b| a.max(b + more))
        };
        let (s_half, s_stripes) = (soft(0.5), soft(0.3));
        let (disc_most, stripes_sc) = match self {
            Self::Disc(at) => (ring_most(at, 0.), (0., 1.)),
            Self::Honeycomb(size, at) => (ring_most(at, size), (0., 1.)),
            Self::Stripes(_, angle) => (0., angle.sin_cos()),
            _ => (0., (0., 1.)),
        };
        let (sin, cos) = stripes_sc;
        let inv_w = 1. / f64::from(wide);
        let inv_h = 1. / f64::from(high);
        let sqrt3 = 3_f64.sqrt();
        let mut mask = Vec::with_capacity((wide * high) as usize);
        for y in 0..high {
            let v = (f64::from(y) + 0.5) * inv_h;
            for x in 0..wide {
                let u = (f64::from(x) + 0.5) * inv_w;
                let cover = match self {
                    Self::Fade | Self::Zoom => part,
                    Self::Wipe(side) => {
                        1. - step(
                            part * (1. + 2. * s_half) - s_half,
                            s_half,
                            match side {
                                0 => 1. - u,
                                1 => u,
                                2 => 1. - v,
                                _ => v,
                            },
                        )
                    }
                    Self::Disc([cx, cy]) => {
                        let d = (u * aspect - cx * aspect).hypot(v - cy);
                        1. - step(part * (disc_most + 2. * s_half) - s_half, s_half, d)
                    }
                    Self::Honeycomb(size, [cx, cy]) => {
                        let px = u * aspect;
                        let (q, r) = (px * 2. / 3. / size, (v * sqrt3 - px) / 3. / size);
                        let (mut a, b, mut c) = (q.round(), (-q - r).round(), r.round());
                        let (da, db, dc) = ((a - q).abs(), (b + q + r).abs(), (c - r).abs());
                        if da > db && da > dc {
                            a = -b - c;
                        } else if dc >= db {
                            c = -a - b;
                        }
                        let d =
                            (a * 1.5 * size - cx * aspect).hypot((a / 2. + c) * sqrt3 * size - cy);
                        1. - step(part * (disc_most + 2. * s_half) - s_half, s_half, d)
                    }
                    Self::Stripes(count, _) => {
                        let px = u * aspect;
                        let along = (px * cos + v * sin) * count / (aspect * cos.abs() + sin.abs());
                        let delay =
                            ((v * cos - px * sin) / (aspect * sin.abs() + cos.abs())).abs() * 0.3;
                        let at = ((part - delay) / (1. - delay)).clamp(0., 1.);
                        let inside = along - along.floor();
                        1. - step(
                            at * (1. + 2. * s_stripes) - s_stripes,
                            s_stripes,
                            if along.floor().rem_euclid(2.) > 0.5 {
                                1. - inside
                            } else {
                                inside
                            },
                        )
                    }
                };
                mask.push((cover * 255.).round() as u8);
            }
        }
        mask
    }
}

struct Decoded {
    image: Image,
    preview: Image,
    raw: Arc<Vec<u8>>,
    /// What it replaces at full size, if a transition needs that and it was dropped.
    old: Option<Image>,
}

/// Largest compressed wallpaper payload kept in RAM so `current` can be dropped
/// between redraws without re-reading disk. Larger files fall back to disk.
const MAX_CACHED_RAW_BYTES: usize = 16 * 1024 * 1024;

#[derive(Default)]
pub struct Background {
    request: Option<(PathBuf, (i32, i32))>,
    worker: Option<JoinHandle<Option<Decoded>>>,
    current: Option<Image>,
    preview: Option<std::rc::Rc<Image>>,
    raw: Option<Arc<Vec<u8>>>,
    /// Decodes the current picture again after `compact`.
    restoring: Option<JoinHandle<Option<Image>>>,
    /// What the current picture replaces, if anything, and how.
    previous: Option<(Option<Image>, Instant, Effect)>,
}

fn make_preview(image: &Image) -> Image {
    const WIDE: f64 = 1000.;
    let high = WIDE * f64::from(image.h) / f64::from(image.w.max(1));
    shrink(image, WIDE, high).unwrap_or_else(|| copy(image))
}

fn copy(image: &Image) -> Image {
    Image {
        pixels: image.pixels.clone(),
        w: image.w,
        h: image.h,
    }
}

impl Background {
    pub fn busy(&self) -> bool {
        self.worker.is_some() || self.restoring.is_some() || self.previous.is_some()
    }
    pub fn changing(&self) -> bool {
        self.previous.is_some()
    }
    pub fn has_image(&self) -> bool {
        self.current.is_some() || self.raw.is_some() || self.preview.is_some()
    }

    /// How to decode the picture again at full size. Takes a while, so not for the main thread.
    fn restore(&self) -> impl FnOnce() -> Option<Image> + Send + 'static {
        let (raw, request) = (self.raw.clone(), self.request.clone());
        move || {
            let (path, room) = request?;
            let image = raw
                .and_then(|raw| Image::from_bytes(&raw))
                .or_else(|| Image::load(&path))?;
            Some(reduce(image, room))
        }
    }

    /// Whether it can be drawn now. If not, it is being decoded, and `busy` until then.
    pub fn ready(&mut self) -> bool {
        if self.current.is_some() || !self.has_image() {
            return true;
        }
        match self.restoring.take() {
            Some(job) if job.is_finished() => {
                // The file may be gone. Then the small copy is all there is.
                self.current = job
                    .join()
                    .ok()
                    .flatten()
                    .or_else(|| self.preview.as_deref().map(copy));
                true
            }
            job => {
                self.restoring = job.or_else(|| {
                    let restore = self.restore();
                    Some(std::thread::spawn(move || {
                        let image = restore();
                        listen::wake();
                        image
                    }))
                });
                false
            }
        }
    }

    /// Drops the full-resolution decoded bitmap once no transition is active,
    /// keeping the small preview and compressed source bytes so redraws can
    /// reconstruct it without holding ~32 MiB per 4K monitor permanently.
    pub fn compact(&mut self) {
        self.restoring = None;
        if !self.changing()
            && self.preview.is_some()
            && (self.raw.is_some() || self.request.is_some())
        {
            self.current = None;
        }
    }

    /// `room` is what the largest outputs need. `effect` is also for the very first picture if `first` says so.
    pub fn update(
        &mut self,
        path: &Path,
        room: (i32, i32),
        effect: Option<Effect>,
        first: bool,
    ) -> bool {
        let mut changed = false;
        if self.worker.as_ref().is_some_and(|job| job.is_finished()) {
            let result = self.worker.take().unwrap().join().ok().flatten();
            if self.request.as_ref().is_some_and(|(old, _)| old == path) {
                if let Some(next) = result {
                    self.restoring = None;
                    let old = self.current.replace(next.image).or(next.old);
                    self.preview = Some(std::rc::Rc::new(next.preview));
                    self.raw = (next.raw.len() <= MAX_CACHED_RAW_BYTES).then_some(next.raw);
                    self.previous = effect
                        .filter(|_| old.is_some() || first)
                        .map(|effect| (old, Instant::now(), effect));
                    changed = true;
                } else {
                    tracing::warn!(?path, "Wallpaper could not be decoded");
                }
            }
        }
        // Nothing to size it for yet.
        if room.0 <= 0 || room.1 <= 0 {
            return changed;
        }
        if self.worker.is_none()
            && self
                .request
                .as_ref()
                .is_none_or(|(old, had)| old != path || had.0 < room.0 || had.1 < room.1)
        {
            let old = self.restore();
            self.request = Some((path.into(), room));
            let source = path.to_path_buf();
            let first = !self.has_image();
            let restore = (effect.is_some() && !first && self.current.is_none()).then_some(old);
            self.worker = Some(std::thread::spawn(move || {
                let load_raw = |p: &Path| {
                    let bytes = std::fs::read(p).ok()?;
                    let image = Image::from_bytes(&bytes)?;
                    Some((bytes, image))
                };
                let loaded = load_raw(&source).or_else(|| {
                    let fallback = default_asset();
                    if first && source != fallback {
                        load_raw(&fallback)
                    } else {
                        None
                    }
                });
                let decoded = loaded.map(|(raw, image)| {
                    let image = reduce(image, room);
                    let preview = make_preview(&image);
                    Decoded {
                        image,
                        preview,
                        raw: Arc::new(raw),
                        old: restore.and_then(|restore| restore()),
                    }
                });
                listen::wake();
                decoded
            }));
        }
        changed
    }

    /// A copy small enough for the pictures in Settings.
    pub fn small(&self) -> Option<std::rc::Rc<Image>> {
        if let Some(preview) = &self.preview {
            return Some(preview.clone());
        }
        const WIDE: f64 = 1000.;
        let image = self.current.as_ref()?;
        let high = WIDE * f64::from(image.h) / f64::from(image.w.max(1));
        shrink(image, WIDE, high).map(std::rc::Rc::new)
    }

    pub fn card(&self, c: &Canvas, rect: draw::Rect) {
        let [x, y, w, h] = rect.map(|n| n.round() as i32);
        if let Some(image) = self.preview.as_deref().or(self.current.as_ref()) {
            c.image_area(image, x, y, w, h, 1.);
        }
    }

    /// Fills a canvas of `size` pixels. `color` shows wherever the picture does not reach.
    pub fn draw(
        &self,
        c: &Canvas,
        size: (f64, f64),
        wall: &look::Wall,
        color: u32,
        span: Option<[f64; 4]>,
        duration: u64,
    ) -> bool {
        if self.current.is_none() {
            return false;
        }
        let fill = wall.fill_mode;
        let layer = |image: Option<&Image>, zoom: f64, alpha: f64| {
            let whole = matches!(fill, Fill::Crop | Fill::Stretch | Fill::Span);
            let paint = |alpha| {
                if alpha >= 1. {
                    c.fill([0., 0., size.0, size.1], [0.; 4], color);
                }
                let Some(image) = image else { return };
                let [sx, sy, x, y] = fitted(fill, (image.w.into(), image.h.into()), size, span);
                let around = |at: f64, middle: f64| middle + (at - middle) * zoom;
                c.paint_image(
                    image,
                    [
                        sx * zoom,
                        sy * zoom,
                        around(x, size.0 / 2.),
                        around(y, size.1 / 2.),
                    ],
                    if whole {
                        Beyond::Edge
                    } else if fill == Fill::Repeat {
                        Beyond::Repeat
                    } else {
                        Beyond::Nothing
                    },
                    alpha,
                );
            };
            // A picture that covers everything can fade by itself.
            if whole {
                paint(alpha);
            } else {
                c.transition(alpha, || paint(1.));
            }
        };
        let current = self.current.as_ref();
        c.scaled(0., 0., 1. / c.scale, || {
            let Some((old, start, effect)) = &self.previous else {
                return layer(current, 1., 1.);
            };
            let part = (start.elapsed().as_secs_f64() * 1000. / duration.max(1) as f64).min(1.);
            if part >= 1. {
                return layer(current, 1., 1.);
            }
            let grow = if *effect == Effect::Zoom { 0.15 } else { 0. };
            layer(old.as_ref(), 1. + grow * part, 1.);
            if matches!(effect, Effect::Fade | Effect::Zoom) {
                return layer(current, 1. + grow * (1. - part), part);
            }
            const WIDE: i32 = 320;
            let aspect = size.0 / size.1;
            let high = ((f64::from(WIDE) / aspect).round() as i32).clamp(1, 2 * WIDE);
            let mut mask =
                effect.fill_mask(wall.edge_smoothness.clamp(0., 1.), aspect, part, WIDE, high);
            c.masked(&mut mask, (WIDE, high), size, || layer(current, 1., 1.));
        });
        true
    }

    pub fn animating(&mut self, duration: u64) -> bool {
        if self
            .previous
            .as_ref()
            .is_some_and(|(_, t, _)| t.elapsed() < Duration::from_millis(duration))
        {
            return true;
        }
        self.previous = None;
        false
    }
}

/// Bundled default wallpaper path, resolved once.
pub fn default_asset() -> PathBuf {
    static PATH: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    PATH.get_or_init(|| settings::asset("rougarou-default-bg.png"))
        .clone()
}

/// The background an output shows: its own once that is there, or the general one.
pub fn shown<'a>(
    own: &'a std::collections::BTreeMap<String, Background>,
    general: &'a Background,
    output: &str,
) -> &'a Background {
    own.get(output)
        .filter(|b| b.has_image())
        .unwrap_or(general)
}

/// An output's place on the desktop and the desktop's size, in the output's own pixels.
pub fn span(outputs: &OutputState, output: &WlOutput) -> Option<[f64; 4]> {
    let areas: Vec<_> = outputs
        .outputs()
        .filter_map(|o| {
            let i = outputs.info(&o)?;
            Some((o, i.logical_position?, i.logical_size?))
        })
        .collect();
    let (_, at, size) = areas.iter().find(|a| a.0 == *output)?;
    let real = f64::from(room(&outputs.info(output)?).0) / f64::from(size.0.max(1));
    let (left, top) = (
        areas.iter().map(|a| a.1.0).min()?,
        areas.iter().map(|a| a.1.1).min()?,
    );
    let (right, bottom) = (
        areas.iter().map(|a| a.1.0 + a.2.0).max()?,
        areas.iter().map(|a| a.1.1 + a.2.1).max()?,
    );
    Some([at.0 - left, at.1 - top, right - left, bottom - top].map(|n| f64::from(n) * real))
}

impl Shell {
    pub fn wall_ready(&mut self, output: &str) -> bool {
        self.own_walls
            .get_mut(output)
            .filter(|wall| wall.has_image())
            .unwrap_or(&mut self.background)
            .ready()
    }
    pub fn walls_busy(&self) -> bool {
        self.background.busy() || self.own_walls.values().any(Background::busy)
    }
    pub fn walls_animate(&mut self) -> bool {
        let ms = self.settings.transition_ms;
        self.own_walls
            .values_mut()
            .fold(self.background.animating(ms), |all, b| {
                b.animating(ms) || all
            })
    }

    /// Changes the pictures when their time is up, and loads those that show.
    pub fn poll_walls(&mut self) {
        let every = Duration::from_secs(self.settings.wall.automation.interval_seconds.max(1));
        let ready = self.surfaces.iter().any(|s| s.kind == Kind::Background);
        if self.settings.wall.automation.enabled
            && ready
            && self.lock.is_none()
            && self.turned.is_none_or(|at| at.elapsed() >= every)
        {
            self.turned = Some(Instant::now());
            let how = if self.settings.wall.automation.order == "alphabetical" {
                "next"
            } else {
                "random"
            };
            if let Err(error) = self.turn_walls(how) {
                tracing::warn!(error, "wallpaper rotation");
            }
        }
        let default = default_asset();
        let mut rooms: Vec<_> =
            self.outputs
                .outputs()
                .filter_map(|o| {
                    let info = self.outputs.info(&o)?;
                    // Pictures that keep their size, or cover several screens, may not be made smaller for one.
                    let need = match self.settings.wall.fill_mode {
                        Fill::Center | Fill::Repeat => (i32::MAX, i32::MAX),
                        Fill::Span => span(&self.outputs, &o)
                            .map_or(room(&info), |s| (s[2] as i32, s[3] as i32)),
                        _ => room(&info),
                    };
                    Some((info.name.unwrap_or_default(), need))
                })
                .collect();
        let s = &self.settings;
        let effect = if s.transition_ms > 0 {
            Effect::pick(&s.wall.transition)
        } else {
            None
        };
        let first = s.wall.transition_on_startup;
        self.own_walls
            .retain(|name, _| s.walls.contains_key(name) && rooms.iter().any(|r| r.0 == *name));
        let mut changed = vec![];
        for (name, need) in &rooms {
            if let Some(path) = s.walls.get(name)
                && self
                    .own_walls
                    .entry(name.clone())
                    .or_default()
                    .update(path, *need, effect, first)
            {
                changed.push(name.clone());
            }
        }
        // The general picture also shows in Control Center and Settings.
        if rooms.iter().any(|r| !s.walls.contains_key(&r.0)) {
            rooms.retain(|r| !s.walls.contains_key(&r.0));
        }
        let need = rooms
            .iter()
            .fold((0, 0), |a, b| (a.0.max(b.1.0), a.1.max(b.1.1)));
        let general = self.background.update(
            s.wallpaper.as_deref().unwrap_or(&default),
            need,
            effect,
            first,
        );
        if general && let Some(w) = &mut self.preferences {
            w.wallpaper(self.background.small());
        }
        for s in self
            .surfaces
            .iter_mut()
            .filter(|s| s.kind == Kind::Background)
        {
            s.dirty |= general || changed.contains(&output_name(&self.outputs, &s.output));
        }
    }

    /// Shows the next, previous or a random picture of the folder, or of each monitor's own.
    pub fn turn_walls(&mut self, how: &str) -> std::result::Result<(), &'static str> {
        let names: Vec<_> = self
            .outputs
            .outputs()
            .map(|o| output_name(&self.outputs, &o))
            .filter(|n| !n.is_empty())
            .collect();
        let saved = (self.settings.wallpaper.clone(), self.settings.walls.clone());
        self.settings.turn(how, &names)?;
        // Not saved, but it outlasts a change of other settings.
        self.rotated.get_or_insert(saved);
        Ok(())
    }
}

#[test]
fn pictures_fit_screens_in_every_way() {
    let at = |fill, span| fitted(fill, (400., 200.), (100., 100.), span);
    assert_eq!(at(Fill::Crop, None), [0.5, 0.5, -50., 0.]);
    assert_eq!(at(Fill::Fit, None), [0.25, 0.25, 0., 25.]);
    assert_eq!(at(Fill::Stretch, None), [0.25, 0.5, 0., 0.]);
    assert_eq!(at(Fill::Center, None), [1., 1., -150., -50.]);
    // The right one of two screens gets the right half.
    assert_eq!(
        at(Fill::Span, Some([100., 0., 200., 100.])),
        [0.5, 0.5, -100., 0.]
    );
}

#[test]
fn effects_start_with_the_old_picture_and_end_with_the_new() {
    let all = [
        Effect::Fade,
        Effect::Zoom,
        Effect::Wipe(0),
        Effect::Wipe(3),
        Effect::Disc([0.2, 0.7]),
        Effect::Stripes(9., 1.),
        Effect::Stripes(4., 5.),
        Effect::Honeycomb(0.05, [0.5, 0.5]),
    ];
    for effect in all {
        for smooth in [0., 0.3, 1.] {
            let row = |part: f64| {
                let mask = effect.fill_mask(smooth, 16. / 9., part, 10, 10);
                mask.into_iter()
                    .map(|n| f64::from(n) / 255.)
                    .collect::<Vec<_>>()
            };
            let near = |list: Vec<f64>, to: f64| list.iter().all(|n| (n - to).abs() < 0.02);
            assert!(
                near(row(0.), 0.) && near(row(1.), 1.),
                "{effect:?} {smooth}"
            );
            let half: f64 = row(0.5).iter().sum();
            assert!((10. ..90.).contains(&half), "{effect:?} {smooth} {half}");
        }
    }
    assert!(Effect::pick(&["sparkle".into()]).is_none());
    assert!(matches!(
        Effect::pick(&["sparkle".into(), "disc".into()]),
        Some(Effect::Disc(_))
    ));
}

#[test]
fn a_picture_that_does_not_fill_the_screen_leaves_the_colour() {
    let image = Image {
        pixels: vec![0xffffffff; 4],
        w: 2,
        h: 2,
    };
    let background = Background {
        current: Some(image),
        previous: Some((
            None,
            Instant::now() - Duration::from_millis(500),
            Effect::Wipe(1),
        )),
        ..Default::default()
    };
    let draw = |fill, duration| {
        let mut data = vec![0; 40 * 20 * 4];
        Canvas::paint(&mut data, 40, 20, 1, |c| {
            background.draw(
                c,
                (40., 20.),
                &look::Wall {
                    fill_mode: fill,
                    edge_smoothness: 0.,
                    ..Default::default()
                },
                0xff102030,
                None,
                duration,
            );
        });
        move |x: usize, y: usize| {
            u32::from_ne_bytes(data[(y * 40 + x) * 4..][..4].try_into().unwrap())
        }
    };
    let fit = draw(Fill::Fit, 1);
    assert_eq!(
        (fit(2, 10), fit(20, 10), fit(38, 10)),
        (0xff102030, 0xffffffff, 0xff102030)
    );
    let center = draw(Fill::Center, 1);
    assert_eq!((center(20, 10), center(24, 10)), (0xffffffff, 0xff102030));
    assert_eq!(draw(Fill::Repeat, 1)(39, 19), 0xffffffff);
    // Halfway through a wipe from the left, over nothing but the colour.
    let half = draw(Fill::Stretch, 1000);
    assert_eq!((half(3, 10), half(37, 10)), (0xffffffff, 0xff102030));
}

#[test]
fn large_pictures_shrink_to_what_the_outputs_need() {
    let half = reduce(
        Image {
            pixels: (0..800)
                .map(|i| if i % 40 < 20 { 0xff000000 } else { 0xffffffff })
                .collect(),
            w: 40,
            h: 20,
        },
        (10, 10),
    );
    assert_eq!(
        (
            half.w,
            half.h,
            half.pixels.len(),
            half.pixels[0],
            half.pixels[19]
        ),
        (20, 10, 200, 0xff000000, 0xffffffff)
    );
    assert_eq!(reduce(half, (30, 2)).w, 20, "never enlarged");
}

#[test]
fn compacted_wallpaper_keeps_preview_and_restores_from_raw_bytes() {
    use std::{
        io::{Read, Seek},
        os::fd::FromRawFd,
    };
    let file =
        unsafe { std::fs::File::from_raw_fd(libc::memfd_create(c"wall".as_ptr(), libc::MFD_CLOEXEC)) };
    draw::write_png(&file, 40, 20, &mut [0xff224466; 800]).unwrap();
    let (mut file, mut raw) = (file, vec![]);
    file.rewind().unwrap();
    file.read_to_end(&mut raw).unwrap();
    let image = Image::from_bytes(&raw).unwrap();
    let preview = std::rc::Rc::new(make_preview(&image));
    let mut background = Background {
        request: Some((PathBuf::from("/nonexistent/wall.png"), (40, 20))),
        current: Some(image),
        preview: Some(preview),
        raw: Some(Arc::new(raw)),
        ..Default::default()
    };
    background.compact();
    assert!(background.current.is_none());
    assert!(background.has_image());
    assert!(background.small().is_some());
    assert!(!background.ready(), "decoded beside the main loop");
    while !background.ready() {
        std::thread::yield_now();
    }
    let restored = background.current.as_ref().unwrap();
    assert_eq!((restored.w, restored.h, restored.pixels[0]), (40, 20, 0xff224466));
}

#[test]
fn png_header_rejects_oversized_dimensions_and_downsample_handles_narrow_images() {
    let dir = crate::dirs::Tree::new("png-guard");
    let bomb = dir.join("bomb.png");
    let mut header = [0u8; 24];
    header[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
    header[12..16].copy_from_slice(b"IHDR");
    header[16..20].copy_from_slice(&30_000u32.to_be_bytes());
    header[20..24].copy_from_slice(&30_000u32.to_be_bytes());
    std::fs::write(&bomb, header).unwrap();
    assert!(!png_header_valid(&bomb));

    let narrow = Image {
        pixels: vec![0xff112233; 720],
        w: 1,
        h: 720,
    };
    let down = narrow.downsample(2);
    assert_eq!((down.w, down.h, down.pixels.len()), (1, 720, 720));
}
