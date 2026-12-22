use std::ffi::{CString, c_char, c_void};
use std::path::Path;

type Ptr = *mut c_void;
#[link(name="cairo")]
unsafe extern "C" {
    fn cairo_image_surface_create_for_data(data:*mut u8,format:i32,w:i32,h:i32,stride:i32)->Ptr;
    fn cairo_image_surface_create(format: i32, width: i32, height: i32) -> Ptr;
    fn cairo_push_group(ctx: Ptr);
    fn cairo_pop_group_to_source(ctx: Ptr);
    fn cairo_save(ctx: Ptr);
    fn cairo_restore(ctx: Ptr);
    fn cairo_translate(ctx: Ptr, x: f64, y: f64);
    fn cairo_paint_with_alpha(ctx: Ptr, alpha: f64);
    fn cairo_surface_destroy(s:Ptr);
    fn cairo_surface_write_to_png(s: Ptr, path: *const c_char) -> i32;
    fn cairo_surface_flush(s:Ptr);
    fn cairo_create(s:Ptr)->Ptr;
    fn cairo_destroy(c:Ptr);
    fn cairo_set_source_rgba(c:Ptr,r:f64,g:f64,b:f64,a:f64);
    fn cairo_new_path(c:Ptr);
    fn cairo_arc(c:Ptr,x:f64,y:f64,r:f64,start:f64,end:f64);
    fn cairo_fill(c:Ptr);
    fn cairo_clip(c:Ptr);
    fn cairo_move_to(c:Ptr,x:f64,y:f64);
    fn cairo_line_to(c:Ptr,x:f64,y:f64);
    fn cairo_set_line_cap(c:Ptr,style:i32);
    fn cairo_set_line_join(c:Ptr,style:i32);
    fn cairo_set_line_width(c:Ptr,width:f64);
    fn cairo_stroke(c:Ptr);
    fn cairo_image_surface_create_from_png(path:*const c_char)->Ptr;
    fn cairo_image_surface_get_data(image:Ptr)->*const u32;
    fn cairo_image_surface_get_stride(image:Ptr)->i32;
    fn cairo_image_surface_get_format(image:Ptr)->i32;
    fn cairo_image_surface_get_width(s:Ptr)->i32;
    fn cairo_image_surface_get_height(s:Ptr)->i32;
    fn cairo_set_source_surface(c:Ptr,s:Ptr,x:f64,y:f64);
    fn cairo_scale(c:Ptr,x:f64,y:f64);
    fn cairo_paint(c:Ptr);
    fn cairo_mask_surface(c: Ptr, mask: Ptr, x: f64, y: f64);
}
#[link(name="pangocairo-1.0")]
#[link(name="pango-1.0")]
#[link(name="gobject-2.0")]
unsafe extern "C" {
    fn pango_cairo_create_layout(c:Ptr)->Ptr;
    fn pango_cairo_show_layout(c:Ptr,l:Ptr);
    fn pango_layout_set_text(l:Ptr,s:*const c_char,len:i32);
    fn pango_layout_set_height(l:Ptr,h:i32);
    fn pango_layout_set_width(l:Ptr,w:i32);
    fn pango_layout_set_alignment(l:Ptr,alignment:i32);
    fn pango_layout_set_ellipsize(l:Ptr,mode:i32);
    fn pango_layout_set_single_paragraph_mode(l:Ptr,on:i32);
    fn pango_font_description_from_string(s:*const c_char)->Ptr;
    fn pango_font_description_free(f:Ptr);
    fn pango_layout_set_font_description(l:Ptr,f:Ptr);
    fn g_object_unref(o:Ptr);
}

