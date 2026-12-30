//! Clipboard history over ext-data-control. It lives in memory only and ends with the shell.
use super::*;
use smithay_client_toolkit::reexports::protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self as device, ExtDataControlDeviceV1 as Device},
    ext_data_control_manager_v1::ExtDataControlManagerV1 as Manager,
    ext_data_control_offer_v1::{self as offer, ExtDataControlOfferV1 as Offer},
    ext_data_control_source_v1::{self as source, ExtDataControlSourceV1 as Source},
};
use std::{
    fs::File,
    io::Read,
    os::fd::{AsFd, FromRawFd},
    sync::{Arc, mpsc},
};
use wayland_client::Dispatch;

type Bytes = Arc<Vec<u8>>;
pub const TEXT: [&str; 3] = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"];
const IMAGES: [&str; 3] = ["image/png", "image/jpeg", "image/jxl"];
/// Set by password managers on anything that must not be kept.
const SECRET: &str = "x-kde-passwordManagerHint";
const MIB: usize = 1024 * 1024;

fn limit(mime: &str) -> usize {
    if mime.starts_with("image/") {
        32 * MIB
    } else {
        4 * MIB
    }
}

/// The type worth reading from an offer, if it may be read at all.
fn choose(mimes: &[String]) -> Option<&'static str> {
    let has = |mime: &str| mimes.iter().any(|m| m.eq_ignore_ascii_case(mime));
    if has(SECRET) {
        return None;
    }
    TEXT.into_iter().chain(IMAGES).find(|mime| has(mime))
}

pub struct Entry {
    pub id: u64,
    pub mime: &'static str,
    pub data: Bytes,
    pub title: String,
    pub at: Instant,
    pub pinned: bool,
    /// A small copy of an image, with the original's size.
    pub thumb: Option<(draw::Icon, (i32, i32))>,
}

impl Entry {
    pub fn is_image(&self) -> bool {
        self.mime.starts_with("image/")
    }
}

/// Pinned entries first, then the rest, newest first.
pub struct Store {
    pub entries: Vec<Entry>,
    next: u64,
    pub most: usize,
    bytes: usize,
}

impl Store {
    fn new(bytes: usize) -> Self {
        Self {
            entries: vec![],
            next: 0,
            most: 100,
            bytes,
        }
    }
    fn pinned(&self) -> usize {
        self.entries.iter().take_while(|e| e.pinned).count()
    }

    fn add(&mut self, mime: &'static str, data: Bytes, thumb: Option<(draw::Icon, (i32, i32))>) {
        let image = mime.starts_with("image/");
        if data.is_empty() || !image && data.iter().all(u8::is_ascii_whitespace) {
            return;
        }
        let top = self.pinned();
        // Copying a pinned entry, or the newest one again, does not add another.
        if self
            .entries
            .iter()
            .take(top + 1)
            .any(|e| e.is_image() == image && e.data == data)
        {
            return;
        }
        let title = if image {
            "Image".into()
        } else {
            let end = data.len().min(200);
            String::from_utf8_lossy(&data[..end])
                .trim_end_matches('\u{fffd}')
                .replace(['\n', '\r', '\t'], " ")
        };
        self.next += 1;
        self.entries.insert(
            top,
            Entry {
                id: self.next,
                mime,
                data,
                title,
                at: Instant::now(),
                pinned: false,
                thumb,
            },
        );
        self.trim();
    }

    /// Drops the oldest unpinned entries until the limits hold.
    pub fn trim(&mut self) {
        let pinned = self.pinned();
        self.entries.truncate(pinned + self.most);
        while self.entries.len() > pinned + 1
            && self.entries.iter().map(|e| e.data.len()).sum::<usize>() > self.bytes
        {
            self.entries.pop();
        }
    }

    pub fn pin(&mut self, i: usize) {
        let mut entry = self.entries.remove(i);
        entry.pinned = !entry.pinned;
        let at = if entry.pinned { 0 } else { self.pinned() };
        self.entries.insert(at, entry);
    }

    /// Moves a copied entry to the top of the unpinned ones.
    pub fn promote(&mut self, i: usize) {
        if self.entries[i].pinned {
            return;
        }
        let mut entry = self.entries.remove(i);
        entry.at = Instant::now();
        let at = self.pinned();
        self.entries.insert(at, entry);
    }

