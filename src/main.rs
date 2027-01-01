#[cfg(feature = "nested")]
mod backend;
mod clipboard;
mod color;
mod cursor;
mod decoration;
mod drm;
mod gamma;
mod handlers;
mod input;
mod ipc;
mod layout;
mod render;
mod screencopy;
mod session;
mod state;
mod touch;
mod workspace;
mod xwayland;

pub(crate) use rougarou_config::process::{
    LOCKED, RESTORE, children, reap_children, restrict_process_memory,
};
pub(crate) use rougarou_config::{config, dirs};
pub(crate) use rougarou_shell as shell;

use std::{
    cell::{Cell, RefCell},
    ffi::{OsStr, OsString},
    io,
    rc::Rc,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use smithay::reexports::{
    calloop::{
        self, EventLoop, Interest, LoopHandle, LoopSignal, PostAction, generic::Generic,
        timer::TimeoutAction, timer::Timer,
    },
    rustix::process::{Pid, Signal, kill_process},
    wayland_server::Display,
};
use state::Rougarou;

#[derive(Debug, PartialEq, Eq)]
enum Mode {
    Direct,
    Nested(Vec<OsString>),
    CapturePreview,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    init_logging();
    let mut args = std::env::args_os();
    args.next();
    let mut args = args.peekable();
    let first = args.peek().and_then(|s| s.to_str());
    if matches!(
        first,
        Some(
            "shell"
                | "msg"
                | "completions"
                | "config"
                | "theme"
                | "dmenu"
                | "check-password"
                | "app-icon"
                | "--version"
                | "-v"
        )
    ) {
        return shell::cli(
            args.collect(),
            shell::Host {
                bin_name: env!("CARGO_BIN_NAME"),
                print_usage,
                log_level,
            },
        );
    }
    let desktop = first != Some("compositor");
    if !desktop {
        args.next();
    }
    // Inside another desktop it opens in a window. The login entry says `--session`.
    if args.peek().is_none()
        && ["WAYLAND_DISPLAY", "DISPLAY"]
            .iter()
            .any(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()))
    {
        return start(Mode::Nested(Vec::new()), desktop);
    }

    let Some(mode) = parse_args(args)? else {
        print_usage();
        return Ok(());
    };
    start(mode, desktop)
}

/// Starts this program again under its full name and version. Fetch tools take the compositor's name from there, and
/// leave the desktop out when both have the same one.
fn take_name() {
    use std::os::unix::process::CommandExt;
    const NAME: &str = concat!("Rougarou ", env!("CARGO_PKG_VERSION"));
    let mut args = std::env::args_os();
    if args.next().is_some_and(|name| name == NAME) {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        // Only comes back when it failed, and then the short name has to do.
        let error = std::process::Command::new(exe).arg0(NAME).args(args).exec();
        tracing::warn!(%error, "the full name could not be set");
    }
}