#[repr(C)]
struct Viewport {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[link(name = "rsvg-2")]
unsafe extern "C" {
    fn rsvg_handle_new_from_file(path: *const c_char, error: *mut Ptr) -> Ptr;
    fn rsvg_handle_render_document(handle: Ptr, ctx: Ptr, viewport: *const Viewport, error: *mut Ptr) -> i32;
}

pub fn png_pixels(file: &std::ffi::CStr) -> Option<super::wallpaper::Image> {
    unsafe {
        let image = Icon(cairo_image_surface_create_from_png(file.as_ptr()));
        let (w,h) = (cairo_image_surface_get_width(image.0),cairo_image_surface_get_height(image.0));
        if w <= 0 || h <= 0 || i64::from(w)*i64::from(h)>40_000_000 ||
            cairo_image_surface_get_stride(image.0) != 4*w { return None; }
        cairo_surface_flush(image.0);
        let ptr = cairo_image_surface_get_data(image.0);
        if ptr.is_null() { return None; }
        let mut pixels = std::slice::from_raw_parts(ptr, (w*h) as usize).to_vec();
        if cairo_image_surface_get_format(image.0) == 1 {
            for p in &mut pixels { *p |= 0xff000000; }
        }
        Some(super::wallpaper::Image { pixels,w,h })
    }
}

pub struct Icon(Ptr);

impl Icon {
    pub fn load(path: &Path) -> Option<Self> {
        if !path.is_file() {
            return None;
        }
        let file = CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
        // Rasterize each visible SVG once, at double the largest standard dock size.
        unsafe {
            let surface = match path.extension()?.to_str()? {
                "png" => Self(cairo_image_surface_create_from_png(file.as_ptr())),
                "svg" => {
                    let handle = rsvg_handle_new_from_file(file.as_ptr(), std::ptr::null_mut());
                    if handle.is_null() {
                        return None;
                    }
                    let image = Self(cairo_image_surface_create(0, 96, 96));
                    let ctx = cairo_create(image.0);
                    let viewport = Viewport { x: 0., y: 0., width: 96., height: 96. };
                    let ok = rsvg_handle_render_document(handle, ctx, &viewport, std::ptr::null_mut());
                    cairo_destroy(ctx);
                    g_object_unref(handle);
                    if ok == 0 {
                        return None;
                    }
                    image
                }
                _ => return None,
            };
            (cairo_image_surface_get_width(surface.0) > 0 && cairo_image_surface_get_height(surface.0) > 0)
                .then_some(surface)
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        unsafe { cairo_surface_destroy(self.0) }
    }
}

pub struct Canvas {
    ctx:Ptr,
    surface:Ptr,
    layout:Ptr,
    scale: i32,
    pub w:i32,
    pub h:i32,
}

fn ink(ctx:Ptr, strokes:&[Vec<(i32,i32)>]) {
    unsafe {
        cairo_save(ctx);
        cairo_set_line_cap(ctx,1);
        cairo_set_line_join(ctx,1);
        cairo_set_line_width(ctx,4.);
        cairo_set_source_rgba(ctx,1.,0.23,0.24,1.);
        for path in strokes {
            let Some(&(x,y)) = path.first() else {continue};
            cairo_new_path(ctx);
            cairo_move_to(ctx,x.into(),y.into());
            for &(x,y) in path { cairo_line_to(ctx,x.into(),y.into()); }
            cairo_stroke(ctx);
        }
        cairo_restore(ctx);
    }
}

pub fn ink_crop(image:&mut super::wallpaper::Image, offset:(i32,i32), scale:(f64,f64), strokes:&[Vec<(i32,i32)>]) {
    if strokes.is_empty() {return}
    assert!(image.w>0 && image.h>0 && image.pixels.len()==image.w as usize * image.h as usize);
    unsafe {
        let surface=cairo_image_surface_create_for_data(image.pixels.as_mut_ptr().cast(),0,image.w,image.h,image.w*4);
        let ctx=cairo_create(surface);
        cairo_translate(ctx,-f64::from(offset.0),-f64::from(offset.1));
        cairo_scale(ctx,scale.0,scale.1);
        ink(ctx,strokes);
        cairo_destroy(ctx);
        cairo_surface_flush(surface);
        cairo_surface_destroy(surface);
    }
}

impl Canvas {
    pub fn ink(&self, strokes:&[Vec<(i32,i32)>]) { ink(self.ctx,strokes); }

