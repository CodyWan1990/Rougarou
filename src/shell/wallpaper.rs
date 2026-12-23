use super::*;
use std::{ffi::{CString, c_char, c_void}, path::{Path,PathBuf}, thread::JoinHandle};

type Ptr = *mut c_void;
#[link(name="gdk_pixbuf-2.0")]
#[link(name="gio-2.0")]
unsafe extern "C" {
    fn gdk_pixbuf_get_file_info(file:*const c_char, w:*mut i32, h:*mut i32) -> Ptr;
    fn gdk_pixbuf_new_from_file(file:*const c_char, error:*mut Ptr) -> Ptr;
    fn g_memory_input_stream_new_from_data(data:*const c_void, len:isize, destroy:Ptr) -> Ptr;
    fn gdk_pixbuf_new_from_stream(stream:Ptr, cancel:Ptr, error:*mut Ptr) -> Ptr;
    fn gdk_pixbuf_apply_embedded_orientation(image:Ptr) -> Ptr;
    fn gdk_pixbuf_get_width(image:Ptr) -> i32;
    fn gdk_pixbuf_get_height(image:Ptr) -> i32;
    fn gdk_pixbuf_get_rowstride(image:Ptr) -> i32;
    fn gdk_pixbuf_get_n_channels(image:Ptr) -> i32;
    fn gdk_pixbuf_read_pixels(image:Ptr) -> *const u8;
    fn g_object_unref(object:Ptr);
}

pub struct Image {
    pub pixels: Vec<u32>,
    pub w: i32,
    pub h: i32,
}

fn valid(w:i32,h:i32) -> bool { w>0 && h>0 && w<=32767 && h<=32767 && i64::from(w)*i64::from(h) <= 40_000_000 }

impl Image {
    /// Decodes an image held in memory.
    pub fn from_bytes(data: &[u8]) -> Option<Self> {
        use std::{io::Write, os::fd::{AsRawFd, FromRawFd}};
        // Sizes are only checked up front for files, so the header is read from an unnamed one.
        let (mut w, mut h) = (0, 0);
        unsafe {
            let fd = libc::memfd_create(c"paw-image".as_ptr(), libc::MFD_CLOEXEC);
            if fd < 0 { return None; }
            let mut file = std::fs::File::from_raw_fd(fd);
            file.write_all(data).ok()?;
            let path = CString::new(format!("/proc/self/fd/{}", file.as_raw_fd())).ok()?;
            // Cairo reads the usual clipboard format itself, without starting a loader process.
            if data.starts_with(b"\x89PNG") {
                let side = |at: usize| Some(i32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
                return if valid(side(16)?, side(20)?) { draw::png_pixels(&path) } else { None };
            }
            if gdk_pixbuf_get_file_info(path.as_ptr(),&mut w,&mut h).is_null() || !valid(w,h) { return None; }
            // The stream borrows `data`, and ends before this returns.
            let stream = g_memory_input_stream_new_from_data(data.as_ptr().cast(), data.len() as isize, std::ptr::null_mut());
            let raw = gdk_pixbuf_new_from_stream(stream,std::ptr::null_mut(),std::ptr::null_mut());
            g_object_unref(stream);
            Self::from_pixbuf(raw)
        }
    }

    pub fn load(path: &Path) -> Option<Self> {
        let file = CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
        if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("png")) {
            return draw::png_pixels(&file);
        }
        let mut w = 0;
        let mut h = 0;
        unsafe {
            if gdk_pixbuf_get_file_info(file.as_ptr(),&mut w,&mut h).is_null() || !valid(w,h) { return None; }
            Self::from_pixbuf(gdk_pixbuf_new_from_file(file.as_ptr(),std::ptr::null_mut()))
        }
    }

    /// Takes over a decoded pixbuf, which may be null.
    unsafe fn from_pixbuf(raw: Ptr) -> Option<Self> {
        unsafe {
            if raw.is_null() { return None; }
            let image = gdk_pixbuf_apply_embedded_orientation(raw);
            g_object_unref(raw);
            if image.is_null() { return None; }
            let (w,h) = (gdk_pixbuf_get_width(image),gdk_pixbuf_get_height(image));
            let stride = gdk_pixbuf_get_rowstride(image);
            let count = gdk_pixbuf_get_n_channels(image);
            let data = gdk_pixbuf_read_pixels(image);
            if !valid(w,h) || !matches!(count,3|4) || stride<w*count || data.is_null() {
                g_object_unref(image);
                return None;
            }
            let mut pixels = Vec::with_capacity((w*h) as usize);
            for y in 0..h {
                let row = std::slice::from_raw_parts(data.add(y as usize*stride as usize),(w*count) as usize);
                for pixel in row.chunks_exact(count as usize) {
                    let a = pixel.get(3).copied().unwrap_or(255);
                    let premul = |v:u8| ((u16::from(v)*u16::from(a)+127)/255) as u8;
                    pixels.push(u32::from_be_bytes([a,premul(pixel[0]),premul(pixel[1]),premul(pixel[2])]));
                }
            }
            g_object_unref(image);
            Some(Self { pixels,w,h })
        }
    }
}

#[derive(Default)]
pub struct Background {
    request: Option<PathBuf>,
    worker: Option<JoinHandle<Option<Image>>>,
    current: Option<Image>,
    previous: Option<(Image,Instant)>,
}

impl Background {
    pub fn update(&mut self, path:&Path, fade:bool) -> bool {
        let mut changed = false;
        if self.worker.as_ref().is_some_and(|job|job.is_finished()) {
            let result = self.worker.take().unwrap().join().ok().flatten();
            if self.request.as_deref() == Some(path) {
                if let Some(next) = result {
                    self.previous = self.current.replace(next).filter(|_|fade).map(|img|(img,Instant::now()));
                    changed = true;
                } else { tracing::warn!(?path,"Wallpaper could not be decoded"); }
            }
        }
        if self.worker.is_none() && self.request.as_deref() != Some(path) {
            self.request = Some(path.into());
            let source = path.to_path_buf();
            let first = self.current.is_none();
            self.worker = Some(std::thread::spawn(move || Image::load(&source).or_else(|| {
                let fallback = settings::asset("rougarou-default-bg.png");
                if first && source != fallback { Image::load(&fallback) } else { None }
            })));
        }
        changed
    }

    pub fn card(&self,c:&Canvas,rect:draw::Rect) {
        let [x,y,w,h]=rect.map(|n|n.round() as i32);
        if let Some(image)=&self.current { c.image_area(image,x,y,w,h,0,1.); }
    }

    pub fn draw(&self, c:&Canvas, duration:u64) -> bool {
        let Some(image) = &self.current else { return false };
        let mut alpha = 1.;
        if let Some((old,start)) = &self.previous {
            alpha = (start.elapsed().as_secs_f64()*1000./duration.max(1) as f64).min(1.);
            if alpha < 1. { c.background(old,1.); }
        }
        c.background(image,alpha);
        true
    }

    pub fn animating(&mut self, duration:u64) -> bool {
        if self.previous.as_ref().is_some_and(|(_,t)|t.elapsed()<Duration::from_millis(duration)) { return true; }
        self.previous = None;
        false
    }
}

#[test]
fn image_decoder_covers_source_and_scales_to_fill() {
    let image = Image::load(&settings::asset("rougarou-default-bg.png")).unwrap();
    assert_eq!(image.pixels.len(),(image.w*image.h) as usize);
    let mut pixels = vec![0; 32*24*4];
    Canvas::paint(&mut pixels,32,24,1,|c| c.background(&image,1.));
    assert!(pixels.chunks_exact(4).any(|p|p[3] != 0));
}