fn start(mode: Mode, desktop: bool) -> Result<(), Box<dyn std::error::Error>> {
    take_name();
    // Before the config adds its theme, so that a restart does not take the old one for the user's.
    let environment: Vec<_> = std::env::vars_os().collect();
    let clock = Instant::now();
    restrict_process_memory();
    // Key bindings run `rougarou msg`, also from a build that is not installed.
    let paths = std::env::var_os("PATH").unwrap_or_default();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && !std::env::split_paths(&paths).any(|p| p.join("rougarou").is_file())
    {
        let path = std::env::join_paths(
            std::iter::once(dir.to_owned()).chain(std::env::split_paths(&paths)),
        )?;
        // SAFETY: session setup runs before any threads or clients start.
        unsafe { std::env::set_var("PATH", path) };
    }
    let cursor_defaults = cursor::CursorSettings::environment();
    let (config, config_watcher, config_error) = config::load()?;
    phase(&clock, "config loaded");
    // Only the environment half runs here: it costs nothing and has to precede
    // every spawned client. The `gsettings` half is one cold process per key, so
    // it waits until the desktop is on screen.
    apply_theme_environment(&config.theme);
    let mut event_loop: EventLoop<Rougarou> = EventLoop::try_new()?;
    let display = Display::new()?;
    let mut state = Rougarou::new(&mut event_loop, display, config, cursor_defaults);
    phase(&clock, "compositor state ready");
    state.initialize_scratchpads();
    state
        .ipc
        .publish_config(config_watcher.document(), config_error);
    // SAFETY: a nested session must never send shell commands to its parent.
    unsafe {
        std::env::remove_var("ROUGAROU_SOCKET");
        std::env::remove_var("PAW2_SOCKET");
    }
    ipc::init(&event_loop.handle(), &mut state);
    install_signal_handlers(event_loop.get_signal());

    let config_watcher = Rc::new(RefCell::new(config_watcher));
    let inotify_ok = watch_config(&event_loop.handle(), &config_watcher);
    // Only poll when inotify could not be installed or a config file/dir is a
    // symlink whose target may live elsewhere.
    if !inotify_ok || config_watcher.borrow().needs_fallback_poll() {
        let fallback_watcher = config_watcher.clone();
        event_loop.handle().insert_source(
            Timer::from_duration(CONFIG_FALLBACK_POLL),
            move |_, _, state| {
                reload_config(state, &mut fallback_watcher.borrow_mut());
                TimeoutAction::ToDuration(CONFIG_FALLBACK_POLL)
            },
        )?;
    }

    let started = match &mode {
        Mode::Direct => drm::init(&mut event_loop, &mut state),
        #[cfg(feature = "nested")]
        Mode::Nested(_) | Mode::CapturePreview => {
            backend::init(&mut event_loop, &mut state, mode == Mode::CapturePreview)
        }
        #[cfg(not(feature = "nested"))]
        Mode::Nested(_) | Mode::CapturePreview => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "nested mode requires building with the `nested` feature",
        )
        .into()),
    };
    if let Err(error) = started {
        // Not a full `shutdown`: nothing below has touched the session
        // environment yet, so unsetting it here would clear the display
        // manager's. But `drm::init` installs the backend before its last few
        // fallible steps, and only `DirectBackend::shutdown` resets the device -
        // dropping it does not. Hand the GPU back while libseat is still up.
        if let Some(backend) = state.direct.take() {
            backend.shutdown();
        }
        return Err(error);
    }
    if mode == Mode::Direct {
        state.apply_startup_monitor();
    }
    phase(&clock, "backend ready");

    // Record session environment for spawned children and D-Bus/systemd
    // activation without mutating process `environ` after backend/EGL threads
    // have already started.
    set_session_env("WAYLAND_DISPLAY", OsString::from(&state.socket_name));
    if mode == Mode::Direct {
        set_session_env("XDG_SESSION_TYPE", OsString::from("wayland"));
        set_session_env("XDG_CURRENT_DESKTOP", OsString::from("Rougarou"));
        set_session_env("XDG_SESSION_DESKTOP", OsString::from("Rougarou"));
    }
    // Never let nested clients escape to the parent X server.
    remove_session_env("DISPLAY");

    // The direct backend has already put the first frame on screen, so the rest
    // of the session handshake - four `gsettings`, a keyring daemon, D-Bus and
    // systemd - runs behind the desktop rather than in front of it.
    if mode == Mode::Direct {
        apply_gsettings_updates(
            theme_gsettings(&state.config.theme)
                .into_iter()
                .map(|(key, value)| (key, Some(value))),
        );
        initialize_keyring();
    }
    match xwayland::start(event_loop.handle(), &mut state) {
        Ok(display) => set_session_env("DISPLAY", OsString::from(format!(":{display}"))),
        Err(error) => tracing::warn!(?error, "XWayland unavailable; continuing Wayland-only"),
    }
    if mode == Mode::Direct {
        import_activation_environment();
        update_graphical_session("start");
    }

    let cursor_settings = state.cursor_settings(&state.config.theme);
    let mut shell_supervisor = if desktop {
        match ShellSupervisor::start(&mut state, &cursor_settings, mode == Mode::Direct) {
            Ok(supervisor) => Some(supervisor),
            Err(error) => {
                tracing::error!(%error, "could not start desktop shell");
                None
            }
        }
    } else {
        None
    };
    for command in &state.config.autostart {
        if shell_startup(command) {
            continue;
        }
        if let Err(error) = spawn(command, &cursor_settings) {
            tracing::error!(
                ?error,
                program = command[0],
                "failed to launch autostart command"
            );
        }
    }

    state.start_scratchpads();

    if let Mode::Nested(command) = &mode
        && !command.is_empty()
    {
        spawn(command, &cursor_settings)?;
    }

    phase(&clock, "startup complete");
    let result = event_loop.run(None, &mut state, |state| {
        if CHILD_EXITED.swap(false, Ordering::AcqRel) {
            reap_children();
            if let Some(supervisor) = &mut shell_supervisor
                && !supervisor.check(state)
            {
                shell_supervisor = None;
            }
        }
        state.end_activity_iteration();
        ipc::flush(state);
        drm::flush_redraw(state);
        let _ = state.display_handle.flush_clients();
    });
    let restart = state.restart_requested;
    shutdown(state, event_loop, &mode);
    result?;
    if restart {
        reexec(environment)?;
    }
    Ok(())
}

/// Replace this process with a fresh Rougarou instance after [`shutdown`] has
/// handed DRM, libseat, and the session environment back cleanly.
fn reexec(environment: Vec<(OsString, OsString)>) -> io::Result<()> {
    use std::os::unix::process::CommandExt;
    let exe = strip_deleted_suffix(std::env::current_exe()?);
    wait_for_children(Duration::from_secs(2));
    tracing::info!(?exe, "restarting Rougarou");
    Err(restart_command(&exe, environment)
        .args(std::env::args_os().skip(1))
        .exec())
}

fn restart_command(
    exe: &std::path::Path,
    environment: Vec<(OsString, OsString)>,
) -> std::process::Command {
    let mut command = std::process::Command::new(exe);
    command.env_clear().envs(environment);
    command
}

/// Reaps what [`shutdown`] ended. The process lives on under the same pid, so init does not.
// shortcut: a child that takes longer stays a zombie once it ends, until logout; adopt the rest after the exec if that bites.
fn wait_for_children(patience: Duration) {
    let started = Instant::now();
    while started.elapsed() < patience {
        // SAFETY: takes no status, and nothing holds a `Child` to wait for any more.
        match unsafe { libc::waitpid(-1, std::ptr::null_mut(), libc::WNOHANG) } {
            0 => std::thread::sleep(Duration::from_millis(10)),
            -1 if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted => return,
            _ => (),
        }
    }
}