    // Keep the Wayland buffer borrowed until Cairo has released its last reference.
    pub fn paint(data:&mut [u8],w:i32,h:i32,scale:i32,draw:impl FnOnce(&mut Self)){
        assert!(w>0 && h>0 && scale>0 && data.len() >= w as usize*h as usize*4);
        data.fill(0);
        unsafe{
            let surface=cairo_image_surface_create_for_data(data.as_mut_ptr(),0,w,h,w*4);
            let ctx=cairo_create(surface);
            cairo_scale(ctx,scale as f64,scale as f64);
            let layout=pango_cairo_create_layout(ctx);
            let font=pango_font_description_from_string(c"Sans SemiBold 14px".as_ptr());
            pango_layout_set_font_description(layout,font);
            pango_font_description_free(font);
            pango_layout_set_ellipsize(layout,3);
            pango_layout_set_single_paragraph_mode(layout,1);
            let mut canvas=Self{ctx,surface,layout,scale,w:w/scale,h:h/scale};
            draw(&mut canvas);
        }
    }
    fn color(&self,color:u32){
        let channel=|shift:u32| ((color>>shift)&255) as f64/255.;
        unsafe{cairo_set_source_rgba(self.ctx,channel(16),channel(8),channel(0),channel(24))}
    }
    pub fn rect(&self,x:i32,y:i32,w:i32,h:i32,r:i32,color:u32){
        self.color(color);
        self.rounded_path(x,y,w,h,r);
        unsafe { cairo_fill(self.ctx); }
    }
    fn rounded_path(&self,x:i32,y:i32,w:i32,h:i32,r:i32) {
        let r=r.min(w/2).min(h/2).max(0);
        let q=std::f64::consts::FRAC_PI_2;
        unsafe{
            cairo_new_path(self.ctx);
            for (i,(a,b)) in [(x+w-r,y+r),(x+w-r,y+h-r),(x+r,y+h-r),(x+r,y+r)].into_iter().enumerate(){
                cairo_arc(self.ctx,a as f64,b as f64,r as f64,(i as f64-1.)*q,i as f64*q);
            }
        }
    }
    pub fn text(&self,x:i32,y:i32,w:i32,s:&str,color:u32){
        if w<=0 || s.is_empty(){return}
        self.color(color);
        unsafe{
            cairo_move_to(self.ctx,x as f64,y as f64);
            pango_layout_set_width(self.layout,w*1024);
            pango_layout_set_text(self.layout,s.as_ptr().cast(),s.len() as i32);
            pango_cairo_show_layout(self.ctx,self.layout);
        }
    }
    pub fn centered(&self,x:i32,y:i32,w:i32,text:&str,color:u32) {
        unsafe {pango_layout_set_alignment(self.layout,1);}
        self.text(x,y,w,text,color);
        unsafe {pango_layout_set_alignment(self.layout,0);}
    }
    pub fn heading(&self, x:i32, y:i32, w:i32, text:&str, color:u32) {
        unsafe {
            cairo_save(self.ctx);
            cairo_translate(self.ctx, x as f64, y as f64);
            cairo_scale(self.ctx, 1.5, 1.5);
            self.text(0, 0, w*2/3, text, color);
            cairo_restore(self.ctx);
        }
    }
    pub fn paragraph(&self, x:i32, y:i32, w:i32, h:i32, text:&str, color:u32) {
        unsafe {
            pango_layout_set_single_paragraph_mode(self.layout, 0);
            pango_layout_set_height(self.layout, h.max(1) * 1024);
            self.text(x, y, w, text, color);
            pango_layout_set_height(self.layout, -1);
            pango_layout_set_single_paragraph_mode(self.layout, 1);
        }
    }
    pub fn symbol(&self, ch: char, x: i32, y: i32, color: u32) -> bool {
        static FONT: std::sync::OnceLock<Option<fontdue::Font>> = std::sync::OnceLock::new();
        let Some(font) = FONT.get_or_init(|| {
            let bytes = std::fs::read(super::settings::asset("fonts/paw2-tabler.ttf")).ok()?;
            fontdue::Font::from_bytes(bytes, Default::default()).ok()
        }) else { return false };
        if font.lookup_glyph_index(ch) == 0 { return false; }
        let (metrics, coverage) = font.rasterize(ch, 21. * self.scale as f32);
        let (w, h) = (metrics.width as i32, metrics.height as i32);
        if w == 0 || h == 0 { return false; }
        let mut pixels: Vec<u32> = coverage.into_iter().map(|a| u32::from(a) << 24).collect();
        // Cairo reads the aligned alpha mask synchronously into our image buffer.
        unsafe {
            let mask = cairo_image_surface_create_for_data(pixels.as_mut_ptr().cast(), 0, w, h, w * 4);
            cairo_save(self.ctx);
            cairo_scale(self.ctx, 1. / self.scale as f64, 1. / self.scale as f64);
            self.color(color);
            cairo_mask_surface(self.ctx, mask, (x * self.scale - w/2) as f64, (y * self.scale - h/2) as f64);
            cairo_restore(self.ctx);
            cairo_surface_destroy(mask);
        }
        true
    }

