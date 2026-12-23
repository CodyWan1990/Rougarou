mod appearance;
mod apps;
mod feed;
mod pages;
mod screen_time;
mod spectrum;
mod frame;
mod pictures;
mod themes;
mod wallpapers;
mod icons;
mod devices;
mod defaults;
mod dock;
mod bar;
mod bus;
mod clipboard;
mod history;
mod popup;
mod tray;
mod view;
mod look;
mod motion;
mod style;
mod menu;
mod popups;
mod preferences;
mod light;
mod idle;
mod launcher;
mod completions;
mod selection;
mod session;
mod lock;
mod listen;
mod switcher;
mod notifications;
mod wallpaper;
mod capture;
pub(crate) const SETTINGS_ID: &str = "rougarou.settings";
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
    compositor::{CompositorState,Region},output::OutputState,registry::RegistryState,
    reexports::{calloop::{EventLoop,Interest,Mode,PostAction,generic::Generic,ping::make_ping},calloop_wayland_source::WaylandSource},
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
        Some("check-password") if args.len()==1=>lock::helper(),
        Some("--daemon"|"-d") if args.len()==1=>{
            std::process::Command::new(std::env::current_exe()?).arg("shell").spawn()?;
            Ok(())
        }
        None|Some("shell") if args.len()<=1=>run(),
        _=>Err("unsupported shell command".into())
    }
}

#[derive(Clone,Copy,PartialEq,Debug)]
enum Kind{Background,Bar,Dock,Panel,Toast,Osd,Fade}
struct Surface{
    // First, so its protocol objects go before the surface they belong to.
    extra: wayland::Extra,
    layer:LayerSurface,output:WlOutput,kind:Kind,size:(u32,u32),scale:f64,dirty:bool,
    entered: Option<Instant>,
    scroll: f64,
    hovered: bool,
    hidden: bool,
    /// Bars, docks and panels that draw their own body.
    place: Option<(bar::Place, settings::AutoHide, Layer)>,
    region: Option<((u32, u32), bool, bar::Place)>,
    motion: motion::Motion,
    /// What the last committed picture was: its hash, size and scale.
    shown: Option<(u64, i32, i32, u64)>,
    pointer: Option<(f64, f64)>,
    hits:Vec<ui::Hit>,
}
struct Shell{
    registry:RegistryState,seats:SeatState,outputs:OutputState,compositor:CompositorState,
    xdg: smithay_client_toolkit::shell::xdg::XdgShell,
    preferences: Option<preferences::Preferences>,
    capture: capture::Capture,
    revision: Option<Vec<(std::path::PathBuf, std::time::SystemTime)>>,
    background: wallpaper::Background,
    /// Listen while a bar shows the volume or the player.
    sound: Option<listen::Listener>,
    players: Option<listen::Listener>,
    notifications: Option<notifications::Service>,
    clipboard: selection::Clipboard,
    history: history::History,
    clip: clipboard::Panel,
    session: session::Panel,
    locks: smithay_client_toolkit::session_lock::SessionLockState,
    lock: Option<lock::Lock>,
    guard: lock::Guard,
    switcher: switcher::Panel,
    pictures: pictures::Pictures,
    gallery: themes::Panel,
    walls: wallpapers::Panel,
    thumbs: switcher::Thumbs,
    /// Windows by when they last had the focus.
    recent: Vec<u64>,
    center: center::Center,
    tray: tray::Tray,
    /// Where a tray menu was asked for, until its rows arrive.
    tray_at: Option<(wayland_client::protocol::wl_surface::WlSurface, (f64, f64))>,
    popups: Vec<popup::Popup>,
    hover: Option<popup::Hover>,
    light: light::Light,
    idle: idle::Idle,
    extras: wayland::Extras,
    /// The output a bar gesture came from, for the panels it opens.
    target: Option<WlOutput>,
    /// Where on its output the bar was clicked, while the command bound to that click runs.
    click: Option<(f64, f64)>,
    inhibit: Option<preferences::Manager>,
    layers:LayerShell,shm:Shm,pool:SlotPool,backdrop:Option<SlotPool>,pointer:Option<ThemedPointer>,keyboard:Option<WlKeyboard>,
    keys:Option<xkb::State>,surfaces:Vec<Surface>,qh:QueueHandle<Self>,
    control:Control,snapshot:Value,settings:Settings,apps:Vec<App>,
    panel:Option<String>,query:String,selected:usize,clock:String,
    menu:Option<(menu::Menu,std::os::unix::net::UnixStream)>,
    toasts:Vec<popups::Toast>,
    status: Status,
    logout: bool,
    osd_enabled: bool,
    jobs: Vec<services::Job>,
    radios: Vec<radio::Job>,
    devices: Vec<devices::Job>,
}