/// Linux appends `" (deleted)"` to `/proc/self/exe` when the binary was
/// replaced on disk; stripping it re-execs the updated binary at that path.
fn strip_deleted_suffix(path: std::path::PathBuf) -> std::path::PathBuf {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let bytes = path.as_os_str().as_bytes();
    match bytes.strip_suffix(b" (deleted)") {
        Some(stripped) if !stripped.is_empty() => {
            std::path::PathBuf::from(OsString::from_vec(stripped.to_vec()))
        }
        _ => path,
    }
}

/// Hand the machine back the way Rougarou found it.
///
/// The order is load-bearing. DRM state can only be restored while the libseat
/// session is still active, and the session is owned by an event source, so it
/// is closed by dropping the event loop - which in turn only happens now that
/// no source callback holds a strong `LoopHandle` back to it.
fn shutdown(mut state: Rougarou, event_loop: EventLoop<'static, Rougarou>, mode: &Mode) {
    state::start_shutdown();
    if *mode == Mode::Direct {
        update_graphical_session("stop");
    }
    if let Some(backend) = state.direct.take() {
        backend.shutdown();
    }
    // Closes the Wayland socket, which is how well-behaved clients learn to exit.
    drop(state);
    // Kills XWayland, closes the libinput devices, and closes the libseat session.
    drop(event_loop);
    terminate_children();
    if *mode == Mode::Direct {
        unset_activation_environment();
    }
}

/// Child-process environment overrides set after backend/worker threads start,
/// avoiding unsound `std::env::set_var`/`remove_var` mutations in a
/// multi-threaded process.
static SESSION_ENV: Mutex<Vec<(&'static str, Option<OsString>)>> = Mutex::new(Vec::new());

fn set_session_env(name: &'static str, value: OsString) {
    let mut env = SESSION_ENV.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(entry) = env.iter_mut().find(|(k, _)| *k == name) {
        entry.1 = Some(value);
    } else {
        env.push((name, Some(value)));
    }
}

fn remove_session_env(name: &'static str) {
    let mut env = SESSION_ENV.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(entry) = env.iter_mut().find(|(k, _)| *k == name) {
        entry.1 = None;
    } else {
        env.push((name, None));
    }
}

fn has_session_or_env(name: &str) -> bool {
    let env = SESSION_ENV.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, value)) = env.iter().find(|(k, _)| *k == name) {
        return value.is_some();
    }
    std::env::var_os(name).is_some()
}

fn apply_session_env(command: &mut std::process::Command) {
    let env = SESSION_ENV.lock().unwrap_or_else(|e| e.into_inner());
    for (name, value) in env.iter() {
        match value {
            Some(v) => {
                command.env(name, v);
            }
            None => {
                command.env_remove(name);
            }
        }
    }
}

/// The variables Rougarou exports to the systemd user manager and the D-Bus
/// activation environment.
///
/// That environment outlives the session, so exactly this list has to be unset
/// again on the way out; otherwise the next compositor starts with a
/// `WAYLAND_DISPLAY` pointing at a dead socket and Rougarou's theme overrides.
fn activation_environment() -> Vec<&'static str> {
    let mut variables = vec![
        "WAYLAND_DISPLAY",
        "XDG_CURRENT_DESKTOP",
        "XDG_SESSION_DESKTOP",
    ];
    for name in [
        "ROUGAROU_SOCKET",
        "PAW2_SOCKET",
        "DISPLAY",
        "GNOME_KEYRING_CONTROL",
        "XCURSOR_THEME",
        "XCURSOR_SIZE",
        "GTK_THEME",
        "QT_STYLE_OVERRIDE",
        "QT_QPA_PLATFORMTHEME",
    ] {
        if has_session_or_env(name) {
            variables.push(name);
        }
    }
    variables
}

/// How often the config is re-read even without an inotify event.
const CONFIG_FALLBACK_POLL: Duration = Duration::from_secs(5);
/// How long after the last inotify event the config is re-read, so a tool
/// writing two files in a row is read once, after both.
const CONFIG_SETTLE: Duration = Duration::from_millis(100);

/// Re-read the config shortly after any file in its directories changes.
///
/// Logs and carries on without it: the fallback poll still catches every edit,
/// only later.
fn watch_config(
    handle: &LoopHandle<'static, Rougarou>,
    config_watcher: &Rc<RefCell<config::ConfigWatcher>>,
) -> bool {
    use smithay::reexports::rustix::fs::inotify;
    let fd = match inotify::init(inotify::CreateFlags::CLOEXEC | inotify::CreateFlags::NONBLOCK) {
        Ok(fd) => fd,
        Err(error) => {
            tracing::warn!(?error, "could not watch the config; polling it instead");
            return false;
        }
    };
    config_watcher.borrow().watch(&fd);
    let config_watcher = config_watcher.clone();
    let settle_pending = Rc::new(Cell::new(false));
    let registered = handle.insert_source(
        Generic::new(fd, Interest::READ, calloop::Mode::Level),
        move |_, fd, state| {
            // Drain the queue; which file changed does not matter, every layer
            // is re-read as a set.
            let mut buffer = [0u8; 4096];
            while let Ok(read) = smithay::reexports::rustix::io::read(&*fd, &mut buffer)
                && read > 0
            {}
            config_watcher.borrow().watch(&*fd);
            if !settle_pending.replace(true) {
                let config_watcher = config_watcher.clone();
                let pending = settle_pending.clone();
                let scheduled = state.loop_handle.insert_source(
                    Timer::from_duration(CONFIG_SETTLE),
                    move |_, _, state| {
                        pending.set(false);
                        reload_config(state, &mut config_watcher.borrow_mut());
                        TimeoutAction::Drop
                    },
                );
                if let Err(error) = scheduled {
                    settle_pending.set(false);
                    tracing::warn!(?error, "could not schedule a config reload");
                }
            }
            Ok(PostAction::Continue)
        },
    );
    if let Err(error) = registered {
        tracing::warn!(?error, "could not watch the config; polling it instead");
        return false;
    }
    true
}

