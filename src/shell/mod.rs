mod apps;
mod calendar;
mod icons;
mod dock;
mod menu;
mod control;
pub(crate) mod draw;
mod settings;
mod services;
mod radio;
use radio::{Radio, Request};
mod status;
use status::{Device, Level, Status};
mod ui;
mod wayland;

use apps::App;
use control::Control;
use draw::Canvas;
use settings::Settings;
use serde_json::{Value,json};
use std::{ffi::OsString,io::Write,time::{Duration,Instant}};
use smithay_client_toolkit::{
    compositor::CompositorState,output::OutputState,registry::RegistryState,
    reexports::{calloop::EventLoop,calloop_wayland_source::WaylandSource},
    seat::{SeatState,pointer::ThemedPointer},
    shell::{WaylandSurface,wlr_layer::{Anchor,KeyboardInteractivity,Layer,LayerShell,LayerSurface}},
    shm::{Shm,slot::SlotPool},
};
use wayland_client::{Connection,QueueHandle,globals::registry_queue_init,protocol::{wl_keyboard::WlKeyboard,wl_output::WlOutput,wl_shm}};
use xkbcommon::xkb;
type Result<T>=std::result::Result<T,Box<dyn std::error::Error>>;

pub fn cli(args:Vec<OsString>)->Result<()>{
    let args=args.into_iter().map(|s|s.into_string().map_err(|_|"invalid UTF-8 argument")).collect::<std::result::Result<Vec<_>,_>>()?;
    match args.first().map(String::as_str){
        Some("theme") if args[1..] == ["--list-templates"] => settings::list_templates(),
        Some("dmenu")=>menu::choose(&args[1..]),
        Some("msg")=>Ok(control::send(&args[1..])?),
        Some("config") if args.get(1).is_some_and(|s|s=="validate") && args.len()<=3=>{
            Settings::load(args.get(2).map(std::path::Path::new))?;
            Ok(())
        }
        Some("--version"|"-v")=>{println!("paw2 {}",env!("CARGO_PKG_VERSION"));Ok(())}
        Some("--help"|"-h")=>{crate::print_usage();Ok(())}
        Some("--daemon"|"-d") if args.len()==1=>{
            std::process::Command::new(std::env::current_exe()?).arg("shell").spawn()?;
            Ok(())
        }
        None|Some("shell") if args.len()<=1=>run(),
        _=>Err("unsupported shell command".into())
    }
}

#[derive(Clone,Copy,PartialEq,Debug)]
enum Kind{Background,Bar,Dock,Panel,Toast,Osd}
struct Surface{
    layer:LayerSurface,output:WlOutput,kind:Kind,size:(u32,u32),scale:i32,dirty:bool,
    scroll: f64,
    requested_width: u32,
    hits:Vec<ui::Hit>,
}
struct Shell{
    registry:RegistryState,seats:SeatState,outputs:OutputState,compositor:CompositorState,
    layers:LayerShell,shm:Shm,pool:SlotPool,pointer:Option<ThemedPointer>,keyboard:Option<WlKeyboard>,
    keys:Option<xkb::State>,surfaces:Vec<Surface>,qh:QueueHandle<Self>,
    control:Control,snapshot:Value,settings:Settings,apps:Vec<App>,
    panel:Option<String>,query:String,selected:usize,clock:String,
    menu:Option<(menu::Menu,std::os::unix::net::UnixStream)>,
    toast:Option<(String,String,Instant)>,
    status: Status,
    osd_enabled: bool,
    jobs: Vec<services::Job>,
    radios: Vec<radio::Job>,
}