    pub fn icon(&self, icon: &Icon, x: i32, y: i32, size: i32, opacity: f64) {
        unsafe {
            let w = cairo_image_surface_get_width(icon.0) as f64;
            let h = cairo_image_surface_get_height(icon.0) as f64;
            let scale = size as f64 / w.max(h);
            cairo_save(self.ctx);
            cairo_translate(self.ctx, x as f64 + (size as f64 - w * scale) / 2.,
                y as f64 + (size as f64 - h * scale) / 2.);
            cairo_scale(self.ctx, scale, scale);
            cairo_set_source_surface(self.ctx, icon.0, 0., 0.);
            cairo_paint_with_alpha(self.ctx, opacity);
            cairo_restore(self.ctx);
        }
    }
    pub fn slide(&self,x:i32,y:i32,w:i32,offset:i32,opacity:f64,draw:impl FnOnce()) {
        if offset==0 { draw(); return; }
        unsafe {
            cairo_save(self.ctx);
            self.rounded_path(x,y,w,self.h-y,0);
            cairo_clip(self.ctx);
            cairo_translate(self.ctx,offset.into(),0.);
            self.transition(opacity,draw);
            cairo_restore(self.ctx);
        }
    }

    pub fn transition(&self, opacity:f64, draw:impl FnOnce()) {
        if opacity >= 1. { draw(); return; }
        unsafe { cairo_push_group(self.ctx); }
        draw();
        unsafe {
            cairo_pop_group_to_source(self.ctx);
            cairo_paint_with_alpha(self.ctx,opacity);
        }
    }

    pub fn background(&self, image:&super::wallpaper::Image, alpha:f64) {
        self.image_area(image,0,0,self.w,self.h,0,alpha);
    }

    pub fn image_area(&self, image:&super::wallpaper::Image, x:i32,y:i32,width:i32,height:i32,r:i32,alpha:f64) {
        let (w,h) = (image.w as f64,image.h as f64);
        let scale = (width as f64/w).max(height as f64/h);
        // The borrowed pixels are only a source, released before this function returns.
        unsafe {
            let surface = cairo_image_surface_create_for_data(image.pixels.as_ptr().cast_mut().cast(),0,image.w,image.h,image.w*4);
            cairo_save(self.ctx);
            if r>0 {
                self.rounded_path(x,y,width,height,r);
                cairo_clip(self.ctx);
            }
            cairo_translate(self.ctx,x.into(),y.into());
            cairo_scale(self.ctx,scale,scale);
            cairo_set_source_surface(self.ctx,surface,(width as f64/scale-w)/2.,(height as f64/scale-h)/2.);
            cairo_paint_with_alpha(self.ctx,alpha);
            cairo_restore(self.ctx);
            cairo_surface_destroy(surface);
        }
    }

