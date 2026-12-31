use super::{
    draw::{Canvas, Icon, g_free, g_object_unref},
    icons,
};
use std::{
    cell::OnceCell,
    ffi::{CStr, CString, c_char, c_void},
    ptr,
};

type Ptr = *mut c_void;

#[repr(C)]
struct List {
    data: Ptr,
    next: *mut List,
    prev: *mut List,
}

#[link(name = "gio-2.0")]
#[link(name = "glib-2.0")]
#[link(name = "gobject-2.0")]
unsafe extern "C" {
    fn g_desktop_app_info_get_type() -> usize;
    fn g_type_check_instance_is_a(info: Ptr, kind: usize) -> i32;
    fn g_desktop_app_info_get_generic_name(info: Ptr) -> *const c_char;
    fn g_app_info_get_description(info: Ptr) -> *const c_char;
    fn g_desktop_app_info_get_filename(info: Ptr) -> *const c_char;
    fn g_desktop_app_info_get_categories(info: Ptr) -> *const c_char;
    fn g_app_info_get_all() -> *mut List;
    fn g_find_program_in_path(program: *const c_char) -> *mut c_char;
    fn g_app_info_create_from_commandline(
        command: *const c_char,
        name: *const c_char,
        flags: i32,
        error: *mut Ptr,
    ) -> Ptr;
    fn g_app_info_get_recommended_for_type(kind: *const c_char) -> *mut List;
    fn g_app_info_get_default_for_type(kind: *const c_char, uris: i32) -> Ptr;
    fn g_app_info_set_as_default_for_type(app: Ptr, kind: *const c_char, error: *mut Ptr) -> i32;
    fn g_desktop_app_info_new(id: *const c_char) -> Ptr;
    fn g_desktop_app_info_get_string(info: Ptr, key: *const c_char) -> *mut c_char;
    fn g_app_info_get_display_name(app: Ptr) -> *const c_char;
    fn g_app_info_get_id(app: Ptr) -> *const c_char;
    fn g_desktop_app_info_has_key(info: Ptr, key: *const c_char) -> i32;
    fn g_app_info_get_executable(app: Ptr) -> *const c_char;
    fn g_app_info_get_icon(app: Ptr) -> Ptr;
    fn g_icon_to_string(icon: Ptr) -> *mut c_char;
    fn g_shell_parse_argv(
        line: *const c_char,
        argc: *mut i32,
        argv: *mut *mut *mut c_char,
        error: *mut Ptr,
    ) -> i32;
    fn g_strfreev(argv: *mut *mut c_char);
    fn g_app_info_should_show(app: Ptr) -> i32;
    fn g_app_info_launch(app: Ptr, files: Ptr, context: Ptr, error: *mut Ptr) -> i32;
    fn g_desktop_app_info_list_actions(info: Ptr) -> *const *const c_char;
    fn g_desktop_app_info_get_action_name(info: Ptr, action: *const c_char) -> *mut c_char;
    fn g_desktop_app_info_launch_action(info: Ptr, action: *const c_char, context: Ptr);
    fn g_list_free(list: *mut List);
    fn g_app_launch_context_new() -> Ptr;
    fn g_app_launch_context_setenv(context: Ptr, name: *const c_char, value: *const c_char);
    #[cfg(test)]
    fn g_app_launch_context_get_environment(context: Ptr) -> *mut *mut c_char;
}

const SHELL: &str = "rougarou";

pub struct App {
    info: Ptr,
    pub name: String,
    pub id: String,
    pub path: String,
    pub subtitle: String,
    /// What kind of application it is, such as "Web Browser", and what it says about itself.
    pub generic: String,
    pub about: String,
    pub category: Option<usize>,
    startup_wm_class: Option<String>,
    icon_name: String,
    icon: OnceCell<Option<Icon>>,
    packaged: OnceCell<bool>,
}