fn run()->Result<()>{
    // It sees passwords and the clipboard.
    crate::restrict_process_memory();
    // Dates and sorting follow the locale. Numbers must keep their dots, so only these categories are set.
    unsafe { libc::setlocale(libc::LC_TIME, c"".as_ptr()); libc::setlocale(libc::LC_COLLATE, c"".as_ptr()); }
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
    status.direct = std::env::var_os("ROUGAROU_DIRECT").as_deref() == Some(std::ffi::OsStr::new("1"));
    status.sample(settings.monitor, false);
    let mut last_sample = Instant::now();
    let mut last_probe = Instant::now();
    let mut bar_clocks = String::new();
    let mut state=Shell{
        revision,
        capture: capture::Capture::new(&globals,&qh),
        pictures: Default::default(), gallery: Default::default(), walls: Default::default(),
        background: wallpaper::Background::default(),
        sound: None, players: None,
        notifications: notifications::Service::start(settings.daemon),
        clipboard: selection::Clipboard::new(&globals,&qh),
        history: history::History::new(&globals,&qh),
        clip: clipboard::Panel::default(),
        session: Default::default(),
        locks: smithay_client_toolkit::session_lock::SessionLockState::new(&globals,&qh),
        lock: None,
        guard: if status.direct { lock::Guard::start() } else { Default::default() },
        switcher: Default::default(),
        thumbs: switcher::Thumbs::new(&globals, &qh),
        recent: vec![],
        center: Default::default(),
        tray: tray::Tray::start()?, tray_at: None, popups: vec![], hover: None,
        light: light::Light::new(&globals,&qh),
        idle: idle::Idle::new(&globals,&qh,status.direct),
        extras: wayland::Extras::new(&globals,&qh),
        target: None,
        click: None,
        inhibit: globals.bind(&qh, 1..=1, ()).ok(),
        registry:RegistryState::new(&globals),seats:SeatState::new(&globals,&qh),
        outputs:OutputState::new(&globals,&qh),compositor:CompositorState::bind(&globals,&qh)?,
        xdg:smithay_client_toolkit::shell::xdg::XdgShell::bind(&globals, &qh)?,preferences:None,
        layers:LayerShell::bind(&globals,&qh)?,pool:SlotPool::new(4096,&shm)?,shm,backdrop:None,
        pointer:None,keyboard:None,keys:None,surfaces:vec![],qh,
        control,snapshot:Value::Null,settings,apps:App::all(),panel:None,query:String::new(),
        selected:0,clock:String::new(),menu:None,toasts:vec![],status,logout:false,osd_enabled:true,jobs:vec![],radios:vec![],devices:vec![],
    };
    let default_wallpaper = settings::asset("rougarou-default-bg.png");
    let mut event_loop=EventLoop::try_new()?;
    WaylandSource::new(conn,queue).insert(event_loop.handle())?;
    let (ping, pinged) = make_ping()?;
    let _ = listen::WAKE.set(ping);
    event_loop.handle().insert_source(pinged, |_, _, _| ()).map_err(|e| e.error)?;
    // Only to wake up for them. What arrived is read below.
    for fd in state.control.sources()? {
        event_loop.handle().insert_source(Generic::new(fd, Interest::READ, Mode::Level), |_, _, _| Ok(PostAction::Continue)).map_err(|e| e.error)?;
    }
    // The last shell died while the session was locked.
    if std::env::var_os(crate::LOCKED).is_some() { state.begin_lock()?; }
    loop{
        let wait = state.patience();
        event_loop.dispatch(wait,&mut state)?;
        if state.logout { return Ok(()); }
        if let Some(snapshot)=state.control.snapshot()?{
            state.status.visit(&state.snapshot, &snapshot);
            state.snapshot=snapshot;
            state.update_bars();
            state.switcher_update();
            state.redraw_surfaces();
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
                if s.kind == Kind::Panel && state.panel.as_deref().and_then(center::tab).is_some() { s.dirty = true; }
            }
        }
        let clocks = bar::clocks(&state.settings);
        if clocks != bar_clocks {
            bar_clocks = clocks;
            for s in state.surfaces.iter_mut().filter(|s| s.kind == Kind::Bar) { s.dirty = true; }
        }
        state.poll_capture();
        state.poll_notifications();
        state.poll_tray();
        state.poll_clipboard();
        state.poll_clip();
        state.poll_hover();
        state.poll_preferences();
        state.poll_center();
        state.poll_session();
        state.poll_lock();
        state.poll_idle();
        state.poll_launcher();
        state.poll_pictures();
        state.poll_thumbs();
        if last_sample.elapsed() >= Duration::from_millis(900) {
            // The graphs take a reading every second, the rest is read every two.
            last_sample = Instant::now();
            state.status.sample(state.settings.monitor, state.panel.as_deref() == Some("system"));
            if state.panel.as_deref() == Some("system") { state.panel_dirty(); }
        }
        let probe = last_probe.elapsed() >= Duration::from_millis(1900);
        state.poll_listeners(probe);
        if probe {
            last_probe = Instant::now();
            let focused = state.snapshot["windows"].as_array().and_then(|w| w.iter().find(|w| w["focused"] == true)).and_then(|w| w["app_id"].as_str()).unwrap_or_default();
            state.center.screen.update(state.settings.shell.screen_time_enabled, focused);
            state.status.levels[Device::Brightness as usize] = services::backlight();
            if bar::shows(&state.settings,&["network","bluetooth"]) { state.refresh_radios(); }
            if let Some(panel) = state.panel.clone().filter(|p| center::tab(p).is_some()) { state.probe_center(&panel); }
            if let Some(panel) = state.panel.as_deref().and_then(devices::Panel::for_panel) {
                state.request_device(panel, "", None);
            }
            if bar::shows(&state.settings, &["power_profile"]) { state.request_device(devices::Panel::Power, "", None); }
            state.refresh_status();
        }
        state.update_radios();
        state.update_devices();
        state.update_levels();
        if last_check.elapsed() >= Duration::from_millis(900) {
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
        let room = state.outputs.outputs().filter_map(|o| state.outputs.info(&o)).map(|info| wallpaper::room(&info)).fold((0, 0), |a, b| (a.0.max(b.0), a.1.max(b.1)));
        if state.background.update(path,room,state.settings.animations && state.settings.transition_ms > 0) {
            for s in &mut state.surfaces { if s.kind == Kind::Background { s.dirty = true; } }
            if let Some(w) = &mut state.preferences { w.wallpaper(state.background.small()); }
        }
        state.paint()?;
        state.paint_popups()?;
        state.paint_lock()?;
        if let Some(w) = &mut state.preferences {
            w.paint(&mut state.pool, &state.settings)?;
        }
    }
}