fn reload_config(state: &mut Rougarou, config_watcher: &mut config::ConfigWatcher) {
    match config_watcher.reload() {
        Ok(Some(config)) => {
            let mut errors = drm::apply_monitor_changes(state, &config.monitors);
            let desktop_theme_changes =
                changed_theme_gsettings(DESKTOP_KEYS, &state.config.theme, &config.theme);
            let cursor_changes =
                changed_theme_gsettings(CURSOR_KEYS, &state.config.theme, &config.theme);
            let cursor_changed = !cursor_changes.is_empty();
            if cursor_changed {
                match drm::reload_cursor(state, &config.theme) {
                    Ok(()) => {
                        if !cursor_changes.is_empty() {
                            apply_gsettings_updates_in_background(cursor_changes);
                        }
                        let settings = state.cursor_settings(&config.theme);
                        if state.direct.is_some() {
                            update_cursor_activation_environment(&settings);
                        }
                    }
                    Err(error) => errors.push(error),
                }
            }
            if !desktop_theme_changes.is_empty() {
                apply_gsettings_updates_in_background(desktop_theme_changes);
            }
            let scratchpads = state.config.scratchpads.clone();
            let restart_required = state.config.apply_runtime(config);
            state.set_middle_click_paste(state.config.input.middle_click_paste);
            state.reconcile_scratchpads(&scratchpads);
            state.reconcile_tab_grouping();
            state.relayout(true);
            drm::redraw(state);
            state.ipc.publish_config(
                config_watcher.document(),
                (!errors.is_empty()).then(|| errors.join("; ")),
            );
            tracing::info!("reloaded configuration");
            if restart_required {
                tracing::warn!(
                    "backend, monitor order, VRR, startup focus, autostart, clipboard clients, Qt style, and font changes require restarting Rougarou"
                );
            }
        }
        Ok(None) => {}
        Err(error) => {
            tracing::warn!(%error, "could not reload configuration");
            // The document is still the config Rougarou is running; a shell
            // needs both that and the reason its edit did not take.
            state
                .ipc
                .publish_config(config_watcher.document(), Some(error.to_string()));
        }
    }
}

/// Run a session-integration helper to completion, logging rather than
/// failing. None of these is worth the session: a desktop without a portal
/// environment is degraded, a desktop that refused to start is not.
fn run(command: &mut std::process::Command, step: &str) {
    match command.status() {
        Ok(status) if status.success() => {}
        Ok(status) => tracing::warn!(%status, step, "session step failed"),
        Err(error) => tracing::warn!(?error, step, "could not run session step"),
    }
}

fn import_activation_environment() {
    let mut command = std::process::Command::new("dbus-update-activation-environment");
    apply_session_env(&mut command);
    command.arg("--systemd").args(activation_environment());
    run(&mut command, "import the portal activation environment");
}

/// Runs on a config reload, so it is not waited for; the fallback poll reaps it.
fn update_cursor_activation_environment(settings: &cursor::CursorSettings) {
    let spawned = std::process::Command::new("dbus-update-activation-environment")
        .arg("--systemd")
        .args(
            settings
                .environment_values()
                .map(|(name, value)| format!("{name}={value}")),
        )
        .spawn();
    match spawned {
        Ok(child) => children().push(child),
        Err(error) => tracing::warn!(?error, "could not update the cursor launch environment"),
    }
}

/// Finish initializing the login daemon that `pam_gnome_keyring` unlocked.
fn initialize_keyring() {
    let output = std::process::Command::new("gnome-keyring-daemon")
        .args(["--start", "--components=secrets"])
        .output();
    let output = match output {
        Ok(output) if output.status.success() => output,
        Ok(output) => {
            tracing::warn!(status = %output.status, "could not initialize GNOME Keyring");
            return;
        }
        Err(error) => {
            tracing::warn!(?error, "could not run gnome-keyring-daemon");
            return;
        }
    };

    let Ok(stdout) = std::str::from_utf8(&output.stdout) else {
        tracing::warn!("GNOME Keyring returned an invalid control path");
        return;
    };
    if let Some(control) = keyring_control(stdout) {
        set_session_env("GNOME_KEYRING_CONTROL", OsString::from(control));
    }
}

fn keyring_control(output: &str) -> Option<&str> {
    output.lines().find_map(|line| {
        line.strip_prefix("GNOME_KEYRING_CONTROL=")
            .filter(|value| !value.is_empty())
    })
}

