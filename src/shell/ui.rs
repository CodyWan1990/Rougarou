use super::*;

pub fn page_size(panel: &str, size: (u32,u32)) -> usize {
    match panel {
        "launcher" if size.0 >= 560 && size.1 >= 380 => 8,
        _ => 7,
    }
}

#[derive(Clone)]
pub enum Action{
    /// A bar widget, by its id.
    Widget(String),
    /// A tray item, one of its submenus, or an entry of its menu.
    Tray(String), TrayMenu(String,i32), TrayClick(String,i32),
    /// An extra action from an application's desktop file.
    AppAction(usize,String),
    Commands(Vec<Value>), Clip(clipboard::Act),
    Tab(&'static str), Center(center::Act),
    Browse(&'static str,Option<usize>), LauncherToggle(&'static str), LauncherPin(usize), DismissMenu,
    PickProvider(&'static str),
    Provider(&'static str), Invoke(Option<usize>), Pin(String), Session(&'static str), Confirm(&'static str),
    Copy(String), Shortcut(usize), Field(usize),
    Run(String, Option<[u32; 3]>), Read(String, String), Back, Page(isize),
    Toggle(Radio),Open(&'static str),Close,Choose(usize),Launch(usize),Command(Value),Message(&'static str),Dismiss,
}
pub struct Hit{pub(super) x:i32,pub(super) y:i32,pub(super) w:i32,pub(super) h:i32,pub action:Action}
impl Hit{
    pub fn rect(&self)->draw::Rect{[self.x,self.y,self.w,self.h].map(f64::from)}
    pub fn contains(&self,x:i32,y:i32)->bool{x>=self.x && x<self.x+self.w && y>=self.y && y<self.y+self.h}
}
pub fn clock()->String{
    let mut buf=[0i8;128];
    unsafe{
        let time=libc::time(std::ptr::null_mut());
        let mut local=std::mem::zeroed();
        if libc::localtime_r(&time,&mut local).is_null(){return String::new()}
        libc::strftime(buf.as_mut_ptr(),buf.len(),c"%a  %b %d    %H:%M".as_ptr(),&local);
        std::ffi::CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
    }
}
pub fn is_settings(panel: &str) -> bool {
    matches!(panel, "settings" | "bar" | "themes" | "wallpapers" | "keyboard" | "media" | "power" | "notifications")
}

fn array(v:&Value)->&[Value]{v.as_array().map(Vec::as_slice).unwrap_or_default()}
fn initial(label: &str) -> String {
    label.chars().next().unwrap_or('?').to_uppercase().collect()
}

pub(super) fn window_name(w: &Value) -> String {
    ["title", "app_id"].iter()
        .find_map(|k| w[*k].as_str().filter(|s| !s.is_empty()))
        .map(str::to_owned)
        .unwrap_or_else(|| format!("Window {}", w["id"]))
}
pub(super) fn browser_rows(panel: &str, query: &str, browser: &[appearance::Choice]) -> Vec<(String, Action)> {
    let mut rows = Vec::new();
    if query.is_empty() {
        if panel == "themes" {
            rows.push(("Switch light / dark appearance".into(), Action::Message("theme-toggle")));
        } else if browser.is_empty() {
            rows.push(("Restore bundled wallpaper".into(), Action::Message("wallpaper-default")));
        } else {
            rows.push(("Choose a random wallpaper".into(), Action::Message("wallpaper-random")));
        }
    }
    for item in browser {
        if item.label.to_lowercase().contains(&query) {
            rows.push((item.label.clone(), Action::Run(item.command.clone(), item.swatches)));
        }
    }
    rows
}

pub(super) fn rows(panel:&str,query:&str,apps:&[App],state:&Value,menu:Option<&menu::Menu>,status:&Status)->Vec<(String,Action)>{
    let query=query.to_lowercase();
    let mut rows: Vec<(String, Action)> = vec![];
    match panel{
        "dmenu"=>if let Some(menu)=menu {
            for (i,item) in menu.items.iter().enumerate() {
                if item.to_lowercase().contains(&query) {
                    rows.push((item.clone(),Action::Choose(i)));
                }
            }
        },
        "confirm-session" => return status.context.clone(),
        "session" => return session::actions(status.direct),
        "launcher" => return launcher::results(&query, apps, state, status),
        "windows"=>for w in array(&state["windows"]){
            rows.push((window_name(w),Action::Command(json!({"cmd":"focus-window","id":w["id"]}))))
        },
        "settings" => {
            rows.extend([
                ("Appearance, themes and color palettes".into(), Action::Open("themes")),
                ("Wallpapers".into(), Action::Open("wallpapers")),
                ("Effects, shadows, blur and animations".into(), Action::Open("effects")),
                ("Dock and pinned applications".into(), Action::Open("dock")),
                ("Launcher".into(), Action::Open("launcher")),
                ("Compositor, input and layouts".into(), Action::Open("paw2")),
                ("Displays and monitors".into(), Action::Open("paw2-displays")),
                ("System, indicators and night light".into(), Action::Open("system")),
                ("Notifications".into(), Action::Open("notifications")),
                ("Top bar".into(), Action::Open("bar")),
                ("Control Center".into(),Action::Open("control-center")),
                ("Media player".into(), Action::Open("media")),
                ("Keyboard & Shortcuts · Keybinds".into(), Action::Open("paw2-shortcuts")),
                ("Keyboard backlight".into(), Action::Open("keyboard")),
                ("Power profiles".into(), Action::Open("power")),
                ("Show or hide dock".into(), Action::Message("dock-toggle")),
                ("Show or hide top bar".into(), Action::Message("bar-toggle")),
                ("Switch light / dark appearance".into(), Action::Message("theme-toggle")),
                ("Do Not Disturb".into(), Action::Message("notification-dnd-toggle")),
                ("On-screen indicators".into(), Action::Message("osd-toggle")),
                ("Reload settings from disk".into(), Action::Message("config-reload")),
            ]);
            rows.retain(|(name, _)| name.to_lowercase().contains(&query));
        }
        "themes" | "wallpapers" => return browser_rows(panel, &query, &status.browser),
        "notifications" => {
            let mode = if status.dnd { "On" } else { "Off" };
            rows.push((format!("Do Not Disturb    {mode}"), Action::Message("notification-dnd-toggle")));
            if !status.history.is_empty() {
                rows.push(("Clear history".into(), Action::Message("notification-clear-history")));
            }
            for n in &status.history {
                rows.push((format!("{}    {}", n.title, n.body), Action::Read(n.title.clone(), n.body.clone())));
            }
        }
        "bar" => rows.extend([
            ("Show or hide top bar".into(), Action::Message("bar-toggle")),
            ("Keep visible".into(), Action::Message("bar-auto-hide-set off")),
            ("Hide when pointer leaves".into(), Action::Message("bar-auto-hide-set on")),
            ("Hide on occupied workspaces".into(), Action::Message("bar-auto-hide-set smart")),
            ("Reserve space for the bar".into(), Action::Message("bar-reserve-toggle")),
            ("Use top layer".into(), Action::Message("bar-layer-set top")),
            ("Use overlay layer".into(), Action::Message("bar-layer-set overlay")),
        ]),
        "keyboard" => rows.extend([
            ("Increase keyboard backlight".into(), Action::Message("keyboard-backlight-up")),
            ("Decrease keyboard backlight".into(), Action::Message("keyboard-backlight-down")),
            ("Toggle keyboard backlight".into(), Action::Message("keyboard-backlight-toggle")),
            ("Set to 50%".into(), Action::Message("keyboard-backlight-set 50")),
            ("Set to 100%".into(), Action::Message("keyboard-backlight-set 100")),
        ]),
        "media" => rows.extend([
            ("Play or pause".into(), Action::Message("media toggle")),
            ("Previous track".into(), Action::Message("media previous")),
            ("Next track".into(), Action::Message("media next")),
            ("Stop playback".into(), Action::Message("media stop")),
            ("Previous player".into(), Action::Message("media previous-player")),
            ("Next player".into(), Action::Message("media next-player")),
        ]),
        "power" => rows.extend([
            (format!("Keep awake    {}", if status.caffeine { "On" } else { "Off" }), Action::Message("caffeine-toggle")),
            ("Toggle forced night light".into(), Action::Message("nightlight-force-toggle")),
            ("Power saver".into(), Action::Message("power-set power-saver")),
            ("Balanced".into(), Action::Message("power-set balanced")),
            ("Performance".into(), Action::Message("power-set performance")),
            ("Next available profile".into(), Action::Message("power-cycle next")),
        ]),
        _ => (),
    }
    rows
}

impl Shell{
    pub fn activate(&mut self,action:Action,output:Option<WlOutput>){
        match action{
            // Settings shows these itself.
            Action::Widget(_) | Action::Tray(_) | Action::Read(..) => (),
            Action::TrayMenu(id,entry) => self.tray.open(&id,entry),
            Action::TrayClick(id,entry) => self.tray.click(&id,entry),
            Action::AppAction(i,name) => if let Some(app)=self.apps.get(i) { app.launch_action(&name); },
            Action::Commands(list) => for cmd in list { self.control.action(cmd); },
            Action::Clip(act) => self.clip_act(act),
            Action::Tab(id) if center::tab(id).is_some() => self.switch_tab(id),
            Action::Tab(id) => self.open(id,"",output),
            Action::Center(act) => self.center_act(act),
            Action::Browse(view,category) => {
                self.query.clear();
                self.status.launcher.menu=None;
                self.status.launcher.view=view.into();
                self.status.launcher.category=category;
                self.selected=0;
                self.redraw();
            }
            Action::LauncherPin(i) => {
                let Some(app)=self.apps.get(i) else {return};
                let mut pins=self.settings.launcher_pins.clone();
                pins.retain(|id|App::find(&self.apps,id)!=Some(i));
                if pins.len()==self.settings.launcher_pins.len() {pins.push(format!("{}.desktop",app.id));}
                self.save_launcher("shell.launcher.pinned",pins.into());
            }
            Action::DismissMenu => {
                if let Some((_,old))=self.status.launcher.menu.take() { self.selected=old; }
                self.redraw();
            }
            Action::LauncherToggle(key) => {
                let old=if key=="shell.launcher.app_grid" {self.settings.launcher_grid} else {self.settings.launcher.sort_by_usage};
                self.save_launcher(key,(!old).into());
            }
            Action::PickProvider(prefix) | Action::Provider(prefix) => {
                self.status.launcher.menu=None;
                self.query = prefix.into();
                self.selected = 0;
                if prefix.starts_with("/wall") { self.status.browser = self.settings.browse("wallpapers"); }
                self.redraw();
            }
            Action::Pin(id) => {
                let pins = dock::toggle_pin(&self.settings.docks.base.pinned,&id);
                self.close();
                match settings::save(&[("dock.pinned",toml::Value::from(pins))]) {
                    Ok(()) => {self.message("config-reload");}
                    Err(e) => self.notify("Dock".into(),e.to_string()),
                }
            }
            Action::Session(id) => if let Err(e)=self.confirm_session(id) {self.notify("Session".into(),e.to_string());},
            Action::Confirm(id) => self.finish_session(id),
            Action::Copy(text) => match self.copy_selection(selection::Offer::Text(text).into()) {
                Ok(()) => self.close(),
                Err(err) => self.notify("Clipboard".into(),err.to_string()),
            },
            Action::Field(index) => self.edit_field(index),
            Action::Shortcut(index) => self.edit_shortcut(index),
            Action::Open(page) if self.panel.as_deref() == Some("launcher")
                && self.query.split_whitespace().next().is_some_and(|p|p.eq_ignore_ascii_case("/settings")) => self.open_preferences(page),
            Action::Open(page @ ("paw2-shortcuts"|"paw2-displays")) => self.open_preferences(page),
            Action::Open(page) if self.panel.as_deref().and_then(center::tab).is_some()
                && center::tab(page).is_some() && self.panel.as_deref()!=Some(page) => self.switch_tab(page),
            Action::Open(name)=>if self.panel.as_deref()==Some(name){self.close()}else{self.open(name,"",output)},
            Action::Close=>self.close(),
            Action::Back => {
                let target = match self.panel.as_deref() {
                    Some("settings") => "control-center",
                    _ => "settings",
                };
                self.open(target, "", output);
            }
            Action::Page(n) => self.scroll_panel(n),
            Action::Toggle(radio) => self.request_radio(radio, Request::Toggle, None),
            Action::Choose(index)=>{
                if let Some((_,mut stream))=self.menu.take(){
                    let _=write!(stream,"{index}");
                }
                self.close();
            }
            Action::Launch(i)=>{
                let track=self.panel.as_deref()==Some("launcher") && self.settings.launcher.track_usage;
                self.close();
                if self.launch(i) && track && let Some(app)=self.apps.get(i) { launcher::record("Applications",&app.path); }
            },
            Action::Command(cmd)=>{self.close();self.control.action(cmd)},
            Action::Run(cmd, _) => {
                let result = self.message(&cmd);
                if result.starts_with("error:") { self.notify("Appearance".into(), result); }
                else if self.panel.as_deref()==Some("launcher") && let Some(path)=cmd.strip_prefix("wallpaper-set ") {
                    if self.settings.launcher.track_usage {launcher::record("Wallpaper",path);}
                    self.close();
                }
            }
            Action::Message(cmd)=>self.command(cmd,output),
            Action::Invoke(index)=>if !self.invoke_notice(index) { self.dismiss(); },
            Action::Dismiss=>self.dismiss(),
        }
    }
    pub fn scroll_panel(&mut self, pages: isize) {
        let Some(panel) = self.panel.as_deref() else { return };
        let menu = self.menu.as_ref().map(|(menu, _)| menu);
        let count = rows(panel, &self.query, &self.apps, &self.snapshot, menu, &self.status).len();
        let size = self.surfaces.iter().find(|s|s.kind==Kind::Panel).map_or((0,0),|s|s.size);
        let per_page = page_size(panel,size);
        let last_page = count.saturating_sub(1) / per_page;
        let page = (self.selected / per_page).saturating_add_signed(pages).min(last_page);
        if page != self.selected / per_page {
            self.selected = (page * per_page + self.selected % per_page).min(count.saturating_sub(1));
            self.redraw();
        }
    }

    pub fn key(&mut self,key:xkb::Keysym,text:String){
        if self.capture.preview.is_some() { self.capture_key(key); return; }
        let Some(panel)=self.panel.as_deref() else{return};
        if center::tab(panel).is_some() { return self.center_key(key, text); }
        if panel == "clipboard" { return self.clip_key(key, text); }
        let choices=rows(panel,&self.query,&self.apps,&self.snapshot,self.menu.as_ref().map(|(menu,_)|menu),&self.status);
        match key{
            xkb::Keysym::Escape if panel=="launcher" && self.status.launcher.menu.is_some()=>self.activate(Action::DismissMenu,None),
            xkb::Keysym::Escape=>self.close(),
            xkb::Keysym::Return|xkb::Keysym::KP_Enter if panel=="launcher" && self.status.launcher.menu.is_none()
                && self.keys.as_ref().is_some_and(|k|k.mod_name_is_active(xkb::MOD_NAME_SHIFT,xkb::STATE_MODS_EFFECTIVE))
                && let Some((_,Action::Launch(i)))=choices.get(self.selected) => self.app_menu(*i),
            xkb::Keysym::Left | xkb::Keysym::Right | xkb::Keysym::Up | xkb::Keysym::Down
                if panel=="launcher" && self.settings.launcher_grid &&
                self.surfaces.iter().any(|s|s.kind==Kind::Panel && page_size(panel,s.size)==8) &&
                launcher::grid(&self.query,&choices) => {
                let delta = match key { xkb::Keysym::Up => -4, xkb::Keysym::Down => 4, xkb::Keysym::Left => -1, _=>1 };
                self.selected=self.selected.saturating_add_signed(delta).min(choices.len().saturating_sub(1));
            }
            xkb::Keysym::Page_Up => self.scroll_panel(-1),
            xkb::Keysym::Page_Down => self.scroll_panel(1),
            xkb::Keysym::Up|xkb::Keysym::ISO_Left_Tab=>self.selected=self.selected.checked_sub(1).unwrap_or(choices.len().saturating_sub(1)),
            xkb::Keysym::Down|xkb::Keysym::Tab=>self.selected=(self.selected+1)%choices.len().max(1),
            xkb::Keysym::Return|xkb::Keysym::KP_Enter=>if let Some((_,action))=choices.get(self.selected){self.activate(action.clone(),None)},
            _ if panel=="launcher" && self.status.launcher.menu.is_some()=>return,
            xkb::Keysym::BackSpace if self.query.is_empty() && is_settings(panel) => self.activate(Action::Back, None),
            xkb::Keysym::BackSpace=>{self.query.pop();self.selected=0},
            _ if matches!(panel,"launcher"|"settings"|"dmenu"|"themes"|"wallpapers") && !text.chars().any(char::is_control) && self.query.len()<256=>{
                self.query.push_str(&text);self.selected=0;
                if panel=="launcher" && self.query.eq_ignore_ascii_case("/wall") { self.status.browser=self.settings.browse("wallpapers"); }
            }
            _=>()
        }
        self.redraw();
    }
}
// Code points from the shell's bundled Tabler font.
pub(super) fn symbol(action: &Action) -> Option<char> {
    Some(match action {
        Action::Toggle(Radio::Wifi) => '\u{eb52}',
        Action::Toggle(Radio::Bluetooth) => '\u{ea37}',
        Action::Open("sound") | Action::Message("volume-up") => '\u{eb51}',
        Action::Open("control-center") => '\u{ea03}',
        Action::Open("launcher") => '\u{eb1c}',
        Action::Open("calendar") => '\u{ea53}',
        Action::Open("themes") => '\u{eb01}',
        Action::Open("wallpapers") => '\u{eb0a}',
        Action::Open("notifications") => '\u{ea35}',
        Action::Open("effects") => '\u{eaf8}',
        Action::Open("paw2") => '\u{eb2d}',
        Action::Open("paw2-displays") => '\u{ea87}',
        Action::Open("system") => '\u{eb20}',
        Action::Open("dock") | Action::Message("dock-toggle") => '\u{ead8}',
        Action::Message("osd-toggle") => '\u{eb51}',
        Action::Message("bar-toggle") | Action::Open("bar") => '\u{ead7}',
        Action::Open("media") => '\u{ea8b}',
        Action::Open("paw2-shortcuts") | Action::Open("keyboard") => '\u{ebd6}',
        Action::Open("session") | Action::Open("power") => '\u{ea38}',
        Action::Message("theme-toggle") => '\u{eaf8}',
        Action::Message("wallpaper-random") => '\u{f000}',
        Action::Message("config-reload") => '\u{f3ae}',
        Action::Message("notification-clear-history") => '\u{eb41}',
        Action::Message("media previous") => '\u{ed48}',
        Action::Message("media next") => '\u{ed49}',
        Action::Message("media stop") => '\u{ed4a}',
        Action::Message("media previous-player") => '\u{ed4c}',
        Action::Message("media next-player") => '\u{ed4b}',
        Action::Message("power-set power-saver") => '\u{ed4f}',
        Action::Message("power-set performance") => '\u{ea38}',
        Action::Message("power-set balanced") => '\u{eab1}',
        Action::Message("power-cycle next") => '\u{f3ae}',
        Action::Message("keyboard-backlight-up") => '\u{eb7e}',
        Action::Message("keyboard-backlight-down") => '\u{eb7d}',
        Action::Message("keyboard-backlight-toggle") => '\u{ebd6}',
        Action::Open("windows") => '\u{eb2d}',
        Action::Open("settings") => '\u{eb20}',
        Action::Message("notification-dnd-toggle") => '\u{ece9}',
        Action::Message("caffeine-toggle") => '\u{ef0e}',
        Action::Message("nightlight-toggle") => '\u{eaf8}',
        Action::Message("volume-down") => '\u{eb4f}',
        Action::Message("volume-mute") => '\u{eb50}',
        Action::Message("mic-mute") => '\u{eaf0}',
        Action::Message("brightness-up") => '\u{eb7e}',
        Action::Message("brightness-down") => '\u{eb7d}',
        Action::Message("media toggle") => '\u{ed46}',
        Action::Command(v) if v["cmd"] == "toggle-overview" => '\u{edba}',
        Action::Command(v) if v["cmd"] == "cycle-keyboard-layout" => '\u{ebd6}',
        Action::Command(v) if v["cmd"] == "set-layout" => '\u{ead8}',
        _ => return None,
    })
}

pub(super) fn current(action: &Action, label: &str, settings: &Settings, status: &Status) -> bool {
    match action {
        Action::Message("bar-layer-set overlay") => settings.bar_overlay,
        Action::Message("bar-layer-set top") => !settings.bar_overlay,
        Action::Message("bar-auto-hide-set on") => settings.bar_hide == settings::AutoHide::On,
        Action::Message("bar-auto-hide-set smart") => settings.bar_hide == settings::AutoHide::Smart,
        Action::Message("bar-auto-hide-set off") => settings.bar_hide == settings::AutoHide::Off,
        Action::Message("bar-reserve-toggle") => settings.bar_reserve,
        Action::Run(cmd, _) if cmd.starts_with("color-scheme-set ") => settings.palette_name == label,
        Action::Run(cmd, _) if cmd.starts_with("wallpaper-set ") => settings.wallpaper.as_deref()
            .is_some_and(|p| p.to_str() == cmd.strip_prefix("wallpaper-set ")),
        Action::Message(cmd) if cmd.starts_with("power-set ") =>
            cmd.strip_prefix("power-set ") == Some(status.devices[devices::Panel::Power as usize].as_str()),
        _ => false,
    }
}

fn meter(c: &Canvas, x: i32, y: i32, width: i32, value: i32, track: u32, fill: u32) {
    if width < 4 { return; }
    c.rect(x, y, width, 4, 2, track);
    let progress = width * value.clamp(0, 100) / 100;
    if progress > 0 {
        c.rect(x, y, progress.max(4), 4, 2, fill);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw(c:&Canvas,kind:Kind,settings:&Settings,state:&Value,apps:&[App],panel:Option<&str>,query:&str,selected:usize,toast:Option<&(String,String,Instant)>,menu:Option<&menu::Menu>,status:&Status,hits:&mut Vec<Hit>){
    let (bg,fg,muted,tile,accent)=if settings.light{(0xfaf4f6ff,0xff182039,0xff535f77,0xffe2e7f6,0xffb3ccff)}else{(0xf8191c2b,0xfff2f5ff,0xffaab3ce,0xff30354b,0xff99d9d4)};
    let bg = settings.color("mSurface", bg);
    let fg = settings.color("mOnSurface", fg);
    let muted = settings.color("mOnSurfaceVariant", muted);
    let tile = settings.color("mSurfaceVariant", tile);
    let accent = settings.color("mPrimary", accent);
    let windows = array(&state["windows"]);
    let mut button = |x, y, w, h, label: &str, active, action: Action| {
        c.rect(x, y, w, h, 10, if active { accent } else { tile });
        let text_color = if active { settings.color("mOnPrimary", 0xff14243a) } else { fg };
        let mut inset = 10;
        if kind == Kind::Panel {
            if w >= 194 && let Some(glyph) = symbol(&action)
                && c.symbol(glyph, x + 23, y + h / 2, if active { text_color } else { accent })
            {
                inset = 43;
            }
            let app = match &action {
                Action::Launch(i) => apps.get(*i),
                Action::Command(cmd) if cmd["cmd"] == "focus-window" => windows.iter()
                    .find(|win| win["id"] == cmd["id"])
                    .and_then(|win| App::find(apps, win["app_id"].as_str()?))
                    .and_then(|i| apps.get(i)),
                _ => None,
            };
            if let Some(app) = app {
                if let Some(icon) = app.icon() {
                    c.icon(icon, x + 10, y + 7, 26, 1.);
                } else {
                    c.rect(x + 10, y + 7, 26, 26, 7, bg);
                    c.text(x + 17, y + 11, 18, &initial(&app.name), fg);
                }
                inset = 48;
            }
        }
        let mut right = 6;
        if let Action::Run(_, Some(colors)) = &action {
            for (i, color) in colors.iter().enumerate() {
                let px = x + w - 70 + 20 * i as i32;
                c.rect(px, y+h/2-9, 18, 18, 9, bg);
                c.rect(px+2, y+h/2-7, 14, 14, 7, *color);
            }
            right = 78;
        }
        c.text(x + inset, y + (h-18)/2, w-inset-right, label, text_color);
        hits.push(Hit { x, y, w, h, action });
    };


    match kind{
        Kind::Background=>{
            c.rect(0,0,c.w,c.h,0,0xff1c243c);
            if !settings.wallpaper.as_ref().is_some_and(|p|c.wallpaper(p)){
                c.wallpaper(&settings::asset("paw2-default-bg.png"));
            }
        }
        Kind::Bar | Kind::Dock => (),
        Kind::Panel=>{
            let panel=panel.unwrap_or("");
            c.rect(0,0,c.w,c.h,22,bg);
            let per_page = page_size(panel,(c.w as u32,c.h as u32));
            if panel == "launcher" && per_page == 8 {
                launcher::draw(c,settings,apps,state,status,query,selected,hits,[bg,fg,muted,tile,accent]);
                return;
            }
            let title=match panel{
                "session"=>"Session", "confirm-session"=>"Confirm session action",
                "themes"=>"Search themes and palettes", "wallpapers"=>"Search wallpapers",
                "bar"=>"Top bar","dmenu"=>menu.map_or("Choose",|m|m.prompt.as_str()),"settings"=>"Search desktop settings","launcher"=>"Search apps    /calc    /emo    /win    /wall    /settings","windows"=>"Windows",_=>""};
            let left = if is_settings(panel) {
                button(16, 12, 38, 34, "‹", false, Action::Back);
                66
            } else { 24 };
            if let Some(device) = devices::Panel::for_panel(panel) {
                let value = &status.devices[device as usize];
                c.text(left, 10, c.w - left - 68, device.title(), fg);
                c.text(left, 31, c.w - left - 68, if value.is_empty() { "Checking…" } else { value }, accent);
            } else {
                c.text(left,21,c.w-left-68,if query.is_empty(){title}else{query},fg);
            }
            button(c.w-54,12,38,34,"×",false,Action::Close);
            let list=rows(panel,query,apps,state,menu,status);
            if panel == "wallpapers" && status.browser.is_empty() && query.is_empty() {
                c.text(26, 125, c.w - 52, "No images in the wallpaper folder", muted);
            }
            if list.is_empty(){c.text(24,84,c.w-48,"No results",muted)}
            let pages = list.len().div_ceil(per_page);
            if pages > 1 {
                let counter = format!("{} / {pages}", selected / per_page + 1);
                button(c.w - 145, c.h - 32, 33, 26, "‹", false, Action::Page(-1));
                c.text(c.w - 104, c.h - 28, 53, &counter, muted);
                button(c.w - 49, c.h - 32, 33, 26, "›", false, Action::Page(1));
            }
            for (i, (label, action)) in list.into_iter().enumerate().skip(selected/per_page*per_page).take(per_page) {
                let current = current(&action, &label, settings, status);
                let label = if current { format!("✓   {label}") } else { label };
                let stride = ((c.h - 92) / 7).clamp(24, 45);
                button(16, 60 + (i % per_page) as i32 * stride, c.w - 32, stride - 5, &label, i == selected, action);
            }
            let hint = if pages > 1 {
                if c.w < 440 { "Enter  Select    Esc  Close" } else { "↑ ↓   Move     Enter   Select     Esc   Close" }
            } else if c.w < 440 {
                "Arrows   Move    Enter   Select    Esc   Close"
            } else {
                "↑ ↓   Navigate       Enter   Select       Esc   Close"
            };
            c.text(24, c.h-29, c.w - if pages > 1 { 176 } else { 42 }, hint, muted);
        }
        Kind::Osd => {
            if let Some((device, level, _)) = status.osd {
                c.rect(0, 0, c.w, c.h, 18, bg);
                c.text(18, 13, c.w - 110, device.label(), fg);
                c.text(c.w - 74, 13, 68, &level.label(), accent);
                meter(c, 18, 46, c.w - 36, level.percent, tile, if level.muted { muted } else { accent });
            }
        }
        Kind::Toast=>{
            if let Some((title,body,_))=toast{
                c.rect(0,0,c.w,c.h,16,bg);
                c.text(18,15,c.w-72,title,fg);
                button(c.w-43,8,34,29,"×",false,Action::Dismiss);
                c.text(18,44,c.w-36,body,muted);
                if !status.actions.is_empty() && c.h>=120 {
                    let slot=(c.w-24)/status.actions.len() as i32;
                    for (i,label) in status.actions.iter().enumerate() {
                        button(12+i as i32*slot,80,slot-5,32,label,false,Action::Invoke(Some(i)));
                    }
                }
                hits.push(Hit{x:0,y:0,w:c.w-46,h:76,action:Action::Invoke(None)});
            }
        }
    }
}

#[test]
fn filtered_menu_returns_original_index() {
    let menu = menu::Menu {
        prompt: "Choose".into(),
        items: vec!["first".into(), "Second".into(), "third".into()],
    };
    let results = rows("dmenu", "SEC", &[], &Value::Null, Some(&menu), &Status::default());
    assert_eq!(results.len(), 1);
    assert!(matches!(results[0].1, Action::Choose(1)));
}

#[test]
fn desktop_surfaces_paint_without_a_display() {
    let settings = Settings::from_values(&toml::from_str("theme.builtin='Tokyo-Night'").unwrap()).unwrap();
    let toast = ("Ready".into(), "Desktop".into(), Instant::now());
    for (kind,w,h) in [(Kind::Background,640,360), (Kind::Panel,480,408), (Kind::Toast,340,84)] {
        let mut pixels = vec![0; (w*h*4) as usize];
        let mut hits = Vec::new();
        Canvas::paint(&mut pixels,w,h,1,|canvas| {
            draw(canvas, kind,&settings,&Value::Null,&[],Some("bar"),"",0,Some(&toast),None,&Status::default(),&mut hits);
        });
        assert!(pixels.chunks_exact(4).any(|p|p[3] != 0));
        if kind == Kind::Background {
            assert!(pixels.chunks_exact(4).any(|p|p != 0xff1c243cu32.to_ne_bytes()));
        } else {
            assert!(!hits.is_empty());
        }
    }
}

#[test]
fn icon_buttons_keep_their_targets_after_paging_and_dock_resizing() {
    let apps: Vec<_> = (0..9).map(|i| App::fixture(&format!("app{i}"))).collect();
    let settings = Settings::from_values(&toml::from_str("dock.pinned=['app8']").unwrap()).unwrap();
    let state = json!({"windows":[{"app_id":"app8","id":42,"focused":true,"output":"DP-1"}]});
    let place = dock::place(&settings, "DP-1", 1, 0.);
    for (kind, width, height, x, y) in [
        (Kind::Panel, 480, 408, 39, 125),
        (Kind::Dock, place.size.0 as i32, place.size.1 as i32, (place.body[0] + 22.) as i32, (place.body[1] + 22.) as i32),
    ] {
        let mut hits = vec![];
        let mut pixels = vec![0; (width * height * 4) as usize];
        Canvas::paint(&mut pixels, width, height, 1, |c| if kind == Kind::Dock {
            dock::Dock { output: "DP-1", settings: &settings, windows: array(&state["windows"]), apps: &apps, pointer: None }
                .draw(c, &place, &mut Default::default(), &mut hits);
        } else {
            draw(c, kind, &settings, &state, &apps, Some("launcher"), "", 8, None, None, &Status::default(), &mut hits);
        });
        let hit = hits.iter().find(|hit| hit.contains(x, y)).unwrap();
        let colors = (x - 9..x + 9).map(|column| {
            let offset = ((y * width + column) * 4) as usize;
            &pixels[offset..offset+4]
        }).collect::<std::collections::HashSet<_>>();
        assert!(colors.len() > 2, "expected icon detail for {kind:?}");
        if kind == Kind::Panel {
            assert!(matches!(hit.action, Action::Launch(8)));
        } else {
            assert!(matches!(&hit.action, Action::Command(v) if v["id"] == 42 && v["cmd"] == "minimize-window"));
            assert_eq!(hits.len(), 1);
        }
    }
}

#[test]
fn private_window_labels_use_only_the_public_id() {
    let w = json!({"id":42, "title":"", "app_id":""});
    assert_eq!(window_name(&w), "Window 42");
    let w = json!({"id":43, "title":"Editor", "app_id":"example"});
    assert_eq!(window_name(&w), "Editor");
}

#[test]
fn status_controls_fit_across_bar_widths() {
    let state = json!({"outputs":[{"name":"DP-1","layout":"scrolling","active":0,"occupied":vec![true;9]}]});
    for w in [160, 320, 421, 640, 641, 960, 1280, 1698] {
        let (hits, _) = bar::paint("", &state, &Status::default(), w);
        let mut widgets: Vec<_> = hits.iter().filter(|h| matches!(h.action, Action::Widget(_))).collect();
        widgets.sort_by_key(|h| h.x);
        assert!(hits.iter().all(|h| h.x >= 0 && h.x + h.w <= w));
        // Hover pills of neighbours without a capsule may touch, but the centre never loses its clock.
        if w > 640 {
            let clock = hits.iter().find(|h| h.contains(w / 2, 15)).unwrap();
            assert!(matches!(&clock.action, Action::Widget(id) if id == "clock"), "width {w}");
        }
    }
}

#[test]
fn osd_level_fills_the_requested_fraction() {
    let settings = Settings::from_values(&toml::Value::Table(Default::default())).unwrap();
    let mut status = Status::default();
    status.osd = Some((Device::Speakers, Level { percent: 50, muted: false }, Instant::now()));
    let mut pixels = vec![0; 304*70*4];
    Canvas::paint(&mut pixels, 304, 70, 1, |canvas| {
        draw(canvas, Kind::Osd, &settings, &Value::Null, &[], None, "", 0,
            None, None, &status, &mut vec![]);
    });
    let sample = |x: usize| &pixels[(48*304+x)*4..(48*304+x+1)*4];
    assert_eq!(sample(100), 0xff99d9d4u32.to_ne_bytes());
    assert_eq!(sample(200), 0xff30354bu32.to_ne_bytes());
}

#[test]
fn settings_panels_have_non_overlapping_controls_and_searchable_rows() {
    let settings = Settings::from_values(&toml::from_str("theme.builtin='Tokyo-Night'").unwrap()).unwrap();
    let mut status = Status::default();
    status.remember("Build finished", "All checks passed.");
    status.remember("Calendar", "Design review in 15 minutes");
    status.devices = ["balanced".into(), "50%".into(), "Music   Artist — Title".into()];
    status.browser = settings.browse("themes");
    for panel in ["settings", "themes", "keyboard", "bar", "wallpapers"] {
        if panel == "wallpapers" { status.browser.clear(); }
        for (width, height) in [(480,408), (360,325)] {
            let mut data = vec![0; (width * height * 4) as usize];
            let mut hits = Vec::new();
            Canvas::paint(&mut data, width, height, 1, |c| {
                draw(c, Kind::Panel, &settings, &Value::Null, &[], Some(panel), "",
                    0, None, None, &status, &mut hits);
            });
            assert!(hits.iter().any(|h| matches!(h.action, Action::Close)));
            assert!(hits.iter().any(|h| matches!(h.action, Action::Back | Action::Open("notifications"))));
            for (i, a) in hits.iter().enumerate() {
                assert!(a.x >= 0 && a.y >= 0 && a.x + a.w <= width && a.y + a.h <= height);
                for b in &hits[..i] {
                    assert!(a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y,
                        "overlapping controls on {panel} at {width}");
                }
            }
        }
    }
    let result = rows("settings", "POWER", &[], &Value::Null, None, &status);
    assert!(matches!(result.as_slice(), [(_, Action::Open("power"))]));
}

#[test]
fn launcher_providers_and_app_targets_fit_both_search_positions() {
    let apps: Vec<_> = (0..9).map(|i| App::fixture(&format!("Application {i}"))).collect();
    let mut settings = Settings::from_values(&toml::Value::Table(Default::default())).unwrap();
    settings.launcher_simple = false;
    for (width,height,grid,bottom,selected) in [(760,500,true,false,0),(560,380,false,true,8)] {
        settings.launcher_grid = grid;
        settings.search_bottom = bottom;
        let mut hits = vec![];
        let mut data = vec![0; (width * height * 4) as usize];
        Canvas::paint(&mut data, width, height, 1, |c| {
            draw(c, Kind::Panel, &settings, &Value::Null, &apps, Some("launcher"), "", selected, None, None, &Status::default(), &mut hits);
        });
        assert_eq!(hits.iter().filter(|h| matches!(h.action,Action::Launch(_))).count(),if selected==0 {8} else {1});
        assert!(hits.iter().any(|h| matches!(h.action, Action::Provider("/settings "))));
        assert!(hits.iter().any(|h| matches!(h.action, Action::Launch(i) if i == selected)));
        for (i,a) in hits.iter().enumerate() {
            assert!(a.x >= 0 && a.y >= 0 && a.x+a.w <= width && a.y+a.h <= height);
            for b in &hits[..i] {
                assert!(a.x+a.w <= b.x || b.x+b.w <= a.x || a.y+a.h <= b.y || b.y+b.h <= a.y);
            }
        }
    }
}