/// An output's connector, such as `DP-1`.
fn output_name(outputs: &OutputState, output: &WlOutput) -> String { outputs.info(output).and_then(|i| i.name).unwrap_or_default() }

/// Whether a text cursor that appeared at `since` shows right now.
fn caret(since: Instant) -> bool { (since.elapsed().as_millis() / 530).is_multiple_of(2) }

impl Shell{
    fn panel_surface(&self) -> Option<&Surface> { self.surfaces.iter().find(|s| s.kind == Kind::Panel) }
    fn panel_surface_mut(&mut self) -> Option<&mut Surface> { self.surfaces.iter_mut().find(|s| s.kind == Kind::Panel) }

    /// How long the main loop may sleep. Whatever arrives wakes it; this is for things that happen by themselves.
    fn patience(&self) -> Duration {
        // The rest of a command follows right behind its connection.
        if self.control.waiting() { return Duration::from_millis(3); }
        let busy = self.panel.is_some() || self.preferences.is_some() || !self.toasts.is_empty() || self.status.osd.is_some()
            || !self.jobs.is_empty() || !self.radios.is_empty() || !self.devices.is_empty()
            || self.lock.as_ref().is_some_and(lock::Lock::busy) || self.hover.as_ref().is_some_and(popup::Hover::waiting)
            || self.background.busy() || self.history.busy() || self.center.feed.working() || self.thumbs.busy() || self.capture.busy() || self.idle.fading();
        if busy { return Duration::from_millis(60); }
        // On the full second, for clocks.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        Duration::from_millis(1001 - u64::from(now.subsec_millis()))
    }

    /// Reads levels and the player again when they changed, or on the `clock` when nothing reports changes.
    fn poll_listeners(&mut self, clock: bool) {
        if bar::shows(&self.settings, &["volume", "brightness"]) {
            let sound = self.sound.get_or_insert_with(listen::Listener::sound);
            if !self.jobs.iter().any(services::Job::reading) && sound.due(clock) { services::Job::refresh(&mut self.jobs); }
        }
        if bar::shows(&self.settings, &["media"]) || self.lock.is_some() {
            let players = self.players.get_or_insert_with(listen::Listener::players);
            if !self.devices.iter().any(|job| job.panel == devices::Panel::Media) && players.due(clock) { self.request_device(devices::Panel::Media, "", None); }
        }
    }

    /// Where a bar or dock goes on an output, and how it behaves there.
    fn place(&self, kind: Kind, output: &WlOutput) -> (bar::Place, settings::AutoHide, Layer) {
        let info = self.outputs.info(output);
        let name = info.as_ref().and_then(|i| i.name.clone()).unwrap_or_default();
        let level = |overlay| if overlay { Layer::Overlay } else { Layer::Top };
        if kind == Kind::Dock {
            let cfg = self.settings.docks.get(&name);
            let windows = ui::windows(&self.snapshot);
            let count = dock::items(&self.settings, &self.apps, windows, &name).len();
            let (w, h) = info.and_then(|i| i.logical_size).unwrap_or_default();
            let room = if cfg.position.vertical() { h } else { w };
            return (dock::place(&self.settings, &name, count, room.into()), cfg.hide(), level(cfg.layer == "overlay"));
        }
        let hide = self.settings.bar_hide;
        (bar::place(self.settings.bars.get(&name), &self.settings.shadow, self.settings.bar_reserve, hide != settings::AutoHide::Off),
            hide, level(self.settings.bar_overlay))
    }