    pub fn clear_unpinned(&mut self) {
        self.entries.retain(|e| e.pinned);
    }
}

struct Reading {
    mime: &'static str,
    data: Vec<u8>,
    thumb: Option<(wallpaper::Image, (i32, i32))>,
}

pub struct History {
    manager: Option<Manager>,
    device: Option<Device>,
    /// Whether selections are read; copying works either way.
    on: bool,
    /// Offers announced but not yet used, with their types.
    offers: Vec<(Offer, Vec<String>)>,
    current: Option<Offer>,
    reading: Option<mpsc::Receiver<Reading>>,
    /// The present selection, kept so it can outlive the application it came from.
    live: Option<(&'static str, Bytes)>,
    orphaned: Option<Instant>,
    pub store: Store,
}

/// Reads a pipe to the end; gives up past `most` bytes or when the writer stalls.
fn drain(mut pipe: File, most: usize) -> Option<Vec<u8>> {
    use std::os::fd::AsRawFd;
    let (mut data, mut chunk) = (vec![], vec![0; 64 * 1024]);
    loop {
        let mut ready = libc::pollfd {
            fd: pipe.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid descriptor for the length of the call.
        if unsafe { libc::poll(&mut ready, 1, 5000) } <= 0 {
            return None;
        }
        match pipe.read(&mut chunk).ok()? {
            0 => return Some(data),
            n if data.len() + n > most => return None,
            n => data.extend_from_slice(&chunk[..n]),
        }
    }
}

/// Decodes an encoded image, scaled down to fit `most` pixels; also gives its full size.
pub fn decode(data: &[u8], most: i32) -> Option<(wallpaper::Image, (i32, i32))> {
    let image = wallpaper::Image::from_bytes(data)?;
    let full = (image.w, image.h);
    let most = f64::from(most);
    Some((wallpaper::shrink(&image, most, most).unwrap_or(image), full))
}

/// Cut-off images are not worth offering again; both formats end with a marker.
fn complete(mime: &str, data: &[u8]) -> bool {
    match mime {
        "image/png" => data.ends_with(b"IEND\xaeB`\x82"),
        "image/jpeg" => data.ends_with(&[0xff, 0xd9]),
        _ => true,
    }
}

impl History {
    pub fn busy(&self) -> bool {
        self.reading.is_some() || self.orphaned.is_some()
    }
    pub fn new(globals: &wayland_client::globals::GlobalList, qh: &QueueHandle<Shell>) -> Self {
        Self {
            manager: globals.bind(qh, 1..=1, ()).ok(),
            device: None,
            on: false,
            offers: vec![],
            current: None,
            reading: None,
            live: None,
            orphaned: None,
            store: Store::new(256 * MIB),
        }
    }

    /// The text that would be pasted now.
    pub fn text(&self) -> Option<String> {
        self.live
            .as_ref()
            .filter(|(mime, _)| !mime.starts_with("image/"))
            .map(|(_, data)| String::from_utf8_lossy(data).into_owned())
    }

    /// Makes `data` the clipboard selection.
    pub fn copy(&self, mime: &'static str, data: Bytes, qh: &QueueHandle<Shell>) -> bool {
        let (Some(manager), Some(device)) = (&self.manager, &self.device) else {
            return false;
        };
        let source = manager.create_data_source(qh, data);
        if mime.starts_with("image/") {
            source.offer(mime.into());
        } else {
            for mime in TEXT {
                source.offer(mime.into());
            }
        }
        device.set_selection(Some(&source));
        true
    }

    fn select(&mut self, offer: Option<Offer>) {
        if let Some(old) = self.current.take() {
            old.destroy();
        }
        self.reading = None;
        let Some(offer) = offer else {
            self.orphaned = Some(Instant::now());
            return;
        };
        (self.orphaned, self.live) = (None, None);
        let mimes = self
            .offers
            .iter()
            .position(|(o, _)| *o == offer)
            .map(|i| self.offers.swap_remove(i).1)
            .unwrap_or_default();
        for (old, _) in self.offers.drain(..) {
            old.destroy();
        }
        if let Some(mime) = choose(&mimes).filter(|_| self.on) {
            let mut ends = [0; 2];
            // SAFETY: both descriptors are new and owned from here on.
            if unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) } == 0 {
                let (from, to) =
                    unsafe { (File::from_raw_fd(ends[0]), File::from_raw_fd(ends[1])) };
                offer.receive(mime.into(), to.as_fd());
                let (tx, rx) = mpsc::channel();
                self.reading = Some(rx);
                std::thread::spawn(move || {
                    if let Some(data) = drain(from, limit(mime)) {
                        let thumb = mime
                            .starts_with("image/")
                            .then(|| decode(&data, 160))
                            .flatten();
                        let _ = tx.send(Reading { mime, data, thumb });
                    }
                });
            }
        }
        self.current = Some(offer);
    }
}

