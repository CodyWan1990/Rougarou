use super::*;
use smithay_client_toolkit::{
    compositor::{CompositorHandler,SurfaceData},delegate_compositor,delegate_layer,delegate_output,delegate_pointer,delegate_registry,delegate_seat,delegate_shm,
    output::OutputHandler,registry::ProvidesRegistryState,registry_handlers,
    seat::{Capability,SeatHandler,pointer::{AxisScroll,CursorIcon,PointerEvent,PointerEventKind,PointerHandler}},
    shell::wlr_layer::{LayerShellHandler,LayerSurfaceConfigure},shm::ShmHandler,
};
use wayland_client::{Dispatch,WEnum,protocol::{wl_seat::WlSeat,wl_surface::WlSurface,wl_keyboard,wl_output::Transform,wl_pointer::WlPointer}};
use std::io::Read;

impl OutputHandler for Shell{
    fn output_state(&mut self)->&mut OutputState{&mut self.outputs}
    fn new_output(&mut self,_:&Connection,_:&QueueHandle<Self>,o:WlOutput){self.desktop(o);self.update_light()}
    fn update_output(&mut self,_:&Connection,_:&QueueHandle<Self>,_:WlOutput){self.redraw()}
    fn output_destroyed(&mut self,_:&Connection,_:&QueueHandle<Self>,o:WlOutput){
        self.surfaces.retain(|s|s.output!=o);
        self.update_light();
        if !self.surfaces.iter().any(|s|s.kind==Kind::Panel){self.panel=None;self.menu=None;self.capture.preview=None;self.status.drag=None;self.status.slide=0}
    }
}
impl CompositorHandler for Shell{
    fn scale_factor_changed(&mut self,_:&Connection,_:&QueueHandle<Self>,surface:&WlSurface,factor:i32){
        if let Some(w) = &mut self.preferences && w.window.wl_surface() == surface {
            w.scale = factor.max(1);
            w.dirty = true;
        }
        if let Some(s)=self.surfaces.iter_mut().find(|s|s.layer.wl_surface()==surface){
            s.scale=factor.max(1);s.dirty=true;
        }
    }
    fn transform_changed(&mut self,_:&Connection,_:&QueueHandle<Self>,_:&WlSurface,_:Transform){}
    fn frame(&mut self,_:&Connection,_:&QueueHandle<Self>,surface:&WlSurface,_:u32){
        if let Some(s)=self.surfaces.iter_mut().find(|s|s.layer.wl_surface()==surface){s.dirty=true;}
    }
    fn surface_enter(&mut self,_:&Connection,_:&QueueHandle<Self>,_:&WlSurface,_:&WlOutput){}
    fn surface_leave(&mut self,_:&Connection,_:&QueueHandle<Self>,_:&WlSurface,_:&WlOutput){}
}
impl LayerShellHandler for Shell{
    fn closed(&mut self,_:&Connection,_:&QueueHandle<Self>,l:&LayerSurface){
        self.surfaces.retain(|s|&s.layer!=l);
        if !self.surfaces.iter().any(|s|s.kind==Kind::Panel){self.panel=None;self.menu=None;self.capture.preview=None;self.status.drag=None;self.status.slide=0}
    }
    fn configure(&mut self,_:&Connection,_:&QueueHandle<Self>,l:&LayerSurface,c:LayerSurfaceConfigure,_:u32){
        if let Some(s)=self.surfaces.iter_mut().find(|s|&s.layer==l){
            if matches!(s.kind,Kind::Panel|Kind::Toast|Kind::Osd) { s.entered.get_or_insert_with(Instant::now); }
            s.size=c.new_size;s.dirty=true;
        }
    }
}
impl SeatHandler for Shell{
    fn seat_state(&mut self)->&mut SeatState{&mut self.seats}
    fn new_seat(&mut self,_:&Connection,_:&QueueHandle<Self>,_:WlSeat){}
    fn remove_seat(&mut self,_:&Connection,_:&QueueHandle<Self>,_:WlSeat){}
    fn new_capability(&mut self,_:&Connection,q:&QueueHandle<Self>,seat:WlSeat,cap:Capability){
        match cap{
            Capability::Pointer if self.pointer.is_none()=>{
                self.pointer=self.seats.get_pointer_with_theme::<Self,SurfaceData>(q,&seat,self.shm.wl_shm(),self.compositor.create_surface(q),Default::default()).ok();
            }
            Capability::Keyboard if self.keyboard.is_none()=>self.keyboard=Some(seat.get_keyboard(q,())),
            _=>()
        }
    }
    fn remove_capability(&mut self,_:&Connection,_:&QueueHandle<Self>,_:WlSeat,cap:Capability){
        match cap{
            Capability::Pointer=>self.pointer=None,
            Capability::Keyboard=>{self.keys=None;if let Some(k)=self.keyboard.take(){k.release()}},
            _=>()
        }
    }
}
impl Dispatch<WlKeyboard,()> for Shell{
    fn event(state:&mut Self,_:&WlKeyboard,event:wl_keyboard::Event,_:&(),_:&Connection,_:&QueueHandle<Self>){
        use wl_keyboard::Event;
        match event{
            Event::Keymap{fd,size,format:WEnum::Value(wl_keyboard::KeymapFormat::XkbV1)} if size<=16*1024*1024=>{
                let mut text=String::new();
                state.keys=None;
                if std::fs::File::from(fd).take(size as u64).read_to_string(&mut text).is_ok(){
                    if text.ends_with('\0'){text.pop();}
                    let context=xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
                    state.keys=xkb::Keymap::new_from_string(&context,text,xkb::KEYMAP_FORMAT_TEXT_V1,xkb::KEYMAP_COMPILE_NO_FLAGS).map(|k|xkb::State::new(&k));
                }
            }
            Event::Modifiers{mods_depressed,mods_latched,mods_locked,group,..}=>{
                if let Some(keys)=&mut state.keys{keys.update_mask(mods_depressed,mods_latched,mods_locked,0,0,group);}
            }
            Event::Enter { ref surface, .. } | Event::Leave { ref surface, .. } => {
                if let Some(w) = &mut state.preferences && w.window.wl_surface() == surface {
                    w.focused = matches!(event, Event::Enter { .. });
                    if !w.focused { w.stop_recording(); }
                    w.dirty = true;
                }
            }
            Event::Key{key,serial,state:WEnum::Value(wl_keyboard::KeyState::Pressed),..}=>{
                state.clipboard.serial = Some(serial);
                let Some(keys)=&state.keys else{return};
                let code=xkb::Keycode::new(key.saturating_add(8));
                let (key, text) = (keys.key_get_one_sym(code), keys.key_get_utf8(code));
                if state.preferences.as_ref().is_some_and(|w| w.focused) {
                    state.preference_key(key, text, code);
                } else if state.panel.is_some() { state.key(key, text); }
            }
            _=>()
        }
    }
}
pub(super) fn scroll_steps(remainder: &mut f64, axis: AxisScroll) -> isize {
    *remainder += if axis.value120 != 0 {
        f64::from(axis.value120) / 120.
    } else if axis.discrete != 0 {
        f64::from(axis.discrete)
    } else {
        axis.absolute / 90.
    };
    let steps = remainder.trunc() as isize;
    *remainder = if axis.stop { 0. } else { remainder.fract() };
    steps
}

