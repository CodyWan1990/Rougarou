use super::{draw::{Icon, g_free, g_object_unref}, icons};
use std::{cell::OnceCell, ffi::{CStr, c_char, c_void}, ptr};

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
    fn g_type_check_instance_is_a(info:Ptr,kind:usize) -> i32;
    fn g_desktop_app_info_get_generic_name(info:Ptr) -> *const c_char;
    fn g_app_info_get_description(info:Ptr) -> *const c_char;
    fn g_desktop_app_info_get_filename(info:Ptr) -> *const c_char;
    fn g_desktop_app_info_get_categories(info:Ptr) -> *const c_char;
    fn g_app_info_get_all() -> *mut List;
    fn g_app_info_get_display_name(app: Ptr) -> *const c_char;
    fn g_app_info_get_id(app: Ptr) -> *const c_char;
    fn g_desktop_app_info_has_key(info: Ptr, key: *const c_char) -> i32;
    fn g_app_info_get_executable(app: Ptr) -> *const c_char;
    fn g_app_info_get_icon(app: Ptr) -> Ptr;
    fn g_icon_to_string(icon: Ptr) -> *mut c_char;
    fn g_shell_parse_argv(line:*const c_char,argc:*mut i32,argv:*mut *mut *mut c_char,error:*mut Ptr)->i32;
    fn g_strfreev(argv:*mut *mut c_char);
    fn g_app_info_should_show(app: Ptr) -> i32;
    fn g_app_info_launch(app: Ptr, files: Ptr, context: Ptr, error: *mut Ptr) -> i32;
    fn g_desktop_app_info_list_actions(info: Ptr) -> *const *const c_char;
    fn g_desktop_app_info_get_action_name(info: Ptr, action: *const c_char) -> *mut c_char;
    fn g_desktop_app_info_launch_action(info: Ptr, action: *const c_char, context: Ptr);
    fn g_list_free(list: *mut List);
}

const SHELL: &str = "rougarou";

pub struct App {
    info: Ptr,
    pub name: String,
    pub id: String,
    pub path: String,
    pub subtitle:String,
    pub category: Option<usize>,
    icon_name: String,
    icon: OnceCell<Option<Icon>>,
    packaged: OnceCell<bool>,
}

impl Drop for App {
    fn drop(&mut self) {
        if !self.info.is_null() {
            unsafe { g_object_unref(self.info) }
        }
    }
}

impl App {
    pub fn icon(&self) -> Option<&Icon> {
        self.icon.get_or_init(|| {
            if self.info.is_null() { return Icon::load(&super::settings::asset("rougarou.svg")); }
            icons::load(&self.icon_name, &self.id)
        }).as_ref()
    }

    /// The shell's own entry, which opens the settings window.
    pub fn is_shell(&self) -> bool { self.id == SHELL }

    pub fn launch(&self) -> bool {
        if self.info.is_null() { return false; }
        if unsafe { g_app_info_launch(self.info, ptr::null_mut(), ptr::null_mut(), ptr::null_mut()) } == 0 {
            tracing::warn!(app=self.id, "could not launch application");
            return false;
        }
        true
    }

    /// The desktop file's extra actions, as ids and names.
    /// Whether it came as a Flatpak, a Snap or an AppImage.
    pub fn packaged(&self) -> bool {
        *self.packaged.get_or_init(|| sandboxed(&self.path) || !self.info.is_null() && {
            // SAFETY: the strings belong to the app info.
            if unsafe { g_type_check_instance_is_a(self.info, g_desktop_app_info_get_type()) != 0 && g_desktop_app_info_has_key(self.info, c"X-AppImage-Version".as_ptr()) != 0 } { return true; }
            let program = unsafe { let p = g_app_info_get_executable(self.info); if p.is_null() { return false; } CStr::from_ptr(p).to_string_lossy().into_owned() };
            appimage(std::path::Path::new(&program))
        })
    }