    fn add(&mut self,output:WlOutput,kind:Kind){
        let info = self.outputs.info(&output);
        let name = info.as_ref().and_then(|i| i.name.clone()).unwrap_or_default();
        let room = info.and_then(|info| info.logical_size).unwrap_or((1280,800));
        let placed = self.panel.as_deref().filter(|_| kind == Kind::Panel).and_then(|panel| {
            let size = match panel {
                "clipboard" => clipboard::SIZE,
                "session" => session::size(&self.settings),
                "themes" => themes::SIZE,
                "screenshot" => capture::SIZE,
                "wallpapers" => wallpapers::SIZE,
                "launcher" | "dmenu" => launcher::size(&self.settings, panel),
                _ if center::tab(panel).is_some() => {
                    let (w, h) = self.center.size(&self.settings);
                    (w.min(f64::from(room.0) - 32.).max(320.), h.min(f64::from(room.1) - 64.).max(240.))
                }
                _ => return None,
            };
            Some((frame::place(&self.settings, &name, panel, room, size, self.click), frame::edge(&self.settings, &name, panel)))
        });
        let floating = if self.settings.shell.panel.floating_layer == "top" { Layer::Top } else { Layer::Overlay };
        let (level,anchor,w,h,zone)=match kind{
            Kind::Background=>(Layer::Background,Anchor::all(),0,0,-1),
            Kind::Bar | Kind::Dock => {
                let (place, _, level) = self.place(kind, &output);
                (level, place.anchor, place.size.0, place.size.1, place.zone)
            }
            Kind::Panel if let Some((place, edge)) = &placed => (if edge.is_some() { Layer::Overlay } else { floating },place.anchor,place.size.0,place.size.1,place.zone),
            Kind::Panel if matches!(self.panel.as_deref(), Some("capture" | "windows")) => (Layer::Overlay,Anchor::all(),0,0,-1),
            Kind::Panel=>(Layer::Overlay,Anchor::empty(),480,408,0),
            Kind::Fade => (Layer::Overlay,Anchor::all(),0,0,-1),
            Kind::Osd | Kind::Toast => { let (level, anchor, size, _) = self.popup_place(kind); (level, anchor, size.0, size.1, 0) }
        };
        let surface=self.compositor.create_surface(&self.qh);
        let namespace = match kind {
            Kind::Background => "rougarou-wallpaper".into(),
            Kind::Bar => format!("rougarou-bar-{}", self.settings.bar_id.trim_start_matches("bar.")),
            Kind::Dock => "rougarou-dock".into(),
            Kind::Panel if self.panel.as_deref() == Some("windows") => "rougarou-window-switcher".into(),
            Kind::Panel => "rougarou-panel".into(),
            Kind::Toast => "rougarou-notification".into(),
            Kind::Osd => "rougarou-osd".into(),
            Kind::Fade => "rougarou-idle".into(),
        };
        let extra = self.extras.attach(&surface, placed.is_some() || !matches!(kind, Kind::Panel | Kind::Background | Kind::Fade), &self.qh);
        let layer=self.layers.create_layer_surface(&self.qh,surface,level,Some(namespace),Some(&output));
        layer.set_anchor(anchor);
        layer.set_size(w,h);
        layer.set_exclusive_zone(zone);
        if matches!(kind, Kind::Osd | Kind::Toast) { let [top, right, bottom, left] = self.popup_place(kind).3; layer.set_margin(top, right, bottom, left); }
        if let Some((place, _)) = &placed { let [top, right, bottom, left] = place.margin; layer.set_margin(top, right, bottom, left); }
        if kind==Kind::Panel{layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive)}
        layer.commit();
        self.surfaces.push(Surface{extra,layer,output,kind,size:(0,0),scale:1.,dirty:false,entered:None,hovered:false,hidden:false,
            place:placed.map(|(place, _)| (place, settings::AutoHide::Off, level)),region:None,shown:None,motion:Default::default(),pointer:None,scroll:0.,hits:vec![]});
    }
    fn desktop(&mut self,output:WlOutput){
        if !self.surfaces.iter().any(|s| s.kind == Kind::Background && s.output == output) {
            self.add(output.clone(),Kind::Background);
        }
        let name = output_name(&self.outputs, &output);
        if self.settings.bar && self.settings.bars.get(&name).enabled { self.add(output.clone(),Kind::Bar); }
        if self.settings.dock && self.settings.docks.get(&name).enabled { self.add(output,Kind::Dock); }
        self.update_bars();
    }
    fn focused(&self)->Option<WlOutput>{
        let name=self.snapshot["outputs"].as_array()?.iter().find(|o|o["focused"]==true)?["name"].as_str()?;
        self.outputs.outputs().find(|o|self.outputs.info(o).and_then(|i|i.name).as_deref()==Some(name))
    }
    fn redraw(&mut self){
        self.redraw_lock();
        if let Some(w) = &mut self.preferences { w.dirty = true; }
        self.redraw_surfaces();
    }
    fn redraw_surfaces(&mut self) { for s in &mut self.surfaces { if s.kind != Kind::Background { s.dirty = true; } } }
    /// Brings bars and docks in line with the settings, the open windows and the pointer.
    fn update_bars(&mut self) {
        for i in 0..self.surfaces.len() {
            let s = &self.surfaces[i];
            if !matches!(s.kind, Kind::Bar | Kind::Dock) { continue; }
            let next @ (place, hide, level) = self.place(s.kind, &s.output);
            let name = output_name(&self.outputs, &s.output);
            let occupied = self.snapshot["outputs"].as_array().and_then(|outputs| outputs.iter().find(|o| o["name"] == name))
                .and_then(|o| o["occupied"].get(o["active"].as_u64()? as usize)).is_some_and(|v| v == true);
            let s = &mut self.surfaces[i];
            let hidden = hide.hidden(s.hovered, occupied);
            if s.hidden != hidden { s.hidden = hidden; s.dirty = true; }
            if s.place == Some(next) { continue; }
            s.place = Some(next);
            s.dirty = true;
            let [top, right, bottom, left] = place.margin;
            s.layer.set_size(place.size.0, place.size.1);
            s.layer.set_margin(top, right, bottom, left);
            s.layer.set_exclusive_zone(place.zone);
            s.layer.set_layer(level);
            s.layer.commit();
        }
    }

    /// Limits input to the visible body and asks the compositor to blur behind it.
    fn update_regions(&mut self, i: usize) {
        let s = &self.surfaces[i];
        let Some((place, hide, _)) = s.place else { return };
        let key = (s.size, s.hidden, place);
        if s.region == Some(key) { return; }
        let name = output_name(&self.outputs, &s.output);
        let (edge, radii, opacity, blur) = if s.kind == Kind::Panel {
            let r = self.settings.radius(12.);
            let bar = self.settings.bars.get(&name);
            if self.panel.as_deref().is_some_and(|p| frame::edge(&self.settings, &name, p).is_some()) {
                // Square where it meets the bar.
                let radii = match bar.position {
                    look::Edge::Top => [0., 0., r, r], look::Edge::Bottom => [r, r, 0., 0.],
                    look::Edge::Left => [0., r, r, 0.], look::Edge::Right => [r, 0., 0., r],
                };
                (bar.position, radii, bar.background_opacity, true)
            } else { (look::Edge::Top, [r; 4], self.settings.shell.panel.opacity(), true) }
        } else if s.kind == Kind::Dock {
            let cfg = self.settings.docks.get(&name);
            (cfg.position, cfg.radii(), cfg.background_opacity, true)
        } else {
            let cfg = self.settings.bars.get(&name);
            (cfg.position, cfg.radii(), cfg.background_opacity, cfg.compositor_blur)
        };
        let (w, h) = (f64::from(s.size.0), f64::from(s.size.1));
        let body = place.body(w, h);
        let mut input = body;
        if hide != settings::AutoHide::Off {
            // Out to the screen edge, so the pointer resting there keeps it open.
            match edge {
                look::Edge::Top => { input[3] += input[1]; input[1] = 0.; }
                look::Edge::Left => { input[2] += input[0]; input[0] = 0.; }
                look::Edge::Bottom => input[3] = h - input[1],
                look::Edge::Right => input[2] = w - input[0],
            }
            if s.hidden {
                match edge {
                    look::Edge::Top => input[3] = 2.,
                    look::Edge::Left => input[2] = 2.,
                    look::Edge::Bottom => { input[1] = h - 2.; input[3] = 2.; }
                    look::Edge::Right => { input[0] = w - 2.; input[2] = 2.; }
                }
            }
        }
        let region = |rows: &[[i32; 4]]| Region::new(&self.compositor).ok().inspect(|r| rows.iter().for_each(|r2| r.add(r2[0], r2[1], r2[2], r2[3])));
        let whole = |r: draw::Rect| r.map(|n| n.round() as i32);
        s.layer.wl_surface().set_input_region(region(&[whole(input)]).as_ref().map(Region::wl_region));
        if let Some(effect) = &s.extra.blur {
            let area = (blur && opacity > 0. && opacity < 1. && !s.hidden).then(|| region(&draw::rounded_rows(body, radii))).flatten();
            effect.set_blur_region(area.as_ref().map(Region::wl_region));
        }
        self.surfaces[i].region = Some(key);
    }

    fn paint(&mut self)->Result<()>{
        let fade = self.background.animating(self.settings.transition_ms);
        for i in 0..self.surfaces.len(){
            let s=&self.surfaces[i];
            if !s.dirty || s.size.0==0 || s.size.1==0{continue}
            if s.kind == Kind::Fade {
                // One pixel, enlarged by the compositor.
                let dark = self.darkness();
                let (w, h) = if s.extra.viewport.is_some() { (1, 1) } else { (s.size.0 as i32, s.size.1 as i32) };
                let (buffer, data) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)?;
                for pixel in data.chunks_exact_mut(4) { pixel.copy_from_slice(&((dark * 255.) as u32 * 0x100_0000).to_ne_bytes()); }
                let surface = s.layer.wl_surface();
                // It must not take the pointer from what is below.
                surface.set_input_region(Region::new(&self.compositor).ok().as_ref().map(Region::wl_region));
                if dark < 1. { surface.frame(&self.qh, surface.clone()); }
                s.extra.present(surface, s.size, 1., &buffer)?;
                self.surfaces[i].dirty = false;
                continue;
            }
            let tab = self.panel.clone().filter(|p| s.kind == Kind::Panel && center::tab(p).is_some());
            let eased = |ms: f64| if self.settings.animations {
                s.entered.map_or(1.,|t| 1. - (1.-t.elapsed().as_secs_f64()*self.settings.animation_speed*1000./ms).max(0.).powi(3))
            } else { 1. };
            let framed = s.kind == Kind::Panel && s.place.is_some();
            let switcher = s.kind == Kind::Panel && self.panel.as_deref() == Some("windows");
            let opacity = eased(if framed || switcher || s.kind == Kind::Osd { style::ANIM_NORMAL as f64 } else { 160. });
            // Blur waits until the panel has slid out.
            if framed { self.surfaces[i].hidden = opacity < 1. && !self.center.switching(); }
            let regions = self.surfaces[i].region;
            self.update_regions(i);
            let settled = self.surfaces[i].region == regions;
            let displays = if tab.as_deref() == Some("monitor") { self.displays() } else { vec![] };
            let mut motion = std::mem::take(&mut self.surfaces[i].motion);
            motion.begin(if self.settings.animations { 1. / self.settings.animation_speed } else { 0. });
            let s = &self.surfaces[i];
            let scale=s.scale;
            let device = |n: u32| (f64::from(n) * scale).round();
            if device(s.size.0) * device(s.size.1) > 64. * 1024. * 1024. { return Err("invalid surface size".into()); }
            let (w,h)=((device(s.size.0) as i32).max(1),(device(s.size.1) as i32).max(1));
            // Wallpapers are large and rarely drawn, so their memory goes back at once, or after the last frame of a fade.
            let pool = if s.kind == Kind::Background { self.backdrop.get_or_insert(SlotPool::new(4096, &self.shm)?) } else { &mut self.pool };
            let (buffer,data)=pool.create_buffer(w,h,w*4,wl_shm::Format::Argb8888)?;
            let name=output_name(&self.outputs, &s.output);
            let mut hits=vec![];
            let mut popup = None;
            Canvas::paint(data,w,h,scale,|c| {
                if framed && let (Some(panel), Some((place, ..))) = (self.panel.as_deref(), &s.place) {
                    let edge = frame::edge(&self.settings, &name, panel);
                    if let Some(tab) = &tab {
                        let page = center::Page {
                            settings: &self.settings, status: &self.status, state: &self.center, apps: &self.apps, background: &self.background,
                            query: &self.query, displays: &displays, edge,
                        };
                        let (opened, switched) = if self.center.switching() { (1., opacity) } else { (opacity, 1.) };
                        return page.draw(c, tab, place.body, s.pointer, &mut hits, opened, switched);
                    }
                    let card = frame::card(&self.settings, edge);
                    frame::chrome(c, &self.settings, place.body, edge, opacity, || {
                        let v = &mut view::View { c, settings: &self.settings, pointer: s.pointer, hits: &mut hits };
                        match panel {
                            "session" => self.session.draw(v, place.body, card),
                            "launcher" | "dmenu" => launcher::View {
                                apps: &self.apps, state: &self.snapshot, status: &self.status, query: &self.query, selected: self.selected,
                                menu: self.menu.as_ref().map(|(menu, _)| menu).filter(|_| panel == "dmenu"), opacity: card, pictures: &self.pictures,
                            }.draw(v, place.body),
                            "screenshot" => if let Some(prompt) = &self.capture.prompt { prompt.draw(v, place.body, &self.query, card) },
                            "themes" => self.gallery.draw(v, place.body, &self.pictures, card),
                            "wallpapers" => self.walls.draw(v, place.body, &self.query, &self.pictures, card, self.status.launcher.cursor),
                            _ => self.clip.draw(c, place.body, &self.settings, &self.history.store, &self.query, card, s.pointer, v.hits),
                        }
                    });
                    return;
                }
                if let Some((place, ..)) = &s.place {
                    let windows = ui::windows(&self.snapshot);
                    let away = 1. - motion.ease("reveal", f64::from(u8::from(!s.hidden)), style::ANIM_NORMAL);
                    let (x, y) = match place.anchor {
                        a if a.contains(Anchor::TOP) && !a.contains(Anchor::BOTTOM) => (0., -away),
                        a if a.contains(Anchor::BOTTOM) && !a.contains(Anchor::TOP) => (0., away),
                        a if a.contains(Anchor::LEFT) => (-away, 0.),
                        _ => (away, 0.),
                    };
                    c.shift(x * f64::from(c.w), y * f64::from(c.h), || if s.kind == Kind::Dock {
                        dock::Dock { output: &name, settings: &self.settings, windows, apps: &self.apps, pointer: s.pointer }
                            .draw(c, place, &mut motion, &mut hits);
                    } else {
                        bar::Bar { output: &name, settings: &self.settings, state: &self.snapshot, apps: &self.apps, status: &self.status, tray: &self.tray, weather: self.center.feed.weather.as_ref(), pointer: s.pointer }
                            .draw(c, place, &mut motion, &mut hits);
                    });
                    return;
                }
                if s.kind == Kind::Panel && let Some(p) = &self.capture.preview { p.draw(c); return; }
                if s.kind == Kind::Toast { popup = Some(popups::draw_toasts(&self.settings, &self.toasts, &self.apps, c, s, &mut motion, &mut hits)); return; }
                if s.kind == Kind::Osd { popup = Some(popups::draw_osd(&self.settings, self.status.osd, c, s, opacity)); return; }
                if switcher {
                    let v = &mut view::View { c, settings: &self.settings, pointer: s.pointer, hits: &mut hits };
                    return self.switcher.draw(v, (f64::from(s.size.0), f64::from(s.size.1)), opacity, &self.apps, &self.thumbs.done);
                }
                if s.kind == Kind::Background {
                    if !self.background.draw(c,self.settings.transition_ms) {
                        c.rect(0,0,c.w,c.h,0,0xff1c243c);
                    }
                    return;
                }
                if s.kind != Kind::Panel { return; }
                c.transition(opacity,|| ui::draw(c,&self.settings,&self.snapshot,&self.apps,self.panel.as_deref(),&self.query,self.selected,self.menu.as_ref().map(|(menu,_)|menu),&self.status,&mut hits));
            });
            let surface=s.layer.wl_surface();
            let popping = popup.as_ref().is_some_and(|p| p.1);
            let mut shown = None;
            if matches!(s.kind, Kind::Bar | Kind::Dock) && !motion.moving && let Some(data) = buffer.canvas(pool) {
                use std::hash::Hasher;
                let mut hash = std::hash::DefaultHasher::new();
                hash.write(data);
                shown = Some((hash.finish(), w, h, scale.to_bits()));
                // Nothing for the compositor to do when it already shows the same.
                if settled && s.shown == shown {
                    let s = &mut self.surfaces[i];
                    (s.dirty, s.hits) = (false, hits);
                    motion.end();
                    s.motion = motion;
                    continue;
                }
            }
            if popping || (opacity < 1. && s.kind != Kind::Toast) || motion.moving || (framed && self.session.armed.is_some()) || (switcher && self.switcher.moving()) || (s.kind == Kind::Background && fade) { surface.frame(&self.qh,surface.clone()); }
            if let Some((cards, _)) = &popup { self.popup_regions(i, cards); }
            s.extra.present(surface, s.size, scale, &buffer)?;
            self.surfaces[i].shown=shown;
            self.surfaces[i].dirty=false;
            self.surfaces[i].hits=hits;
            motion.end();
            self.surfaces[i].motion=motion;
        }
        if !fade { self.backdrop = None; }
        Ok(())
    }
    /// Gives back what large, short-lived surfaces needed. Buffers still on screen keep theirs.
    fn trim_pool(&mut self) { if self.pool.len() > 32 << 20 && let Ok(pool) = SlotPool::new(4096, &self.shm) { self.pool = pool; } }
    fn close(&mut self){
        self.capture.clear();
        self.status.browser.clear();
        self.menu=None;
        self.panel=None;
        self.redraw();
        self.surfaces.retain(|s|s.kind!=Kind::Panel);
        self.trim_pool();
        self.clip = Default::default();
        self.session = Default::default();
        self.switcher = Default::default();
        self.thumbs.clear();
        self.pictures.clear();
    }
    fn open(&mut self,panel:&str,query:&str,output:Option<WlOutput>){
        if panel == "settings" {
            self.open_preferences(query);
            return;
        }
        self.close();
        let Some(out)=output.or_else(||self.target.clone()).or_else(||self.focused()).or_else(||self.outputs.outputs().next()) else{return};
        // Asked for a tab that is off: Home, with the sidebar of a single section.
        self.center_open(panel != "control-center" || !query.is_empty());
        self.panel=Some(panel.into());
        self.query=if panel == "control-center" { String::new() } else { query.into() };
        self.selected=0;
        if panel == "themes" { self.themes_open(query == "wallpapers"); }
        if panel == "wallpapers" { self.walls_open(); }
        self.probe_panel(panel);
        if panel == "clipboard" { self.clip_reset(); }
        if panel=="launcher"{
            self.apps=App::reload(std::mem::take(&mut self.apps));
            self.status.launcher=launcher::Browser::open(&self.settings,&self.apps);
            if query.starts_with("/wall") {self.status.browser=self.settings.browse("wallpapers");}
        }
        if panel == "windows" { self.switcher_open(&out); }
        self.redraw();
        self.add(out,Kind::Panel);
    }
    fn refresh_status(&mut self) {
        self.redraw_lock();
        for surface in &mut self.surfaces {
            if surface.kind == Kind::Bar || (surface.kind == Kind::Panel
                && matches!(self.panel.as_deref(), Some("sound" | "control-center" | "network" | "bluetooth" | "monitor" | "media"))) {
                surface.dirty = true;
            }
        }
    }

    fn update_levels(&mut self) {
        self.poll_osd();
        let mut i = 0;
        while i < self.jobs.len() {
            let Some(update) = self.jobs[i].poll() else {
                i += 1;
                continue;
            };
            self.jobs.remove(i);
            match update {
                services::Update::Reading(device, level, show) => {
                    let old = std::mem::replace(&mut self.status.levels[device as usize], level);
                    if !show && old == level { continue; }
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

    /// Runs a command from a button or gesture, reporting failures as a notification.
    fn command(&mut self, line: &str, output: Option<WlOutput>) {
        if let Some(command) = line.strip_prefix("exec ") {
            if let Err(err) = std::process::Command::new("sh").args(["-lc", command]).stdin(std::process::Stdio::null()).spawn() { self.notify("Settings".into(), err.to_string()); }
            return;
        }
        if let Some((radio, request)) = radio::parse(line) { return self.request_radio(radio, request, None); }
        if let Some(panel) = line.split_whitespace().next().and_then(devices::Panel::for_command) {
            return self.request_device(panel, line, None);
        }
        self.target = output;
        let result = self.message(line);
        self.target = None;
        if result.starts_with("error:") { self.notify("Settings".into(), result); }
    }

    fn launch(&mut self, index: usize) -> bool {
        let Some(app) = self.apps.get(index) else { return false };
        if app.is_shell() { self.open_preferences(""); return true; }
        app.launch()
    }

    fn message(&mut self,line:&str)->String{
        let words=line.split_whitespace().collect::<Vec<_>>();
        match words.as_slice(){
            ["log-level-set",level] => return crate::log_level(Some(level)).unwrap_or_else(|e|format!("error: {e}")),
            ["log-level-status"] => return crate::log_level(None).unwrap_or_else(|e|format!("error: {e}")),
            ["launch-app", id] => {
                let Some(index) = App::find(&self.apps, id) else { return "error: application not found".into() };
                self.launch(index);
            }
            ["launch-default", kind] => {
                let Some(app) = defaults::Kind::find(kind).and_then(defaults::Kind::current) else { return "error: no application is chosen for this".into() };
                if !app.launch() { return "error: the application could not be started".into(); }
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
            ["session", name] => if let Err(err)=self.session_command(name) { return format!("error: {err}"); },
            ["settings-open-widget", rest @ ..] if rest.len() <= 2 => {
                if rest.len() == 2 && self.settings.bar_id != format!("bar.{}",rest[0]) { return "error: unknown bar".into(); }
                self.open_preferences("bar");
                if let Some(id) = rest.last() && let Some(w) = &mut self.preferences { w.widget(id); }
            }
            ["settings-close"] | ["panel-close","settings"] => self.preferences = None,
            ["panel-close",..]|["window-switcher","close"|"hide"]=>self.close(),
            ["panel-toggle","settings",..] | ["settings-toggle",..] if self.preferences.is_some() => self.preferences = None,
            ["settings-open"|"settings-toggle",rest @ ..] => self.open_preferences(&rest.join(" ")),
            ["panel-open"|"panel-toggle","clipboard",..] if !self.settings.shell.clipboard_enabled => return "error: clipboard history is off".into(),
            ["clipboard-clear"] => { self.history.store.clear_unpinned(); self.clip_changed(); }
            ["clipboard-copy",_,..] => {
                let text = line.trim_start().strip_prefix("clipboard-copy").unwrap().trim_start();
                if !clipboard::text(self,text) { return "error: clipboard access is not available".into(); }
            }
            ["clipboard-text"] => return self.history.text().unwrap_or_default(),
            ["panel-open"|"panel-toggle",p @ ("launcher"|"clipboard"|"control-center"|"sound"|"calendar"|"notifications"|"themes"|"wallpapers"|"wallpaper"|"bar"|"media"|"power"|"keyboard"|"windows"|"settings"|"session"),rest @ ..]=>{
                let target = match (*p, rest) {
                    ("wallpaper", _) => "wallpapers",
                    ("control-center", [tab,..]) => center::named(tab, &self.settings).unwrap_or("control-center"),
                    _ => *p,
                };
                if words[0] == "panel-toggle" && self.panel.as_deref() == Some(target) {
                    self.close();
                } else {
                    let query = if target == *p && rest != ["home"] { rest.join(" ") } else { String::new() };
                    self.open(target, &query, None);
                }
            }
            ["window-switcher"] | ["window-switcher","hold"] => self.switch_windows(words.len() == 2),
            ["config-reload"|"dock-reload"]=>{
                self.revision = settings::revision().ok();
                for listener in [&self.sound, &self.players].into_iter().flatten() { listener.refresh(); }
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
                self.status.sample(self.settings.monitor, self.panel.as_deref() == Some("system"));
                self.close_popups(0);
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
                }else{self.close_popups(0);self.surfaces.retain(|s|s.kind!=kind)}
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
            ["workspace-switch",dir @ ("prev"|"next")] | ["rougarou-layout",dir @ "prev"]=>{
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
                .unwrap_or_else(||settings::asset("rougarou-default-bg.png")).display().to_string(),
            ["notification-invoke-latest"] => if !self.latest_notice().is_some_and(|key| self.invoke_notice(key, None)) { return "error: no default notification action".into(); },
            ["notification-clear-active"]=>self.dismiss(),
            ["notification-clear-history"] => {
                self.status.history.clear();
                if self.panel.as_deref() == Some("notifications") { self.selected = 0; }
            }
            [cmd, ..] if cmd.starts_with("workspace-alert-") => {
                let reply = self.status.alert(&self.snapshot, &words);
                self.redraw();
                return reply;
            }
            ["rougarou-overview"|"overview-toggle"]=>self.control.action(json!({"cmd":"toggle-overview"})),
            ["rougarou-layout","next"]=>self.control.action(json!({"cmd":"set-layout"})),
            ["rougarou-layout",layout] if self.snapshot["layouts"].as_array().is_some_and(|l|l.iter().any(|v|v==*layout))=>self.control.action(json!({"cmd":"set-layout","layout":layout})),
            _=>return services::start(&words, &mut self.jobs),
        }
        if let Some(w) = &mut self.preferences {
            w.changed(words.first().copied().unwrap_or(""));
        }
        if self.status.dnd{self.dismiss()}
        self.redraw();
        "ok\n".into()
    }
}
