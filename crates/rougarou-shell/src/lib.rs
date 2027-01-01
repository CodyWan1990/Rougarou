mod appearance;
mod apps;
mod art;
mod auth;
mod bar;
mod bus;
mod calendar;
mod capture;
mod clipboard;
mod completions;
mod defaults;
mod desk;
mod devices;
mod dock;
mod drives;
mod events;
mod external;
mod feed;
mod frame;
mod generate;
mod history;
mod icons;
mod idle;
mod den;
mod launcher;
mod layouts;
mod light;
mod listen;
pub mod lock;
mod look;
mod machine;
mod menu;
mod motion;
mod notifications;
mod pads;
mod pages;
mod pairing;
mod picker;
mod pictures;
mod popup;
mod popups;
mod preferences;
mod privacy;
mod profiles;
mod rates;
mod record;
mod screen_time;
mod session;
mod shelf;
mod shot;
mod spectrum;
mod style;
mod styles;
mod switcher;
mod taskbar;
pub(crate) use rougarou_config::{
    config, dirs,
    process::{
        LOCKED, RESTORE, children, push_child, reap_children, restrict_process_memory,
        restrict_process_memory_strict,
    },
};

pub mod templates;
mod themes;
mod tray;
mod view;
mod wallpaper;
mod wallpapers;
pub const SETTINGS_ID: &str = "rougarou.settings";
mod center;
mod control;
pub mod draw;
mod radio;
mod services;
mod settings;
use radio::{Radio, Request};
mod status;
use status::{Device, Level, Shown, Status};
mod ui;
mod wayland;
mod welcome;
mod work;

use apps::App;
use control::Control;
use draw::Canvas;
use serde_json::{Value, json};
use settings::Settings;
use smithay_client_toolkit::{
    compositor::{CompositorState, Region},
    output::OutputState,
    reexports::{
        calloop::{EventLoop, Interest, Mode, PostAction, generic::Generic, ping::make_ping},
        calloop_wayland_source::WaylandSource,
    },
    registry::RegistryState,
    seat::{SeatState, pointer::ThemedPointer},
    shell::{
        WaylandSurface,
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerSurface},
    },
    shm::{Shm, slot::SlotPool},
};
use std::{
    ffi::OsString,
    io::Write,
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, QueueHandle,
    globals::registry_queue_init,
    protocol::{wl_keyboard::WlKeyboard, wl_output::WlOutput, wl_shm},
};
use xkbcommon::xkb;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub struct Host {
    pub bin_name: &'static str,
    pub print_usage: fn(),
    pub log_level: fn(Option<&str>) -> Result<String>,
}

static HOST: std::sync::OnceLock<Host> = std::sync::OnceLock::new();

fn log_level(level: Option<&str>) -> Result<String> {
    match HOST.get() {
        Some(host) => (host.log_level)(level),
        None => Err("Logging unavailable".into()),
    }
}