    pub fn actions(&self) -> Vec<(String, String)> {
        let mut found = vec![];
        if self.info.is_null() { return found; }
        // SAFETY: the list belongs to the app info and ends with a null; the names are ours to free.
        unsafe {
            if g_type_check_instance_is_a(self.info, g_desktop_app_info_get_type()) == 0 { return found; }
            let mut next = g_desktop_app_info_list_actions(self.info);
            while !next.is_null() && !(*next).is_null() {
                let name = g_desktop_app_info_get_action_name(self.info, *next);
                if !name.is_null() {
                    found.push((CStr::from_ptr(*next).to_string_lossy().into_owned(), CStr::from_ptr(name).to_string_lossy().into_owned()));
                    g_free(name.cast());
                }
                next = next.add(1);
            }
        }
        found
    }

    pub fn launch_action(&self, id: &str) {
        // Only ids the desktop file lists are valid here.
        if self.actions().iter().any(|(known, _)| known == id) && let Ok(id) = std::ffi::CString::new(id) {
            unsafe { g_desktop_app_info_launch_action(self.info, id.as_ptr(), ptr::null_mut()) }
        }
    }

    /// Reads the installed applications again. Icons that are loaded already are kept, they take most of the time.
    /// shortcut: a new picture under the same icon name shows after a restart, compare file times if that bothers anyone
    pub fn reload(old: Vec<Self>) -> Vec<Self> {
        thread_local! { static THEME: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) }; }
        let (new, theme) = (Self::all(), icons::theme());
        if THEME.replace(theme.clone()) != theme { return new; }
        let mut kept: std::collections::HashMap<_, _> = old.into_iter()
            .filter_map(|mut app| Some(((app.path.clone(), app.icon_name.clone()), app.icon.take().flatten()?))).collect();
        for app in &new { if let Some(icon) = kept.remove(&(app.path.clone(), app.icon_name.clone())) { let _ = app.icon.set(Some(icon)); } }
        new
    }

    pub fn all() -> Vec<Self> {
        let mut apps = Vec::new();
        unsafe {
            let list = g_app_info_get_all();
            let mut node = list;
            while !node.is_null() {
                let info = (*node).data;
                node = (*node).next;
                let id = g_app_info_get_id(info);
                if id.is_null() || g_app_info_should_show(info) == 0 {
                    g_object_unref(info);
                    continue;
                }
                let id = CStr::from_ptr(id).to_string_lossy().trim_end_matches(".desktop").to_owned();
                let name = CStr::from_ptr(g_app_info_get_display_name(info)).to_string_lossy().into_owned();
                let mut subtitle=String::new();
                let mut path=id.clone();
                let mut category=None;
                if g_type_check_instance_is_a(info,g_desktop_app_info_get_type())!=0 {
                    let mut desc=g_desktop_app_info_get_generic_name(info);
                    if desc.is_null() {desc=g_app_info_get_description(info);}
                    if !desc.is_null() {subtitle=CStr::from_ptr(desc).to_string_lossy().into_owned();}
                    let file=g_desktop_app_info_get_filename(info);
                    if !file.is_null() {path=CStr::from_ptr(file).to_string_lossy().into_owned();}
                    let raw=g_desktop_app_info_get_categories(info);
                    if !raw.is_null() {category=super::launcher::category(&CStr::from_ptr(raw).to_string_lossy());}
                }
                let mut icon_name = String::new();
                // GAppInfo owns the icon, but the serialized icon name belongs to us.
                let icon = g_app_info_get_icon(info);
                let raw = if icon.is_null() { ptr::null_mut() } else { g_icon_to_string(icon) };
                if !raw.is_null() {
                    icon_name = CStr::from_ptr(raw).to_string_lossy().into_owned();
                    g_free(raw.cast());
                }
                let app = Self { info, id, name, path, category, subtitle, icon_name, icon: OnceCell::new(), packaged: OnceCell::new() };
                if !app.is_shell() {
                    apps.push(app);
                }
            }
            g_list_free(list);
        }
        apps.push(Self {
            info: ptr::null_mut(), name: SHELL.into(), id: SHELL.into(), path: SHELL.into(),
            category: None, subtitle: String::new(), icon_name: String::new(), icon: OnceCell::new(), packaged: OnceCell::new(),
        });
        let mut keyed: Vec<_> = apps.into_iter().map(|a| (std::ffi::CString::new(a.name.to_lowercase()).unwrap_or_default(), a)).collect();
        // SAFETY: both are valid C strings.
        keyed.sort_by(|a, b| unsafe { libc::strcoll(a.0.as_ptr(), b.0.as_ptr()) }.cmp(&0));
        let apps: Vec<_> = keyed.into_iter().map(|(_, a)| a).collect();
        apps
    }

    pub fn find(apps: &[App], id: &str) -> Option<usize> {
        let id = if id == super::SETTINGS_ID { SHELL } else { id.trim_end_matches(".desktop") };
        if id.is_empty() {
            return None;
        }
        apps.iter().position(|a| a.id.eq_ignore_ascii_case(id))
            .or_else(|| apps.iter().position(|a| a.name.eq_ignore_ascii_case(id)))
    }

    #[cfg(test)]
    pub fn fixture(id: &str) -> Self {
        Self {
            info: ptr::null_mut(),
            name: id.to_owned(),
            id: id.to_owned(),
            path:format!("/apps/{id}.desktop"), category:None, subtitle:String::new(), icon_name:String::new(),
            icon: OnceCell::from(Icon::load(&super::settings::asset("rougarou.svg"))), packaged: OnceCell::new(),
        }
    }
}