    pub fn wallpaper(&self,path:&Path)->bool{
        let Ok(name)=CString::new(path.as_os_str().as_encoded_bytes()) else{return false};
        unsafe{
            let image=cairo_image_surface_create_from_png(name.as_ptr());
            let w=cairo_image_surface_get_width(image) as f64;
            let h=cairo_image_surface_get_height(image) as f64;
            if w>0. && h>0. {
                let scale=(self.w as f64/w).max(self.h as f64/h);
                cairo_scale(self.ctx,scale,scale);
                cairo_set_source_surface(self.ctx,image,(self.w as f64/scale-w)/2.,(self.h as f64/scale-h)/2.);
                cairo_paint(self.ctx);
            }
            cairo_surface_destroy(image);
            w>0. && h>0.
        }
    }
}
impl Drop for Canvas{
    fn drop(&mut self){
        unsafe{
            g_object_unref(self.layout);
            cairo_destroy(self.ctx);
            cairo_surface_flush(self.surface);
            cairo_surface_destroy(self.surface);
        }
    }
}

pub(crate) fn save_preview(path: &Path, w: i32, h: i32, rgba: &[u8]) -> std::io::Result<()> {
    save_rgb(path,w,h,&mut preview_pixels(w,h,rgba)?)
}

pub(crate) fn preview_pixels(w:i32,h:i32,rgba:&[u8]) -> std::io::Result<Vec<u32>> {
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
        pixels.extend(row.chunks_exact(4).map(|p| u32::from_be_bytes([255, p[0], p[1], p[2]])));
    }
    Ok(pixels)
}

pub(super) fn save_rgb(path:&Path,w:i32,h:i32,pixels:&mut [u32]) -> std::io::Result<()> {
    use std::{fs::OpenOptions, os::unix::fs::OpenOptionsExt};
    let file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    write_png(&file,w,h,pixels)
}

pub(super) fn write_png(file:&std::fs::File,w:i32,h:i32,pixels:&mut [u32]) -> std::io::Result<()> {
    use std::{io,os::fd::AsRawFd};
    let stride = w.checked_mul(4).filter(|&n|n>0).ok_or_else(||io::Error::other("invalid width"))?;
    if h<=0 || w as u64*h as u64!=pixels.len() as u64 {return Err(io::Error::other("invalid pixel count"));}
    let fd = CString::new(format!("/proc/self/fd/{}", file.as_raw_fd()))?;
    // SAFETY: the checked, aligned pixel buffer and open file outlive the Cairo surface.
    let status = unsafe {
        let surface = cairo_image_surface_create_for_data(pixels.as_mut_ptr().cast(), 1, w, h, stride);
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
    fn drawing_a_button_after_text_preserves_the_gap() {
        for scale in [1, 2] {
            let width = 180 * scale;
            let height = 60 * scale;
            let mut pixels = vec![0; (width * height * 4) as usize];
            Canvas::paint(&mut pixels, width, height, scale, |c| {
                c.rect(10, 9, 70, 42, 10, 0xffb3ccff);
                c.text(20, 21, 54, "Apps", 0xff14243a);
                c.rect(88, 9, 84, 42, 10, 0xff30354b);
            });
            let gap = (80 * scale * 4) as usize..(88 * scale * 4) as usize;
            for row in pixels.chunks_exact((width * 4) as usize) {
                assert!(row[gap.clone()].iter().all(|&b| b == 0), "scale {scale}");
            }
        }
    }

    #[test]
    fn preview_png_preserves_orientation_and_existing_files() {
        let path = std::env::temp_dir().join(format!("paw2-test-{}.png", std::process::id()));
        let rgba = [0, 0, 255, 255, 255, 0, 0, 255];
        assert_eq!(preview_pixels(1,2,&rgba).unwrap(),[0xffff0000,0xff0000ff]);
        assert!(save_preview(&path, 2, 2, &rgba).is_err());
        save_preview(&path, 1, 2, &rgba).unwrap();
        assert_eq!(save_preview(&path, 1, 2, &rgba).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
        let mut decoded = [0; 8];
        Canvas::paint(&mut decoded, 1, 2, 1, |c| assert!(c.wallpaper(&path)));
        std::fs::remove_file(path).unwrap();
        assert_eq!(decoded[..4], 0xffff0000u32.to_ne_bytes());
        assert_eq!(decoded[4..], 0xff0000ffu32.to_ne_bytes());
    }

    #[test]
    fn renders_into_shared_memory(){
        let mut pixels=vec![0;240*60*4];
        Canvas::paint(&mut pixels,240,60,2,|c|{
            c.rect(0,0,120,30,8,0xff123456);
            c.text(10,4,100,"PAW  12:34",0xffffffff);
        });
        assert_eq!(&pixels[..4],&[0;4]);
        assert!(pixels.chunks_exact(4).any(|p|p==0xff123456u32.to_ne_bytes()));
        assert!(pixels.chunks_exact(4).any(|p|p==[255;4]));
    }
}
