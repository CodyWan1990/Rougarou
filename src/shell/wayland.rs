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
    fn new_output(&mut self,_:&Connection,_:&QueueHandle<Self>,o:WlOutput){self.desktop(o)}
    fn update_output(&mut self,_:&Connection,_:&QueueHandle<Self>,_:WlOutput){self.redraw()}
    fn output_destroyed(&mut self,_:&Connection,_:&QueueHandle<Self>,o:WlOutput){
        self.surfaces.retain(|s|s.output!=o);
        if !self.surfaces.iter().any(|s|s.kind==Kind::Panel){self.panel=None;self.menu=None}
    }
}
impl CompositorHandler for Shell{
    fn scale_factor_changed(&mut self,_:&Connection,_:&QueueHandle<Self>,surface:&WlSurface,factor:i32){
        if let Some(s)=self.surfaces.iter_mut().find(|s|s.layer.wl_surface()==surface){
            s.scale=factor.max(1);s.dirty=true;
        }
    }
    fn transform_changed(&mut self,_:&Connection,_:&QueueHandle<Self>,_:&WlSurface,_:Transform){}
    fn frame(&mut self,_:&Connection,_:&QueueHandle<Self>,_:&WlSurface,_:u32){}
    fn surface_enter(&mut self,_:&Connection,_:&QueueHandle<Self>,_:&WlSurface,_:&WlOutput){}
    fn surface_leave(&mut self,_:&Connection,_:&QueueHandle<Self>,_:&WlSurface,_:&WlOutput){}
}
impl LayerShellHandler for Shell{
    fn closed(&mut self,_:&Connection,_:&QueueHandle<Self>,l:&LayerSurface){
        self.surfaces.retain(|s|&s.layer!=l);
        if !self.surfaces.iter().any(|s|s.kind==Kind::Panel){self.panel=None;self.menu=None}
    }
    fn configure(&mut self,_:&Connection,_:&QueueHandle<Self>,l:&LayerSurface,c:LayerSurfaceConfigure,_:u32){
        if let Some(s)=self.surfaces.iter_mut().find(|s|&s.layer==l){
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
            Event::Key{key,state:WEnum::Value(wl_keyboard::KeyState::Pressed),..} if state.panel.is_some()=>{
                let Some(keys)=&state.keys else{return};
                let code=xkb::Keycode::new(key.saturating_add(8));
                state.key(keys.key_get_one_sym(code),keys.key_get_utf8(code));
            }
            _=>()
        }
    }
}
fn scroll_steps(remainder: &mut f64, axis: AxisScroll) -> isize {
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

impl PointerHandler for Shell {
    fn pointer_frame(&mut self, conn: &Connection, _: &QueueHandle<Self>, _: &WlPointer, events: &[PointerEvent]) {
        for event in events {
            let Some(s) = self.surfaces.iter_mut().find(|s| s.layer.wl_surface() == &event.surface) else {
                continue;
            };
            let (x, y) = event.position;
            let hit = s.hits.iter().find(|h| h.contains(x as i32, y as i32));
            match event.kind {
                PointerEventKind::Enter { .. } => {
                    if let Some(p) = &self.pointer {
                        let _ = p.set_cursor(conn, CursorIcon::Default);
                    }
                }
                PointerEventKind::Motion { .. } if s.kind == Kind::Panel && self.panel.as_deref() != Some("calendar") => {
                    let row = s.hits.iter().filter(|h| !matches!(h.action, ui::Action::Close))
                        .position(|h| h.contains(x as i32, y as i32));
                    if let Some(row) = row {
                        let page = ui::page_size(self.panel.as_deref().unwrap_or_default());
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
                PointerEventKind::Press { button: 0x110, .. } => {
                    if let Some(hit) = hit {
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