impl Shell {
    pub fn poll_clipboard(&mut self) {
        let (settings, history) = (&self.settings.shell, &mut self.history);
        if history.on != settings.clipboard_enabled {
            history.on = settings.clipboard_enabled;
            // A new device is told the present selection again, so turning this on reads it.
            history.device.take().inspect(Device::destroy);
            (history.reading, history.live) = (None, None);
            history.store.entries.clear();
            self.clip_changed();
        }
        let (settings, history) = (&self.settings.shell, &mut self.history);
        if history.device.is_none()
            && let (Some(manager), Some(seat)) = (&history.manager, self.seats.seats().next())
        {
            history.device = Some(manager.get_data_device(&seat, &self.qh, ()));
        }
        let most = settings.clipboard_history_max_entries.clamp(10, 10_000);
        if history.store.most != most {
            history.store.most = most;
            history.store.trim();
        }
        match history.reading.as_ref().map(mpsc::Receiver::try_recv) {
            Some(Ok(Reading { mime, data, thumb })) => {
                history.reading = None;
                let data = Arc::new(data);
                history.live = Some((mime, data.clone()));
                history.store.add(
                    mime,
                    data,
                    thumb.and_then(|(image, full)| Some((draw::Icon::from_image(&image)?, full))),
                );
                self.clip_changed();
                return;
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => history.reading = None,
            _ => (),
        }
        // A short gap is normal while one application hands over to another.
        if history
            .orphaned
            .is_some_and(|since| since.elapsed() >= Duration::from_millis(100))
        {
            history.orphaned = None;
            if let Some((mime, data)) = history.live.take()
                && settings.clipboard_keep_from_closed_apps
                && complete(mime, &data)
            {
                history.copy(mime, data, &self.qh);
            }
        }
    }
}

wayland_client::delegate_noop!(Shell: ignore Manager);

impl Dispatch<Device, ()> for Shell {
    wayland_client::event_created_child!(Shell, Device, [device::EVT_DATA_OFFER_OPCODE => (Offer, ())]);
    fn event(
        state: &mut Self,
        _: &Device,
        event: device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let history = &mut state.history;
        match event {
            device::Event::DataOffer { id } => history.offers.push((id, vec![])),
            device::Event::Selection { id } => history.select(id),
            device::Event::PrimarySelection { id: Some(id) } => {
                history.offers.retain(|(offer, _)| *offer != id);
                id.destroy();
            }
            device::Event::Finished => {
                if let Some(device) = history.device.take() {
                    device.destroy();
                }
            }
            _ => (),
        }
    }
}

impl Dispatch<Offer, ()> for Shell {
    fn event(
        state: &mut Self,
        offer: &Offer,
        event: offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let offer::Event::Offer { mime_type } = event
            && let Some((_, mimes)) = state.history.offers.iter_mut().find(|(o, _)| o == offer)
            && mimes.len() < 256
        {
            mimes.push(mime_type);
        }
    }
}

impl Dispatch<Source, Bytes> for Shell {
    fn event(
        _: &mut Self,
        source: &Source,
        event: source::Event,
        data: &Bytes,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            source::Event::Send { fd, .. } => {
                // Readers that never finish must not pile up threads across entries.
                static WRITERS: std::sync::atomic::AtomicUsize =
                    std::sync::atomic::AtomicUsize::new(0);
                const MAX_WRITERS: usize = 32;
                if Arc::strong_count(data) > 12 {
                    return;
                }
                let prev = WRITERS.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                if prev >= MAX_WRITERS {
                    WRITERS.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                    return;
                }
                struct Guard;
                impl Drop for Guard {
                    fn drop(&mut self) {
                        WRITERS.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                    }
                }
                let guard = Guard;
                let data = data.clone();
                // `Builder::spawn` drops the closure (and `guard`) on error, releasing `WRITERS`.
                let _ = std::thread::Builder::new().spawn(move || {
                    let _guard = guard;
                    write_with_timeout(File::from(fd), &data, Duration::from_secs(5));
                });
            }
            source::Event::Cancelled => source.destroy(),
            _ => (),
        }
    }
}