/// Writes the icon of a window's application as `side` rows of `side` pixels, premultiplied RGBA. The compositor
/// runs this as a program of its own, so no broken icon can take the session down.
pub fn write_icon(side: &str, app_id: &str) -> super::Result<()> {
    use std::io::Write;
    let side: u16 = side.parse()?;
    if !(1..=512).contains(&side) {
        return Err("expected a size from 1 to 512".into());
    }
    let apps = App::all();
    let loose;
    let icon = match App::for_window(&apps, app_id).and_then(|i| apps[i].icon()) {
        Some(icon) => icon,
        None => {
            loose = icons::load(app_id, app_id).ok_or("no icon")?;
            &loose
        }
    };
    let size = usize::from(side);
    let mut pixels = vec![0; size * size * 4];
    Canvas::paint(&mut pixels, side.into(), side.into(), 1, |c| {
        c.picture(icon, 0., 0., side.into(), 1.);
    });
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let [a, r, g, b] = u32::from_ne_bytes(*pixel).to_be_bytes();
        *pixel = [r, g, b, a];
    }
    std::io::stdout().write_all(&pixels)?;
    Ok(())
}

impl Drop for App {
    fn drop(&mut self) {
        if !self.info.is_null() {
            unsafe { g_object_unref(self.info) }
        }
    }
}

fn desktop_dirs_stamp() -> Vec<(std::path::PathBuf, Option<std::time::SystemTime>)> {
    crate::dirs::data()
        .into_iter()
        .map(|d| {
            let dir = d.join("applications");
            let mtime = std::fs::metadata(&dir).and_then(|m| m.modified()).ok();
            (dir, mtime)
        })
        .collect()
}

type ReloadStamp = (
    Vec<(std::path::PathBuf, Option<std::time::SystemTime>)>,
    String,
);
thread_local! {
    static LAST_RELOAD: std::cell::RefCell<Option<ReloadStamp>> = const { std::cell::RefCell::new(None) };
}

impl App {
    pub fn icon(&self) -> Option<&Icon> {
        self.icon
            .get_or_init(|| {
                if self.info.is_null() {
                    return Icon::load(&super::settings::asset("rougarou.png"));
                }
                icons::load(&self.icon_name, &self.id)
            })
            .as_ref()
    }

    pub fn take_icon(mut self) -> Option<Icon> {
        self.icon();
        self.icon.take().flatten()
    }

    /// The shell's own entry, which opens the settings window.
    pub fn is_shell(&self) -> bool {
        self.id == SHELL
    }

    pub fn launch(&self, how: &super::look::Shell) -> bool {
        if self.info.is_null() {
            return false;
        }
        if self.key(c"Terminal").as_deref() == Some("true") || how.launches_differently() {
            match self.key(c"Exec") {
                Some(exec) => return self.start(&exec, how),
                // Only reachable over D-Bus.
                None => tracing::warn!(app = self.id, "this application has no command to change"),
            }
        }
        // SAFETY: both objects are valid, and the context is ours to free.
        let launched = unsafe {
            let context = launch_context(&super::templates::environment());
            let launched =
                g_app_info_launch(self.info, ptr::null_mut(), context, ptr::null_mut()) != 0;
            g_object_unref(context);
            launched
        };
        if !launched {
            tracing::warn!(app = self.id, "could not launch application");
            return false;
        }
        true
    }

    /// The desktop file's extra actions, as ids and names.
    /// Whether it came as a Flatpak, a Snap or an AppImage.
    pub fn packaged(&self) -> bool {
        *self.packaged.get_or_init(|| {
            sandboxed(&self.path)
                || !self.info.is_null() && {
                    // SAFETY: the strings belong to the app info.
                    if unsafe {
                        g_type_check_instance_is_a(self.info, g_desktop_app_info_get_type()) != 0
                            && g_desktop_app_info_has_key(self.info, c"X-AppImage-Version".as_ptr())
                                != 0
                    } {
                        return true;
                    }
                    let program = unsafe {
                        let p = g_app_info_get_executable(self.info);
                        if p.is_null() {
                            return false;
                        }
                        CStr::from_ptr(p).to_string_lossy().into_owned()
                    };
                    appimage(std::path::Path::new(&program))
                }
        })
    }