fn run()->Result<()>{
    let conn=Connection::connect_to_env()?;
    let (globals,queue)=registry_queue_init::<Shell>(&conn)?;
    let qh=queue.handle();
    let shm=Shm::bind(&globals,&qh)?;
    let control=Control::new()?;
    let settings=Settings::load(None).unwrap_or_else(|error|{
        tracing::warn!(%error,"using default shell settings");
        Settings::from_values(&toml::Value::Table(Default::default())).unwrap()
    });
    let mut revision = settings::revision().ok();
    let mut last_check = Instant::now();
    let mut status = Status::default();
    status.sample(settings.monitor);
    let mut last_sample = Instant::now();
    let mut state=Shell{
        registry:RegistryState::new(&globals),seats:SeatState::new(&globals,&qh),
        outputs:OutputState::new(&globals,&qh),compositor:CompositorState::bind(&globals,&qh)?,
        layers:LayerShell::bind(&globals,&qh)?,pool:SlotPool::new(4096,&shm)?,shm,
        pointer:None,keyboard:None,keys:None,surfaces:vec![],qh,
        control,snapshot:Value::Null,settings,apps:App::all(),panel:None,query:String::new(),
        selected:0,clock:String::new(),menu:None,toast:None,status,osd_enabled:true,jobs:vec![],radios:vec![],
    };
    let mut event_loop=EventLoop::try_new()?;
    WaylandSource::new(conn,queue).insert(event_loop.handle())?;
    loop{
        event_loop.dispatch(Duration::from_millis(60),&mut state)?;
        if let Some(snapshot)=state.control.snapshot()?{
            state.snapshot=snapshot;
            if state.panel.as_deref() == Some("windows") {
                let count = state.snapshot["windows"].as_array().map_or(0, Vec::len);
                state.selected = state.selected.min(count.saturating_sub(1));
            }
            state.redraw();
        }
        for (mut client,line) in state.control.requests(){
            if let Some(request) = line.strip_prefix("dmenu ") {
                state.menu_request(client, request);
                continue;
            }
            if let Some((radio, request)) = radio::parse(&line) {
                state.request_radio(radio, request, Some(client));
                continue;
            }
            let reply=state.message(&line);
            let _=client.write_all(reply.as_bytes());
        }
        let clock=ui::clock();
        if clock!=state.clock{
            state.clock=clock;
            for s in &mut state.surfaces {
                if s.kind == Kind::Bar || (s.kind == Kind::Panel && state.panel.as_deref() == Some("calendar")) {
                    s.dirty = true;
                }
            }
        }
        if state.toast.as_ref().is_some_and(|t|t.2.elapsed()>Duration::from_secs(5)){
            state.dismiss();
        }
        if last_sample.elapsed() >= Duration::from_secs(2) {
            last_sample = Instant::now();
            state.status.sample(state.settings.monitor);
            if state.panel.as_deref() == Some("sound") {
                services::Job::refresh(&mut state.jobs);
            }
            if state.panel.as_deref() == Some("control-center") {
                state.refresh_radios();
            }
            state.refresh_status();
        }
        state.update_radios();
        state.update_levels();
        if last_check.elapsed() >= Duration::from_secs(1) {
            last_check = Instant::now();
            if let Ok(next) = settings::revision() && revision.as_ref() != Some(&next) {
                revision = Some(next);
                let result = state.message("config-reload");
                if result.starts_with("error:") {
                    state.notify("Settings unchanged".into(), result);
                }
            }
        }
        crate::reap_children();
        state.paint()?;
    }
}

impl Shell{
    fn dock_width(&self, output: &WlOutput) -> u32 {
        let name = self.outputs.info(output).and_then(|i| i.name).unwrap_or_default();
        let windows = self.snapshot["windows"].as_array().map(Vec::as_slice).unwrap_or_default();
        dock::width(dock::items(&self.settings, &self.apps, windows, &name).len())
    }

