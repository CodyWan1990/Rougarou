//! Small versions of picture files, decoded away from the interface.
use super::{
    draw::{Icon, Radii, Rect},
    wallpaper::Image,
    *,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    thread::JoinHandle,
};

/// A file and the size in pixels it has to cover.
type Key = (PathBuf, i32, i32);

/// How many files are decoded at once.
const WORKERS: usize = 3;

struct Kept {
    bytes: usize,
    icon: Option<Icon>,
    /// When it was last drawn, by `Pictures::clock`.
    used: Cell<u64>,
}

#[derive(Default)]
pub struct Pictures {
    kept: HashMap<Key, Kept>,
    clock: Cell<u64>,
    bytes: usize,
    wanted: RefCell<Vec<Key>>,
    jobs: Vec<(Key, JoinHandle<Option<Image>>)>,
}

/// Maximum cached thumbnails and total decoded pixel bytes before evicting those not drawn for longest.
const MAX_KEPT: usize = 256;
const MAX_BYTES: usize = 32 * 1024 * 1024;

impl Pictures {
    /// Fills `rect` with the picture. `Some(false)` when there is none to show, `None` until it is ready.
    pub fn draw(&self, c: &Canvas, path: &Path, rect: Rect, round: Radii) -> Option<bool> {
        let [x, y, w, h] = rect;
        let key = (
            path.to_path_buf(),
            (w * c.scale).ceil() as i32,
            (h * c.scale).ceil() as i32,
        );
        let found = self.kept.get(&key).or_else(|| {
            let mut wanted = self.wanted.borrow_mut();
            if !wanted.contains(&key) {
                wanted.push(key);
            }
            // Another size of it stands in meanwhile, so that nothing flashes.
            self.kept
                .iter()
                .filter(|(k, kept)| k.0 == path && kept.icon.is_some())
                .max_by_key(|(k, _)| k.1)
                .map(|(_, kept)| kept)
        })?;
        found.used.set(self.tick());
        let Some(icon) = &found.icon else {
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

    fn tick(&self) -> u64 {
        self.clock.set(self.clock.get() + 1);
        self.clock.get()
    }

    /// Keeps a decoded picture, and drops those not drawn for longest when there are too many.
    fn keep(&mut self, key: Key, icon: Option<Icon>) {
        let bytes = icon.as_ref().map_or(0, |i| {
            let (w, h) = i.size();
            (w.max(0) as usize) * (h.max(0) as usize) * 4
        });
        let used = Cell::new(self.tick());
        self.bytes += bytes;
        if let Some(old) = self.kept.insert(key, Kept { bytes, icon, used }) {
            self.bytes -= old.bytes;
        }
        while self.kept.len() > 1 && (self.kept.len() > MAX_KEPT || self.bytes > MAX_BYTES) {
            let oldest = self.kept.iter().min_by_key(|(_, k)| k.used.get());
            let Some(key) = oldest.map(|(key, _)| key.clone()) else {
                break;
            };
            self.bytes -= self.kept.remove(&key).map_or(0, |k| k.bytes);
        }
    }

    /// Collects finished pictures and starts on those asked for since. Tells whether there is something new.
    pub fn poll(&mut self) -> bool {
        let (done, busy): (Vec<_>, Vec<_>) =
            self.jobs.drain(..).partition(|(_, job)| job.is_finished());
        self.jobs = busy;
        let new = !done.is_empty();
        for (key, job) in done {
            let icon = job.join().ok().flatten().and_then(|i| Icon::from_image(&i));
            self.keep(key, icon);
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
                    let out = image.downsample(by);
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
            self.welcome.repaint();
            self.panel_dirty();
            self.desk_dirty();
            self.bar_status_dirty |= bar::shows(&self.settings, &["wallpaper"]);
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
fn pictures_in_view_stay_and_another_size_stands_in() {
    let icon = |side: i32| {
        Icon::from_image(&Image {
            pixels: vec![0xff204060; (side * side) as usize],
            w: side,
            h: side,
        })
    };
    let draw = |pictures: &Pictures, path: &str, side: i32| {
        let mut found = None;
        Canvas::paint(&mut vec![0; 40 * 40 * 4], 40, 40, 1, |c| {
            let side = f64::from(side);
            found = pictures.draw(c, Path::new(path), [0., 0., side, side], [0.; 4]);
        });
        found
    };
    let mut pictures = Pictures::default();
    pictures.keep(("/seen".into(), 20, 20), icon(20));
    pictures.keep(("/unseen".into(), 20, 20), icon(20));
    // Shown at once in a size that is not there yet, which is still asked for.
    assert_eq!(draw(&pictures, "/seen", 40), Some(true));
    assert_eq!(*pictures.wanted.borrow(), [("/seen".into(), 40, 40)]);
    // Large previews fill the cache while the small one stays in view.
    for i in 0..12 {
        pictures.keep((format!("/large{i}").into(), 1000, 1000), icon(1000));
        assert_eq!(draw(&pictures, "/seen", 20), Some(true));
    }
    assert_eq!(draw(&pictures, "/unseen", 20), None);
    assert!(pictures.bytes <= MAX_BYTES);
    let sum: usize = pictures.kept.values().map(|k| k.bytes).sum();
    assert_eq!(pictures.bytes, sum);
}

#[test]
fn downsample_image_averages_blocks_without_byte_copy() {
    let img = Image {
        pixels: vec![0xff204060; 16],
        w: 4,
        h: 4,
    };
    let small = img.downsample(2);
    assert_eq!(
        (small.w, small.h, small.pixels),
        (2, 2, vec![0xff204060; 4])
    );
}