    pub fn actions(&self) -> Vec<(String, String)> {
        let mut found = vec![];
        if self.info.is_null() {
            return found;
        }
        // SAFETY: the list belongs to the app info and ends with a null; the names are ours to free.
        unsafe {
            if g_type_check_instance_is_a(self.info, g_desktop_app_info_get_type()) == 0 {
                return found;
            }
            let mut next = g_desktop_app_info_list_actions(self.info);
            while !next.is_null() && !(*next).is_null() {
                let name = g_desktop_app_info_get_action_name(self.info, *next);
                if !name.is_null() {
                    found.push((
                        CStr::from_ptr(*next).to_string_lossy().into_owned(),
                        CStr::from_ptr(name).to_string_lossy().into_owned(),
                    ));
                    g_free(name.cast());
                }
                next = next.add(1);
            }
        }
        found
    }

    pub fn launch_action(&self, id: &str, how: &super::look::Shell) {
        // Only ids the desktop file lists are valid here.
        if self.actions().iter().any(|(known, _)| known == id)
            && let Ok(name) = std::ffi::CString::new(id)
        {
            // GIO only reads the main part of the file for us.
            let exec = || {
                super::icons::raw(
                    &std::fs::read_to_string(&self.path).ok()?,
                    &format!("Desktop Action {id}"),
                    "Exec",
                )
                .map(|e| e.replace(r"\\", r"\"))
            };
            if how.launches_differently()
                && let Some(exec) = exec()
            {
                self.start(&exec, how);
                return;
            }
            // SAFETY: both objects are valid, and the context is ours to free.
            unsafe {
                let context = launch_context(&super::templates::environment());
                g_desktop_app_info_launch_action(self.info, name.as_ptr(), context);
                g_object_unref(context);
            }
        }
    }

    /// Reads the installed applications again when any `.desktop` directory or
    /// the active icon theme changed. Loaded icons are preserved across reloads.
    pub fn reload(old: Vec<Self>) -> Vec<Self> {
        let stamp = desktop_dirs_stamp();
        let theme = icons::theme();
        let prev_theme = LAST_RELOAD.with_borrow(|last| {
            last.as_ref().map(|(s, t)| (s == &stamp, t.clone()))
        });
        if !old.is_empty()
            && let Some((same_dirs, prev)) = &prev_theme
            && *same_dirs
            && *prev == theme
        {
            return old;
        }
        let same_theme = prev_theme.as_ref().is_some_and(|(_, prev)| *prev == theme);
        let new = Self::all();
        LAST_RELOAD.with_borrow_mut(|last| *last = Some((stamp, theme)));
        if !same_theme {
            return new;
        }
        let mut kept: std::collections::HashMap<_, _> = old
            .into_iter()
            .filter_map(|mut app| {
                Some((
                    (app.path.clone(), app.icon_name.clone()),
                    app.icon.take().flatten()?,
                ))
            })
            .collect();
        for app in &new {
            if let Some(icon) = kept.remove(&(app.path.clone(), app.icon_name.clone())) {
                let _ = app.icon.set(Some(icon));
            }
        }
        new
    }

    /// Takes over the reference to `info`.
    pub(super) fn read(info: Ptr, unsaved: Option<&str>) -> Option<Self> {
        // SAFETY: the strings and the icon belong to the app info, the serialized icon name to us.
        unsafe {
            if info.is_null() {
                return None;
            }
            let id = g_app_info_get_id(info);
            let id = if !id.is_null() {
                CStr::from_ptr(id)
                    .to_string_lossy()
                    .trim_end_matches(".desktop")
                    .to_owned()
            } else if let Some(id) = unsaved {
                id.to_owned()
            } else {
                g_object_unref(info);
                return None;
            };
            let display_name = g_app_info_get_display_name(info);
            let name = if display_name.is_null() {
                id.clone()
            } else {
                CStr::from_ptr(display_name).to_string_lossy().into_owned()
            };
            let mut subtitle = String::new();
            let (mut generic, mut about) = (String::new(), String::new());
            let mut path = id.clone();
            let mut category = None;
            let mut startup_wm_class = None;
            if g_type_check_instance_is_a(info, g_desktop_app_info_get_type()) != 0 {
                let text = |raw: *const c_char| {
                    if raw.is_null() {
                        return String::new();
                    }
                    CStr::from_ptr(raw).to_string_lossy().into_owned()
                };
                generic = text(g_desktop_app_info_get_generic_name(info));
                about = text(g_app_info_get_description(info));
                subtitle = if generic.is_empty() { &about } else { &generic }.clone();
                let file = g_desktop_app_info_get_filename(info);
                if !file.is_null() {
                    path = CStr::from_ptr(file).to_string_lossy().into_owned();
                }
                let raw = g_desktop_app_info_get_categories(info);
                if !raw.is_null() {
                    category = super::launcher::category(&CStr::from_ptr(raw).to_string_lossy());
                }
                let wm_class = g_desktop_app_info_get_string(info, c"StartupWMClass".as_ptr());
                if !wm_class.is_null() {
                    startup_wm_class = Some(CStr::from_ptr(wm_class).to_string_lossy().into_owned());
                    g_free(wm_class.cast());
                }
            }
            let mut icon_name = String::new();
            let icon = g_app_info_get_icon(info);
            let raw = if icon.is_null() {
                ptr::null_mut()
            } else {
                g_icon_to_string(icon)
            };
            if !raw.is_null() {
                icon_name = CStr::from_ptr(raw).to_string_lossy().into_owned();
                g_free(raw.cast());
            }
            Some(Self {
                info,
                id,
                name,
                path,
                category,
                subtitle,
                generic,
                about,
                startup_wm_class,
                icon_name,
                icon: OnceCell::new(),
                packaged: OnceCell::new(),
            })
        }
    }

    pub fn open(id: &str) -> Option<Self> {
        let id = CString::new(format!("{id}.desktop")).ok()?;
        Self::read(unsafe { g_desktop_app_info_new(id.as_ptr()) }, None)
    }

    /// GIO gives this command a desktop file and a permanent ID only when made the default.
    pub fn terminal_editor(program: &str, name: &str) -> Option<Self> {
        const NEEDS_TERMINAL: i32 = 1;
        let exe = CString::new(program).ok()?;
        let name = CString::new(name).ok()?;
        let command = CString::new(format!("{program} --")).ok()?;
        // SAFETY: GLib owns copies of the strings and returns an allocated path and a new app reference.
        unsafe {
            let path = g_find_program_in_path(exe.as_ptr());
            if path.is_null() {
                return None;
            }
            g_free(path.cast());
            let info = g_app_info_create_from_commandline(
                command.as_ptr(),
                name.as_ptr(),
                NEEDS_TERMINAL,
                ptr::null_mut(),
            );
            Self::read(info, Some(&format!("editor:{program}")))
        }
    }

    pub fn runs_in_terminal(&self, program: &str) -> bool {
        self.key(c"Terminal").as_deref() == Some("true")
            && self
                .key(c"Exec")
                .and_then(|s| command(&s).ok())
                .is_some_and(|args| {
                    args.first().is_some_and(|p| {
                        std::path::Path::new(p).file_name() == Some(program.as_ref())
                    })
                })
    }

    /// What opens this type of file or link.
    pub fn default_for(kind: &str) -> Option<Self> {
        let kind = CString::new(kind).ok()?;
        Self::read(
            unsafe { g_app_info_get_default_for_type(kind.as_ptr(), 0) },
            None,
        )
    }

    /// The applications that list this type as one they can open.
    pub fn ids_for(kind: &str) -> Vec<String> {
        let Ok(kind) = CString::new(kind) else {
            return vec![];
        };
        let mut ids = vec![];
        // SAFETY: the list and its entries are ours to free.
        unsafe {
            let list = g_app_info_get_recommended_for_type(kind.as_ptr());
            let mut node = list;
            while !node.is_null() {
                let data = (*node).data;
                if !data.is_null() {
                    let id = g_app_info_get_id(data);
                    if !id.is_null() {
                        ids.push(
                            CStr::from_ptr(id)
                                .to_string_lossy()
                                .trim_end_matches(".desktop")
                                .to_owned(),
                        );
                    }
                    g_object_unref(data);
                }
                node = (*node).next;
            }
            g_list_free(list);
        }
        ids
    }

    pub fn make_default(&self, kind: &str) -> super::Result<()> {
        if self.info.is_null() {
            return Err("This entry cannot be set as a default application.".into());
        }
        let kind = CString::new(kind)?;
        // SAFETY: `self.info` is non-null and `kind` is a valid C string.
        if unsafe { g_app_info_set_as_default_for_type(self.info, kind.as_ptr(), ptr::null_mut()) }
            == 0
        {
            return Err("The list of default applications could not be written.".into());
        }
        Ok(())
    }

    /// A value of the desktop file.
    fn key(&self, name: &CStr) -> Option<String> {
        // SAFETY: the returned string is ours to free.
        unsafe {
            if self.info.is_null()
                || g_type_check_instance_is_a(self.info, g_desktop_app_info_get_type()) == 0
            {
                return None;
            }
            let raw = g_desktop_app_info_get_string(self.info, name.as_ptr());
            if raw.is_null() {
                return None;
            }
            let text = CStr::from_ptr(raw).to_string_lossy().into_owned();
            g_free(raw.cast());
            Some(text)
        }
    }

    pub fn is_terminal(&self) -> bool {
        self.key(c"Categories")
            .is_some_and(|c| c.split(';').any(|c| c == "TerminalEmulator"))
    }

    /// The id its windows most likely have.
    pub fn window_id(&self) -> String {
        self.key(c"StartupWMClass")
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(|| self.id.clone())
    }

    /// Whether `program` is what it starts.
    pub fn runs(&self, program: &str) -> bool {
        if self.info.is_null() {
            return false;
        }
        // SAFETY: the string belongs to the app info.
        let own = unsafe {
            let p = g_app_info_get_executable(self.info);
            if p.is_null() {
                return false;
            }
            CStr::from_ptr(p).to_string_lossy()
        };
        own.rsplit('/').next() == Some(program)
    }

    /// The application a window with this id is from.
    pub fn for_window(apps: &[Self], id: &str) -> Option<usize> {
        Self::find(apps, id).or_else(|| {
            if id.is_empty() {
                None
            } else {
                apps.iter().position(|a| {
                    a.startup_wm_class
                        .as_deref()
                        .is_some_and(|class| class.eq_ignore_ascii_case(id))
                })
            }
        })
    }

    /// The command that starts it. In a terminal its windows would be like those of any other terminal, so there they
    /// get an id of their own, made from `slug`, which is returned too.
    pub fn command_as(&self, slug: &str) -> super::Result<(Vec<String>, Option<String>)> {
        let exec = |app: &Self| {
            command(
                &app.key(c"Exec")
                    .ok_or_else(|| format!("{} has no command to start it with.", app.name))?,
            )
        };
        let mut line = exec(self)?;
        let inside = self.key(c"Terminal").as_deref() == Some("true");
        if !inside && !self.is_terminal() {
            return Ok((line, None));
        }
        let other = if inside {
            Some(super::defaults::terminal().ok_or("No terminal is installed.")?)
        } else {
            None
        };
        let terminal = other.as_ref().unwrap_or(self);
        let mut outer = if inside {
            exec(terminal)?
        } else {
            std::mem::take(&mut line)
        };
        let program = outer
            .first()
            .and_then(|p| p.rsplit('/').next())
            .unwrap_or_default()
            .to_string();
        let own = terminal
            .key(c"X-TerminalArgAppId")
            .filter(|arg| !arg.is_empty())
            .or_else(|| {
                Some(
                    match program.as_str() {
                        "kitty" | "alacritty" => "--class",
                        "foot" | "footclient" => "--app-id",
                        "ghostty" => "--class=",
                        _ => return None,
                    }
                    .into(),
                )
            })
            .map(|flag| {
                // GTK only takes ids with a dot in them.
                let id = if program == "ghostty" {
                    format!("com.rougarou.{slug}")
                } else {
                    format!("rougarou-{slug}")
                };
                if flag.ends_with('=') {
                    outer.push(flag + &id);
                } else {
                    outer.extend([flag, id.clone()]);
                }
                id
            });
        if inside {
            outer.push(terminal.key(c"X-TerminalArgExec").unwrap_or("-e".into()));
            outer.retain(|word| !word.is_empty());
            outer.append(&mut line);
        }
        let id = own.unwrap_or_else(|| terminal.window_id());
        Ok((outer, Some(id)))
    }

    /// The command that runs another in this terminal.
    pub fn around(&self, mut line: Vec<String>) -> super::Result<Vec<String>> {
        let mut outer = command(&self.key(c"Exec").unwrap_or_default())?;
        outer.push(self.key(c"X-TerminalArgExec").unwrap_or("-e".into()));
        outer.retain(|word| !word.is_empty());
        outer.append(&mut line);
        Ok(outer)
    }

    /// Runs a command of the application the way the settings say, in the chosen terminal if it needs one. GIO only knows a few of them.
    fn start(&self, exec: &str, how: &super::look::Shell) -> bool {
        let run = || -> super::Result<()> {
            let mut line = wrap(&how.launch_apps_custom_command, command(exec)?)?;
            if self.key(c"Terminal").as_deref() == Some("true") {
                let terminal = super::defaults::terminal().ok_or("No terminal is installed.")?;
                line = terminal.around(line)?;
            }
            let dir = self.key(c"Path").filter(|d| !d.is_empty());
            if line.is_empty() {
                return Err("There is nothing to run.".into());
            }
            let spawn = |line: &[String], dir: Option<&str>| {
                let mut run = std::process::Command::new(&line[0]);
                run.args(&line[1..])
                    .envs(super::templates::environment())
                    .stdin(std::process::Stdio::null());
                if let Some(dir) = dir {
                    run.current_dir(dir);
                }
                run.spawn()
            };
            let id = self.id.clone();
            if how.launch_apps_as_systemd_services
                && let Ok(mut child) = spawn(
                    &service(
                        &id,
                        dir.as_deref(),
                        &super::templates::environment(),
                        line.clone(),
                    ),
                    None,
                )
            {
                std::thread::spawn(move || {
                    if child.wait().is_ok_and(|s| !s.success()) {
                        tracing::warn!(app = id, "systemd did not start it, so it starts without");
                        if let Ok(mut child) = spawn(&line, dir.as_deref()) {
                            let _ = child.wait();
                        }
                    }
                });
                return Ok(());
            }
            let child = spawn(&line, dir.as_deref())?;
            crate::push_child(child);
            Ok(())
        };
        run()
            .inspect_err(
                |error| tracing::warn!(app=self.id, %error, "could not launch application"),
            )
            .is_ok()
    }

    pub fn all() -> Vec<Self> {
        let mut apps = Vec::new();
        // SAFETY: the list is ours to free, and `read` takes over its entries.
        unsafe {
            let list = g_app_info_get_all();
            let mut node = list;
            while !node.is_null() {
                let info = (*node).data;
                node = (*node).next;
                if info.is_null() {
                    continue;
                }
                if g_app_info_should_show(info) == 0 {
                    g_object_unref(info);
                    continue;
                }
                apps.extend(Self::read(info, None).filter(|app| !app.is_shell()));
            }
            g_list_free(list);
        }
        apps.push(Self {
            info: ptr::null_mut(),
            name: SHELL.into(),
            id: SHELL.into(),
            path: SHELL.into(),
            category: None,
            subtitle: String::new(),
            generic: String::new(),
            about: String::new(),
            startup_wm_class: None,
            icon_name: String::new(),
            icon: OnceCell::new(),
            packaged: OnceCell::new(),
        });
        let mut keyed: Vec<_> = apps
            .into_iter()
            .map(|a| {
                (
                    std::ffi::CString::new(a.name.to_lowercase()).unwrap_or_default(),
                    a,
                )
            })
            .collect();
        // SAFETY: both are valid C strings.
        keyed.sort_by(|a, b| unsafe { libc::strcoll(a.0.as_ptr(), b.0.as_ptr()) }.cmp(&0));
        let apps: Vec<_> = keyed.into_iter().map(|(_, a)| a).collect();
        LAST_RELOAD.with_borrow_mut(|last| {
            if last.is_none() {
                *last = Some((desktop_dirs_stamp(), icons::theme()));
            }
        });
        apps
    }

    pub fn find(apps: &[App], id: &str) -> Option<usize> {
        let id = if id == super::SETTINGS_ID {
            SHELL
        } else {
            id.trim_end_matches(".desktop")
        };
        if id.is_empty() {
            return None;
        }
        apps.iter()
            .position(|a| a.id.eq_ignore_ascii_case(id))
            .or_else(|| apps.iter().position(|a| a.name.eq_ignore_ascii_case(id)))
    }

    #[cfg(test)]
    pub fn fixture(id: &str) -> Self {
        Self {
            info: ptr::null_mut(),
            name: id.to_owned(),
            id: id.to_owned(),
            path: format!("/apps/{id}.desktop"),
            category: None,
            subtitle: String::new(),
            generic: String::new(),
            about: String::new(),
            startup_wm_class: None,
            icon_name: String::new(),
            icon: OnceCell::from(Icon::load(&super::settings::asset("rougarou.png"))),
            packaged: OnceCell::new(),
        }
    }
}

/// Adds variables to what GIO starts. The caller frees it.
fn launch_context(env: &[(String, std::path::PathBuf)]) -> Ptr {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: GIO copies the strings.
    unsafe {
        let context = g_app_launch_context_new();
        for (name, value) in env {
            if let (Ok(name), Ok(value)) = (
                CString::new(name.as_str()),
                CString::new(value.as_os_str().as_bytes()),
            ) {
                g_app_launch_context_setenv(context, name.as_ptr(), value.as_ptr());
            }
        }
        context
    }
}

#[test]
fn apps_started_by_gio_get_the_variables() {
    let context = launch_context(&[("KITTY_CONFIG_DIRECTORY".into(), "/own/kitty".into())]);
    // SAFETY: the list ends with a null and is ours to free, as is the context.
    unsafe {
        let env = g_app_launch_context_get_environment(context);
        let found = (0..)
            .map(|i| *env.add(i))
            .take_while(|entry| !entry.is_null())
            .any(|entry| CStr::from_ptr(entry) == c"KITTY_CONFIG_DIRECTORY=/own/kitty");
        g_strfreev(env);
        g_object_unref(context);
        assert!(found);
    }
}

fn sandboxed(path: &str) -> bool {
    path.contains("/flatpak/") && path.contains("/exports/share/applications/")
        || path.contains("/snap/")
        || path.contains("/snapd/desktop/applications/")
}

/// AppImages say so right after the start of the file.
fn appimage(program: &std::path::Path) -> bool {
    use std::io::Read;
    let mut head = [0; 10];
    program.is_absolute()
        && std::fs::File::open(program)
            .and_then(|mut f| f.read_exact(&mut head))
            .is_ok()
        && head.starts_with(b"\x7fELF")
        && head.ends_with(b"AI")
}

#[test]
fn packaged_applications_are_told_from_installed_ones() {
    assert!(
        sandboxed("/var/lib/flatpak/exports/share/applications/a.desktop")
            && sandboxed("/var/lib/snapd/desktop/applications/a.desktop")
    );
    assert!(!sandboxed("/usr/share/applications/flatpak.desktop"));
    let dir = crate::dirs::Tree::new("appimage");
    let file = dir.join("app");
    std::fs::write(&file, b"\x7fELF\x02\x01\x01\0AI\x02").unwrap();
    assert!(appimage(&file) && !appimage(std::path::Path::new("/bin/sh")));
}

/// The words of a desktop file's `Exec`, without its places for files, links and the like.
fn command(exec: &str) -> super::Result<Vec<String>> {
    Ok(parse_command(exec)?
        .into_iter()
        .filter(|word| !(word.len() == 2 && word.starts_with('%') && word != "%%"))
        .map(|word| word.replace("%%", "%"))
        .collect())
}

/// Puts the words of a command where a custom one says $CMD, or behind it.
fn wrap(custom: &str, words: Vec<String>) -> super::Result<Vec<String>> {
    if custom.trim().is_empty() {
        return Ok(words);
    }
    let (mut line, mut placed) = (vec![], false);
    for part in parse_command(custom)? {
        placed |= part.contains("$CMD");
        match part.as_str() {
            "$CMD" => line.extend_from_slice(&words),
            // Within a word it is for a shell to read.
            _ => line.push(
                part.replace(
                    "$CMD",
                    &words
                        .iter()
                        .map(|w| format!("'{}'", w.replace('\'', r"'\''")))
                        .collect::<Vec<_>>()
                        .join(" "),
                ),
            ),
        }
    }
    if !placed {
        line.extend(words);
    }
    if line.first().is_some_and(|first| {
        first
            .split_once('=')
            .is_some_and(|(name, _)| !name.contains('/'))
    }) {
        line.insert(0, "env".into());
    }
    Ok(line)
}

/// The command that runs a line as a service of its own, which lasts until its last process ends.
fn service(
    id: &str,
    dir: Option<&str>,
    env: &[(String, std::path::PathBuf)],
    line: Vec<String>,
) -> Vec<String> {
    let name: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut run: Vec<String> = [
        "systemd-run",
        "--user",
        "--collect",
        "--quiet",
        "--slice=app.slice",
        "--property=ExitType=cgroup",
    ]
    .map(Into::into)
    .into();
    run.push(format!("--unit=app-rougarou-{name}-{now:x}.service"));
    // Without one it starts in the home folder.
    run.extend(dir.map(|dir| format!("--working-directory={dir}")));
    // The service manager doesn't pass on what it isn't told.
    run.extend(env.iter().map(|(name, _)| format!("--setenv={name}")));
    run.push("--".into());
    run.extend(line);
    run
}

#[test]
fn a_custom_command_and_a_service_go_around_the_program() {
    let words = || vec!["app".to_owned(), "it's".into()];
    let line = |custom: &str| wrap(custom, words()).unwrap().join("|");
    assert_eq!(line(" "), "app|it's");
    assert_eq!(line("nice -n 5 $CMD --end"), "nice|-n|5|app|it's|--end");
    assert_eq!(line("sh -c 'exec $CMD'"), r"sh|-c|exec 'app' 'it'\''s'");
    assert_eq!(line("A=1 gamemoderun"), "env|A=1|gamemoderun|app|it's");
    assert!(wrap("'open", words()).is_err());
    let file = "[Desktop Entry]\nExec=a\n[Desktop Action new]\nExec=sh -c \"b c\"";
    assert_eq!(
        command(super::icons::raw(file, "Desktop Action new", "Exec").unwrap()).unwrap(),
        ["sh", "-c", "b c"]
    );
    let run = service("org.a-b/c", None, &[("KEY".into(), "/a".into())], words());
    assert!(
        run[6].starts_with("--unit=app-rougarou-org.a_b_c-")
            && run[7..] == ["--setenv=KEY", "--", "app", "it's"]
    );
}

#[test]
fn a_command_loses_its_places_for_files() {
    assert_eq!(
        command("nvim %F --title 'a 100%%' %u").unwrap(),
        ["nvim", "--title", "a 100%"]
    );
}

pub fn parse_command(text: &str) -> super::Result<Vec<String>> {
    let line = std::ffi::CString::new(text)?;
    let mut argv = ptr::null_mut();
    let mut count = 0;
    // SAFETY: `line` is a valid C string; `g_shell_parse_argv` writes a `count`-element
    // NUL-terminated array owned by us and freed via `g_strfreev`.
    unsafe {
        if g_shell_parse_argv(line.as_ptr(), &mut count, &mut argv, ptr::null_mut()) == 0 {
            return Err("Enter a program and close any quotation marks".into());
        }
        if count <= 0 || argv.is_null() {
            if !argv.is_null() {
                g_strfreev(argv);
            }
            return Err("Enter a program and close any quotation marks".into());
        }
        let parts = std::slice::from_raw_parts(argv, count as usize)
            .iter()
            .filter(|arg| !arg.is_null())
            .map(|arg| CStr::from_ptr(*arg).to_string_lossy().into_owned())
            .collect();
        g_strfreev(argv);
        Ok(parts)
    }
}

#[test]
fn command_entry_preserves_arguments_without_expansion() {
    assert_eq!(
        parse_command("app 'two words' \"$HOME\"").unwrap(),
        ["app", "two words", "$HOME"]
    );
    assert!(parse_command("app 'unclosed").is_err());
    assert!(parse_command("").is_err());
}
