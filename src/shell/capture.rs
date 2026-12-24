use super::{*, preferences::catalog::tr, style::{FONT_CAPTION, FONT_TITLE, SPACE_LG, SPACE_MD, SPACE_SM}, ui::Action, view::{Variant, View}};
use std::path::{Path, PathBuf};
use smithay_client_toolkit::{reexports::protocols::ext::{
    image_capture_source::v1::client::{
        ext_image_capture_source_v1::ExtImageCaptureSourceV1 as Source,
        ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1 as Sources,
    },
    image_copy_capture::v1::client::{
        ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1 as Manager, Options},
        ext_image_copy_capture_session_v1::{self as session, ExtImageCopyCaptureSessionV1 as Session},
        ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1 as Frame},
    }
}, shm::slot::Buffer, seat::pointer::PointerEventKind};
use wayland_client::{Dispatch, WEnum, globals::GlobalList};

wayland_client::delegate_noop!(Shell: ignore Sources);
wayland_client::delegate_noop!(Shell: ignore Manager);
wayland_client::delegate_noop!(Shell: ignore Source);

type Point = (i32,i32);

/// `[shell.screenshot]`
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Config {
    /// Asks what to do with a capture. The two below apply when it is off.
    pub ask_action: bool,
    pub copy_to_clipboard: bool,
    pub save_to_file: bool,
    pub confirm_region: bool,
    pub directory: String,
    pub filename_pattern: String,
}

impl Default for Config {
    fn default() -> Self {
        Self { ask_action: true, copy_to_clipboard: true, save_to_file: true, confirm_region: false, directory: String::new(), filename_pattern: String::new() }
    }
}

impl Config {
    fn folder(&self) -> Option<PathBuf> {
        if self.directory.is_empty() { std::env::home_dir().map(|home| home.join("Pictures/Screenshots")) } else { Some(settings::expand(&self.directory)) }
    }

    /// The name a capture made at `now` gets, without its extension.
    fn name(&self, now: i64, label: &str) -> String {
        let pattern = if self.filename_pattern.is_empty() { "%B-%d-%Y-%I-%M-%S-%p" } else { &self.filename_pattern };
        let stem = Some(file_name(&style::date(pattern, now))).filter(|s| !s.is_empty()).unwrap_or_else(|| "screenshot".into());
        if label.is_empty() { stem } else { format!("{stem}-{label}") }
    }
}

/// What was typed as a file name: never a path, nor hidden.
fn file_name(typed: &str) -> String {
    let name = typed.trim().replace(['/', '\\', '\0'], "-");
    let name = name.trim_start_matches('.');
    name.strip_suffix(".png").unwrap_or(name).to_string()
}