fn slider_value(hit:&ui::Hit,x:f64)->i32 {
    ((x-hit.x as f64)*100. / hit.w.max(1) as f64).round().clamp(0.,100.) as i32
}

impl PointerHandler for Shell {
    fn pointer_frame(&mut self, conn: &Connection, _: &QueueHandle<Self>, pointer: &WlPointer, events: &[PointerEvent]) {
        for event in events {
            if self.preferences.as_ref().is_some_and(|w| w.window.wl_surface() == &event.surface) {
                self.preference_pointer(conn, pointer, event);
                continue;
            }
            let Some(s) = self.surfaces.iter_mut().find(|s| s.layer.wl_surface() == &event.surface) else {
                continue;
            };
            let (x, y) = event.position;
            if s.kind == Kind::Panel && let Some(preview) = &mut self.capture.preview {
                preview.pointer((x as i32,y as i32),&event.kind);
                s.dirty=true;
                continue;
            }
            if s.kind==Kind::Panel && let Some((i,_))=self.status.drag {
                if let Some(track)=s.hits.iter().find(|h|matches!(h.action,ui::Action::Slider(n) if n==i)) {
                    let value=slider_value(track,x);
                    s.dirty=true;
                    match event.kind {
                        PointerEventKind::Motion {..} => self.status.drag=Some((i,value)),
                        PointerEventKind::Release {button:0x110,..} => {
                            self.status.drag=None;
                            let cmd=["volume-set","mic-volume-set","brightness-set"][i];
                            let reply=self.message(&format!("{cmd} {value}%"));
                            if reply.starts_with("error:") { self.notify("Controls".into(),reply); }
                        }
                        PointerEventKind::Leave {..} => self.status.drag=None,
                        _=>()
                    }
                    continue;
                }
                self.status.drag=None;
            }
            let hit = s.hits.iter().find(|h| h.contains(x as i32, y as i32));
            match event.kind {
                PointerEventKind::Leave { .. } if matches!(s.kind,Kind::Bar|Kind::Dock) => {
                    s.hovered = false;
                    self.update_bars();
                }
                PointerEventKind::Enter { .. } => {
                    if matches!(s.kind,Kind::Bar|Kind::Dock) {
                        s.hovered = true;
                        self.update_bars();
                    }
                    if let Some(p) = &self.pointer {
                        let _ = p.set_cursor(conn, CursorIcon::Default);
                    }
                }
                PointerEventKind::Motion { .. } if s.kind == Kind::Panel && self.panel.as_deref() != Some("calendar") => {
                    if self.panel.as_deref()==Some("launcher") {
                        let hint=hit.and_then(|h|launcher::hint(&h.action,&self.settings));
                        if self.status.launcher.hint!=hint { self.status.launcher.hint=hint; s.dirty=true; }
                    }
                    let row = s.hits.iter().filter(|h| !matches!(h.action, ui::Action::Browse(..) | ui::Action::LauncherToggle(_) | ui::Action::Tab(_) | ui::Action::Slider(_) | ui::Action::Close | ui::Action::Back | ui::Action::Provider(_) | ui::Action::Page(_)))
                        .position(|h| h.contains(x as i32, y as i32));
                    if let Some(row) = row {
                        let page = ui::page_size(self.panel.as_deref().unwrap_or_default(),s.size);
                        let index = self.selected / page * page + row;
                        if self.selected != index {
                            self.selected = index;
                            s.dirty = true;
                        }
                    }
                }
                PointerEventKind::Axis { vertical, .. } if s.kind == Kind::Panel => {
                    let steps = scroll_steps(&mut s.scroll, vertical);
                    if steps != 0 {
                        self.scroll_panel(steps);
                    }
                }
                PointerEventKind::Press {button:0x111,..} if s.kind==Kind::Panel && self.panel.as_deref()==Some("launcher") => {
                    if let Some(ui::Hit{action:ui::Action::Launch(i),..})=hit {let index=*i; self.app_menu(index);}
                }
                PointerEventKind::Press {button:0x111,..} if s.kind==Kind::Panel && self.panel.as_deref()==Some("control-center") => {
                    if let Some(action)=hit.and_then(|h|center::secondary(&h.action)) { self.activate(action,None); }
                }
                PointerEventKind::Press { button:0x111,.. } if s.kind == Kind::Dock => {
                    let index = ((x as i32)-82).div_euclid(dock::STEP);
                    if index < 0 || hit.is_none() { continue; }
                    let output=s.output.clone();
                    let name=self.outputs.info(&output).and_then(|i|i.name).unwrap_or_default();
                    let windows=self.snapshot["windows"].as_array().map(Vec::as_slice).unwrap_or_default();
                    let items=dock::items(&self.settings,&self.apps,windows,&name);
                    if let Some(item)=items.get(index as usize) {
                        let rows=dock::menu(item,&self.settings,&self.apps);
                        self.open("dock-context","",Some(output));
                        self.status.context=rows;
                    }
                }
                PointerEventKind::Press { button: 0x110, serial, .. } => {
                    self.clipboard.serial = Some(serial);
                    if let Some(track @ ui::Hit {action:ui::Action::Slider(i),..})=hit {
                        self.status.drag=Some((*i,slider_value(track,x)));
                        s.dirty=true;
                    } else if let Some(hit) = hit {
                        let action = hit.action.clone();
                        let output = s.output.clone();
                        self.activate(action, Some(output));
                    } else if s.kind != Kind::Panel {
                        self.close();
                    }
                }
                _ => (),
            }
        }
    }
}

