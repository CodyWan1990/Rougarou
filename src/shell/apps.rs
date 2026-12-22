use super::{draw::Icon, icons};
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
    fn g_app_info_get_icon(app: Ptr) -> Ptr;
    fn g_icon_to_string(icon: Ptr) -> *mut c_char;
    fn g_shell_parse_argv(line:*const c_char,argc:*mut i32,argv:*mut *mut *mut c_char,error:*mut Ptr)->i32;
    fn g_strfreev(argv:*mut *mut c_char);
    fn g_free(data: Ptr);
    fn g_app_info_should_show(app: Ptr) -> i32;
    fn g_app_info_launch(app: Ptr, files: Ptr, context: Ptr, error: *mut Ptr) -> i32;
    fn g_object_unref(o: Ptr);
    fn g_list_free(list: *mut List);
}

pub struct App {
    info: Ptr,
    pub name: String,
    pub id: String,
    pub path: String,
    pub subtitle:String,
    pub category: Option<usize>,
    icon: OnceCell<Option<Icon>>,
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
            let mut name = String::new();
            // GAppInfo owns the icon, but the serialized icon name belongs to us.
            unsafe {
                let icon = g_app_info_get_icon(self.info);
                if !icon.is_null() {
                    let raw = g_icon_to_string(icon);
                    if !raw.is_null() {
                        name = CStr::from_ptr(raw).to_string_lossy().into_owned();
                        g_free(raw.cast());
                    }
                }
            }
            icons::load(&name, &self.id)
        }).as_ref()
    }

    pub fn launch(&self) -> bool {
        if unsafe { g_app_info_launch(self.info, ptr::null_mut(), ptr::null_mut(), ptr::null_mut()) } == 0 {
            tracing::warn!(app=self.id, "could not launch application");
            return false;
        }
        true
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
                let app = Self { info, id, name, path, category, subtitle, icon: OnceCell::new() };
                if app.id != "paw2-shell" {
                    apps.push(app);
                }
            }
            g_list_free(list);
        }
        apps.sort_by_cached_key(|a| a.name.to_lowercase());
        apps
    }

    pub fn find(apps: &[App], id: &str) -> Option<usize> {
        let id = id.trim_end_matches(".desktop");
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
            path:format!("/apps/{id}.desktop"), category:None, subtitle:String::new(),
            icon: OnceCell::from(Icon::load(&super::settings::asset("paw2.svg"))),
        }
    }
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