fn update_graphical_session(action: &str) {
    let mut command = std::process::Command::new("systemctl");
    command.arg("--user");
    // Nothing in Rougarou waits on the target's units, so starting it is fire and
    // forget. Stopping stays blocking: `shutdown` needs those services gone
    // while the compositor is still alive to serve them.
    if action == "start" {
        command.arg("--no-block");
    }
    run(
        command.args([action, "rougarou-session.target"]),
        "update the graphical session target",
    );
}

/// `dbus-update-activation-environment` has no unset verb, but the systemd user
/// manager is what a systemd-launched session inherits, so clearing it there is
/// what keeps the next session clean.
fn unset_activation_environment() {
    let mut variables = vec!["--user", "unset-environment"];
    variables.extend(activation_environment());
    for name in ["XCURSOR_THEME", "XCURSOR_SIZE"] {
        if !variables.contains(&name) {
            variables.push(name);
        }
    }
    run(
        std::process::Command::new("systemctl").args(variables),
        "clear the session environment",
    );
}

fn apply_theme_environment(theme: &config::ThemeConfig) {
    // SAFETY: startup is single-threaded and no clients have been spawned yet.
    unsafe {
        for (name, value) in theme_environment(theme) {
            std::env::set_var(name, value);
        }
    }
}

/// Every `gsettings` here is a cold process that loads glib and D-Bus-activates
/// `dconf`, and that latency is the same whether one runs or four do. Spawning
/// the whole set before waiting on any of it pays for it once.
///
/// Waits, for startup: clients launched next must read the new values.
fn apply_gsettings_updates(settings: impl IntoIterator<Item = (&'static str, Option<String>)>) {
    for (key, mut child) in spawn_gsettings(settings) {
        match child.wait() {
            Ok(status) if status.success() => {}
            Ok(status) => tracing::warn!(%status, key, "could not apply desktop theme setting"),
            Err(error) => tracing::warn!(?error, key, "could not wait for gsettings"),
        }
    }
}

/// [`apply_gsettings_updates`] without the wait, for a config reload: a second
/// of `gsettings` start-up there would be a second of frozen desktop. The
/// fallback poll reaps them.
fn apply_gsettings_updates_in_background(
    settings: impl IntoIterator<Item = (&'static str, Option<String>)>,
) {
    children().extend(
        spawn_gsettings(settings)
            .into_iter()
            .map(|(_, child)| child),
    );
}

fn spawn_gsettings(
    settings: impl IntoIterator<Item = (&'static str, Option<String>)>,
) -> Vec<(&'static str, std::process::Child)> {
    let mut running = Vec::new();
    for (key, value) in settings {
        let mut command = std::process::Command::new("gsettings");
        command.arg(if value.is_some() { "set" } else { "reset" });
        command.args(["org.gnome.desktop.interface", key]);
        if let Some(value) = value {
            command.arg(value);
        }
        match command.spawn() {
            Ok(child) => running.push((key, child)),
            Err(error) => {
                tracing::warn!(
                    ?error,
                    "could not run gsettings; desktop theme was not synchronized"
                );
                break;
            }
        }
    }
    running
}

fn theme_environment(theme: &config::ThemeConfig) -> Vec<(&'static str, String)> {
    let mut variables = Vec::new();
    if let Some(value) = &theme.cursor_theme {
        variables.push(("XCURSOR_THEME", value.clone()));
    }
    if let Some(value) = theme.cursor_size {
        variables.push(("XCURSOR_SIZE", value.to_string()));
    }
    if let Some(value) = &theme.qt_style {
        variables.push(("QT_STYLE_OVERRIDE", value.clone()));
    }
    if let Some(value) = &theme.qt_platform_theme {
        variables.push(("QT_QPA_PLATFORMTHEME", value.clone()));
    } else if theme.icon_theme.is_some() || theme.font.is_some() {
        variables.push(("QT_QPA_PLATFORMTHEME", "gtk3".into()));
    }
    variables
}

const CURSOR_KEYS: std::ops::Range<usize> = 0..2;
const DESKTOP_KEYS: std::ops::Range<usize> = 2..4;

/// `org.gnome.desktop.interface` keys: `[0..2]` cursor (live + cursor reload),
/// `[2..4]` desktop (live), `[4..]` startup-only (`font-name` is restart-only).
fn theme_gsettings_pairs(theme: &config::ThemeConfig) -> [(&'static str, Option<String>); 5] {
    [
        ("cursor-theme", theme.cursor_theme.clone()),
        ("cursor-size", theme.cursor_size.map(|s| s.to_string())),
        ("icon-theme", theme.icon_theme.clone()),
        ("gtk-theme", theme.gtk_theme.clone()),
        ("font-name", theme.font.clone()),
    ]
}

fn changed_theme_gsettings(
    range: std::ops::Range<usize>,
    current: &config::ThemeConfig,
    updated: &config::ThemeConfig,
) -> Vec<(&'static str, Option<String>)> {
    let old = theme_gsettings_pairs(current);
    let new = theme_gsettings_pairs(updated);
    old[range.clone()]
        .iter()
        .zip(&new[range])
        .filter(|((_, old), (_, new))| old != new)
        .map(|(_, (key, new))| (*key, new.clone()))
        .collect()
}

fn theme_gsettings(theme: &config::ThemeConfig) -> Vec<(&'static str, String)> {
    theme_gsettings_pairs(theme)
        .into_iter()
        .filter_map(|(key, value)| value.map(|value| (key, value)))
        .collect()
}

fn shell_startup(command: &[String]) -> bool {
    let Some((program, args)) = command.split_first() else {
        return false;
    };
    match std::path::Path::new(program)
        .file_name()
        .and_then(OsStr::to_str)
    {
        Some("rougarou") => {
            matches!(args, [arg] if matches!(arg.as_str(), "shell" | "--daemon" | "-d"))
        }
        // The original's shell would draw a second bar.
        Some("paw2-shell") => args.is_empty() || args == ["--daemon"] || args == ["-d"],
        _ => false,
    }
}

struct ShellSupervisor {
    command: std::process::Command,
    child: std::process::Child,
    direct: bool,
    started: Instant,
    retries: u32,
}

impl ShellSupervisor {
    fn start(
        state: &mut Rougarou,
        cursor: &cursor::CursorSettings,
        direct: bool,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let mut command = std::process::Command::new(std::env::current_exe()?);
        apply_session_env(&mut command);
        command
            .arg("shell")
            .env("ROUGAROU_DIRECT", if direct { "1" } else { "0" })
            .envs(cursor.environment_values());
        if let Some(theme) = &state.config.theme.icon_theme {
            command.env("ROUGAROU_ICON_THEME", theme);
        }
        // Only for the first one: a shell that comes back must not open everything again.
        let restore = state.restore_session();
        if !restore.is_empty() {
            command.env(RESTORE, restore.join("\n"));
        }
        let child = command.spawn()?;
        command.env_remove(RESTORE);
        state.shell = Some(child.id());
        Ok(Self {
            command,
            child,
            direct,
            started: Instant::now(),
            retries: 0,
        })
    }

    /// Reaps the shell child if it exited and restarts it when appropriate.
    /// Returns `false` when supervision should stop.
    fn check(&mut self, state: &mut Rougarou) -> bool {
        let exited = self.child.try_wait();
        if !matches!(exited, Ok(None)) {
            state.shell = None;
        }
        match exited {
            Ok(None) => return true,
            Ok(Some(status)) if status.success() && !self.direct => {
                state.begin_shutdown();
                return false;
            }
            Ok(Some(status)) => {
                // At most one start a second: a shell that dies at once must not use up its retries
                // in a blink, or spin on a locked session, which never gives up.
                let rest = Duration::from_secs(1).saturating_sub(self.started.elapsed());
                if !rest.is_zero()
                    && state
                        .loop_handle
                        .insert_source(Timer::from_duration(rest), |_, _, _| {
                            CHILD_EXITED.store(true, Ordering::Release);
                            TimeoutAction::Drop
                        })
                        .is_ok()
                {
                    return true;
                }
                tracing::warn!(%status, "desktop shell exited");
            }
            Err(error) => {
                tracing::error!(%error, "lost shell process");
                return false;
            }
        }
        if self.started.elapsed() >= Duration::from_secs(60) {
            self.retries = 0;
        }
        // Without a shell nobody could unlock, so a locked session never gives up.
        let locked = state.session_locked();
        if locked {
            self.command.env(LOCKED, "1");
        } else {
            self.command.env_remove(LOCKED);
        }
        if self.retries >= 3 && !locked {
            tracing::error!("shell restart limit reached");
            return false;
        }
        self.retries += 1;
        match self.command.spawn() {
            Ok(next) => {
                state.shell = Some(next.id());
                self.child = next;
                self.started = Instant::now();
                true
            }
            Err(error) => {
                tracing::error!(%error, "shell restart failed");
                false
            }
        }
    }
}

pub(crate) fn spawn<T: AsRef<OsStr>>(
    command: &[T],
    cursor_settings: &cursor::CursorSettings,
) -> io::Result<()> {
    let Some((program, args)) = command.split_first() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "command cannot be empty",
        ));
    };
    let mut cmd = std::process::Command::new(program);
    apply_session_env(&mut cmd);
    let child = cmd
        .args(args)
        .envs(cursor_settings.environment_values())
        .envs(shell::templates::environment())
        .spawn()?;
    children().push(child);
    Ok(())
}

/// Wayland clients exit on their own once the socket closes; anything else we
/// launched would outlive the session and keep logind from ending it.
fn terminate_children() {
    // Signalled, not waited for: a child that ignores `TERM` must not hold the
    // session open past logout. The process is on its way out, so the zombies
    // this leaves are reparented and reaped by init.
    for child in children().drain(..) {
        if let Some(pid) = Pid::from_raw(child.id() as i32) {
            let _ = kill_process(pid, Signal::TERM);
        }
    }
}

/// The event loop's stop switch, so the signal handler can reach it.
static LOOP_SIGNAL: OnceLock<LoopSignal> = OnceLock::new();
/// Set by `SIGCHLD` so the main loop reaps children and restarts the shell
/// immediately instead of polling on a 1 s timer.
static CHILD_EXITED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_terminate(_signal: libc::c_int) {
    state::start_shutdown();
    if let Some(signal) = LOOP_SIGNAL.get() {
        signal.stop();
        signal.wakeup();
    }
}

extern "C" fn on_child(_signal: libc::c_int) {
    CHILD_EXITED.store(true, Ordering::Release);
    if let Some(signal) = LOOP_SIGNAL.get() {
        signal.wakeup();
    }
}

/// A display manager ends the session with `SIGTERM`. Without a handler the
/// process dies on the spot and none of [`shutdown`] runs, leaving the seat
/// open and the session environment polluted.
fn install_signal_handlers(signal: LoopSignal) {
    let _ = LOOP_SIGNAL.set(signal);
    // SAFETY: the handlers only perform atomic stores and a write to the
    // event loop's eventfd, all of which are async-signal-safe.
    unsafe {
        libc::signal(
            libc::SIGTERM,
            on_terminate as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGINT,
            on_terminate as *const () as libc::sighandler_t,
        );
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_child as *const () as libc::sighandler_t;
        action.sa_flags = libc::SA_RESTART | libc::SA_NOCLDSTOP;
        libc::sigaction(libc::SIGCHLD, &action, std::ptr::null_mut());
    }
}

fn parse_args(args: impl IntoIterator<Item = OsString>) -> io::Result<Option<Mode>> {
    let mut args = args.into_iter();
    match args.next().as_deref() {
        None => Ok(Some(Mode::Direct)),
        Some(value) if value == "--capture-preview" && args.next().is_none() => {
            Ok(Some(Mode::CapturePreview))
        }
        Some(value) if value == "--session" && args.next().is_none() => Ok(Some(Mode::Direct)),
        Some(value) if value == "--nested" => Ok(Some(Mode::Nested(args.collect()))),
        Some(value) if value == "--help" || value == "-h" => {
            if args.next().is_some() {
                Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "--help takes no arguments",
                ))
            } else {
                Ok(None)
            }
        }
        Some(value) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("unknown argument `{}`; try --help", value.to_string_lossy()),
        )),
    }
}

