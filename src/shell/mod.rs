mod appearance;
mod apps;
mod calendar;
mod icons;
mod devices;
mod dock;
mod bar;
mod menu;
mod preferences;
mod fields;
mod light;
mod launcher;
mod completions;
mod selection;
mod session;
mod notifications;
mod wallpaper;
mod capture;
pub(crate) const SETTINGS_ID: &str = "paw-MAX.settings";
mod control;
mod center;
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
        Some("completions") if args.len()==2 => completions::write(&args[1]),
        Some("config") if args.get(1).is_some_and(|s|s=="export") && args.len()<=3 => {
            let mode = args.get(2).map(String::as_str).unwrap_or("merged");
            if !matches!(mode,"merged"|"full") {return Err("Expected merged or full".into());}
            print!("{}", settings::export(mode=="full")?);
            Ok(())
        }
        Some("msg") if args[1..] == ["--help"] => { println!("{}",completions::MESSAGES); Ok(()) }
        Some("msg")=>Ok(control::send(&args[1..])?),
        Some("config") if args.get(1).is_some_and(|s|s=="validate") && args.len()<=3=>{
            Settings::load(args.get(2).map(std::path::Path::new))?;
            Ok(())
        }
        Some("--version"|"-v")=>{println!("{} {}",env!("CARGO_BIN_NAME"),env!("CARGO_PKG_VERSION"));Ok(())}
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
    entered: Option<Instant>,
    scroll: f64,
    hovered: bool,
    bar_state: Option<(u32, bool, bool)>,
    requested_width: u32,
    hits:Vec<ui::Hit>,
}
struct Shell{
    registry:RegistryState,seats:SeatState,outputs:OutputState,compositor:CompositorState,
    xdg: smithay_client_toolkit::shell::xdg::XdgShell,
    preferences: Option<preferences::Preferences>,
    capture: capture::Capture,
    revision: Option<Vec<(std::path::PathBuf, std::time::SystemTime)>>,
    background: wallpaper::Background,
    notifications: Option<notifications::Service>,
    clipboard: selection::Clipboard,
    light: light::Light,
    inhibit: Option<preferences::Manager>,
    layers:LayerShell,shm:Shm,pool:SlotPool,pointer:Option<ThemedPointer>,keyboard:Option<WlKeyboard>,
    keys:Option<xkb::State>,surfaces:Vec<Surface>,qh:QueueHandle<Self>,
    control:Control,snapshot:Value,settings:Settings,apps:Vec<App>,
    panel:Option<String>,query:String,selected:usize,clock:String,
    menu:Option<(menu::Menu,std::os::unix::net::UnixStream)>,
    toast:Option<(String,String,Instant)>,
    status: Status,
    logout: bool,
    osd_enabled: bool,
    jobs: Vec<services::Job>,
    radios: Vec<radio::Job>,
    devices: Vec<devices::Job>,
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
    let revision = settings::revision().ok();
    let mut last_check = Instant::now();
    let mut status = Status::default();
    status.direct = std::env::var_os("PAW_MAX_DIRECT").as_deref() == Some(std::ffi::OsStr::new("1"));
    status.sample(settings.monitor);
    let mut last_sample = Instant::now();
    let mut state=Shell{
        revision,
        capture: capture::Capture::new(&globals,&qh),
        background: wallpaper::Background::default(),
        notifications: notifications::Service::start(settings.daemon),
        clipboard: selection::Clipboard::new(&globals,&qh),
        light: light::Light::new(&globals,&qh),
        inhibit: globals.bind(&qh, 1..=1, ()).ok(),
        registry:RegistryState::new(&globals),seats:SeatState::new(&globals,&qh),
        outputs:OutputState::new(&globals,&qh),compositor:CompositorState::bind(&globals,&qh)?,
        xdg:smithay_client_toolkit::shell::xdg::XdgShell::bind(&globals, &qh)?,preferences:None,
        layers:LayerShell::bind(&globals,&qh)?,pool:SlotPool::new(4096,&shm)?,shm,
        pointer:None,keyboard:None,keys:None,surfaces:vec![],qh,
        control,snapshot:Value::Null,settings,apps:App::all(),panel:None,query:String::new(),
        selected:0,clock:String::new(),menu:None,toast:None,status,logout:false,osd_enabled:true,jobs:vec![],radios:vec![],devices:vec![],
    };
    let default_wallpaper = settings::asset("paw2-default-bg.png");
    let mut event_loop=EventLoop::try_new()?;
    WaylandSource::new(conn,queue).insert(event_loop.handle())?;
    loop{
        event_loop.dispatch(Duration::from_millis(60),&mut state)?;
        if state.logout { return Ok(()); }
        if let Some(snapshot)=state.control.snapshot()?{
            state.status.visit(&state.snapshot, &snapshot);
            state.snapshot=snapshot;
            if state.settings.bar_hide == settings::AutoHide::Smart || state.settings.dock_hide == settings::AutoHide::Smart { state.update_bars(); }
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
            if let Some(panel) = line.split_whitespace().next().and_then(devices::Panel::for_command) {
                state.request_device(panel, &line, Some(client));
                continue;
            }
            let reply=state.message(&line);
            let _=client.write_all(reply.as_bytes());
        }
        let clock=ui::clock();
        if clock!=state.clock{
            state.clock=clock;
            state.update_light();
            for s in &mut state.surfaces {
                if s.kind == Kind::Bar || (s.kind == Kind::Panel && matches!(state.panel.as_deref(),Some("calendar"|"control-center"))) {
                    s.dirty = true;
                }
            }
        }
        state.poll_capture();
        state.poll_notifications();
        if last_sample.elapsed() >= Duration::from_secs(2) {
            last_sample = Instant::now();
            state.status.sample(state.settings.monitor);
            if matches!(state.panel.as_deref(),Some("sound"|"monitor")) || state.settings.lanes.iter().flatten().any(|id| matches!(id.as_str(),"volume"|"brightness")) {
                services::Job::refresh(&mut state.jobs);
            }
            if matches!(state.panel.as_deref(),Some("control-center"|"network"|"bluetooth")) {
                state.refresh_radios();
            }
            if let Some(panel) = state.panel.as_deref().and_then(devices::Panel::for_panel) {
                state.request_device(panel, "", None);
            }
            if let Some(device) = state.preferences.as_ref().and_then(|w| w.device())
                && state.panel.as_deref().and_then(devices::Panel::for_panel) != Some(device) {
                state.request_device(device, "", None);
            }
            state.refresh_status();
        }
        state.update_radios();
        state.update_devices();
        state.update_levels();
        if last_check.elapsed() >= Duration::from_secs(1) {
            last_check = Instant::now();
            if let Ok(next) = settings::revision() && state.revision.as_ref() != Some(&next) {
                let result = state.message("config-reload");
                if result.starts_with("error:") {
                    state.notify("Settings unchanged".into(), result);
                }
            }
        }
        crate::reap_children();
        let path = state.settings.wallpaper.as_deref().unwrap_or(&default_wallpaper);
        if state.background.update(path,state.settings.animations && state.settings.transition_ms > 0) {
            for s in &mut state.surfaces { if s.kind == Kind::Background { s.dirty = true; } }
        }
        state.paint()?;
        if let Some(w) = &mut state.preferences {
            w.paint(&mut state.pool, &state.settings, &state.status, state.osd_enabled)?;
        }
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
            Kind::Bar=>(if self.settings.bar_overlay { Layer::Overlay } else { Layer::Top },
                (if self.settings.bar_bottom { Anchor::BOTTOM } else { Anchor::TOP })|Anchor::LEFT|Anchor::RIGHT,0,38,if self.settings.bar_reserve {38}else{0}),
            Kind::Dock=>(Layer::Top,if self.settings.dock_top { Anchor::TOP } else { Anchor::BOTTOM },self.dock_width(&output),60,if self.settings.reserve{60}else{0}),
            Kind::Panel if self.panel.as_deref() == Some("capture") => (Layer::Overlay,Anchor::all(),0,0,-1),
            Kind::Panel if self.panel.as_deref() == Some("launcher") => {
                let requested = if self.settings.launcher_simple { 560 } else { self.settings.launcher_width };
                let (w,h) = self.outputs.info(&output).and_then(|info| info.logical_size).unwrap_or((1280,800));
                (Layer::Overlay,Anchor::empty(),requested.min((w-32).max(250) as u32),500.min((h-64).max(240) as u32),0)
            }
            Kind::Panel if self.panel.as_deref().and_then(center::tab).is_some() => {
                let (w,h)=self.outputs.info(&output).and_then(|o|o.logical_size).unwrap_or((1024,768));
                let (w,h)=((w-32).clamp(360,self.settings.center.width),(h-100).clamp(325,602));
                let (w,h)=if center::wide(w,h) {(w,h)} else {(w.min(480),h.min(408))};
                (Layer::Overlay,Anchor::empty(),w as u32,h as u32,0)
            }
            Kind::Panel=>(Layer::Overlay,Anchor::empty(),480,408,0),
            Kind::Osd => (Layer::Overlay, Anchor::BOTTOM, 304, 70, 0),
            Kind::Toast=>(Layer::Overlay,Anchor::TOP|Anchor::RIGHT,340,84,0),
        };
        let surface=self.compositor.create_surface(&self.qh);
        let layer=self.layers.create_layer_surface(&self.qh,surface,level,Some("paw2-shell"),Some(&output));
        layer.set_anchor(anchor);
        layer.set_size(w,h);
        layer.set_exclusive_zone(zone);
        if kind==Kind::Dock{ let top = if self.settings.dock_top { 12 } else { 0 }; layer.set_margin(top,0,12-top,0) }
        if kind == Kind::Osd { layer.set_margin(0, 0, 90, 0) }
        if kind==Kind::Toast{layer.set_margin(12,12,0,0)}
        if kind==Kind::Panel{layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive)}
        let bar_state = match kind {
            Kind::Bar => Some((h, self.settings.bar_reserve, self.settings.bar_overlay)),
            Kind::Dock => Some((h, self.settings.reserve, false)),
            _ => None,
        };
        layer.commit();
        self.surfaces.push(Surface{layer,output,kind,size:(0,0),scale:1,dirty:false,entered:None,hovered:false,bar_state,scroll:0.,requested_width:w,hits:vec![]});
    }
    fn desktop(&mut self,output:WlOutput){
        if !self.surfaces.iter().any(|s| s.kind == Kind::Background && s.output == output) {
            self.add(output.clone(),Kind::Background);
        }
        if self.settings.bar{self.add(output.clone(),Kind::Bar);self.update_bars()}
        if self.settings.dock{self.add(output,Kind::Dock);self.update_bars()}
    }
    fn focused(&self)->Option<WlOutput>{
        let name=self.snapshot["outputs"].as_array()?.iter().find(|o|o["focused"]==true)?["name"].as_str()?;
        self.outputs.outputs().find(|o|self.outputs.info(o).and_then(|i|i.name).as_deref()==Some(name))
    }
    fn redraw(&mut self){
        if let Some(w) = &mut self.preferences { w.dirty = true; }
        for s in &mut self.surfaces{if s.kind!=Kind::Background{s.dirty=true}}
    }
    fn update_bars(&mut self) {
        for s in self.surfaces.iter_mut().filter(|s| matches!(s.kind, Kind::Bar | Kind::Dock)) {
            let name = self.outputs.info(&s.output).and_then(|info| info.name).unwrap_or_default();
            let occupied = self.snapshot["outputs"].as_array().and_then(|outputs| outputs.iter().find(|o| o["name"] == name))
                .and_then(|o| o["occupied"].get(o["active"].as_u64()? as usize)).is_some_and(|v| v == true);
            let dock = s.kind == Kind::Dock;
            let (hide, reserve, overlay, full) = if dock {
                (self.settings.dock_hide, self.settings.reserve, false, 60)
            } else { (self.settings.bar_hide, self.settings.bar_reserve, self.settings.bar_overlay, 38) };
            let height = if hide.hidden(s.hovered, occupied) { 2 } else { full };
            let state = (height, reserve, overlay);
            if s.bar_state == Some(state) { continue; }
            s.bar_state = Some(state);
            s.layer.set_size(s.requested_width, height);
            if dock {
                let margin = if height == 2 { 0 } else { 12 };
                let top = if self.settings.dock_top { margin } else { 0 };
                s.layer.set_margin(top,0,margin-top,0);
            }
            s.layer.set_exclusive_zone(if reserve { height as i32 } else { 0 });
            s.layer.set_layer(if overlay { Layer::Overlay } else { Layer::Top });
            s.layer.commit();
        }
    }

    fn paint(&mut self)->Result<()>{
        let fade = self.background.animating(self.settings.transition_ms);
        for i in 0..self.surfaces.len(){
            let s=&self.surfaces[i];
            if !s.dirty || s.size.0==0 || s.size.1==0{continue}
            if s.kind == Kind::Dock {
                let width = self.dock_width(&s.output);
                if width != s.requested_width {
                    s.layer.set_size(width, s.bar_state.map_or(60, |b| b.0));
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
            let opacity = if self.settings.animations {
                s.entered.map_or(1.,|t| 1. - (1.-t.elapsed().as_secs_f64()/0.16).max(0.).powi(3))
            } else { 1. };
            Canvas::paint(data,w,h,scale,|c| {
                if s.kind == Kind::Panel && let Some(p) = &self.capture.preview { p.draw(c); return; }
                if s.kind == Kind::Background {
                    if !self.background.draw(c,self.settings.transition_ms) {
                        c.rect(0,0,c.w,c.h,0,0xff1c243c);
                    }
                    return;
                }
                if s.kind==Kind::Panel && center::wide(c.w,c.h)
                    && let Some(panel)=self.panel.as_deref().filter(|p|center::tab(p).is_some()) {
                    let opening=self.status.slide==0;
                    c.transition(if opening {opacity} else {1.},|| center::draw(c,panel,&self.settings,&self.status,
                        self.selected,&self.clock,&self.background,&mut hits,if opening {1.} else {opacity}));
                    return;
                }
                c.transition(opacity,|| ui::draw(c,s.kind,&name,&self.settings,&self.snapshot,&self.apps,self.panel.as_deref(),&self.query,self.selected,&self.clock,self.toast.as_ref(),self.menu.as_ref().map(|(menu,_)|menu),&self.status,&mut hits));
            });
            let surface=s.layer.wl_surface();
            if opacity < 1. || (s.kind == Kind::Background && fade) { surface.frame(&self.qh,surface.clone()); }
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
        self.status.drag=None;
        self.status.slide=0;
        self.capture.preview = None;
        self.status.context.clear();
        self.status.detail = None;
        self.status.browser.clear();
        self.menu=None;
        self.panel=None;
        self.redraw();
        self.surfaces.retain(|s|s.kind!=Kind::Panel);
    }
    fn open(&mut self,panel:&str,query:&str,output:Option<WlOutput>){
        if panel == "settings" {
            self.open_preferences(query);
            return;
        }
        self.close();
        let Some(out)=output.or_else(||self.focused()).or_else(||self.outputs.outputs().next()) else{return};
        self.status.section_open=panel!="control-center";
        self.panel=Some(panel.into());
        self.status.month = 0;
        self.query=query.into();
        self.selected=0;
        if matches!(panel, "themes" | "wallpapers") {
            self.status.browser = self.settings.browse(panel);
        }
        self.probe_panel(panel);
        if panel=="launcher"{
            self.apps=App::all();
            self.status.launcher=launcher::Browser::open(&self.settings,&self.apps);
            if query.starts_with("/wall") {self.status.browser=self.settings.browse("wallpapers");}
        }
        self.redraw();
        self.add(out,Kind::Panel);
    }
    fn dismiss(&mut self){
        if let Some(service) = &mut self.notifications { service.close(2); }
        self.status.actions.clear();
        self.toast=None;
        self.surfaces.retain(|s|s.kind!=Kind::Toast);
    }
    fn notify(&mut self,title:String,body:String){
        self.status.remember(&title, &body);
        if let Some(w) = &mut self.preferences { w.dirty = true; }
        for surface in &mut self.surfaces {
            if surface.kind == Kind::Bar || (surface.kind == Kind::Panel && self.panel.as_deref() == Some("notifications")) {
                surface.dirty = true;
            }
        }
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
                && matches!(self.panel.as_deref(), Some("sound" | "control-center" | "network" | "bluetooth" | "monitor" | "system"))) {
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
            ["log-level-set",level] => return crate::log_level(Some(level)).unwrap_or_else(|e|format!("error: {e}")),
            ["log-level-status"] => return crate::log_level(None).unwrap_or_else(|e|format!("error: {e}")),
            ["launch-app", id] => {
                let Some(index) = App::find(&self.apps, id) else { return "error: application not found".into() };
                self.apps[index].launch();
            }
            [name @ ("caffeine-enable" | "caffeine-disable" | "caffeine-toggle")] => return self.caffeine(name),
            [name @ ("nightlight-enable" | "nightlight-disable" | "nightlight-toggle" | "nightlight-force-toggle")] => {
                let night = &mut self.settings.night;
                match *name {
                    "nightlight-enable" => night[0] = true,
                    "nightlight-disable" => night[0] = false,
                    "nightlight-force-toggle" => night[1] = !night[1],
                    _ => night[0] = !night[0],
                }
                self.update_light();
            }
            ["annotate"] => {
                self.open("capture","",None);
                if self.panel.is_none() {return "error: no display".into();}
                self.capture.preview = Some(capture::Preview::live());
            }
            ["screenshot-annotate"] | ["screenshot-fullscreen"] | ["screenshot-fullscreen","monitor"] | ["screenshot-region"] => {
                if let Err(err) = self.screenshot(words[0],vec![]) { return format!("error: {err}"); }
            }
            ["brightness-list-backlight-devices"] => return devices::backlights(),
            ["status"]=>return json!({"running":true,"settings":self.preferences.is_some(),"panel":self.panel,"dock":self.settings.dock,"bar":self.settings.bar}).to_string(),
            ["session", name] => if let Err(err)=self.confirm_session(name) { return format!("error: {err}"); },
            ["settings-open-widget", rest @ ..] if rest.len() <= 2 => {
                if rest.len() == 2 && self.settings.bar_id != format!("bar.{}",rest[0]) { return "error: unknown bar".into(); }
                self.open_preferences("bar");
                if let Some(id) = rest.last() && let Some(w) = &mut self.preferences { w.search(id); }
            }
            ["settings-close"] | ["panel-close","settings"] => self.preferences = None,
            ["panel-close",..]|["window-switcher","close"|"hide"]=>self.close(),
            ["panel-toggle","settings",..] | ["settings-toggle",..] if self.preferences.is_some() => self.preferences = None,
            ["settings-open"|"settings-toggle",rest @ ..] => self.open_preferences(&rest.join(" ")),
            ["panel-open"|"panel-toggle",p @ ("launcher"|"control-center"|"sound"|"calendar"|"notifications"|"themes"|"wallpapers"|"bar"|"media"|"power"|"keyboard"|"windows"|"settings"|"session"),rest @ ..]=>{
                let target = match (*p, rest) {
                    ("control-center", ["audio",..]) => "sound",
                    ("control-center", [tab,..]) if center::tab(tab).is_some() => *tab,
                    _ => *p,
                };
                if words[0] == "panel-toggle" && self.panel.as_deref() == Some(target) {
                    self.close();
                } else {
                    self.open(target, &if target == *p && *p != "control-center" { rest.join(" ") } else { String::new() }, None);
                }
            }
            ["window-switcher"]=>self.open("windows","",None),
            ["config-reload"|"dock-reload"]=>{
                self.revision = settings::revision().ok();
                let old_daemon = self.settings.daemon;
                self.settings=match Settings::load(None){Ok(s)=>s,Err(e)=>return format!("error: {e}")};
                if self.panel.as_deref()==Some("launcher") {
                    self.status.launcher.configure(&self.settings,&self.apps);
                    self.selected=0;
                }
                if old_daemon != self.settings.daemon {
                    self.notifications = notifications::Service::start(self.settings.daemon);
                }
                if self.status.osd.is_some_and(|(device, _, _)| !self.settings.osd_kinds[device as usize]) {
                    self.hide_osd();
                }
                if let Some(panel @ ("themes" | "wallpapers")) = self.panel.as_deref() {
                    self.status.browser = self.settings.browse(panel);
                    self.selected = 0;
                }
                self.status.sample(self.settings.monitor);
                self.surfaces.retain(|s| !matches!(s.kind, Kind::Bar | Kind::Dock));
                for o in self.outputs.outputs().collect::<Vec<_>>(){self.desktop(o)}
                self.update_light();
                self.redraw();
            }
            [cmd @ ("dock-toggle"|"dock-show"|"dock-hide"|"bar-toggle"|"bar-show"|"bar-hide")]=>{
                let (kind,show)=if cmd.starts_with("dock"){(Kind::Dock,&mut self.settings.dock)}else{(Kind::Bar,&mut self.settings.bar)};
                *show=if cmd.ends_with("toggle"){!*show}else{cmd.ends_with("show")};
                if *show{
                    for o in self.outputs.outputs().collect::<Vec<_>>(){
                        if !self.surfaces.iter().any(|s|s.output==o && s.kind==kind){self.add(o,kind)}
                    }
                    self.update_bars();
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
            [name @ ("volume-osd" | "mic-volume-osd" | "brightness-osd" | "keyboard-backlight-osd"), value] => {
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
            ["notification-dnd-set","on"|"off"|"true"|"false"|"1"|"0"]=>self.status.dnd=matches!(words[1],"on"|"true"|"1"),
            ["notification-dnd-toggle"]=>self.status.dnd=!self.status.dnd,
            ["theme-toggle"|"theme-mode-toggle"]=>{ self.settings.auto_mode = false; self.settings.light=!self.settings.light; }
            ["bar-layer-set", layer @ ("overlay" | "top")] => {
                self.settings.bar_overlay = *layer == "overlay";
                self.update_bars();
            }
            ["bar-reserve-toggle"] => {
                self.settings.bar_reserve = !self.settings.bar_reserve;
                self.update_bars();
            }
            ["bar-auto-hide-set", mode] => {
                let Some(mode) = settings::AutoHide::parse(mode) else { return "error: expected on, off or smart".into() };
                self.settings.bar_hide = mode;
                self.update_bars();
            }
            ["color-scheme-get"] => return format!("builtin {}\n", self.settings.palette_name),
            ["theme-list"] => return self.settings.themes.list(),
            ["color-scheme-set", "builtin", _, ..] | ["wallpaper-set" | "theme-apply", _, ..]
            | ["wallpaper-default" | "theme-next" | "theme-previous" | "theme-wallpaper-next" | "theme-wallpaper-previous"
                | "theme-wallpaper-random" | "wallpaper-next" | "wallpaper-previous" | "wallpaper-random"] => {
                let old = self.settings.wallpaper.clone();
                if let Err(e) = self.settings.appearance(line) { return format!("error: {e}"); }
                if old != self.settings.wallpaper {
                    for s in &mut self.surfaces { if s.kind == Kind::Background { s.dirty = true; } }
                }
            }
            ["theme-mode-get"]=>return if self.settings.auto_mode {"auto"}else if self.settings.light{"light"}else{"dark"}.into(),
            ["theme-mode-set",mode @ ("dark"|"light"|"auto")]=>{
                self.settings.auto_mode = *mode == "auto";
                self.settings.light = *mode == "light" || self.settings.auto_mode && light::daylight(&self.settings);
            }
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
            ["notification-invoke-latest"] => if !self.invoke_notice(None) { return "error: no default notification action".into(); },
            ["notification-clear-active"]=>self.dismiss(),
            ["notification-clear-history"] => {
                self.status.history.clear();
                if self.panel.as_deref() == Some("notice") { self.open("notifications", "", None); }
                if self.panel.as_deref() == Some("notifications") { self.selected = 0; }
            }
            [cmd, ..] if cmd.starts_with("workspace-alert-") => {
                let reply = self.status.alert(&self.snapshot, &words);
                self.redraw();
                return reply;
            }
            ["paw2-overview"|"overview-toggle"]=>self.control.action(json!({"cmd":"toggle-overview"})),
            ["paw2-layout","next"]=>self.control.action(json!({"cmd":"set-layout"})),
            ["paw2-layout",layout] if self.snapshot["layouts"].as_array().is_some_and(|l|l.iter().any(|v|v==*layout))=>self.control.action(json!({"cmd":"set-layout","layout":layout})),
            _=>return services::start(&words, &mut self.jobs),
        }
        if self.panel.as_deref() == Some("themes") && matches!(words.first(), Some(&"theme-toggle" | &"theme-mode-set" | &"theme-mode-toggle")) {
            self.status.browser = self.settings.browse("themes");
        }
        if let Some(w) = &mut self.preferences {
            w.changed(&self.settings, words.first().copied().unwrap_or(""));
        }
        if self.status.dnd{self.dismiss()}
        self.redraw();
        "ok\n".into()
    }
}
