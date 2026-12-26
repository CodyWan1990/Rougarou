//! Small versions of picture files, decoded away from the interface.
use super::{
    draw::{Icon, Radii, Rect},
    wallpaper::Image,
    *,
};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    thread::JoinHandle,
};

/// A file and the size in pixels it has to cover.
type Key = (PathBuf, i32, i32);

/// How many files are decoded at once.
const WORKERS: usize = 3;

#[derive(Default)]
pub struct Pictures {
    kept: HashMap<Key, (usize, Option<Icon>)>,
    order: VecDeque<Key>,
    bytes: usize,
    wanted: RefCell<Vec<Key>>,
    jobs: Vec<(Key, JoinHandle<Option<Image>>)>,
}

/// Maximum cached thumbnails and total decoded pixel bytes before evicting oldest entries.
const MAX_KEPT: usize = 256;
const MAX_BYTES: usize = 32 * 1024 * 1024;

/// Box-downsamples an ARGB `Image` directly on `&[u32]` without an intermediate byte copy.
fn downsample_image(image: Image, by: usize) -> Image {
    if by <= 1 {
        return image;
    }
    let (iw, ih) = (image.w.max(1) as usize, image.h.max(1) as usize);
    let (w, h) = ((iw / by).max(1), (ih / by).max(1));
    let count = (by * by) as u32;
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        let y0 = y * by;
        for x in 0..w {
            let x0 = x * by;
            let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
            for dy in 0..by {
                let row = (y0 + dy) * iw + x0;
                for dx in 0..by {
                    let p = image.pixels[row + dx];
                    r += (p >> 16) & 0xff;
                    g += (p >> 8) & 0xff;
                    b += p & 0xff;
                }
            }
            pixels.push(0xff00_0000 | ((r / count) << 16) | ((g / count) << 8) | (b / count));
        }
    }
    Image {
        pixels,
        w: w as i32,
        h: h as i32,
    }
}

impl Pictures {
    /// Fills `rect` with the picture. `Some(false)` when there is none to show, `None` until it is ready.
    pub fn draw(&self, c: &Canvas, path: &Path, rect: Rect, round: Radii) -> Option<bool> {
        let [x, y, w, h] = rect;
        let key = (
            path.to_path_buf(),
            (w * c.scale).ceil() as i32,
            (h * c.scale).ceil() as i32,
        );
        let Some((_, found)) = self.kept.get(&key) else {
            let mut wanted = self.wanted.borrow_mut();
            if !wanted.contains(&key) {
                wanted.push(key);
            }
            return None;
        };
        let Some(icon) = found else {
            return Some(false);
        };
        let (iw, ih) = icon.size();
        let (iw, ih) = (f64::from(iw), f64::from(ih));
        let size = (w / iw).max(h / ih) * iw.max(ih);
        c.clip(rect, round, || {
            c.picture(icon, x + (w - size) / 2., y + (h - size) / 2., size, 1.)
        });
        Some(true)
    }

    /// Collects finished pictures and starts on those asked for since. Tells whether there is something new.
    pub fn poll(&mut self) -> bool {
        let (done, busy): (Vec<_>, Vec<_>) =
            self.jobs.drain(..).partition(|(_, job)| job.is_finished());
        self.jobs = busy;
        let new = !done.is_empty();
        for (key, job) in done {
            let icon = job.join().ok().flatten().and_then(|i| Icon::from_image(&i));
            let size = icon.as_ref().map_or(0, |i| {
                let (w, h) = i.size();
                (w.max(0) as usize) * (h.max(0) as usize) * 4
            });
            if let Some((old, _)) = self.kept.insert(key.clone(), (size, icon)) {
                self.bytes = self.bytes.saturating_sub(old);
            } else {
                self.order.push_back(key);
            }
            self.bytes = self.bytes.saturating_add(size);
            while self.kept.len() > 1 && (self.kept.len() > MAX_KEPT || self.bytes > MAX_BYTES) {
                if let Some(evict) = self.order.pop_front()
                    && let Some((dropped, _)) = self.kept.remove(&evict)
                {
                    self.bytes = self.bytes.saturating_sub(dropped);
                }
            }
        }
        // Each drawing asks again for what is still missing, so pictures scrolled past are dropped.
        for key in self.wanted.take() {
            if self.jobs.len() >= WORKERS {
                break;
            }
            if self.kept.contains_key(&key) || self.jobs.iter().any(|(k, _)| *k == key) {
                continue;
            }
            let (path, w, h) = key.clone();
            self.jobs.push((
                key,
                std::thread::spawn(move || {
                    let image = Image::load(&path)?;
                    let by = (image.w / w.max(1)).min(image.h / h.max(1)).max(1) as usize;
                    let out = downsample_image(image, by);
                    super::listen::wake();
                    Some(out)
                }),
            ));
        }
        new
    }

    pub fn busy(&self) -> bool {
        !self.jobs.is_empty()
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

impl Shell {
    pub fn poll_pictures(&mut self) {
        // Drawing again also asks again for those there was no room for.
        if self.pictures.poll() {
            self.picker.repaint();
            self.panel_dirty();
            self.desk_dirty();
        }
    }
}

#[test]
fn pictures_arrive_later_and_missing_ones_are_remembered() {
    let mut pictures = Pictures::default();
    let draw = |pictures: &Pictures, path: &Path| {
        let (mut data, mut found) = (vec![0; 40 * 20 * 4], None);
        Canvas::paint(&mut data, 40, 20, 1, |c| {
            found = pictures.draw(c, path, [0., 0., 40., 20.], [0.; 4])
        });
        (found, data[3])
    };
    let good = settings::asset("rougarou-default-bg.png");
    let bad = PathBuf::from("/missing.png");
    assert_eq!(
        (draw(&pictures, &good), draw(&pictures, &bad)),
        ((None, 0), (None, 0))
    );
    pictures.poll();
    let start = Instant::now();
    while !pictures.jobs.is_empty() && start.elapsed() < Duration::from_secs(20) {
        pictures.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(draw(&pictures, &good), (Some(true), 255));
    assert_eq!(draw(&pictures, &bad).0, Some(false));
}

#[test]
fn downsample_image_averages_blocks_without_byte_copy() {
    let img = Image {
        pixels: vec![0xff204060; 16],
        w: 4,
        h: 4,
    };
    let small = downsample_image(img, 2);
    assert_eq!(
        (small.w, small.h, small.pixels),
        (2, 2, vec![0xff204060; 4])
    );
}