fn sandboxed(path: &str) -> bool {
    path.contains("/flatpak/") && path.contains("/exports/share/applications/") || path.contains("/snap/") || path.contains("/snapd/desktop/applications/")
}

/// AppImages say so right after the start of the file.
fn appimage(program: &std::path::Path) -> bool {
    use std::io::Read;
    let mut head = [0; 10];
    program.is_absolute() && std::fs::File::open(program).and_then(|mut f| f.read_exact(&mut head)).is_ok() && head.starts_with(b"\x7fELF") && head.ends_with(b"AI")
}

#[test]
fn packaged_applications_are_told_from_installed_ones() {
    assert!(sandboxed("/var/lib/flatpak/exports/share/applications/a.desktop") && sandboxed("/var/lib/snapd/desktop/applications/a.desktop"));
    assert!(!sandboxed("/usr/share/applications/flatpak.desktop"));
    let dir = crate::dirs::Tree::new("appimage");
    let file = dir.join("app");
    std::fs::write(&file, b"\x7fELF\x02\x01\x01\0AI\x02").unwrap();
    assert!(appimage(&file) && !appimage(std::path::Path::new("/bin/sh")));
}

pub fn parse_command(text:&str) -> super::Result<Vec<String>> {
    let line = std::ffi::CString::new(text)?;
    let mut argv = ptr::null_mut();
    let mut count = 0;
    unsafe {
        if g_shell_parse_argv(line.as_ptr(),&mut count,&mut argv,ptr::null_mut()) == 0 {
            return Err("Enter a program and close any quotation marks".into());
        }
        let parts = std::slice::from_raw_parts(argv,count as usize).iter()
            .map(|arg| CStr::from_ptr(*arg).to_string_lossy().into_owned()).collect();
        g_strfreev(argv);
        Ok(parts)
    }
}

#[test]
fn command_entry_preserves_arguments_without_expansion() {
    assert_eq!(parse_command("app 'two words' \"$HOME\"").unwrap(), ["app","two words","$HOME"]);
    assert!(parse_command("app 'unclosed").is_err());
    assert!(parse_command("").is_err());
}