fn print_usage() {
    println!(
        "Usage:\n  rougarou\n  rougarou --session\n  rougarou compositor [--nested [COMMAND [ARG...]]]\n  rougarou shell\n  rougarou msg COMMAND [ARG...]\n  rougarou config validate [PATH]\n  rougarou config export [merged|full]\n  rougarou completions bash|fish|zsh\n  rougarou dmenu [-p PROMPT]\n  rougarou theme --list-templates | --restore\n  rougarou --nested [COMMAND [ARG...]]\n  rougarou --capture-preview\n  rougarou --help"
    );
}

/// Startup phase timing, so a slow login is legible in the session log instead
/// of reconstructed from the timestamps of unrelated lines.
pub(crate) fn phase(clock: &Instant, name: &str) {
    tracing::info!(
        name,
        elapsed_ms = clock.elapsed().as_millis(),
        "startup phase"
    );
}

type LogFilter = tracing_subscriber::reload::Handle<
    tracing_subscriber::filter::Targets,
    tracing_subscriber::Registry,
>;
static LOG_FILTER: std::sync::OnceLock<LogFilter> = std::sync::OnceLock::new();

fn parse_log_filter(spec: &str) -> Result<tracing_subscriber::filter::Targets, String> {
    spec.parse::<tracing_subscriber::filter::Targets>()
        .map_err(|error| error.to_string())
}