pub fn cli(args: Vec<OsString>, host: Host) -> Result<()> {
    let bin_name = host.bin_name;
    let print_usage = host.print_usage;
    let _ = HOST.set(host);
    let args = args
        .into_iter()
        .map(|s| s.into_string().map_err(|_| "invalid UTF-8 argument"))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    match args.first().map(String::as_str) {
        Some("theme") if args[1..] == ["--list-templates"] => settings::list_templates(),
        Some("theme") if args[1..] == ["--restore"] => templates::restore(),
        Some("dmenu") => menu::choose(&args[1..]),
        Some("completions") if args.len() == 2 => completions::write(&args[1]),
        Some("config") if args.get(1).is_some_and(|s| s == "export") && args.len() <= 3 => {
            let mode = args.get(2).map(String::as_str).unwrap_or("merged");
            if !matches!(mode, "merged" | "full") {
                return Err("Expected merged or full".into());
            }
            print!("{}", settings::export(mode == "full")?);
            Ok(())
        }
        Some("msg") if args[1..] == ["--help"] => {
            println!("{}", completions::MESSAGES);
            Ok(())
        }
        Some("msg") => Ok(control::send(&args[1..])?),
        Some("config") if args.get(1).is_some_and(|s| s == "validate") && args.len() <= 3 => {
            Settings::load(args.get(2).map(std::path::Path::new))?;
            Ok(())
        }
        Some("--version" | "-v") => {
            println!("{} {}", bin_name, env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("--help" | "-h") => {
            print_usage();
            Ok(())
        }
        Some("check-password") if args.len() == 1 => lock::helper(),
        Some("app-icon") if args.len() == 3 => apps::write_icon(&args[1], &args[2]),
        Some("--daemon" | "-d") if args.len() == 1 => {
            std::process::Command::new(std::env::current_exe()?)
                .arg("shell")
                .spawn()?;
            Ok(())
        }
        None | Some("shell") if args.len() <= 1 => run(),
        _ => Err("unsupported shell command".into()),
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Background,
    /// Files and widgets on the wallpaper.
    Desk,
    Bar,
    Dock,
    Panel,
    Shelf,
    Toast,
    Osd,
    Fade,
    /// Covers a screen, unseen, to hold the menu of a window and to notice a click beside it.
    Menu,
    /// A rounded screen corner and one that reacts to the pointer, clockwise from the top left.
    Corner(u8),
    Hot(u8),
}
struct Surface {
    // First, so its protocol objects go before the surface they belong to.
    extra: wayland::Extra,
    layer: LayerSurface,
    output: WlOutput,
    kind: Kind,
    size: (u32, u32),
    scale: f64,
    dirty: bool,
    entered: Option<Instant>,
    scroll: f64,
    /// The same to the side.
    sideways: f64,
    hovered: bool,
    /// When the pointer left it.
    left: Option<Instant>,
    hidden: bool,
    /// Bars, docks and panels that draw their own body.
    place: Option<(bar::Place, settings::AutoHide, Layer)>,
    region: Option<((u32, u32), bool, bar::Place)>,
    /// Last applied input/blur card rectangles for Toast/OSD surfaces.
    popup_region: Option<(u64, u64, Vec<[i32; 4]>)>,
    motion: motion::Motion,
    /// Slow movement goes on only once the compositor has shown the last step, which it does less often for what is covered.
    waiting: bool,
    /// What the last committed picture was: its hash, size and scale.
    shown: Option<(u64, i32, i32, u64)>,
    pointer: Option<(f64, f64)>,
    drag: Option<dock::Drag>,
    hits: Vec<ui::Hit>,
}
struct Shell {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    compositor: CompositorState,
    xdg: smithay_client_toolkit::shell::xdg::XdgShell,
    preferences: Option<preferences::Preferences>,
    capture: capture::Capture,
    revision: Option<Vec<(std::path::PathBuf, std::time::SystemTime)>>,
    background: wallpaper::Background,
    /// Of the monitors that show a picture of their own.
    own_walls: std::collections::BTreeMap<String, wallpaper::Background>,
    /// When the pictures last changed, and what was saved before they did so by themselves.
    turned: Option<Instant>,
    rotated: Option<(
        Option<std::path::PathBuf>,
        std::collections::BTreeMap<String, std::path::PathBuf>,
    )>,
    moment: Option<events::Moment>,
    /// A track that may just be passing by.
    upcoming: Option<(String, Instant)>,
    chimed: Option<Instant>,
    /// Outputs whose workspace just changed.
    peeks: Vec<(String, Instant)>,
    /// The corner the pointer rests in.
    corner: Option<(u8, WlOutput, Instant)>,
    /// Listen while a bar shows the volume or the player.
    sound: Option<listen::Listener>,
    players: Option<listen::Listener>,
    machine: Option<listen::Listener>,
    paired: Option<listen::Listener>,
    drive_news: Option<listen::Listener>,
    recorders: Option<listen::Listener>,
    cameras: Option<listen::Listener>,
    /// Set when sampled metrics shown on the bar changed since the last probe.
    bar_status_dirty: bool,
    /// Who captured the screen when that was last looked at.
    captures: Vec<String>,
    /// The monitors that were asked for their brightness, and those busy changing it.
    external_for: Vec<String>,
    external_busy: std::collections::HashSet<u8>,
    work: work::Work,
    machine_now: machine::Reading,
    /// Display modes on trial: since when, and what takes them back.
    modes: Option<(Instant, Vec<preferences::Change>)>,
    desk: desk::Desk,
    pairing: Option<pairing::Agent>,
    notifications: Option<notifications::Service>,
    /// The last key or button press, for popups that need one.
    serial: Option<u32>,
    history: history::History,
    clip: clipboard::Panel,
    session: session::Panel,
    auth: auth::Auth,
    locks: smithay_client_toolkit::session_lock::SessionLockState,
    lock: Option<lock::Lock>,
    guard: lock::Guard,
    locking: Option<lock::Wish>,
    switcher: switcher::Panel,
    picker: picker::Panel,
    welcome: welcome::Page,
    shelf: shelf::Shelf,
    pictures: pictures::Pictures,
    /// How to take back the last change of the look, and what the colours were taken from.
    look_undo: Option<themes::Undo>,
    themed: templates::Apps,
    coloured: Option<(appearance::Colors, std::path::PathBuf)>,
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
    /// A window menu that waits for the surface it opens on.
    window_menu: Option<Value>,
    /// Where on its output the bar was clicked, while the command bound to that click runs.
    click: Option<(f64, f64)>,
    inhibit: Option<preferences::Manager>,
    layers: LayerShell,
    shm: Shm,
    pool: SlotPool,
    backdrop: Option<SlotPool>,
    pointer: Option<ThemedPointer>,
    keyboard: Option<WlKeyboard>,
    keys: Option<xkb::State>,
    surfaces: Vec<Surface>,
    qh: QueueHandle<Self>,
    control: Control,
    snapshot: Value,
    topo_rev: u64,
    settings: Settings,
    apps: Vec<App>,
    panel: Option<String>,
    query: String,
    selected: usize,
    clock: String,
    menu: Option<(menu::Menu, std::os::unix::net::UnixStream)>,
    toasts: Vec<popups::Toast>,
    status: Status,
    logout: bool,
    osd_enabled: bool,
    jobs: Vec<services::Job>,
    radios: Vec<radio::Job>,
    devices: Vec<devices::Job>,
    rates: rates::Fetch,
}

fn run() -> Result<()> {
    // It sees passwords and the clipboard.
    crate::restrict_process_memory();
    // By default glibc raises this with every large block freed, and then keeps decoded pictures
    // in the heaps of the threads that decoded them.
    #[cfg(target_env = "gnu")]
    // SAFETY: only sets a number of the allocator.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 1 << 20);
    }
    // Dates and sorting follow the locale. Numbers must keep their dots, so only these categories are set.
    unsafe {
        libc::setlocale(libc::LC_TIME, c"".as_ptr());
        libc::setlocale(libc::LC_COLLATE, c"".as_ptr());
    }
    let conn = Connection::connect_to_env()?;
    let (globals, queue) = registry_queue_init::<Shell>(&conn)?;
    let qh = queue.handle();
    let shm = Shm::bind(&globals, &qh)?;
    let control = Control::new()?;
    let mut settings = Settings::load(None).unwrap_or_else(|error| {
        tracing::warn!(%error,"using default shell settings");
        Settings::from_values(&toml::Value::Table(Default::default())).unwrap()
    });
    let colors = settings.theme.colors();
    // Without waiting, the shell would start in other colours.
    if colors.is_from_picture()
        && let Some(palette) = generate::of(&settings.leading(), &colors.name, true)
    {
        (settings.palette, settings.palette_name) = (Some(palette), colors.title());
    }
    let revision = settings::revision().ok();
    let mut last_check = Instant::now();
    let mut status = Status::default();
    status.direct =
        std::env::var_os("ROUGAROU_DIRECT").as_deref() == Some(std::ffi::OsStr::new("1"));
    status.sample(settings.monitor, &bar::wanted(&settings));
    let mut last_sample = Instant::now();
    let mut last_probe = Instant::now();
    let mut last_second = i64::MIN;
    let mut bar_clocks = String::new();
    let work = work::Work::default();
    let mut state = Shell {
        revision,
        capture: capture::Capture::new(&globals, &qh),
        pictures: Default::default(),
        look_undo: None,
        themed: Default::default(),
        coloured: None,
        background: wallpaper::Background::default(),
        own_walls: Default::default(),
        turned: None,
        rotated: None,
        moment: None,
        upcoming: None,
        chimed: None,
        peeks: vec![],
        corner: None,
        sound: None,
        players: None,
        machine: None,
        paired: None,
        drive_news: None,
        recorders: None,
        cameras: None,
        bar_status_dirty: true,
        captures: vec![],
        external_for: vec![],
        external_busy: Default::default(),
        pairing: pairing::Agent::start(status.direct, work.tx.clone()),
        work,
        machine_now: Default::default(),
        modes: None,
        desk: Default::default(),
        notifications: notifications::Service::start(settings.daemon),
        serial: None,
        history: history::History::new(&globals, &qh),
        clip: clipboard::Panel::default(),
        session: Default::default(),
        auth: Default::default(),
        locks: smithay_client_toolkit::session_lock::SessionLockState::new(&globals, &qh),
        lock: None,
        locking: None,
        guard: if status.direct {
            lock::Guard::start()
        } else {
            Default::default()
        },
        switcher: Default::default(),
        picker: Default::default(),
        welcome: Default::default(),
        shelf: Default::default(),
        thumbs: switcher::Thumbs::new(&globals, &qh),
        recent: vec![],
        center: Default::default(),
        tray: tray::Tray::start()?,
        tray_at: None,
        popups: vec![],
        hover: None,
        light: light::Light::new(&globals, &qh),
        idle: idle::Idle::new(&globals, &qh, status.direct),
        extras: wayland::Extras::new(&globals, &qh),
        target: None,
        click: None,
        inhibit: globals.bind(&qh, 1..=1, ()).ok(),
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        compositor: CompositorState::bind(&globals, &qh)?,
        xdg: smithay_client_toolkit::shell::xdg::XdgShell::bind(&globals, &qh)?,
        preferences: None,
        layers: LayerShell::bind(&globals, &qh)?,
        pool: SlotPool::new(4096, &shm)?,
        shm,
        backdrop: None,
        pointer: None,
        keyboard: None,
        keys: None,
        surfaces: vec![],
        qh,
        control,
        snapshot: Value::Null,
        topo_rev: 1,
        settings,
        apps: App::all(),
        panel: None,
        query: String::new(),
        selected: 0,
        clock: String::new(),
        menu: None,
        window_menu: None,
        toasts: vec![],
        status,
        logout: false,
        osd_enabled: true,
        jobs: vec![],
        radios: vec![],
        devices: vec![],
        rates: Default::default(),
    };
    state.go_offline();
    state.control.action(json!({"cmd":"offer-shelf"}));
    let mut event_loop = EventLoop::try_new()?;
    WaylandSource::new(conn, queue).insert(event_loop.handle())?;
    let (ping, pinged) = make_ping()?;
    let _ = listen::WAKE.set(ping);
    event_loop
        .handle()
        .insert_source(pinged, |_, _, _| ())
        .map_err(|e| e.error)?;
    // Only to wake up for them. What arrived is read below.
    for fd in state.control.sources()? {
        event_loop
            .handle()
            .insert_source(Generic::new(fd, Interest::READ, Mode::Level), |_, _, _| {
                Ok(PostAction::Continue)
            })
            .map_err(|e| e.error)?;
    }
    let mut config_watcher = settings::Watcher::new();
    let config_fired = std::rc::Rc::new(std::cell::Cell::new(false));
    let mut config_covered = config_watcher.as_ref().is_some_and(settings::Watcher::covered);
    if let Some(watcher) = &config_watcher {
        use std::os::fd::BorrowedFd;
        let fired = config_fired.clone();
        // SAFETY: `watcher` lives for the entire duration of `run()`, outliving `event_loop`.
        let fd = unsafe { BorrowedFd::borrow_raw(watcher.raw_fd()) };
        if event_loop
            .handle()
            .insert_source(
                Generic::new(fd, Interest::READ, Mode::Level),
                move |_, _, _| {
                    fired.set(true);
                    Ok(PostAction::Continue)
                },
            )
            .is_err()
        {
            config_covered = false;
            config_watcher = None;
        }
    }
    // The last shell died while the session was locked.
    if std::env::var_os(crate::LOCKED).is_some() {
        state.begin_lock(vec![])?;
    }
    state
        .status
        .load_notes(state.settings.notification.save_history);
    state.hook("started", &[]);
    state.restore_apps();
    let mut greet = welcome::due();
    loop {
        let wait = state.patience();
        event_loop.dispatch(wait, &mut state)?;
        if state.logout {
            return Ok(());
        }
        if let Some(snapshot) = state.control.snapshot()? {
            state.status.visit(&state.snapshot, &snapshot);
            for name in changed_workspaces(&state.snapshot, &snapshot) {
                state.peeks.push((name, Instant::now()));
            }
            state.snapshot = snapshot;
            state.topo_rev = state.topo_rev.wrapping_add(1);
            state.update_bars();
            state.switcher_update();
            state.shelf_update();
            state.redraw_surfaces();
        }
        if let Some(asked) = state.control.window_menu.take() {
            state.ask_window_menu(asked);
        }
        if let Some(answer) = state.control.geometry.take() {
            state.capture_windows(answer);
        }
        for (mut client, line) in state.control.requests() {
            if let Some(request) = line.strip_prefix("dmenu ") {
                state.menu_request(client, request);
                continue;
            }
            if let Some((radio, request)) = radio::parse(&line) {
                state.request_radio(radio, request, Some(client));
                continue;
            }
            if let Some(panel) = line
                .split_whitespace()
                .next()
                .and_then(devices::Panel::for_command)
            {
                state.request_device(panel, &line, Some(client));
                continue;
            }
            let reply = state.message(&line);
            let _ = client.write_all(reply.as_bytes());
        }
        let now_sec = style::now();
        if now_sec != last_second {
            last_second = now_sec;
            let clock = ui::clock();
            if clock != state.clock {
                state.clock = clock;
                let hours = state.settings.notification.history_retention_hours;
                if hours > 0 {
                    state
                        .status
                        .history
                        .retain(|n| n.id.is_some() || now_sec - n.at < hours.saturating_mul(3600));
                }
                state.update_light();
                for s in &mut state.surfaces {
                    if s.kind == Kind::Panel
                        && state.panel.as_deref().and_then(center::tab).is_some()
                    {
                        s.dirty = true;
                    }
                }
            }
            let clocks = bar::clocks(&state.settings);
            if clocks != bar_clocks {
                bar_clocks = clocks;
                for s in state.surfaces.iter_mut().filter(|s| s.kind == Kind::Bar) {
                    s.dirty = true;
                }
            }
        }
        // Once there is a screen to show it on.
        if greet && state.panel.is_none() && state.lock.is_none() && state.surfaces.iter().any(|s| s.kind == Kind::Background) {
            greet = false;
            state.open(welcome::PANEL, "", None);
        }
        state.poll_work();
        state.poll_auth();
        state.poll_drives();
        state.poll_capture();
        state.poll_notifications();
        state.poll_tray();
        state.poll_clipboard();
        state.poll_clip();
        state.poll_hover();
        state.poll_corner();
        state.poll_bars();
        state.poll_preferences();
        state.poll_modes();
        state.poll_center();
        state.poll_session();
        state.poll_lock();
        state.poll_idle();
        state.poll_launcher();
        state.poll_den();
        state.poll_pictures();
        state.poll_picker();
        state.poll_welcome();
        state.poll_thumbs();
        if last_sample.elapsed() >= Duration::from_millis(900) {
            // The graphs take a reading every second, the rest is read every two.
            last_sample = Instant::now();
            state.sample();
            if state.panel.as_deref() == Some("system") {
                state.panel_dirty();
            }
        }
        let probe = last_probe.elapsed() >= Duration::from_millis(1900);
        state.poll_listeners(probe);
        if probe {
            last_probe = Instant::now();
            let focused = state.snapshot["windows"]
                .as_array()
                .and_then(|w| w.iter().find(|w| w["focused"] == true))
                .and_then(|w| w["app_id"].as_str())
                .unwrap_or_default();
            state
                .center
                .screen
                .update(state.settings.shell.screen_time_enabled, focused);
            state.poll_privacy();
            state.poll_external();
            let prev_brightness = state.status.levels[Device::Brightness as usize];
            state.status.levels[Device::Brightness as usize] = services::backlight()
                .or_else(|| state.status.external.first().map(|m| Level { percent: m.percent, muted: false }));
            let brightness_changed = state.status.levels[Device::Brightness as usize] != prev_brightness;
            if let Some(panel) = state.panel.clone().filter(|p| center::tab(p).is_some()) {
                state.probe_center(&panel);
            }
            if let Some(panel) = state.panel.as_deref().and_then(devices::Panel::for_panel) {
                state.request_device(panel, "", None);
            }
            let status_panel_open = state.panel.as_deref().is_some_and(|p| {
                matches!(
                    p,
                    "sound" | "control-center" | "network" | "bluetooth" | "monitor" | "media"
                )
            });
            if std::mem::take(&mut state.bar_status_dirty)
                || brightness_changed
                || status_panel_open
                || state.lock.is_some()
            {
                state.refresh_status();
            }
        }
        state.update_radios();
        state.update_devices();
        state.update_levels();
        let check_tick = last_check.elapsed() >= Duration::from_millis(900);
        let config_event = config_fired.replace(false);
        if config_event && let Some(watcher) = &mut config_watcher {
            config_covered = watcher.drain_and_arm();
        }
        if check_tick {
            last_check = Instant::now();
            state.poll_calendar();
            state.poll_machine();
            state.poll_desk();
            state
                .status
                .save_notes(state.settings.notification.save_history);
            if !config_covered && let Some(watcher) = &mut config_watcher {
                config_covered = watcher.arm();
            }
        }
        if (config_event || (check_tick && !config_covered))
            && let Ok(next) = settings::revision()
            && state.revision.as_ref() != Some(&next)
        {
            let result = state.message("config-reload");
            if result.starts_with("error:") {
                state.notify("Settings unchanged".into(), result);
            }
            if let Some(watcher) = &mut config_watcher {
                config_covered = watcher.arm();
            }
        }
        crate::reap_children();
        state.poll_walls();
        state.poll_colors();
        if check_tick || state.themed.busy() {
            state.poll_apps();
        }
        state.poll_events();
        for s in &mut state.surfaces {
            s.dirty |= !s.waiting && s.motion.next.is_some_and(|at| at <= Instant::now());
        }
        state.paint()?;
        state.paint_popups()?;
        state.paint_lock()?;
        if let Some(w) = &mut state.preferences {
            w.paint(&mut state.pool, &state.settings, &state.qh)?;
        }
    }
}

/// An output's connector, such as `DP-1`.
fn output_name(outputs: &OutputState, output: &WlOutput) -> String {
    outputs
        .info(output)
        .and_then(|i| i.name)
        .unwrap_or_default()
}

/// The outputs that show another workspace than before.
fn changed_workspaces(old: &Value, new: &Value) -> Vec<String> {
    let list = |v: &Value| v["outputs"].as_array().cloned().unwrap_or_default();
    let before = list(old);
    list(new)
        .iter()
        .filter(|o| {
            before
                .iter()
                .any(|b| b["name"] == o["name"] && b["active"] != o["active"])
        })
        .filter_map(|o| o["name"].as_str().map(Into::into))
        .collect()
}

/// Whether a text cursor that appeared at `since` shows right now.
fn caret(since: Instant) -> bool {
    (since.elapsed().as_millis() / 530).is_multiple_of(2)
}

impl Shell {
    fn panel_surface(&self) -> Option<&Surface> {
        self.surfaces.iter().find(|s| s.kind == Kind::Panel)
    }
    fn panel_surface_mut(&mut self) -> Option<&mut Surface> {
        self.surfaces.iter_mut().find(|s| s.kind == Kind::Panel)
    }

    /// How long the main loop may sleep. Whatever arrives wakes it; this is for things that happen by themselves.
    fn patience(&self) -> Duration {
        self.surfaces
            .iter()
            .filter(|s| !s.waiting)
            .filter_map(|s| s.motion.next)
            .map(|at| at.saturating_duration_since(Instant::now()))
            .fold(self.pause(), Duration::min)
    }

    fn pause(&self) -> Duration {
        // The rest of a command follows right behind its connection.
        if self.control.waiting() {
            return Duration::from_millis(3);
        }
        let media_spectrum = self.center.spectrum.is_some()
            && self.status.media.as_ref().is_some_and(|t| t.playing);
        let osd_fading = self.status.osd.as_ref().is_some_and(|(_, start)| {
            start.elapsed() >= Duration::from_millis(self.settings.osd_delay_ms)
        });
        let busy = self.center.switching()
            || media_spectrum
            || self
                .preferences
                .as_ref()
                .is_some_and(preferences::Preferences::busy)
            || osd_fading
            || !self.jobs.is_empty()
            || !self.radios.is_empty()
            || !self.devices.is_empty()
            || self.lock.as_ref().is_some_and(lock::Lock::busy)
            || self.hover.as_ref().is_some_and(popup::Hover::waiting)
            || self.corner.is_some()
            || !self.peeks.is_empty()
            || self.surfaces.iter().any(|s| s.left.is_some())
            || self.walls_busy()
            || self.history.busy()
            || self.thumbs.busy()
            || self.capture.busy()
            || self.idle.fading()
            || generate::busy()
            || self.themed.busy();
        if busy {
            return Duration::from_millis(60);
        }
        // On the full second, for clocks.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let mut wait = Duration::from_millis(1001 - u64::from(now.subsec_millis()));
        // Caret blinking only needs ~260 ms cadence, not 60 ms.
        let blinking = matches!(
            self.panel.as_deref(),
            Some("launcher" | "den" | "dmenu" | "bar" | "keyboard" | "clipboard" | auth::PANEL)
        ) || self.center.prompt.is_some()
            || self
                .preferences
                .as_ref()
                .is_some_and(preferences::Preferences::blinking);
        if blinking {
            wait = wait.min(Duration::from_millis(260));
        }
        // Wake right when an active OSD delay ends (to start its fade-out).
        if let Some((_, start)) = &self.status.osd {
            let delay = Duration::from_millis(self.settings.osd_delay_ms);
            wait = wait.min(delay.saturating_sub(start.elapsed()).max(Duration::from_millis(16)));
        }
        // Wake right when the soonest toast timeout expires (progress bars use `motion.next`).
        for t in &self.toasts {
            if let (Some(since), Some(timeout)) = (t.since, t.timeout) {
                let rem = timeout.saturating_sub(since.elapsed());
                wait = wait.min(rem.max(Duration::from_millis(16)));
            }
        }
        wait
    }

    /// Reads levels and the player again when they changed, or on the `clock` when nothing reports changes.
    fn poll_listeners(&mut self, clock: bool) {
        if bar::shows(&self.settings, &["volume", "brightness"]) {
            let sound = self.sound.get_or_insert_with(listen::Listener::sound);
            if !self.jobs.iter().any(services::Job::reading) && sound.due(clock) {
                services::Job::refresh(&mut self.jobs);
            }
        }
        let announced = self.settings.osd.enabled
            && self.settings.osd_texts[events::KINDS.iter().position(|k| *k == "media").unwrap()];
        if announced || bar::shows(&self.settings, &["media", "audio_visualizer"]) || self.lock.is_some() {
            let players = self.players.get_or_insert_with(listen::Listener::players);
            if !self
                .devices
                .iter()
                .any(|job| job.panel == devices::Panel::Media)
                && players.due(clock)
            {
                self.request_device(devices::Panel::Media, "", None);
            }
        }
        // Without word from them these are asked only for the bar.
        let clock = clock && bar::shows(&self.settings, &["network", "bluetooth", "power_profile"]);
        let machine = self.machine.get_or_insert_with(listen::Listener::devices);
        if self.radios.is_empty()
            && !self
                .devices
                .iter()
                .any(|job| job.panel == devices::Panel::Power)
            && machine.due(clock)
        {
            self.refresh_radios();
            self.request_device(devices::Panel::Power, "", None);
            for kind in [feed::Kind::Network, feed::Kind::Bluetooth] {
                if self.names(kind) {
                    self.center.feed.renew(kind);
                }
            }
        }
        if self.names(feed::Kind::Bluetooth)
            && self
                .paired
                .get_or_insert_with(listen::Listener::paired)
                .due(false)
        {
            self.center.feed.renew(feed::Kind::Bluetooth);
        }
        // A widget that was just added has nothing to show yet, one that is gone needs nothing.
        for (kind, known) in [
            (feed::Kind::Network, self.status.online.is_some()),
            (feed::Kind::Bluetooth, self.status.paired.is_some()),
        ] {
            match (self.names(kind), known) {
                (true, false) if !self.center.feed.loading(kind) => self.center.feed.request(kind),
                (false, true) => {
                    self.name(kind);
                }
                _ => (),
            }
        }
    }

    /// Whether a bar has the widget for this.
    fn names(&self, kind: feed::Kind) -> bool {
        let widget = match kind {
            feed::Kind::Network => "network",
            _ => "bluetooth",
        };
        bar::shows(&self.settings, &[widget])
    }

    /// Hands the bar what was read, if it has a widget for it. Returns whether that is news.
    fn name(&mut self, kind: feed::Kind) -> bool {
        let shown = self.names(kind);
        let feed = &self.center.feed;
        if kind == feed::Kind::Network {
            let new = feed.network.clone().filter(|_| shown);
            let news = self.status.online != new;
            self.status.online = new;
            news
        } else {
            let new = feed.bluetooth.clone().filter(|_| shown);
            let news = self.status.paired != new;
            self.status.paired = new;
            news
        }
    }

    /// Where a bar or dock goes on an output, and how it behaves there.
    fn place(&self, kind: Kind, output: &WlOutput) -> (bar::Place, settings::AutoHide, Layer) {
        let info = self.outputs.info(output);
        let name = info
            .as_ref()
            .and_then(|i| i.name.clone())
            .unwrap_or_default();
        let level = |overlay| if overlay { Layer::Overlay } else { Layer::Top };
        if kind == Kind::Dock {
            let cfg = self.settings.docks.get(&name);
            let windows = ui::windows(&self.snapshot);
            let count = dock::items(&self.settings, &self.apps, windows, &name).len();
            let (w, h) = info.and_then(|i| i.logical_size).unwrap_or_default();
            let room = if cfg.position.vertical() { h } else { w };
            return (
                dock::place(&self.settings, &name, count, room.into()),
                cfg.hide(),
                level(cfg.layer == "overlay"),
            );
        }
        let hide = self.settings.bar_hide;
        (
            bar::place(
                self.settings.bars.get(&name),
                &self.settings.shadow,
                self.settings.bar_reserve,
                hide != settings::AutoHide::Off,
            ),
            hide,
            level(self.settings.bar_overlay),
        )
    }

    fn add(&mut self, output: WlOutput, kind: Kind) {
        let info = self.outputs.info(&output);
        let name = info
            .as_ref()
            .and_then(|i| i.name.clone())
            .unwrap_or_default();
        let room = info
            .and_then(|info| info.logical_size)
            .unwrap_or((1280, 800));
        let placed = self
            .panel
            .as_deref()
            .filter(|_| kind == Kind::Panel)
            .and_then(|panel| {
                let size = match panel {
                    "clipboard" => clipboard::SIZE,
                    auth::PANEL => auth::SIZE,
                    "session" => session::size(&self.settings),
                    "den" => self.status.den.options.as_ref()?.size(),
                    "launcher" | "dmenu" | "bar" | "keyboard" => {
                        launcher::size(&self.settings, panel)
                    }
                    _ if center::tab(panel).is_some() => {
                        let (w, h) = self.center.size(&self.settings);
                        (
                            w.min(f64::from(room.0) - 32.).max(320.),
                            h.min(f64::from(room.1) - 64.).max(240.),
                        )
                    }
                    _ => return None,
                };
                Some((
                    frame::place(&self.settings, &name, panel, room, size, self.click),
                    frame::edge(&self.settings, &name, panel),
                ))
            });
        let floating = if self.settings.shell.panel.floating_layer == "top" {
            Layer::Top
        } else {
            Layer::Overlay
        };
        let (level, anchor, w, h, zone) = match kind {
            Kind::Background => (Layer::Background, Anchor::all(), 0, 0, -1),
            // Beside the bars.
            Kind::Desk => (Layer::Bottom, Anchor::all(), 0, 0, 0),
            Kind::Bar | Kind::Dock => {
                let (place, _, level) = self.place(kind, &output);
                (level, place.anchor, place.size.0, place.size.1, place.zone)
            }
            Kind::Panel if let Some((place, edge)) = &placed => (
                if edge.is_some() {
                    Layer::Overlay
                } else {
                    floating
                },
                place.anchor,
                place.size.0,
                place.size.1,
                place.zone,
            ),
            // The rest cover the screen: the switchers and a capture.
            Kind::Panel | Kind::Fade | Kind::Menu => (Layer::Overlay, Anchor::all(), 0, 0, -1),
            // Placed by whoever adds it, from the corner of the screen.
            Kind::Shelf => (Layer::Overlay, Anchor::TOP | Anchor::LEFT, 1, 1, -1),
            Kind::Corner(i) | Kind::Hot(i) => {
                let anchor = [
                    Anchor::TOP | Anchor::LEFT,
                    Anchor::TOP | Anchor::RIGHT,
                    Anchor::BOTTOM | Anchor::RIGHT,
                    Anchor::BOTTOM | Anchor::LEFT,
                ][usize::from(i)];
                let side = if kind == Kind::Hot(i) {
                    2
                } else {
                    self.settings.shell.screen_corners.size.clamp(1, 100) as u32
                };
                // As high as the bar, which would take the pointer from it otherwise.
                (
                    if kind == Kind::Hot(i) && self.settings.bar_overlay {
                        Layer::Overlay
                    } else {
                        Layer::Top
                    },
                    anchor,
                    side,
                    side,
                    -1,
                )
            }
            Kind::Osd | Kind::Toast => {
                let (level, anchor, size, _) = self.popup_place(kind);
                (level, anchor, size.0, size.1, 0)
            }
        };
        let surface = self.compositor.create_surface(&self.qh);
        let namespace = match kind {
            Kind::Background => "rougarou-wallpaper".into(),
            Kind::Desk => "rougarou-desktop".into(),
            Kind::Bar => format!(
                "rougarou-bar-{}",
                self.settings.bar_id.trim_start_matches("bar.")
            ),
            Kind::Dock => "rougarou-dock".into(),
            Kind::Panel if self.panel.as_deref() == Some("windows") => {
                "rougarou-window-switcher".into()
            }
            // The compositor closes one with this name on a click elsewhere.
            Kind::Panel
                if self.panel.as_deref() == Some("den")
                    && self.status.den.options.as_ref().is_some_and(|o| !o.stay_open) =>
            {
                "rougarou-menu".into()
            }
            Kind::Menu => "rougarou-menu".into(),
            Kind::Panel => "rougarou-panel".into(),
            Kind::Shelf => "rougarou-shelf".into(),
            Kind::Toast => "rougarou-notification".into(),
            Kind::Osd => "rougarou-osd".into(),
            Kind::Fade => "rougarou-idle".into(),
            Kind::Corner(_) => "rougarou-corner".into(),
            Kind::Hot(_) => "rougarou-hot-corner".into(),
        };
        let extra = self.extras.attach(
            &surface,
            placed.is_some()
                || !matches!(
                    kind,
                    Kind::Panel | Kind::Background | Kind::Desk | Kind::Fade | Kind::Menu | Kind::Corner(_) | Kind::Hot(_)
                ),
            &self.qh,
        );
        let layer = self.layers.create_layer_surface(
            &self.qh,
            surface,
            level,
            Some(namespace),
            Some(&output),
        );
        layer.set_anchor(anchor);
        layer.set_size(w, h);
        layer.set_exclusive_zone(zone);
        if matches!(kind, Kind::Osd | Kind::Toast) {
            let [top, right, bottom, left] = self.popup_place(kind).3;
            layer.set_margin(top, right, bottom, left);
        }
        if let Some((place, _)) = &placed {
            let [top, right, bottom, left] = place.margin;
            layer.set_margin(top, right, bottom, left);
        }
        if matches!(kind, Kind::Panel | Kind::Menu) {
            layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive)
        }
        layer.commit();
        self.surfaces.push(Surface {
            extra,
            layer,
            output,
            kind,
            size: (0, 0),
            scale: 1.,
            dirty: false,
            entered: None,
            hovered: false,
            left: None,
            hidden: false,
            place: placed.map(|(place, _)| (place, settings::AutoHide::Off, level)),
            region: None,
            popup_region: None,
            shown: None,
            motion: Default::default(),
            waiting: false,
            pointer: None,
            drag: None,
            scroll: 0.,
            sideways: 0.,
            hits: vec![],
        });
    }
    fn desktop(&mut self, output: WlOutput) {
        if !self
            .surfaces
            .iter()
            .any(|s| s.kind == Kind::Background && s.output == output)
        {
            self.add(output.clone(), Kind::Background);
        }
        let desk = self
            .surfaces
            .iter()
            .any(|s| s.kind == Kind::Desk && s.output == output);
        if self.has_desk() && !desk {
            self.add(output.clone(), Kind::Desk);
        }
        let name = output_name(&self.outputs, &output);
        if self.settings.bar && self.settings.bars.get(&name).enabled {
            self.add(output.clone(), Kind::Bar);
        }
        if self.settings.dock
            && self.settings.docks.get(&name).enabled
            && !self.settings.dock_in_bar(&name)
        {
            self.add(output.clone(), Kind::Dock);
        }
        self.corners(&output);
        self.update_bars();
    }
    /// Puts an output's corners above its bar and dock.
    fn corners(&mut self, output: &WlOutput) {
        self.surfaces
            .retain(|s| s.output != *output || !matches!(s.kind, Kind::Corner(_) | Kind::Hot(_)));
        for i in 0..4 {
            if self.settings.shell.screen_corners.enabled {
                self.add(output.clone(), Kind::Corner(i));
            }
            if self.settings.hot_corners.act(i).is_some() {
                self.add(output.clone(), Kind::Hot(i));
            }
        }
    }
    /// Does what the corner is for once the pointer has rested there.
    fn poll_corner(&mut self) {
        let delay = Duration::from_millis(self.settings.hot_corners.delay_ms);
        let Some((corner, output, _)) = self.corner.take_if(|c| c.2.elapsed() >= delay) else {
            return;
        };
        if let Some(line) = self.settings.hot_corners.act(corner) {
            self.command(&line, Some(output));
        }
    }
    /// Hides bars whose time is up.
    fn poll_bars(&mut self) {
        const PEEK: Duration = Duration::from_millis(530);
        if self.peeks.is_empty() && self.surfaces.iter().all(|s| s.left.is_none()) {
            return;
        }
        self.peeks.retain(|(_, at)| at.elapsed() < PEEK);
        for i in 0..self.surfaces.len() {
            let s = &self.surfaces[i];
            let delay = Duration::from_millis(
                self.settings
                    .bars
                    .get(&output_name(&self.outputs, &s.output))
                    .auto_hide_delay_ms,
            );
            if s.kind != Kind::Bar
                || self.settings.bar_hide != settings::AutoHide::On
                || s.left.is_some_and(|at| at.elapsed() >= delay)
            {
                self.surfaces[i].left = None;
            }
        }
        self.update_bars();
    }
    fn focused(&self) -> Option<WlOutput> {
        let name = self.snapshot["outputs"]
            .as_array()?
            .iter()
            .find(|o| o["focused"] == true)?["name"]
            .as_str()?;
        self.outputs
            .outputs()
            .find(|o| self.outputs.info(o).and_then(|i| i.name).as_deref() == Some(name))
    }
    fn redraw(&mut self) {
        self.redraw_lock();
        if let Some(w) = &mut self.preferences {
            w.dirty = true;
        }
        self.redraw_surfaces();
    }
    fn redraw_surfaces(&mut self) {
        for s in &mut self.surfaces {
            if !matches!(s.kind, Kind::Background | Kind::Desk) {
                s.dirty = true;
            }
        }
    }
    /// Brings bars and docks in line with the settings, the open windows and the pointer.
    fn update_bars(&mut self) {
        for i in 0..self.surfaces.len() {
            let s = &self.surfaces[i];
            if !matches!(s.kind, Kind::Bar | Kind::Dock) {
                continue;
            }
            let next @ (place, hide, level) = self.place(s.kind, &s.output);
            let name = output_name(&self.outputs, &s.output);
            let occupied = self.snapshot["outputs"]
                .as_array()
                .and_then(|outputs| outputs.iter().find(|o| o["name"] == name))
                .and_then(|o| o["occupied"].get(o["active"].as_u64()? as usize))
                .is_some_and(|v| v == true);
            let peek = s.kind == Kind::Bar
                && self.settings.bars.get(&name).show_on_workspace_switch
                && self.peeks.iter().any(|p| p.0 == name);
            let s = &mut self.surfaces[i];
            let hidden = hide.hidden(s.hovered || s.left.is_some() || peek, occupied);
            if s.hidden != hidden {
                s.hidden = hidden;
                s.dirty = true;
            }
            if s.place == Some(next) {
                continue;
            }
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
        let Some((place, hide, _)) = s.place else {
            return;
        };
        let key = (s.size, s.hidden, place);
        if s.region == Some(key) {
            return;
        }
        let name = output_name(&self.outputs, &s.output);
        let (edge, radii, opacity, blur) = if s.kind == Kind::Panel {
            let r = self.settings.radius(12.);
            let bar = self.settings.bars.get(&name);
            if self
                .panel
                .as_deref()
                .is_some_and(|p| frame::edge(&self.settings, &name, p).is_some())
            {
                // Square where it meets the bar.
                let radii = match bar.position {
                    look::Edge::Top => [0., 0., r, r],
                    look::Edge::Bottom => [r, r, 0., 0.],
                    look::Edge::Left => [0., r, r, 0.],
                    look::Edge::Right => [r, 0., 0., r],
                };
                (bar.position, radii, bar.background_opacity, true)
            } else {
                (
                    look::Edge::Top,
                    [r; 4],
                    self.settings.shell.panel.opacity(),
                    true,
                )
            }
        } else if s.kind == Kind::Dock {
            let cfg = self.settings.docks.get(&name);
            (cfg.position, cfg.radii(), cfg.background_opacity, true)
        } else {
            let cfg = self.settings.bars.get(&name);
            (
                cfg.position,
                cfg.radii(),
                cfg.background_opacity,
                cfg.compositor_blur,
            )
        };
        let (w, h) = (f64::from(s.size.0), f64::from(s.size.1));
        let body = place.body(w, h);
        let mut input = body;
        if hide != settings::AutoHide::Off {
            // Out to the screen edge, so the pointer resting there keeps it open.
            match edge {
                look::Edge::Top => {
                    input[3] += input[1];
                    input[1] = 0.;
                }
                look::Edge::Left => {
                    input[2] += input[0];
                    input[0] = 0.;
                }
                look::Edge::Bottom => input[3] = h - input[1],
                look::Edge::Right => input[2] = w - input[0],
            }
            if s.hidden {
                match edge {
                    look::Edge::Top => input[3] = 2.,
                    look::Edge::Left => input[2] = 2.,
                    look::Edge::Bottom => {
                        input[1] = h - 2.;
                        input[3] = 2.;
                    }
                    look::Edge::Right => {
                        input[0] = w - 2.;
                        input[2] = 2.;
                    }
                }
            }
        }
        let region = |rows: &[[i32; 4]]| {
            Region::new(&self.compositor)
                .ok()
                .inspect(|r| rows.iter().for_each(|r2| r.add(r2[0], r2[1], r2[2], r2[3])))
        };
        let whole = |r: draw::Rect| r.map(|n| n.round() as i32);
        s.layer
            .wl_surface()
            .set_input_region(region(&[whole(input)]).as_ref().map(Region::wl_region));
        if let Some(effect) = &s.extra.blur {
            let area = (blur && opacity > 0. && opacity < 1. && !s.hidden)
                .then(|| region(&draw::rounded_rows(body, radii)))
                .flatten();
            effect.set_blur_region(area.as_ref().map(Region::wl_region));
        }
        self.surfaces[i].region = Some(key);
    }

    fn paint(&mut self) -> Result<()> {
        let fade = self.walls_animate();
        for i in 0..self.surfaces.len() {
            let s = &self.surfaces[i];
            if !s.dirty || s.size.0 == 0 || s.size.1 == 0 {
                continue;
            }
            let name = output_name(&self.outputs, &s.output);
            // It keeps what it shows until the picture is there.
            if s.kind == Kind::Background
                && self.settings.wall.on(&name)
                && !self.wall_ready(&name)
            {
                continue;
            }
            let s = &self.surfaces[i];
            if matches!(s.kind, Kind::Fade | Kind::Menu) {
                let fade = s.kind == Kind::Fade;
                // One pixel, enlarged by the compositor.
                let dark = if fade { self.darkness() } else { 0. };
                let (w, h) = if s.extra.viewport.is_some() {
                    (1, 1)
                } else {
                    (s.size.0 as i32, s.size.1 as i32)
                };
                let (buffer, data) =
                    self.pool
                        .create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)?;
                for pixel in data.as_chunks_mut::<4>().0 {
                    pixel.copy_from_slice(&((dark * 255.) as u32 * 0x100_0000).to_ne_bytes());
                }
                let surface = s.layer.wl_surface();
                // It must not take the pointer from what is below.
                if fade {
                    surface.set_input_region(
                        Region::new(&self.compositor)
                            .ok()
                            .as_ref()
                            .map(Region::wl_region),
                    );
                }
                if fade && dark < 1. {
                    surface.frame(
    &self.qh,
    smithay_client_toolkit::compositor::FrameCallbackData(surface.clone()),
);
                }
                s.extra.present(surface, s.size, 1., &buffer)?;
                self.surfaces[i].dirty = false;
                if !fade {
                    self.open_window_menu();
                }
                continue;
            }
            let tab = self
                .panel
                .clone()
                .filter(|p| s.kind == Kind::Panel && center::tab(p).is_some());
            let eased = |ms: f64| {
                s.entered.map_or(1., |t| {
                    motion::ease_out(t, ms, self.settings.animation_speed, self.settings.animations)
                })
            };
            let framed = s.kind == Kind::Panel && s.place.is_some();
            let switcher = s.kind == Kind::Panel && self.panel.as_deref() == Some("windows");
            let picker = s.kind == Kind::Panel && picker::is(self.panel.as_deref());
            let welcome = s.kind == Kind::Panel && self.panel.as_deref() == Some(welcome::PANEL);
            let opacity = eased(
                if framed || switcher || picker || welcome || s.kind == Kind::Shelf || s.kind == Kind::Osd {
                    style::ANIM_NORMAL as f64
                } else {
                    160.
                },
            );
            // Blur waits until the panel has slid out.
            if framed {
                self.surfaces[i].hidden = opacity < 1. && !self.center.switching();
            }
            let regions = self.surfaces[i].region;
            self.update_regions(i);
            let settled = self.surfaces[i].region == regions;
            let displays = if tab.as_deref() == Some("monitor") {
                self.displays()
            } else {
                vec![]
            };
            let mut motion = std::mem::take(&mut self.surfaces[i].motion);
            motion.begin(if self.settings.animations {
                1. / self.settings.animation_speed
            } else {
                0.
            });
            let s = &self.surfaces[i];
            let scale = s.scale;
            let device = |n: u32| (f64::from(n) * scale).round();
            if device(s.size.0) * device(s.size.1) > 64. * 1024. * 1024. {
                return Err("invalid surface size".into());
            }
            let (w, h) = (
                (device(s.size.0) as i32).max(1),
                (device(s.size.1) as i32).max(1),
            );
            // Wallpapers are large and rarely drawn, so their memory goes back at once, or after the last frame of a fade.
            let pool = if matches!(s.kind, Kind::Background | Kind::Desk) {
                match &mut self.backdrop {
                    Some(pool) => pool,
                    slot => slot.insert(SlotPool::new(4096, &self.shm)?),
                }
            } else {
                &mut self.pool
            };
            let (buffer, data) = pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)?;
            let mut hits = vec![];
            let mut popup = None;
            Canvas::paint(data, w, h, scale, |c| {
                c.skin.set(view::skin(
                    &self.settings,
                    match s.kind {
                        Kind::Dock => "dock",
                        Kind::Toast => "notifications",
                        Kind::Osd => "osd",
                        Kind::Panel if tab.is_some() => "control_center",
                        Kind::Panel if matches!(self.panel.as_deref(), Some("launcher" | "den" | "dmenu" | "bar" | "keyboard")) => "launcher",
                        _ => "popups",
                    },
                ));
                if framed
                    && let (Some(panel), Some((place, ..))) = (self.panel.as_deref(), &s.place)
                {
                    let edge = frame::edge(&self.settings, &name, panel);
                    if let Some(tab) = &tab {
                        let page = center::Page {
                            settings: &self.settings,
                            status: &self.status,
                            state: &self.center,
                            apps: &self.apps,
                            background: &self.background,
                            displays: &displays,
                            edge,
                        };
                        let (opened, switched) = if self.center.switching() {
                            (1., opacity)
                        } else {
                            (opacity, 1.)
                        };
                        return page
                            .draw(c, tab, place.body, s.pointer, &mut hits, opened, switched);
                    }
                    let dense = match &self.status.den.options {
                        Some(o) if panel == "den" => o.menu_opacity.clamp(0., 1.),
                        _ => 1.,
                    };
                    let card = frame::card(&self.settings, edge) * dense;
                    frame::chrome(c, &self.settings, place.body, edge, (opacity, dense), || {
                        let v = &mut view::View {
                            c,
                            settings: &self.settings,
                            pointer: s.pointer,
                            hits: &mut hits,
                        };
                        match panel {
                            auth::PANEL => self.auth.draw(v, place.body),
                            "session" => self.session.draw(v, place.body),
                            "launcher" | "den" | "dmenu" | "bar" | "keyboard" => launcher::View {
                                panel,
                                apps: &self.apps,
                                state: &self.snapshot,
                                status: &self.status,
                                query: &self.query,
                                selected: self.selected,
                                menu: self.menu.as_ref().map(|(menu, _)| menu),
                                opacity: card,
                                pictures: &self.pictures,
                            }
                            .draw(v, place.body, &mut motion),
                            _ => self.clip.draw(
                                c,
                                place.body,
                                &self.settings,
                                &self.history.store,
                                &self.query,
                                card,
                                s.pointer,
                                v.hits,
                            ),
                        }
                    });
                    return;
                }
                if let Some((place, ..)) = &s.place {
                    let windows = ui::windows(&self.snapshot);
                    let away = 1.
                        - motion.ease("reveal", f64::from(u8::from(!s.hidden)), style::ANIM_NORMAL);
                    let (x, y) = match place.anchor {
                        a if a.contains(Anchor::TOP) && !a.contains(Anchor::BOTTOM) => (0., -away),
                        a if a.contains(Anchor::BOTTOM) && !a.contains(Anchor::TOP) => (0., away),
                        a if a.contains(Anchor::LEFT) => (-away, 0.),
                        _ => (away, 0.),
                    };
                    c.shift(x * f64::from(c.w), y * f64::from(c.h), || {
                        if s.kind == Kind::Dock {
                            dock::Dock {
                                output: &name,
                                settings: &self.settings,
                                windows,
                                apps: &self.apps,
                                pointer: s.pointer,
                                drag: s.drag.as_ref().filter(|d| d.moved).map(|d| d.item),
                            }
                            .draw(c, place, &mut motion, &mut hits);
                        } else {
                            bar::Bar {
                                output: &name,
                                settings: &self.settings,
                                state: &self.snapshot,
                                apps: &self.apps,
                                status: &self.status,
                                tray: &self.tray,
                                weather: self.center.feed.weather.as_ref(),
                                pictures: Some(&self.pictures),
                                pointer: s.pointer,
                            }
                            .draw(c, place, &mut motion, &mut hits);
                        }
                    });
                    return;
                }
                if s.kind == Kind::Panel
                    && let Some(shot) = &self.capture.shot
                {
                    let v = &mut view::View {
                        c,
                        settings: &self.settings,
                        pointer: s.pointer,
                        hits: &mut hits,
                    };
                    if let Some(screen) = shot.screens.iter().position(|s| s.name == name) {
                        shot.draw(v, screen, &self.query, &self.settings.shell.screenshot);
                    }
                    return;
                }
                if s.kind == Kind::Toast {
                    popup = Some(popups::draw_toasts(
                        &self.settings,
                        &self.toasts,
                        &self.apps,
                        c,
                        s,
                        &mut motion,
                        &mut hits,
                    ));
                    return;
                }
                if s.kind == Kind::Osd {
                    popup = Some(popups::draw_osd(
                        &self.settings,
                        &self.status.osd,
                        c,
                        s,
                        opacity,
                    ));
                    return;
                }
                if switcher {
                    let v = &mut view::View {
                        c,
                        settings: &self.settings,
                        pointer: s.pointer,
                        hits: &mut hits,
                    };
                    return self.switcher.draw(
                        v,
                        (f64::from(s.size.0), f64::from(s.size.1)),
                        opacity,
                        &self.apps,
                        &self.thumbs.done,
                    );
                }
                if (picker || welcome) && let Some(panel) = &self.panel {
                    let v = &mut view::View {
                        c,
                        settings: &self.settings,
                        pointer: s.pointer,
                        hits: &mut hits,
                    };
                    let live = bar::Bar {
                        output: &name,
                        settings: &self.settings,
                        state: &self.snapshot,
                        apps: &self.apps,
                        status: &self.status,
                        tray: &self.tray,
                        weather: self.center.feed.weather.as_ref(),
                        pictures: Some(&self.pictures),
                        pointer: None,
                    };
                    let room = (f64::from(s.size.0), f64::from(s.size.1));
                    if welcome {
                        return self.welcome.draw(v, room, opacity, &self.pictures, &live);
                    }
                    return self.picker.draw(
                        v,
                        panel,
                        room,
                        opacity,
                        &self.pictures,
                        &live,
                    );
                }
                if s.kind == Kind::Shelf {
                    let v = &mut view::View {
                        c,
                        settings: &self.settings,
                        pointer: s.pointer,
                        hits: &mut hits,
                    };
                    return self.shelf.draw(
                        v,
                        (f64::from(s.size.0), f64::from(s.size.1)),
                        opacity,
                        &self.snapshot,
                        &self.apps,
                        &self.thumbs.done,
                    );
                }
                if let Kind::Corner(i) = s.kind {
                    return c.corner(i, s.size.0.into());
                }
                if s.kind == Kind::Desk {
                    let v = &view::View {
                        c,
                        settings: &self.settings,
                        pointer: None,
                        hits: &mut hits,
                    };
                    return desk::Look {
                        desk: &self.desk,
                        settings: &self.settings,
                        center: &self.center,
                        pictures: &self.pictures,
                    }
                    .draw(v, [s.size.0, s.size.1].map(f64::from));
                }
                if s.kind == Kind::Background {
                    // Off leaves the screen to another program's wallpaper.
                    if !self.settings.wall.on(&name) {
                        return;
                    }
                    let wall = &self.settings.wall;
                    let color = wall
                        .monitor
                        .get(&name)
                        .and_then(|m| self.settings.spec(&m.fill_color))
                        .or_else(|| self.settings.spec(&wall.fill_color))
                        .unwrap_or(0xff000000);
                    if !wallpaper::shown(&self.own_walls, &self.background, &name).draw(
                        c,
                        (w.into(), h.into()),
                        wall,
                        color,
                        wallpaper::span(&self.outputs, &s.output),
                        self.settings.transition_ms,
                    ) {
                        c.fill([0., 0., c.w.into(), c.h.into()], [0.; 4], 0xff1c243c);
                    }
                }
            });
            let surface = s.layer.wl_surface();
            let popping = popup.as_ref().is_some_and(|p| p.1);
            let mut shown = None;
            if matches!(s.kind, Kind::Bar | Kind::Dock)
                && !motion.moving
                && let Some(data) = buffer.canvas(pool)
            {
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
            let mut waiting = s.waiting;
            if popping
                || (opacity < 1. && s.kind != Kind::Toast)
                || motion.moving
                || (framed && self.session.armed.is_some())
                || (switcher && self.switcher.moving())
                || (picker && self.picker.moving())
                || (s.kind == Kind::Background
                    && wallpaper::shown(&self.own_walls, &self.background, &name).changing())
            {
                surface.frame(
    &self.qh,
    smithay_client_toolkit::compositor::FrameCallbackData(surface.clone()),
);
                waiting = false;
            } else if motion.next.is_some() && !waiting {
                surface.frame(
    &self.qh,
    smithay_client_toolkit::compositor::FrameCallbackData(surface.clone()),
);
                waiting = true;
            }
            if let Some((cards, _)) = &popup {
                self.popup_regions(i, cards);
            }
            let s = &self.surfaces[i];
            let surface = s.layer.wl_surface();
            if matches!(s.kind, Kind::Corner(_)) {
                surface.set_input_region(
                    Region::new(&self.compositor)
                        .ok()
                        .as_ref()
                        .map(Region::wl_region),
                );
            }
            s.extra.present(surface, s.size, scale, &buffer)?;
            self.surfaces[i].waiting = waiting;
            self.surfaces[i].shown = shown;
            self.surfaces[i].dirty = false;
            self.surfaces[i].hits = hits;
            motion.end();
            self.surfaces[i].motion = motion;
        }
        if !fade {
            self.backdrop = None;
            if !self
                .surfaces
                .iter()
                .any(|s| s.kind == Kind::Background && s.dirty)
            {
                self.background.compact();
                for wall in self.own_walls.values_mut() {
                    wall.compact();
                }
            }
        }
        Ok(())
    }
    /// Gives back what large, short-lived surfaces needed. Buffers still on screen keep theirs.
    fn trim_pool(&mut self) {
        if self.pool.len() > 8 << 20
            && let Ok(pool) = SlotPool::new(4096, &self.shm)
        {
            self.pool = pool;
        }
    }
    fn close_preferences(&mut self) {
        if self.preferences.take().is_some() {
            self.trim_pool();
        }
    }
    fn close(&mut self) {
        if self.panel.as_deref() == Some(welcome::PANEL) {
            self.welcome_leave();
        }
        self.capture.clear();
        self.status.browser.clear();
        self.menu = None;
        self.panel = None;
        self.redraw();
        self.surfaces.retain(|s| s.kind != Kind::Panel);
        self.trim_pool();
        self.clip = Default::default();
        self.session = Default::default();
        self.status.den = Default::default();
        self.switcher = Default::default();
        self.picker = Default::default();
        self.thumbs.clear();
        self.pictures.clear();
    }
    fn open(&mut self, panel: &str, query: &str, output: Option<WlOutput>) {
        if panel == "settings" {
            self.open_preferences(query);
            return;
        }
        self.close();
        let Some(out) = output
            .or_else(|| self.target.clone())
            .or_else(|| self.focused())
            .or_else(|| self.outputs.outputs().next())
        else {
            return;
        };
        // Asked for a tab that is off: Home, with the sidebar of a single section.
        self.center_open(panel != "control-center" || !query.is_empty());
        self.panel = Some(panel.into());
        self.query = if matches!(panel, "control-center" | "den") {
            String::new()
        } else {
            query.into()
        };
        self.selected = 0;
        self.probe_panel(panel);
        if panel == "clipboard" {
            self.clip_reset();
        }
        if matches!(panel, "launcher" | "den") {
            self.apps = App::reload(std::mem::take(&mut self.apps));
            self.status.launcher = launcher::Browser::open(&self.settings, &self.apps);
            self.launcher_typed();
        }
        let clicked = self.click;
        if panel == "den" {
            // What comes with it is the widget it belongs to.
            let id = if query.is_empty() { den::first(&self.settings) } else { query.into() };
            self.status.den = den::Menu::open(&self.settings, &id, &self.status.launcher);
            self.click = self.den_button(&id, &out).or(clicked);
        }
        if panel == "windows" {
            self.switcher_open(&out);
        }
        if picker::is(Some(panel)) {
            self.picker_open(&out);
        }
        if panel == welcome::PANEL {
            self.welcome_open(&out);
        }
        self.redraw();
        self.add(out, Kind::Panel);
        self.click = clicked;
    }
    fn sample(&mut self) {
        let mut wanted = bar::wanted(&self.settings);
        // The graphs of the System tab show the card too.
        wanted.gpu |= self.panel.as_deref() == Some("system");
        let show_sysmon = bar::shows(&self.settings, &["sysmon"]);
        let show_drives = bar::shows(&self.settings, &["drives"]);
        if show_drives {
            wanted.disks.extend(self.status.drives.iter().filter_map(|d| d.mount.clone()));
        }
        let before_drives = self.status.disks.clone();
        let show_battery = bar::shows(&self.settings, &["battery"]);
        let before_battery = show_battery.then(|| (self.status.battery, self.status.charge.clone(), self.status.flow.clone()));
        let before_sysmon = show_sysmon.then(|| {
            (
                self.status.cpu,
                self.status.memory,
                self.status.swap,
                self.status.cpu_temp.map(f64::to_bits),
                self.status.cpu_clock.map(|(a, b)| (a.to_bits(), b.to_bits())),
                self.status.gpu,
                self.status.network.map(|(a, b)| (a.to_bits(), b.to_bits())),
                self.status.disks.len(),
            )
        });
        self.status.sample(self.settings.monitor, &wanted);
        if let Some((bat, charge, flow)) = before_battery
            && (self.status.battery != bat || self.status.charge != charge || self.status.flow != flow)
        {
            self.bar_status_dirty = true;
        }
        self.bar_status_dirty |= show_drives && self.status.disks != before_drives;
        if let Some(prev) = before_sysmon {
            let now = (
                self.status.cpu,
                self.status.memory,
                self.status.swap,
                self.status.cpu_temp.map(f64::to_bits),
                self.status.cpu_clock.map(|(a, b)| (a.to_bits(), b.to_bits())),
                self.status.gpu,
                self.status.network.map(|(a, b)| (a.to_bits(), b.to_bits())),
                self.status.disks.len(),
            );
            if now != prev {
                self.bar_status_dirty = true;
            }
        }
    }

    fn refresh_status(&mut self) {
        self.redraw_lock();
        for surface in &mut self.surfaces {
            if surface.kind == Kind::Bar
                || (surface.kind == Kind::Panel
                    && matches!(
                        self.panel.as_deref(),
                        Some(
                            "sound"
                                | "control-center"
                                | "network"
                                | "bluetooth"
                                | "monitor"
                                | "media"
                        )
                    ))
            {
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
                    if !show && old == level {
                        continue;
                    }
                    if show {
                        if let Some(level) = level {
                            self.show_osd(Shown::Level(device, level));
                            // Holding a key down should not pile them up.
                            if matches!(device, Device::Speakers | Device::Microphone)
                                && self
                                    .chimed
                                    .is_none_or(|at| at.elapsed() >= Duration::from_millis(100))
                            {
                                self.chimed = Some(Instant::now());
                                self.play("audio-volume-change");
                            }
                        } else {
                            self.notify(
                                device.label().into(),
                                "Could not read the current level".into(),
                            );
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

    fn request_radio(
        &mut self,
        radio: Radio,
        request: Request,
        client: Option<std::os::unix::net::UnixStream>,
    ) {
        if self.radios.iter().any(|job| job.radio == radio) {
            if let Some(mut client) = client {
                let _ = client.write_all(b"error: radio busy");
            } else if request != Request::Status {
                self.notify(
                    radio.name().into(),
                    "Checking device, try again shortly".into(),
                );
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
            if !self.radios[i].ready() {
                continue;
            }
            let job = self.radios.swap_remove(i);
            let (radio, request) = (job.radio, job.request);
            let result = job.finish();
            self.status.radios[radio as usize] = result.as_ref().ok().copied();
            self.status.switching[radio as usize] = false;
            if request != Request::Status
                && let Err(error) = result
            {
                self.notify(radio.name().into(), error);
            }
            self.refresh_status();
        }
    }

    /// Runs a command from a button or gesture, reporting failures as a notification.
    fn command(&mut self, line: &str, output: Option<WlOutput>) {
        if let Some(command) = line.strip_prefix("exec ") {
            match std::process::Command::new("sh")
                .args(["-lc", command])
                .envs(templates::environment())
                .stdin(std::process::Stdio::null())
                .spawn()
            {
                Ok(child) => crate::push_child(child),
                Err(err) => self.notify("Settings".into(), err.to_string()),
            }
            return;
        }
        if let Some((radio, request)) = radio::parse(line) {
            return self.request_radio(radio, request, None);
        }
        if let Some(panel) = line
            .split_whitespace()
            .next()
            .and_then(devices::Panel::for_command)
        {
            return self.request_device(panel, line, None);
        }
        self.target = output;
        let result = self.message(line);
        self.target = None;
        if result.starts_with("error:") {
            self.notify("Settings".into(), result);
        }
    }

    fn go_offline(&self) {
        feed::OFFLINE.store(
            self.settings.shell.offline_mode,
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    /// Starts what was open when the last session ended.
    fn restore_apps(&mut self) {
        let list = std::env::var(crate::RESTORE).unwrap_or_default();
        for id in list.lines() {
            match App::for_window(&self.apps, id).and_then(|i| self.apps.get(i)) {
                Some(app) if !app.is_shell() => {
                    app.launch(&self.settings.shell);
                }
                _ => tracing::info!(id, "no application to start again"),
            }
        }
    }

    /// Opens a file or folder in its application.
    fn open_file(&mut self, path: &std::path::Path) {
        match std::process::Command::new("xdg-open")
            .arg(path)
            .envs(templates::environment())
            .stdin(std::process::Stdio::null())
            .spawn()
        {
            Ok(child) => crate::push_child(child),
            Err(error) => self.notify("Could not open this".into(), format!("xdg-open: {error}")),
        }
    }

    /// Commands about drives, recordings, monitors with a cable and pairing.
    fn desk_command(&mut self, words: &[&str], line: &str) -> Option<String> {
        if let Some(path) = line.trim_start().strip_prefix("open-file ") {
            self.open_file(std::path::Path::new(path));
            return Some("ok\n".into());
        }
        match words {
            ["pairing-accept"] => self.pairing(Some(String::new())),
            ["display-keep"] => self.settle_modes(true),
            ["display-revert"] => self.settle_modes(false),
            ["pairing-reject"] => self.pairing(None),
            [name @ ("brightness-up" | "brightness-down" | "brightness-set"), rest @ ..]
                if rest.len() <= 1 && !self.status.external.is_empty() =>
            {
                let percent = match rest {
                    [text] => services::percent(text)?,
                    _ if *name == "brightness-set" => return None,
                    _ => 5,
                };
                if !self.external_command(name, percent) {
                    return None;
                }
            }
            _ => return self.drive_command(words).or_else(|| self.record_command(words)),
        }
        Some("ok\n".into())
    }

    fn launch(&mut self, index: usize) -> bool {
        let Some(app) = self.apps.get(index) else {
            return false;
        };
        if app.is_shell() {
            self.open_preferences("");
            return true;
        }
        app.launch(&self.settings.shell)
    }

    fn message(&mut self, line: &str) -> String {
        let words = line.split_whitespace().collect::<Vec<_>>();
        match words.as_slice(){
            ["log-level-set",level] => return crate::log_level(Some(level)).unwrap_or_else(|e|format!("error: {e}")),
            ["log-level-status"] => return crate::log_level(None).unwrap_or_else(|e|format!("error: {e}")),
            ["launch-app", id] => {
                let Some(index) = App::find(&self.apps, id) else { return "error: application not found".into() };
                self.launch(index);
            }
            ["launch-default", kind] => {
                let Some(app) = defaults::Kind::find(kind).and_then(defaults::Kind::current) else { return "error: no application is chosen for this".into() };
                if !app.launch(&self.settings.shell) { return "error: the application could not be started".into(); }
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
            ["annotate"] => if let Err(err) = self.annotate() { return format!("error: {err}"); },
            ["screenshot-annotate" | "screenshot-region" | "screenshot-window" | "screenshot-fullscreen"] | ["screenshot-fullscreen","monitor"] => {
                let mode = match words[0] {
                    "screenshot-region" => capture::Mode::Region, "screenshot-window" => capture::Mode::Window,
                    "screenshot-annotate" => capture::Mode::Annotate, _ => capture::Mode::Screen,
                };
                if let Err(err) = self.screenshot(mode, None) { return format!("error: {err}"); }
            }
            ["brightness-list-backlight-devices"] => return devices::backlights(),
            ["status"]=>return json!({"running":true,"settings":self.preferences.is_some(),"panel":self.panel,"dock":self.settings.dock,"bar":self.settings.bar}).to_string(),
            ["session", name] => if let Err(err)=self.session_command(name) { return format!("error: {err}"); },
            ["settings-open-widget", rest @ ..] if rest.len() <= 2 => {
                if rest.len() == 2 && self.settings.bar_id != format!("bar.{}",rest[0]) { return "error: unknown bar".into(); }
                self.open_preferences("bar");
                if let Some(id) = rest.last() && let Some(w) = &mut self.preferences { w.widget(id); }
            }
            ["settings-close"] | ["panel-close","settings"] => self.close_preferences(),
            ["panel-close",..]|["window-switcher","close"|"hide"]=>self.close(),
            ["panel-toggle","settings",..] | ["settings-toggle",..] if self.preferences.is_some() => self.close_preferences(),
            ["settings-open"|"settings-toggle",rest @ ..] => self.open_preferences(&rest.join(" ")),
            ["panel-open"|"panel-toggle",panel @ ("themes"|"wallpapers"|"wallpaper"),rest @ ..] => {
                let tab = if *panel == "themes" && !matches!(rest, ["wallpapers" | "wallpaper", ..]) { "themes" } else { "wallpapers" };
                if words[0] == "panel-toggle" && self.preferences.as_ref().is_some_and(|w| w.shows(tab)) { self.close_preferences(); }
                else { self.open_preferences(tab); }
            }
            ["panel-open"|"panel-toggle","clipboard",..] if !self.settings.shell.clipboard_enabled => return "error: clipboard history is off".into(),
            ["clipboard-clear"] => { self.history.store.clear_unpinned(); self.clip_changed(); }
            ["clipboard-copy",_,..] => {
                let text = line.trim_start().strip_prefix("clipboard-copy").unwrap_or_default().trim_start();
                if !clipboard::text(self,text) { return "error: clipboard access is not available".into(); }
            }
            ["clipboard-text"] if !self.settings.shell.clipboard_read_command => return "error: reading the clipboard from commands is off (Settings, Panels)".into(),
            ["clipboard-text"] => return self.history.text().unwrap_or_default(),
            ["panel-open"|"panel-toggle",p @ ("launcher"|"clipboard"|"control-center"|"sound"|"calendar"|"notifications"|"bar"|"media"|"power"|"keyboard"|"windows"|"settings"|"session"),rest @ ..]=>{
                let target = match (*p, rest) {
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
            [verb @ ("panel-open"|"panel-toggle"),"den",rest @ ..] if rest.len() <= 1 => {
                let id = rest.first().map_or_else(|| den::first(&self.settings), |id| (*id).into());
                if bar::kind(&self.settings, &id) != "den" { return "error: that widget is not a Den".into(); }
                if *verb == "panel-toggle" && self.panel.as_deref() == Some("den") && self.status.den.id == id { self.close(); }
                else { self.open("den", &id, None); }
            }
            ["window-switcher"] | ["window-switcher","hold"] => self.switch_windows(words.len() == 2),
            ["look-switcher"] => self.switch_saved("looks"),
            ["bar-switcher"] => self.switch_saved("bars"),
            ["profile-list"] => {
                let names = profiles::all();
                return if names.is_empty() { "(no profiles)\n".into() } else { names.join("\n") + "\n" };
            }
            [verb @ ("profile-save"|"profile-show"|"profile-use"), ..] => return self.profile_message(verb, line.trim().strip_prefix(verb).unwrap_or_default().trim()).unwrap_or_else(|err| format!("error: {err}")),
            ["welcome"] => self.open(welcome::PANEL, "", None),
            ["config-reload"|"dock-reload"]=>{
                self.revision = settings::revision().ok();
                for listener in [&self.sound, &self.players].into_iter().flatten() { listener.refresh(); }
                let old_daemon = self.settings.daemon;
                let shown = (self.settings.wallpaper.clone(), self.settings.walls.clone());
                let coloured = self.coloured.as_ref().map(|_| (self.settings.palette.take(), self.settings.palette_name.clone()));
                self.settings=match Settings::load(None){Ok(s)=>s,Err(e)=>{
                    if let Some((palette, _)) = coloured { self.settings.palette = palette; }
                    return format!("error: {e}");
                }};
                // Until the new ones are ready, colours from the wallpaper stay.
                if let Some(old) = coloured.filter(|_| self.settings.theme.colors().is_from_picture()) { (self.settings.palette, self.settings.palette_name) = old; }
                self.go_offline();
                if self.browsing() {
                    self.status.launcher.configure(&self.settings,&self.apps);
                    self.selected=0;
                }
                if self.panel.as_deref()==Some("den") {
                    self.status.den.configure(&self.settings);
                    self.selected=0;
                }
                if old_daemon != self.settings.daemon {
                    self.notifications = notifications::Service::start(self.settings.daemon);
                }
                match self.rotated.take() {
                    // The pictures moved on by themselves, and nobody chose another since.
                    Some(saved) if saved == (self.settings.wallpaper.clone(), self.settings.walls.clone()) => {
                        (self.settings.wallpaper, self.settings.walls) = shown;
                        self.rotated = Some(saved);
                    }
                    _ => (),
                }
                if picker::is(self.panel.as_deref()) { self.picker_load(); }
                if self.panel.as_deref() == Some(welcome::PANEL) { self.welcome_load(); }
                self.hide_osd();
                self.sample();
                self.close_popups(0);
                self.surfaces.retain(|s| !matches!(s.kind, Kind::Bar | Kind::Dock | Kind::Desk));
                self.corner = None;
                for s in self.surfaces.iter_mut().filter(|s| s.kind == Kind::Background) { s.dirty = true; }
                for o in self.outputs.outputs().collect::<Vec<_>>(){self.desktop(o)}
                self.update_light();
                self.poll_apps();
                self.redraw();
            }
            [cmd @ ("dock-toggle"|"dock-show"|"dock-hide"|"bar-toggle"|"bar-show"|"bar-hide")]=>{
                let (kind,show)=if cmd.starts_with("dock"){(Kind::Dock,&mut self.settings.dock)}else{(Kind::Bar,&mut self.settings.bar)};
                *show=if cmd.ends_with("toggle"){!*show}else{cmd.ends_with("show")};
                if *show{
                    for o in self.outputs.outputs().collect::<Vec<_>>(){
                        if kind==Kind::Dock && self.settings.dock_in_bar(&output_name(&self.outputs,&o)){continue}
                        if !self.surfaces.iter().any(|s|s.output==o && s.kind==kind){self.add(o.clone(),kind);self.corners(&o)}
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
                self.show_osd(Shown::Level(device, level));
            }
            ["notification-show",_,..]=>{
                let raw = line.trim_start().strip_prefix("notification-show").unwrap_or_default().trim_start();
                if let Ok(v)=serde_json::from_str::<Value>(raw){
                    let Some(title)=v["summary"].as_str() else{return "error: missing summary".into()};
                    self.notify(title.into(),v["body"].as_str().unwrap_or("").into())
                }else{self.notify(raw.into(),String::new())}
            }
            ["notification-dnd-status"]=>return if self.status.dnd{"on"}else{"off"}.into(),
            ["notification-dnd-set","on"|"off"|"true"|"false"|"1"|"0"]=>self.status.dnd=matches!(words[1],"on"|"true"|"1"),
            ["notification-dnd-toggle"] => self.status.dnd = !self.status.dnd,
            ["theme-toggle"|"theme-mode-toggle"] => { self.settings.auto_mode = false; self.settings.light = !self.settings.light; }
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
            ["color-scheme-get"] => { let colors = self.settings.theme.colors(); return format!("{} {}\n", colors.source, colors.name); }
            ["theme-list"] => return self.settings.themes.list(),
            ["color-scheme-set", "builtin" | "custom" | "wallpaper", _, ..] | ["wallpaper-set" | "theme-apply", _, ..]
            | ["wallpaper-default" | "theme-next" | "theme-previous" | "theme-wallpaper-next" | "theme-wallpaper-previous"
                | "theme-wallpaper-random"] => {
                if let Err(e) = self.apply_look(line) { return format!("error: {e}"); }
            }
            ["wallpaper-next" | "wallpaper-previous" | "wallpaper-random"] => if let Err(e) = self.turn_walls(words[0].trim_start_matches("wallpaper-")) { return format!("error: {e}"); },
            ["theme-mode-get"]=>return if self.settings.auto_mode {"auto"}else if self.settings.light{"light"}else{"dark"}.into(),
            ["theme-mode-set",mode @ ("dark"|"light"|"auto")]=>{
                self.settings.auto_mode = *mode == "auto";
                self.settings.light = *mode == "light" || self.settings.auto_mode && light::daylight(&self.settings);
            }
            ["workspace-switch",dir @ ("prev"|"next")]=>{
                let Some(out)=self.snapshot["outputs"].as_array().and_then(|a|a.iter().find(|o|o["focused"]==true)) else{return "error: no focused monitor".into()};
                let active=out["active"].as_u64().unwrap_or(0);
                let last=out["occupied"].as_array().map_or(0,|a|a.len().saturating_sub(1) as u64);
                let index=if *dir=="next"{(active+1).min(last)}else{active.saturating_sub(1)};
                self.control.action(json!({"cmd":"focus-workspace","index":index}));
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
            ["wallpaper-get", output @ ..] if output.len() < 2 => return output.first().map(|name| (*name).to_owned())
                .or_else(|| self.focused().map(|o| output_name(&self.outputs, &o)))
                .and_then(|name| self.settings.walls.get(&name).cloned()).or_else(|| self.settings.wallpaper.clone())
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
            ["rougarou-layout",what]=>return self.layout_command(what),
            _ => match self.desk_command(&words, line) { Some(reply) => return reply, None => return services::start(&words, &mut self.jobs, self.settings.least_brightness()) },
        }
        if let Some(w) = &mut self.preferences {
            w.changed(words.first().copied().unwrap_or(""));
        }
        if self.status.dnd {
            self.silence()
        }
        self.redraw();
        "ok\n".into()
    }
}

#[test]
fn a_bar_peeks_only_where_the_workspace_changed() {
    let state = |a: i32, b: i32| json!({"outputs": [{"name": "DP-1", "active": a}, {"name": "DP-2", "active": b}]});
    assert_eq!(changed_workspaces(&state(1, 2), &state(1, 3)), ["DP-2"]);
    assert!(
        changed_workspaces(&Value::Null, &state(1, 2)).is_empty(),
        "a monitor that just appeared did not change"
    );
}

#[test]
fn corners_do_what_they_are_set_to() {
    let read = |on: bool| {
        Settings::read(&format!("[hot_corners]\nenabled={on}\n[hot_corners.top_left]\naction='launcher'\n[hot_corners.bottom_right]\naction='command'\ncommand='foot -e top'\n[hot_corners.bottom_left]\naction='command'\n")).hot_corners
    };
    assert_eq!(
        [0, 1, 2, 3].map(|i| read(true).act(i)),
        [
            Some("panel-toggle launcher".into()),
            None,
            Some("exec foot -e top".into()),
            None
        ]
    );
    assert_eq!(read(false).act(0), None);
}