/// Writes `data` to a selection pipe without blocking forever on a stalled reader.
fn write_with_timeout(mut pipe: File, data: &[u8], timeout: Duration) -> bool {
    use std::os::fd::AsRawFd;
    let fd = pipe.as_raw_fd();
    // SAFETY: valid owned fd; sets O_NONBLOCK so partial writes never stall past `poll`.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return false;
    }
    let mut deadline = Instant::now() + timeout;
    let mut offset = 0;
    while offset < data.len() {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return false;
        };
        let wait_ms = remaining.as_millis().clamp(1, i32::MAX as u128) as i32;
        let mut ready = libc::pollfd {
            fd,
            events: libc::POLLOUT,
            revents: 0,
        };
        // SAFETY: one valid descriptor for the length of the call.
        let rc = unsafe { libc::poll(&mut ready, 1, wait_ms) };
        if rc < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return false;
        }
        if rc == 0 {
            return false;
        }
        match pipe.write(&data[offset..]) {
            Ok(0) => return false,
            Ok(n) => {
                offset += n;
                deadline = Instant::now() + timeout;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
            Err(_) => return false,
        }
    }
    true
}

#[test]
fn history_keeps_its_limits_and_never_reads_secrets() {
    let types = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        choose(&types(&["image/png", "text/plain"])),
        Some("text/plain")
    );
    assert_eq!(
        choose(&types(&["text/html", "image/jpeg"])),
        Some("image/jpeg")
    );
    assert_eq!(choose(&types(&["text/plain", SECRET])), None);
    assert_eq!(choose(&types(&["application/pdf"])), None);

    let mut store = Store::new(40);
    store.most = 3;
    let add = |store: &mut Store, text: &str| store.add(TEXT[0], Arc::new(text.into()), None);
    let titles = |store: &Store| {
        store
            .entries
            .iter()
            .map(|e| e.title.clone())
            .collect::<Vec<_>>()
    };
    for text in ["one", " \n", "", "two", "two", "three", "one"] {
        add(&mut store, text);
    }
    assert_eq!(titles(&store), ["one", "three", "two"]);
    store.pin(2);
    // A pinned entry does not count, and copying it again adds nothing.
    for text in ["four", "two"] {
        add(&mut store, text);
    }
    assert_eq!(titles(&store), ["two", "four", "one", "three"]);
    store.promote(3);
    assert_eq!(titles(&store), ["two", "three", "four", "one"]);
    // Past the byte limit the oldest go, but never the newest or a pinned one.
    add(&mut store, &"x".repeat(38));
    assert_eq!(store.entries.len(), 2);
    store.clear_unpinned();
    assert_eq!(titles(&store), ["two"]);
}

#[test]
fn pipes_past_the_limit_are_dropped_and_images_shrink() {
    let pipe = |data: &[u8]| {
        let mut ends = [0; 2];
        assert_eq!(
            unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) },
            0
        );
        let (from, mut to) = unsafe { (File::from_raw_fd(ends[0]), File::from_raw_fd(ends[1])) };
        to.write_all(data).unwrap();
        from
    };
    assert_eq!(
        drain(pipe(b"hello"), 5).as_deref(),
        Some(b"hello".as_slice())
    );
    assert_eq!(drain(pipe(b"hello"), 4), None);
    let file = unsafe { File::from_raw_fd(libc::memfd_create(c"t".as_ptr(), libc::MFD_CLOEXEC)) };
    draw::write_png(&file, 40, 20, &mut [0xff112233; 800]).unwrap();
    use std::io::Seek;
    let (mut file, mut data) = (file, vec![]);
    file.rewind().unwrap();
    file.read_to_end(&mut data).unwrap();
    assert!(complete("image/png", &data) && !complete("image/png", &data[..data.len() - 1]));
    let (image, full) = decode(&data, 10).unwrap();
    assert_eq!(
        (image.w, image.h, full, image.pixels[25]),
        (10, 5, (40, 20), 0xff112233)
    );
    assert!(decode(b"not an image", 10).is_none());
}