    fn add(&mut self,output:WlOutput,kind:Kind){
        let (level,anchor,w,h,zone)=match kind{
            Kind::Background=>(Layer::Background,Anchor::all(),0,0,-1),
            Kind::Bar=>(Layer::Top,Anchor::TOP|Anchor::LEFT|Anchor::RIGHT,0,38,38),
            Kind::Dock=>(Layer::Top,Anchor::BOTTOM,self.dock_width(&output),60,if self.settings.reserve{60}else{0}),
            Kind::Panel=>(Layer::Overlay,Anchor::empty(),480,408,0),
            Kind::Osd => (Layer::Overlay, Anchor::BOTTOM, 304, 70, 0),
            Kind::Toast=>(Layer::Overlay,Anchor::TOP|Anchor::RIGHT,340,84,0),
        };
        let surface=self.compositor.create_surface(&self.qh);
        let layer=self.layers.create_layer_surface(&self.qh,surface,level,Some("paw2-shell"),Some(&output));
        layer.set_anchor(anchor);
        layer.set_size(w,h);
        layer.set_exclusive_zone(zone);
        if kind==Kind::Dock{layer.set_margin(0,0,12,0)}
        if kind == Kind::Osd { layer.set_margin(0, 0, 90, 0) }
        if kind==Kind::Toast{layer.set_margin(12,12,0,0)}
        if kind==Kind::Panel{layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive)}
        layer.commit();
        self.surfaces.push(Surface{layer,output,kind,size:(0,0),scale:1,dirty:false,scroll:0.,requested_width:w,hits:vec![]});
    }
    fn desktop(&mut self,output:WlOutput){
        self.add(output.clone(),Kind::Background);
        if self.settings.bar{self.add(output.clone(),Kind::Bar)}
        if self.settings.dock{self.add(output,Kind::Dock)}
    }
    fn focused(&self)->Option<WlOutput>{
        let name=self.snapshot["outputs"].as_array()?.iter().find(|o|o["focused"]==true)?["name"].as_str()?;
        self.outputs.outputs().find(|o|self.outputs.info(o).and_then(|i|i.name).as_deref()==Some(name))
    }
    fn redraw(&mut self){
        for s in &mut self.surfaces{if s.kind!=Kind::Background{s.dirty=true}}
    }
    fn paint(&mut self)->Result<()>{
        for i in 0..self.surfaces.len(){
            let s=&self.surfaces[i];
            if !s.dirty || s.size.0==0 || s.size.1==0{continue}
            if s.kind == Kind::Dock {
                let width = self.dock_width(&s.output);
                if width != s.requested_width {
                    s.layer.set_size(width, 60);
                    self.surfaces[i].requested_width = width;
                }
            }
            let s = &self.surfaces[i];
            let scale=s.scale;
            let (w,h)=(i32::try_from(s.size.0)?.checked_mul(scale).ok_or("invalid width")?,i32::try_from(s.size.1)?.checked_mul(scale).ok_or("invalid height")?);
            if w<=0 || h<=0 || i64::from(w)*i64::from(h)>64*1024*1024{return Err("invalid surface size".into())}
            let (buffer,data)=self.pool.create_buffer(w,h,w*4,wl_shm::Format::Argb8888)?;
            let name=self.outputs.info(&s.output).and_then(|i|i.name).unwrap_or_default();
            let mut hits=vec![];
            Canvas::paint(data,w,h,scale,|c|ui::draw(c,s.kind,&name,&self.settings,&self.snapshot,&self.apps,self.panel.as_deref(),&self.query,self.selected,&self.clock,self.toast.as_ref(),self.menu.as_ref().map(|(menu,_)|menu),&self.status,&mut hits));
            let surface=s.layer.wl_surface();
            surface.set_buffer_scale(scale);
            surface.damage_buffer(0,0,w,h);
            buffer.attach_to(surface)?;
            s.layer.commit();
            self.surfaces[i].dirty=false;
            self.surfaces[i].hits=hits;
        }
        Ok(())
    }
    fn close(&mut self){
        self.menu=None;
        self.panel=None;
        self.redraw();
        self.surfaces.retain(|s|s.kind!=Kind::Panel);
    }
    fn open(&mut self,panel:&str,query:&str,output:Option<WlOutput>){
        self.close();
        let Some(out)=output.or_else(||self.focused()).or_else(||self.outputs.outputs().next()) else{return};
        self.panel=Some(panel.into());
        self.status.month = 0;
        self.query=query.into();
        self.selected=0;
        if panel == "control-center" { self.refresh_radios(); }
        if panel == "sound" { services::Job::refresh(&mut self.jobs); }
        if panel=="launcher"{self.apps=App::all()}
        self.redraw();
        self.add(out,Kind::Panel);
    }
    fn dismiss(&mut self){
        self.toast=None;
        self.surfaces.retain(|s|s.kind!=Kind::Toast);
    }
    fn notify(&mut self,title:String,body:String){
        self.dismiss();
        if self.status.dnd{return}
        let out=self.focused().or_else(||self.outputs.outputs().next());
        if let Some(out)=out{
            self.toast=Some((title,body,Instant::now()));
            self.add(out,Kind::Toast);
        }
    }
    fn refresh_status(&mut self) {
        for surface in &mut self.surfaces {
            if surface.kind == Kind::Bar || (surface.kind == Kind::Panel
                && matches!(self.panel.as_deref(), Some("sound" | "control-center"))) {
                surface.dirty = true;
            }
        }
    }

    fn hide_osd(&mut self) {
        self.status.osd = None;
        self.surfaces.retain(|s| s.kind != Kind::Osd);
    }

    fn show_osd(&mut self, device: Device, level: Level) {
        if !self.osd_enabled || !self.settings.osd_kinds[device as usize] { return; }
        self.status.osd = Some((device, level, Instant::now()));
        if let Some(s) = self.surfaces.iter_mut().find(|s| s.kind == Kind::Osd) {
            s.dirty = true;
        } else if let Some(output) = self.focused().or_else(|| self.outputs.outputs().next()) {
            self.add(output, Kind::Osd);
        }
    }

    fn update_levels(&mut self) {
        if self.status.osd.is_some_and(|(_, _, start)| {
            start.elapsed() >= Duration::from_millis(self.settings.osd_delay_ms)
        }) {
            self.hide_osd();
        }
        let mut i = 0;
        while i < self.jobs.len() {
            let Some(update) = self.jobs[i].poll() else {
                i += 1;
                continue;
            };
            self.jobs.remove(i);
            match update {
                services::Update::Reading(device, level, show) => {
                    self.status.levels[device as usize] = level;
                    if show {
                        if let Some(level) = level {
                            self.show_osd(device, level);
                        } else {
                            self.notify(device.label().into(), "Could not read the current level".into());
                        }
                    }
                    self.refresh_status();
                }
                services::Update::Failed(device) => {
                    self.notify(device.label().into(), "Could not change this device".into());
                }
            }
        }
    }

    fn refresh_radios(&mut self) {
        for radio in Radio::ALL {
            self.request_radio(radio, Request::Status, None);
        }
    }

    fn request_radio(&mut self, radio: Radio, request: Request, client: Option<std::os::unix::net::UnixStream>) {
        if self.radios.iter().any(|job| job.radio == radio) {
            if let Some(mut client) = client {
                let _ = client.write_all(b"error: radio busy");
            } else if request != Request::Status {
                self.notify(radio.name().into(), "Checking device, try again shortly".into());
            }
            return;
        }
        if let Some(job) = radio::Job::start(radio, request, client) {
            self.radios.push(job);
            if request != Request::Status {
                self.status.switching[radio as usize] = true;
                self.refresh_status();
            }
        }
    }

    fn update_radios(&mut self) {
        for i in (0..self.radios.len()).rev() {
            if !self.radios[i].ready() { continue; }
            let job = self.radios.swap_remove(i);
            let (radio, request) = (job.radio, job.request);
            let result = job.finish();
            self.status.radios[radio as usize] = result.ok();
            self.status.switching[radio as usize] = false;
            if request != Request::Status {
                let message = match result {
                    Ok(true) => "On",
                    Ok(false) => "Off",
                    Err(error) => error,
                };
                if result.is_err() || self.osd_enabled {
                    self.notify(radio.name().into(), message.into());
                }
            }
            self.refresh_status();
        }
    }

    fn message(&mut self,line:&str)->String{
        let words=line.split_whitespace().collect::<Vec<_>>();
        match words.as_slice(){
            ["status"]=>return json!({"running":true,"panel":self.panel,"dock":self.settings.dock,"bar":self.settings.bar}).to_string(),
            ["panel-close",..]|["settings-close"]|["window-switcher","close"|"hide"]=>self.close(),
            ["panel-open"|"panel-toggle",p @ ("launcher"|"control-center"|"sound"|"calendar"),rest @ ..]=>{
                let target = if *p == "control-center" && rest.first() == Some(&"calendar") {
                    "calendar"
                } else {
                    *p
                };
                if words[0] == "panel-toggle" && self.panel.as_deref() == Some(target) {
                    self.close();
                } else {
                    self.open(target, &rest.join(" "), None);
                }
            }
            ["settings-toggle",..] if self.panel.as_deref()==Some("settings")=>self.close(),
            ["settings-open"|"settings-toggle",..]=>self.open("settings","",None),
            ["window-switcher"]=>self.open("windows","",None),
            ["config-reload"|"dock-reload"]=>{
                self.settings=match Settings::load(None){Ok(s)=>s,Err(e)=>return format!("error: {e}")};
                if self.status.osd.is_some_and(|(device, _, _)| !self.settings.osd_kinds[device as usize]) {
                    self.hide_osd();
                }
                self.status.sample(self.settings.monitor);
                self.surfaces.retain(|s|matches!(s.kind,Kind::Panel|Kind::Toast|Kind::Osd));
                for o in self.outputs.outputs().collect::<Vec<_>>(){self.desktop(o)}
                self.redraw();
            }
            [cmd @ ("dock-toggle"|"dock-show"|"dock-hide"|"bar-toggle"|"bar-show"|"bar-hide")]=>{
                let (kind,show)=if cmd.starts_with("dock"){(Kind::Dock,&mut self.settings.dock)}else{(Kind::Bar,&mut self.settings.bar)};
                *show=if cmd.ends_with("toggle"){!*show}else{cmd.ends_with("show")};
                if *show{
                    for o in self.outputs.outputs().collect::<Vec<_>>(){
                        if !self.surfaces.iter().any(|s|s.output==o && s.kind==kind){self.add(o,kind)}
                    }
                }else{self.surfaces.retain(|s|s.kind!=kind)}
            }
            [name @ ("osd-enable" | "osd-disable" | "osd-toggle")] => {
                self.osd_enabled = match *name {
                    "osd-enable" => true,
                    "osd-disable" => false,
                    _ => !self.osd_enabled,
                };
                if !self.osd_enabled { self.hide_osd(); }
                if *name == "osd-toggle" {
                    return if self.osd_enabled { "on" } else { "off" }.into();
                }
            }
            [name @ ("volume-osd" | "mic-volume-osd" | "brightness-osd"), value] => {
                let Some((device, level)) = services::display_level(name, value) else {
                    return "error: expected a volume or brightness level".into();
                };
                self.show_osd(device, level);
            }
            ["notification-show",_,..]=>{
                let raw=line.trim_start().strip_prefix("notification-show").unwrap().trim_start();
                if let Ok(v)=serde_json::from_str::<Value>(raw){
                    let Some(title)=v["summary"].as_str() else{return "error: missing summary".into()};
                    self.notify(title.into(),v["body"].as_str().unwrap_or("").into())
                }else{self.notify(raw.into(),String::new())}
            }
            ["notification-dnd-status"]=>return if self.status.dnd{"on"}else{"off"}.into(),
            ["notification-dnd-set","on"|"off"]=>self.status.dnd=words[1]=="on",
            ["notification-dnd-toggle"]=>self.status.dnd=!self.status.dnd,
            ["theme-toggle"|"theme-mode-toggle"]=>self.settings.light=!self.settings.light,
            ["color-scheme-set","builtin",name @ ..] => {
                let Ok(palette) = settings::palette(&name.join(" ")) else {
                    return "error: unknown palette".into();
                };
                self.settings.palette = Some(palette);
            }
            ["theme-mode-get"]=>return if self.settings.light{"light"}else{"dark"}.into(),
            ["theme-mode-set",mode @ ("dark"|"light")]=>self.settings.light=*mode=="light",
            ["workspace-switch",dir @ ("prev"|"next")] | ["paw2-layout",dir @ "prev"]=>{
                let Some(out)=self.snapshot["outputs"].as_array().and_then(|a|a.iter().find(|o|o["focused"]==true)) else{return "error: no focused monitor".into()};
                if words[0]=="workspace-switch"{
                    let active=out["active"].as_u64().unwrap_or(0);
                    let last=out["occupied"].as_array().map_or(0,|a|a.len().saturating_sub(1) as u64);
                    let index=if *dir=="next"{(active+1).min(last)}else{active.saturating_sub(1)};
                    self.control.action(json!({"cmd":"focus-workspace","index":index}));
                }else if let Some(layouts)=self.snapshot["layouts"].as_array()
                    && let Some(i)=layouts.iter().position(|l|l==&out["layout"]){
                    self.control.action(json!({"cmd":"set-layout","layout":layouts[(i+layouts.len()-1)%layouts.len()]}));
                }
            }
            ["keyboard-layout-cycle"] => self.control.action(json!({"cmd":"cycle-keyboard-layout"})),
            ["taskbar-cycle", direction @ ("next"|"prev")] => {
                if let Some(list) = self.snapshot["windows"].as_array() && !list.is_empty() {
                    let focused = list.iter().position(|w|w["focused"]==true);
                    let index = match (focused,*direction) {
                        (Some(i),"prev") => (i+list.len()-1)%list.len(),
                        (Some(i),_) => (i+1)%list.len(),
                        _ => 0,
                    };
                    self.control.action(json!({"cmd":"focus-window","id":list[index]["id"]}));
                }
            }
            ["wallpaper-get"] => return self.settings.wallpaper.clone()
                .unwrap_or_else(||settings::asset("paw2-default-bg.png")).display().to_string(),
            ["wallpaper-set",_,..] => {
                let path = std::path::PathBuf::from(line.trim_start()["wallpaper-set".len()..].trim_start());
                if !path.is_absolute() || !path.is_file() || !path.extension().is_some_and(|s| s.eq_ignore_ascii_case("png")) {
                    return "error: expected an absolute PNG file path".into();
                }
                self.settings.wallpaper = Some(path);
                for s in &mut self.surfaces {
                    if s.kind==Kind::Background {s.dirty=true}
                }
            }
            ["notification-clear-active"]=>self.dismiss(),
            ["paw2-overview"|"overview-toggle"]=>self.control.action(json!({"cmd":"toggle-overview"})),
            ["paw2-layout","next"]=>self.control.action(json!({"cmd":"set-layout"})),
            ["paw2-layout",layout] if self.snapshot["layouts"].as_array().is_some_and(|l|l.iter().any(|v|v==*layout))=>self.control.action(json!({"cmd":"set-layout","layout":layout})),
            _=>return services::start(&words, &mut self.jobs),
        }
        if self.status.dnd{self.dismiss()}
        self.redraw();
        "ok\n".into()
    }
}