fn log_level(level: Option<&str>) -> Result<String, Box<dyn std::error::Error>> {
    let filter = LOG_FILTER.get().ok_or("Logging unavailable")?;
    if let Some(level) = level {
        if !matches!(level, "debug" | "info" | "warn" | "error") {
            return Err("Expected debug, info, warn or error".into());
        }
        filter.reload(parse_log_filter(level)?)?;
        Ok("ok\n".into())
    } else {
        Ok(filter.with_current(|f| format!("{f}\n"))?)
    }
}

fn init_logging() {
    let filter = std::env::var("RUST_LOG")
        .ok()
        .and_then(|spec| parse_log_filter(&spec).ok())
        .unwrap_or_else(|| {
            tracing_subscriber::filter::Targets::new()
                .with_default(tracing_subscriber::filter::LevelFilter::INFO)
        });
    // stderr, not the default stdout: a display manager keeps the session's
    // stderr (SDDM's `SessionLogFile`) and sends its stdout to /dev/null, so
    // this is the difference between a startup failure being diagnosable and
    // being invisible.
    use tracing_subscriber::prelude::*;
    let (layer, handle) = tracing_subscriber::reload::Layer::new(filter);
    tracing_subscriber::registry()
        .with(layer)
        .with(tracing_subscriber::fmt::layer().with_writer(io::stderr))
        .init();
    let _ = LOG_FILTER.set(handle);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // One test, not two: `CHILDREN` is a global and `terminate_children` drains
    // it, so a sibling test running in parallel would be reaping this one's.
    fn shutdown_terminates_tracked_children() {
        let settings = cursor::CursorSettings::environment();
        spawn(&["sleep", "10"], &settings).unwrap();
        spawn(&["true"], &settings).unwrap();
        assert_eq!(children().len(), 2);

        // `true` exits immediately, but not synchronously with `spawn`; the
        // sleeper has to survive every reap.
        let reaped = (0..200).any(|_| {
            reap_children();
            std::thread::sleep(Duration::from_millis(10));
            children().len() == 1
        });
        assert!(reaped, "an exited child was never reaped");

        let sleeper = children()[0].id();
        terminate_children();
        assert!(children().is_empty());
        // Ended, and only waiting to be reaped.
        let ended = (0..200).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            std::fs::read_to_string(format!("/proc/{sleeper}/stat"))
                .map_or(true, |stat| stat.contains(") Z "))
        });
        assert!(ended, "a child outlived the session");
    }

    #[test]
    fn reads_only_a_valid_keyring_control_path() {
        assert_eq!(
            keyring_control(
                "SSH_AUTH_SOCK=/tmp/ssh\nGNOME_KEYRING_CONTROL=/run/user/1000/keyring\n"
            ),
            Some("/run/user/1000/keyring")
        );
        assert_eq!(keyring_control("GNOME_KEYRING_CONTROL=\n"), None);
        assert_eq!(keyring_control("UNRELATED=value\n"), None);
    }

    #[test]
    fn shell_autostart_does_not_swallow_commands() {
        assert!(shell_startup(&[
            "/usr/bin/paw2-shell".into(),
            "--daemon".into()
        ]));
        assert!(shell_startup(&["rougarou".into(), "shell".into()]));
        assert!(shell_startup(&[
            "/usr/bin/rougarou".into(),
            "--daemon".into()
        ]));
        assert!(!shell_startup(&[
            "rougarou".into(),
            "msg".into(),
            "status".into()
        ]));
        assert!(!shell_startup(&["waybar".into()]));
    }

    #[test]
    fn a_restart_keeps_only_the_environment_it_is_given() {
        // `cargo test` sets the second one. Nix builds have a shell, but no `/usr/bin/env`.
        let output = restart_command("/bin/sh".as_ref(), vec![("A".into(), "1".into())])
            .args(["-c", "echo \"$A$CARGO_MANIFEST_DIR\""])
            .output()
            .unwrap();
        assert_eq!(output.stdout, b"1\n");
    }

    #[test]
    fn strip_deleted_suffix_handles_replaced_binaries() {
        assert_eq!(
            strip_deleted_suffix(std::path::PathBuf::from("/usr/bin/rougarou (deleted)")),
            std::path::PathBuf::from("/usr/bin/rougarou")
        );
        assert_eq!(
            strip_deleted_suffix(std::path::PathBuf::from("/usr/bin/rougarou")),
            std::path::PathBuf::from("/usr/bin/rougarou")
        );
    }

    #[test]
    fn parses_cli() {
        assert_eq!(parse_args([]).unwrap(), Some(Mode::Direct));
        assert_eq!(
            parse_args(["--session".into()]).unwrap(),
            Some(Mode::Direct)
        );
        assert!(parse_args(["--session".into(), "extra".into()]).is_err());
        assert_eq!(
            parse_args(["--capture-preview".into()]).unwrap(),
            Some(Mode::CapturePreview)
        );
        assert!(parse_args(["--capture-preview".into(), "extra".into()]).is_err());
        assert_eq!(
            parse_args(["--nested".into(), "kitty".into()]).unwrap(),
            Some(Mode::Nested(vec!["kitty".into()]))
        );
        assert_eq!(parse_args(["--help".into()]).unwrap(), None);
        assert!(parse_args(["kitty".into()]).is_err());
    }

    #[test]
    fn maps_theme_to_desktop_interfaces() {
        let qt_override = config::ThemeConfig {
            icon_theme: Some("Icons".into()),
            qt_platform_theme: Some("qt6ct".into()),
            ..Default::default()
        };
        assert_eq!(
            theme_environment(&qt_override),
            [("QT_QPA_PLATFORMTHEME", "qt6ct".into())]
        );

        let theme = config::ThemeConfig {
            cursor_theme: Some("Cursor".into()),
            cursor_size: Some(32),
            icon_theme: Some("Icons".into()),
            gtk_theme: Some("Gtk".into()),
            qt_style: Some("Qt".into()),
            qt_platform_theme: None,
            font: Some("Sans 11".into()),
            titlebar_font: None,
        };
        assert_eq!(
            theme_environment(&theme),
            [
                ("XCURSOR_THEME", "Cursor".into()),
                ("XCURSOR_SIZE", "32".into()),
                ("QT_STYLE_OVERRIDE", "Qt".into()),
                ("QT_QPA_PLATFORMTHEME", "gtk3".into()),
            ]
        );
        assert_eq!(theme_gsettings(&theme).len(), 5);
        assert_eq!(
            changed_theme_gsettings(CURSOR_KEYS, &config::ThemeConfig::default(), &theme),
            [
                ("cursor-theme", Some("Cursor".into())),
                ("cursor-size", Some("32".into())),
            ]
        );
        assert_eq!(
            changed_theme_gsettings(CURSOR_KEYS, &theme, &config::ThemeConfig::default()),
            [("cursor-theme", None), ("cursor-size", None)]
        );
        assert_eq!(
            changed_theme_gsettings(DESKTOP_KEYS, &config::ThemeConfig::default(), &theme),
            [
                ("icon-theme", Some("Icons".into())),
                ("gtk-theme", Some("Gtk".into())),
            ]
        );
        assert_eq!(
            changed_theme_gsettings(DESKTOP_KEYS, &theme, &config::ThemeConfig::default()),
            [("icon-theme", None), ("gtk-theme", None)]
        );
    }
}