#[test]
fn wheel_tracks_fractional_steps_without_double_counting() {
    let mut delta = 0.;
    let half = AxisScroll { value120: 60, absolute: 15., ..Default::default() };
    assert_eq!(scroll_steps(&mut delta, half), 0);
    assert_eq!(scroll_steps(&mut delta, half), 1);
    assert_eq!(scroll_steps(&mut delta, AxisScroll { discrete: -1, ..Default::default() }), -1);
    assert_eq!(scroll_steps(&mut delta, AxisScroll { absolute: -91., ..Default::default() }), -1);
}

impl ShmHandler for Shell{fn shm_state(&mut self)->&mut Shm{&mut self.shm}}
impl ProvidesRegistryState for Shell{
    fn registry(&mut self)->&mut RegistryState{&mut self.registry}
    registry_handlers![OutputState,SeatState];
}
delegate_compositor!(Shell);
delegate_output!(Shell);
delegate_layer!(Shell);
delegate_shm!(Shell);
delegate_pointer!(Shell);
delegate_seat!(Shell);
delegate_registry!(Shell);

#[test]
fn dragging_past_slider_edges_clamps_and_previews_only_that_device() {
    let track=ui::Hit{x:180,y:80,w:200,h:36,action:ui::Action::Slider(1)};
    assert_eq!(slider_value(&track,0.),0);
    assert_eq!(slider_value(&track,305.),63);
    assert_eq!(slider_value(&track,500.),100);
    let mut status=Status::default();
    status.drag=Some((1,63));
    assert_eq!(status.tiles(true).map(|(_,level)|level),[None,Some(63),None]);
    assert!(status.levels[1].is_none());
}
