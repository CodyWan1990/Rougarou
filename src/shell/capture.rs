use super::*;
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
    saving: Option<std::thread::JoinHandle<std::io::Result<std::path::PathBuf>>>,
}

impl Capture {
    pub fn busy(&self) -> bool { self.request.is_some() || self.saving.is_some() }
    pub fn new(globals: &GlobalList,qh:&QueueHandle<Shell>) -> Self {
        Self {
            managers: globals.bind(qh,1..=1,()).ok().zip(globals.bind(qh,1..=1,()).ok()),
            request:None,preview:None,saving:None,
        }
    }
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
            let w = (c.w-24).min(550);
            c.rect((c.w-w)/2,c.h-64,w,46,14,0xf5191c2b);
            let message = if self.image.is_none() { "Draw    ·    Z  Undo    ·    F  Freeze screen    ·    Esc  Close" }
                else if self.pen { "Draw    ·    Z  Undo    ·    A  Crop    ·    C  Copy    ·    Enter  Save    ·    B  Both" }
                else if self.region && self.start.is_none() { "Drag to select a region     ·     Esc cancels" }
                else { "Drag to crop    ·    A  Draw    ·    C  Copy    ·    Enter  Save    ·    B  Both    ·    Esc" };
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
        let output=self.surfaces.iter().find(|s|s.kind==Kind::Panel && self.capture.preview.is_some())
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
        let copy = matches!(key,xkb::Keysym::c|xkb::Keysym::C|xkb::Keysym::b|xkb::Keysym::B);
        let save = matches!(key,xkb::Keysym::Return|xkb::Keysym::KP_Enter|xkb::Keysym::s|xkb::Keysym::S|xkb::Keysym::b|xkb::Keysym::B);
        if !copy && !save {return}
        let Some(s)=self.surfaces.iter().find(|s|s.kind==Kind::Panel) else {return};
        let view=(s.size.0 as i32,s.size.1 as i32);
        let Some(image)=p.cropped(view) else {return};
        let offer = std::sync::Arc::new(selection::Offer::Image(image));
        if copy && let Err(err) = self.copy_selection(offer.clone()) {
            self.notify("Copy failed".into(),err.to_string());
            if !save { return; }
        }
        self.close();
        if !save { return; }
        self.capture.saving=Some(std::thread::spawn(move || {
            use std::io::Error;
            let dir=std::env::home_dir().ok_or_else(||Error::other("No home directory"))?.join("Pictures/Screenshots");
            std::fs::create_dir_all(&dir)?;
            let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(Error::other)?.as_millis();
            let path=dir.join(format!("Screenshot-{now}.png"));
            let selection::Offer::Image(img) = offer.as_ref() else { unreachable!() };
            draw::save_rgb(&path,img.w,img.h,&mut img.pixels.clone())?;
            Ok(path)
        }));
    }

    fn failed_capture(&mut self) {
        self.capture.request=None;
        self.notify("Screenshot".into(),"Could not capture this display.".into());
    }

    pub fn poll_capture(&mut self) {
        if self.capture.request.as_ref().is_some_and(|r|r.started.elapsed()>Duration::from_secs(8)) { self.failed_capture(); }
        if self.capture.saving.as_ref().is_some_and(|j|j.is_finished()) {
            match self.capture.saving.take().unwrap().join() {
                Ok(Ok(path))=>self.notify("Screenshot saved".into(),path.display().to_string()),
                Ok(Err(e))=>self.notify("Screenshot failed".into(),e.to_string()),
                Err(_)=>self.notify("Screenshot failed".into(),"Could not encode image".into()),
            }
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
                let mut request=state.capture.request.take().unwrap();
                let strokes=std::mem::take(&mut request.strokes);
                state.open("capture","",Some(output));
                state.capture.preview=Some(Preview { image:Some(wallpaper::Image { pixels,w,h }),region:request.region,pen:request.pen,strokes,..Preview::live() });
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