/// Writes a new file into `dir`. A name that is taken gets a number.
fn store(dir: &Path, name: &str, png: &[u8]) -> std::io::Result<PathBuf> {
    use std::{fs::OpenOptions, os::unix::fs::OpenOptionsExt};
    std::fs::create_dir_all(dir)?;
    for n in 1.. {
        let path = dir.join(if n == 1 { format!("{name}.png") } else { format!("{name}-{n}.png") });
        match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
            Ok(mut file) => return file.write_all(png).map(|()| path),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    }
    unreachable!()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Deliver { Copy, Save, Both }

const ANSWERS: [(Deliver, &str, &str); 3] = [
    (Deliver::Copy, "bar.screenshot.action-copy", "copy"),
    (Deliver::Save, "bar.screenshot.action-save", "device-floppy"),
    (Deliver::Both, "bar.screenshot.action-both", "files"),
];
const PICTURE: f64 = 180.;
const BUTTON: f64 = 38.;
const INSET: f64 = center::PAD + SPACE_LG;
pub const SIZE: (f64, f64) = (460., 2. * INSET + PICTURE + 2. * BUTTON + 46. + 4. * SPACE_MD);

/// A capture that waits for an answer. The name being typed is the shell's `query`.
pub struct Prompt {
    image: wallpaper::Image,
    small: Option<draw::Icon>,
    /// Its name when none is typed.
    name: String,
    chosen: usize,
}

impl Prompt {
    pub fn draw(&self, v: &mut View, [x, y, w, h]: draw::Rect, typed: &str, opacity: f64) {
        let settings = v.settings;
        let (left, wide, mut top) = (x + INSET, w - 2. * INSET, y + INSET);
        let title = v.c.room(v.font(FONT_TITLE, 700)).max(23.);
        v.c.glyph(style::glyph("camera"), FONT_TITLE, left + FONT_TITLE / 2., top + title / 2., settings.role("primary"));
        v.text(tr("bar.screenshot.prompt-title"), (FONT_TITLE, 700), left + FONT_TITLE + SPACE_SM, top + title / 2., wide, settings.role("on_surface"));
        top += title + SPACE_MD;
        if let Some(small) = &self.small { v.c.fitted(small, [left, top, wide, PICTURE]); }
        top += PICTURE + SPACE_MD;
        v.field([left, top, wide, BUTTON], typed, &self.name, opacity, true);
        top += BUTTON + SPACE_MD;
        let widths = ANSWERS.map(|(_, label, glyph)| v.wide(glyph, tr(label)));
        let mut at = left + (wide - widths.iter().sum::<f64>() - 2. * SPACE_SM) / 2.;
        for (i, (how, label, glyph)) in ANSWERS.into_iter().enumerate() {
            v.wide_button([at, top, widths[i], BUTTON], glyph, tr(label), if i == self.chosen { Variant::Primary } else { Variant::Outline }, Action::Shot(how));
            at += widths[i] + SPACE_SM;
        }
        let hint = v.c.line(v.font(FONT_CAPTION, 400), tr("bar.screenshot.prompt-hint"), Some(wide));
        v.c.write(&hint, left + (wide - hint.w) / 2., y + h - INSET - hint.h, settings.role("on_surface_variant"));
    }
}

struct Request {
    session: Session,
    output: WlOutput,
    size: (u32,u32),
    frame: Option<(Frame, Buffer)>,
    started: Instant,
    region: bool,
    pen: bool,
    strokes: Vec<Vec<Point>>,
}

impl Drop for Request {
    fn drop(&mut self) {
        if let Some((frame,_)) = self.frame.take() { frame.destroy(); }
        self.session.destroy();
    }
}

pub struct Capture {
    managers: Option<(Sources, Manager)>,
    request: Option<Request>,
    pub preview: Option<Preview>,
    pub prompt: Option<Prompt>,
    saving: Option<std::thread::JoinHandle<Delivery>>,
}

/// An encoded capture for the clipboard, and what became of its file.
struct Delivery { copy: Option<std::io::Result<Vec<u8>>>, saved: Option<std::io::Result<PathBuf>> }

impl Capture {
    pub fn busy(&self) -> bool { self.request.is_some() || self.saving.is_some() }
    pub fn new(globals: &GlobalList,qh:&QueueHandle<Shell>) -> Self {
        Self {
            managers: globals.bind(qh,1..=1,()).ok().zip(globals.bind(qh,1..=1,()).ok()),
            request:None,preview:None,prompt:None,saving:None,
        }
    }
    /// Drops what the closed panel showed.
    pub fn clear(&mut self) { (self.preview, self.prompt) = (None, None); }
}

pub struct Preview {
    image: Option<wallpaper::Image>,
    start: Option<Point>,
    end: Point,
    dragging: bool,
    region: bool,
    pen: bool,
    strokes: Vec<Vec<Point>>,
}

fn crop_bounds(a:Point,b:Point,view:Point,image:Point) -> [i32;4] {
    let coord = |n:i32, size:i32, pixels:i32| (i64::from(n.clamp(0,size))*i64::from(pixels)/i64::from(size.max(1))) as i32;
    [coord(a.0.min(b.0),view.0,image.0),coord(a.1.min(b.1),view.1,image.1),
     coord(a.0.max(b.0),view.0,image.0),coord(a.1.max(b.1),view.1,image.1)]
}

impl Preview {
    /// Whether the pointer selects a region, rather than drawing.
    pub fn picks(&self) -> bool { self.region && !self.pen }

    pub fn live() -> Self {
        Self { image:None,start:None,end:(0,0),dragging:false,region:false,pen:true,strokes:vec![] }
    }

    pub fn draw(&self,c:&Canvas) {
        if let Some(image) = &self.image { c.background(image,1.); }
        c.ink(&self.strokes);
        if let Some(start)=self.start {
            let (w,h)=(c.w,c.h);
            let [l,t,r,b]=crop_bounds(start,self.end,(w,h),(w,h));
            for (x,y,width,height) in [(0,0,w,t),(0,t,l,b-t),(r,t,w-r,b-t),(0,b,w,h-b)] {
                c.rect(x,y,width,height,0,0x99000000);
            }
            for (x,y,width,height) in [(l,t,r-l,2),(l,t,2,b-t),(r-2,t,2,b-t),(l,b-2,r-l,2)] {
                c.rect(x,y,width,height,0,0xff99d9d4);
            }
        } else if self.region {
            c.rect(0,0,c.w,c.h,0,0x66000000);
        }
        if !self.dragging {
            let w = (c.w-24).min(620);
            c.rect((c.w-w)/2,c.h-64,w,46,14,0xf5191c2b);
            let message = if self.image.is_none() { "Draw    ·    Z  Undo    ·    F  Freeze screen    ·    Esc  Close" }
                else if self.pen { "Draw    ·    Z  Undo    ·    A  Crop    ·    C  Copy    ·    S  Save    ·    Enter  Done" }
                else if self.region && self.start.is_none() { "Drag to select a region     ·     Esc cancels" }
                else { "Enter  Done    ·    Drag to change    ·    A  Draw    ·    C  Copy    ·    S  Save    ·    Esc" };
            c.text((c.w-w)/2+20,c.h-51,w-40,message,0xfffafafa);
        }
    }

    pub fn pointer(&mut self,point:Point,kind:&PointerEventKind) {
        match kind {
            PointerEventKind::Press { button:0x110,.. } => {
                if self.pen { self.strokes.push(vec![point]); }
                else { self.start=Some(point); self.end=point; }
                self.dragging=true;
            }
            PointerEventKind::Motion { .. } if self.dragging => {
                if self.pen {
                    if let Some(path)=self.strokes.last_mut() && path.last()!=Some(&point) {path.push(point);}
                } else {self.end=point;}
            }
            PointerEventKind::Release { button:0x110,.. } if self.dragging => {
                if !self.pen {self.end=point;}
                self.dragging=false;
            }
            _=>{}
        }
    }

    fn cropped(&self,view:Point) -> Option<wallpaper::Image> {
        let image = self.image.as_ref()?;
        let (w,h)=(image.w,image.h);
        if view.0 <= 0 || view.1 <= 0 {return None;}
        if self.dragging || (self.start.is_none() && self.region) { return None; }
        let bounds = self.start.map_or([0,0,w,h],|start|crop_bounds(start,self.end,view,(w,h)));
        let [l,t,r,b]=bounds;
        if r<=l || b<=t {return None;}
        let mut pixels=Vec::with_capacity(((r-l)*(b-t)) as usize);
        for row in image.pixels.chunks_exact(w as usize).take(b as usize).skip(t as usize) {
            pixels.extend_from_slice(&row[l as usize..r as usize]);
        }
        let mut result=wallpaper::Image { w:r-l,h:b-t,pixels };
        draw::ink_crop(&mut result,(l,t),(w as f64/view.0 as f64,h as f64/view.1 as f64),&self.strokes);
        Some(result)
    }
}

impl Shell {
    pub fn screenshot(&mut self,mode:&str,strokes:Vec<Vec<Point>>) -> Result<()> {
        let Some((sources,manager))=&self.capture.managers else { return Err("Screen capture unavailable".into()) };
        if self.capture.request.is_some() || self.capture.saving.is_some() { return Err("Capture already in progress".into()); }
        let region=mode=="screenshot-region";
        let pen=mode=="screenshot-annotate";
        let output=self.panel_surface().filter(|_|self.capture.preview.is_some())
            .map(|s|s.output.clone()).or_else(||self.focused()).or_else(||self.outputs.outputs().next()).ok_or("No display")?;
        let source=sources.create_source(&output,&self.qh,());
        let session=manager.create_session(&source,Options::empty(),&self.qh,());
        source.destroy();
        self.close();
        self.capture.request=Some(Request { session,output,size:(0,0),frame:None,started:Instant::now(),region,pen,strokes });
        Ok(())
    }

    pub fn capture_key(&mut self,key:xkb::Keysym) {
        if key==xkb::Keysym::Escape { self.close(); return; }
        let Some(p)=self.capture.preview.as_mut() else {return};
        if p.dragging { return; }
        if matches!(key,xkb::Keysym::Return|xkb::Keysym::KP_Enter) && p.image.is_some() { return self.capture_done(); }
        if matches!(key,xkb::Keysym::z|xkb::Keysym::Z) {
            p.strokes.pop();
            self.redraw();
            return;
        }
        if p.image.is_none() {
            if matches!(key,xkb::Keysym::f|xkb::Keysym::F) {
                let strokes=p.strokes.clone();
                if let Err(err)=self.screenshot("screenshot-annotate",strokes) {self.notify("Freeze failed".into(),err.to_string());}
            }
            return;
        }
        if matches!(key,xkb::Keysym::a|xkb::Keysym::A) && (!p.region || p.start.is_some()) {
            p.pen=!p.pen;
            self.redraw();
            return;
        }
        let how = match key {
            xkb::Keysym::c|xkb::Keysym::C => Deliver::Copy,
            xkb::Keysym::s|xkb::Keysym::S => Deliver::Save,
            xkb::Keysym::b|xkb::Keysym::B => Deliver::Both,
            _ => return,
        };
        if let Some((image,label,_)) = self.captured() {
            self.close();
            self.deliver(image,self.capture_name(label),how);
        }
    }

    /// The selected part of the open capture with what was drawn on it, its label, and the display.
    fn captured(&self) -> Option<(wallpaper::Image,&'static str,WlOutput)> {
        let (p,s)=(self.capture.preview.as_ref()?,self.panel_surface()?);
        let image=p.cropped((s.size.0 as i32,s.size.1 as i32))?;
        Some((image,if p.region {"region"} else {"annotated"},s.output.clone()))
    }

    fn capture_name(&self,label:&str) -> String { self.settings.shell.screenshot.name(style::now(),label) }

    /// Goes on with what is selected.
    pub fn capture_done(&mut self) {
        if let Some((image,label,output)) = self.captured() { self.capture_take(image,label,Some(output)); }
    }

    /// Asks what to do with a finished capture, or does what the settings say.
    fn capture_take(&mut self,image:wallpaper::Image,label:&str,output:Option<WlOutput>) {
        let name=self.capture_name(label);
        let cfg=&self.settings.shell.screenshot;
        if cfg.ask_action {
            self.open("screenshot","",output);
            // Twice the size it shows at, for scaled displays.
            let small=wallpaper::shrink(&image,2.*(SIZE.0-2.*INSET),2.*PICTURE);
            self.capture.prompt=Some(Prompt { small:draw::Icon::from_image(small.as_ref().unwrap_or(&image)),image,name,chosen:0 });
            return;
        }
        let how=match (cfg.copy_to_clipboard,cfg.save_to_file) {
            (true,true) => Deliver::Both, (true,false) => Deliver::Copy, (false,true) => Deliver::Save,
            (false,false) => { self.close(); return self.notify("Screenshot".into(),"Saving and copying are both off in Settings.".into()); }
        };
        self.close();
        self.deliver(image,name,how);
    }

    pub fn prompt_answer(&mut self,how:Deliver) {
        let Some(prompt)=self.capture.prompt.take() else {return};
        let typed=file_name(&self.query);
        self.close();
        self.deliver(prompt.image,if typed.is_empty() {prompt.name} else {typed},how);
    }

    pub fn prompt_key(&mut self,key:xkb::Keysym,text:String) {
        let Some(prompt)=&mut self.capture.prompt else {return};
        let count=ANSWERS.len();
        match key {
            xkb::Keysym::Escape => return self.close(),
            xkb::Keysym::Return|xkb::Keysym::KP_Enter => { let how=ANSWERS[prompt.chosen].0; return self.prompt_answer(how); }
            xkb::Keysym::Tab => prompt.chosen=(prompt.chosen+1)%count,
            xkb::Keysym::ISO_Left_Tab => prompt.chosen=(prompt.chosen+count-1)%count,
            xkb::Keysym::BackSpace => { self.query.pop(); }
            // File names end at 255 bytes, with room for a number and the extension.
            _ if !text.chars().any(char::is_control) && self.query.len()+text.len()<=240 => self.query.push_str(&text),
            _ => return,
        }
        self.panel_dirty();
    }

    /// Encodes a capture in the background; `poll_capture` finishes it.
    fn deliver(&mut self,mut image:wallpaper::Image,name:String,how:Deliver) {
        let dir=self.settings.shell.screenshot.folder();
        self.capture.saving=Some(std::thread::spawn(move || {
            let png=draw::png(image.w,image.h,&mut image.pixels);
            let saved=(how!=Deliver::Copy).then(|| {
                let png=png.as_ref().map_err(|e| std::io::Error::other(e.to_string()))?;
                store(&dir.ok_or_else(|| std::io::Error::other("No home directory"))?,&name,png)
            });
            Delivery { copy:(how!=Deliver::Save).then_some(png),saved }
        }));
    }

    fn failed_capture(&mut self) {
        self.capture.request=None;
        self.notify("Screenshot".into(),"Could not capture this display.".into());
    }

    pub fn poll_capture(&mut self) {
        if self.capture.request.as_ref().is_some_and(|r|r.started.elapsed()>Duration::from_secs(8)) { self.failed_capture(); }
        if self.capture.saving.as_ref().is_some_and(|j|j.is_finished()) {
            let Ok(Delivery { copy,saved })=self.capture.saving.take().unwrap().join() else {
                return self.notify("Screenshot failed".into(),"Could not encode image".into());
            };
            let copied=copy.map(|png| png.map_err(|e|e.to_string()).and_then(|png|
                self.history.copy("image/png",png.into(),&self.qh).then_some(()).ok_or_else(||"The clipboard is not available".into())));
            match (saved,&copied) {
                (Some(Ok(path)),_)=>self.notify("Screenshot saved".into(),path.display().to_string()),
                (Some(Err(e)),_)=>self.notify("Screenshot failed".into(),e.to_string()),
                (None,Some(Ok(())))=>self.notify("Screenshot".into(),"Copied to clipboard".into()),
                _=>{}
            }
            if let Some(Err(e))=copied { self.notify("Copy failed".into(),e); }
        }
    }
}

impl Dispatch<Session,()> for Shell {
    fn event(state:&mut Self,session:&Session,event:session::Event,_:&(),_:&Connection,qh:&QueueHandle<Self>) {
        let Some(r)=&mut state.capture.request else {return};
        if &r.session!=session {return}
        match event {
            session::Event::BufferSize {width,height} if r.frame.is_none()=>r.size=(width,height),
            session::Event::Done if r.frame.is_none()=>{
                let (w,h)=r.size;
                if w==0 || h==0 || u64::from(w)*u64::from(h)>40_000_000 {state.failed_capture();return}
                let (w,h)=(w as i32,h as i32);
                let Ok((buffer,_))=state.pool.create_buffer(w,h,w*4,wl_shm::Format::Xrgb8888) else {state.failed_capture();return};
                let frame=session.create_frame(qh,());
                frame.attach_buffer(buffer.wl_buffer());
                frame.damage_buffer(0,0,w,h);
                frame.capture();
                r.frame=Some((frame,buffer));
            }
            session::Event::Stopped=>state.failed_capture(),
            _=>{}
        }
    }
}

impl Dispatch<Frame,()> for Shell {
    fn event(state:&mut Self,frame:&Frame,event:frame::Event,_:&(),_:&Connection,_:&QueueHandle<Self>) {
        let Some(r)=&state.capture.request else {return};
        let Some((f,buffer))=&r.frame else {return};
        if frame!=f {return}
        match event {
            frame::Event::Ready=>{
                let Some(bytes)=buffer.canvas(&mut state.pool) else {state.failed_capture();return};
                let (w,h)=(r.size.0 as i32,r.size.1 as i32);
                let pixels=bytes.chunks_exact(4).take((w*h) as usize).map(|p|u32::from_ne_bytes(p.try_into().unwrap())|0xff000000).collect();
                let output=r.output.clone();
                state.play("screen-capture");
                let mut request=state.capture.request.take().unwrap();
                let strokes=std::mem::take(&mut request.strokes);
                let image=wallpaper::Image { pixels,w,h };
                if !request.region && !request.pen { return state.capture_take(image,"",Some(output)); }
                state.open("capture","",Some(output));
                state.capture.preview=Some(Preview { image:Some(image),region:request.region,pen:request.pen,strokes,..Preview::live() });
            }
            frame::Event::Transform { transform:WEnum::Value(wayland_client::protocol::wl_output::Transform::Normal) } => {}
            frame::Event::Transform { .. } | frame::Event::Failed { .. }=>state.failed_capture(),
            _=>{}
        }
    }
}

#[test]
fn selection_handles_reverse_drag_and_scaled_edges() {
    assert_eq!(crop_bounds((100,80),(-20,5),(100,100),(200,200)),[0,10,200,160]);
    assert_eq!(crop_bounds((0,0),(101,100),(100,100),(125,125)),[0,0,125,125]);
}

#[test]
fn pen_scales_and_crops_without_changing_original_pixels() {
    let mut p = Preview::live();
    assert!(p.cropped((50,50)).is_none());
    p.image=Some(wallpaper::Image { w:100,h:100,pixels:vec![0xff000000;10000] });
    p.start=Some((35,35));
    p.end=(10,10);
    p.strokes.push(vec![(8,20),(21,20)]);
    let crop=p.cropped((50,50)).unwrap();
    assert_eq!((crop.w,crop.h),(50,50));
    assert_eq!(crop.pixels[20*50+10] >> 16,0xffff);
    assert_eq!(crop.pixels[20*50+30],0xff000000);
    p.strokes.pop();
    assert!(p.cropped((50,50)).unwrap().pixels.iter().all(|&v|v==0xff000000));
}

#[test]
fn typed_names_stay_in_the_folder_and_never_replace_a_file() {
    assert_eq!(["../../etc/x", " my shot.png ", ".hidden", "a/b", "..", ""].map(file_name), ["-..-etc-x", "my shot", "hidden", "a-b", "", ""]);
    let cfg=Config { filename_pattern:"%Y/shot".into(),..Default::default() };
    assert!(cfg.name(0,"region").ends_with("-shot-region") && !cfg.name(0,"").contains('/'));
    let dir=crate::dirs::Tree::new("shots");
    for (name,data) in [("a.png",b"one"),("a-2.png",b"two")] {
        assert_eq!(store(&dir,"a",data).unwrap(),dir.join(name));
    }
    assert_eq!(std::fs::read(dir.join("a.png")).unwrap(),b"one");
}
