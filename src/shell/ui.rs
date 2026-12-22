use super::*;

pub fn page_size(panel: &str, size: (u32,u32)) -> usize {
    match panel {
        "control-center" => 10,
        "launcher" if size.0 >= 560 && size.1 >= 380 => 8,
        _ => 7,
    }
}

#[derive(Clone)]
pub enum Action{
    Tab(&'static str), Slider(usize),
    Provider(&'static str), Invoke(Option<usize>), Pin(String), Session(&'static str), Confirm(&'static str),
    Copy(String), Shortcut(usize), Field(usize),
    Run(String, Option<[u32; 3]>), Read(String, String), Back, Page(isize),
    Toggle(Radio),Month(i32),Open(&'static str),Close,Choose(usize),Launch(usize),Command(Value),Message(&'static str),Dismiss,
}
pub struct Hit{pub(super) x:i32,pub(super) y:i32,pub(super) w:i32,pub(super) h:i32,pub action:Action}
impl Hit{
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
    matches!(panel, "settings" | "bar" | "themes" | "wallpapers" | "keyboard" | "media" | "power" | "notifications" | "notice")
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
        "dock-context" | "confirm-session" => return status.context.clone(),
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
            for (title, body) in &status.history {
                rows.push((format!("{title}    {body}"), Action::Read(title.clone(), body.clone())));
            }
        }
        "notice" => rows.push(("Back to notifications".into(), Action::Open("notifications"))),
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
        "network" | "bluetooth" => {
            let radio=if panel=="network" {Radio::Wifi} else {Radio::Bluetooth};
            let i=radio as usize;
            let state=if status.switching[i] {"Changing…"} else {match status.radios[i] {
                Some(true)=>"On",Some(false)=>"Off",None=>"Unavailable",
            }};
            rows.push((format!("{}    {state}",radio.name()),Action::Toggle(radio)));
        }
        "monitor" => rows.extend([
            ("Increase brightness".into(),Action::Message("brightness-up")),
            ("Decrease brightness".into(),Action::Message("brightness-down")),
            ("Toggle night light".into(),Action::Message("nightlight-force-toggle")),
            ("Display settings".into(),Action::Open("paw2-displays")),
        ]),
        "system" => rows.extend([
            ("Keep awake".into(),Action::Message("caffeine-toggle")),
            ("Desktop settings".into(),Action::Open("settings")),
            ("Session actions".into(),Action::Open("session")),
        ]),
        "sound"=>rows.extend([
            ("Volume up".into(),Action::Message("volume-up")),
            ("Volume down".into(),Action::Message("volume-down")),
            ("Mute speakers".into(),Action::Message("volume-mute")),
            ("Mute microphone".into(),Action::Message("mic-mute")),
            ("Brightness up".into(),Action::Message("brightness-up")),
            ("Brightness down".into(),Action::Message("brightness-down")),
            ("Play or pause".into(),Action::Message("media toggle")),
        ]),
        _=>rows.extend([
            ("Sound & brightness".into(), Action::Open("sound")),
            ("Calendar".into(), Action::Open("calendar")),
            ("Wi-Fi".into(), Action::Toggle(Radio::Wifi)),
            ("Bluetooth".into(), Action::Toggle(Radio::Bluetooth)),
            ("Switch windows".into(),Action::Open("windows")),
            ("Workspace overview".into(),Action::Command(json!({"cmd":"toggle-overview"}))),
            ("Next keyboard layout".into(),Action::Command(json!({"cmd":"cycle-keyboard-layout"}))),
            ("Next tiling layout".into(),Action::Command(json!({"cmd":"set-layout"}))),
            ("Toggle Do Not Disturb".into(),Action::Message("notification-dnd-toggle")),
            ("Desktop settings".into(),Action::Open("settings")),
        ])
    }
    rows
}

impl Shell{
    pub fn activate(&mut self,action:Action,output:Option<WlOutput>){
        match action{
            Action::Tab(id) if center::tab(id).is_some() => self.switch_tab(id),
            Action::Tab(id) => self.open(id,"",output),
            Action::Slider(_) => (),
            Action::Provider(prefix) => {
                self.query = prefix.into();
                self.selected = 0;
                if prefix.starts_with("/wall") { self.status.browser = self.settings.browse("wallpapers"); }
                self.redraw();
            }
            Action::Pin(id) => {
                let pins = dock::toggle_pin(&self.settings.pinned,&id);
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
                    Some("notice") => "notifications",
                    _ => "settings",
                };
                self.open(target, "", output);
            }
            Action::Page(n) => self.scroll_panel(n),
            Action::Toggle(radio) => self.request_radio(radio, Request::Toggle, None),
            Action::Month(step) => {
                self.status.month = if step == 0 { 0 } else { (self.status.month + step).clamp(-1200, 1200) };
                self.redraw();
            }
            Action::Choose(index)=>{
                if let Some((_,mut stream))=self.menu.take(){
                    let _=write!(stream,"{index}");
                }
                self.close();
            }
            Action::Launch(i)=>{self.close();if let Some(app)=self.apps.get(i){app.launch()}},
            Action::Command(cmd)=>{self.close();self.control.action(cmd)},
            Action::Read(title, body) => {
                self.open("notice", "", output);
                self.status.detail = Some((title, body));
            }
            Action::Run(cmd, _) => {
                let result = self.message(&cmd);
                if result.starts_with("error:") { self.notify("Appearance".into(), result); }
            }
            Action::Message(cmd)=>{
                if let Some(panel) = cmd.split_whitespace().next().and_then(devices::Panel::for_command) {
                    self.request_device(panel, cmd, None);
                    return;
                }
                let result=self.message(cmd);
                if result.starts_with("error:"){self.notify("Settings".into(),result)}
            }
            Action::Invoke(index)=>if !self.invoke_notice(index) { self.dismiss(); },
            Action::Dismiss=>self.dismiss(),
        }
    }
    pub fn scroll_panel(&mut self, pages: isize) {
        let Some(panel) = self.panel.as_deref() else { return };
        if panel == "calendar" {
            self.activate(Action::Month(pages.signum() as i32), None);
            return;
        }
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
        if matches!(key,xkb::Keysym::Tab|xkb::Keysym::ISO_Left_Tab)
            && self.surfaces.iter().any(|s|s.kind==Kind::Panel && center::wide(s.size.0 as i32,s.size.1 as i32))
            && let Some(next)=center::cycle(panel,key==xkb::Keysym::ISO_Left_Tab,&self.settings) {
            self.switch_tab(next);
            return;
        }
        if panel == "calendar" {
            match key {
                xkb::Keysym::Left | xkb::Keysym::Page_Up => self.activate(Action::Month(-1), None),
                xkb::Keysym::Right | xkb::Keysym::Page_Down => self.activate(Action::Month(1), None),
                xkb::Keysym::Home => self.activate(Action::Month(0), None),
                xkb::Keysym::Escape => self.close(),
                _ => (),
            }
            return;
        }
        let wide=panel=="control-center" && self.surfaces.iter().any(|s|s.kind==Kind::Panel && center::wide(s.size.0 as i32,s.size.1 as i32));
        let choices=if wide {center::shortcuts(&self.settings,&self.status)} else {
            rows(panel,&self.query,&self.apps,&self.snapshot,self.menu.as_ref().map(|(menu,_)|menu),&self.status)
        };
        match key{
            xkb::Keysym::Escape=>self.close(),
            xkb::Keysym::Left | xkb::Keysym::Right | xkb::Keysym::Up | xkb::Keysym::Down if panel == "control-center" => {
                self.selected = if wide && choices.len()<=2 {self.selected ^ usize::from(choices.len()==2)}
                    else {grid_move(self.selected, key, choices.len())};
            }
            xkb::Keysym::Left | xkb::Keysym::Right | xkb::Keysym::Up | xkb::Keysym::Down
                if panel=="launcher" && self.settings.launcher_grid &&
                self.surfaces.iter().any(|s|s.kind==Kind::Panel && page_size(panel,s.size)==8) &&
                choices.iter().all(|(_,a)|matches!(a,Action::Launch(_))) => {
                let delta = match key { xkb::Keysym::Up => -4, xkb::Keysym::Down => 4, xkb::Keysym::Left => -1, _=>1 };
                self.selected=self.selected.saturating_add_signed(delta).min(choices.len().saturating_sub(1));
            }
            xkb::Keysym::Page_Up => self.scroll_panel(-1),
            xkb::Keysym::Page_Down => self.scroll_panel(1),
            xkb::Keysym::Up|xkb::Keysym::ISO_Left_Tab=>self.selected=self.selected.checked_sub(1).unwrap_or(choices.len().saturating_sub(1)),
            xkb::Keysym::Down|xkb::Keysym::Tab=>self.selected=(self.selected+1)%choices.len().max(1),
            xkb::Keysym::Return|xkb::Keysym::KP_Enter=>if let Some((_,action))=choices.get(self.selected){self.activate(action.clone(),None)},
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

fn grid_move(selected: usize, key: xkb::Keysym, count: usize) -> usize {
    if count==0 {return 0;}
    let selected=selected.min(count-1);
    if count%2==1 {
        return match key {
            xkb::Keysym::Left|xkb::Keysym::Right=>(selected^1).min(count-1),
            xkb::Keysym::Up if selected<2=>(count-1).saturating_sub(selected),
            xkb::Keysym::Up=>selected-2,
            xkb::Keysym::Down if selected+2>=count=>selected%2,
            xkb::Keysym::Down=>selected+2,
            _=>selected,
        };
    }
    match key {
        xkb::Keysym::Left | xkb::Keysym::Right => selected ^ 1,
        xkb::Keysym::Up => (selected + count - 2) % count,
        xkb::Keysym::Down => (selected + 2) % count,
        _ => selected,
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
pub fn draw(c:&Canvas,kind:Kind,name:&str,settings:&Settings,state:&Value,apps:&[App],panel:Option<&str>,query:&str,selected:usize,clock:&str,toast:Option<&(String,String,Instant)>,menu:Option<&menu::Menu>,status:&Status,hits:&mut Vec<Hit>){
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
        Kind::Bar=>{
            if c.h <= 2 { c.rect(0, 0, c.w, c.h, 0, accent); return; }
            c.rect(0,0,c.w,c.h,0,bg);
            bar::draw(c,name,settings,state,clock,status,hits,[bg,fg,muted,tile,accent]);
        }
        Kind::Dock => {
            if c.h <= 2 { c.rect(0,0,c.w,c.h,0,accent); return; }
            c.rect(0, 0, c.w, c.h, 20, bg);
            button(10, 9, 64, 42, "Apps", panel == Some("launcher"), Action::Open("launcher"));
            button(c.w - 94, 9, 84, 42, "Windows", panel == Some("windows"), Action::Open("windows"));
            let entries = dock::items(settings, apps, windows, name);
            for (index, entry) in entries.iter().enumerate() {
                let x = 82 + index as i32 * dock::STEP;
                if x + dock::STEP > c.w - 94 { break }
                let active = entry.windows.iter().any(|w| w["focused"] == true);
                let minimized = !entry.windows.is_empty() && entry.windows.iter().all(|w| w["minimized"] == true);
                if active {
                    c.rect(x, 6, 46, 46, 13, tile);
                }
                let app = entry.app.and_then(|i| apps.get(i));
                if let Some(icon) = app.and_then(App::icon) {
                    c.icon(icon, x + 6, 11, 34, if minimized { 0.5 } else { 1. });
                } else {
                    let label = match (app, entry.windows.first()) {
                        (Some(app), _) => initial(&app.name),
                        (_, Some(w)) if w["app_id"].as_str().unwrap_or("").is_empty() => w["id"].to_string(),
                        (_, Some(w)) => initial(&window_name(w)),
                        _ => "?".into(),
                    };
                    c.rect(x + 6, 11, 34, 34, 10, tile);
                    let inset = 17 - 4 * label.chars().count().saturating_sub(1).min(2) as i32;
                    c.text(x + inset, 19, 38 - inset, &label, if minimized { muted } else { fg });
                }
                let dots = entry.windows.len().min(3) as i32;
                for n in 0..dots {
                    c.rect(x + 24 - dots * 4 + n * 8, 51, 6, 4, 2, if active { accent } else { muted });
                }
                hits.push(Hit { x, y: 4, w: 46, h: 52, action: entry.action() });
            }
        }
        Kind::Panel=>{
            let panel=panel.unwrap_or("");
            c.rect(0,0,c.w,c.h,22,bg);
            let per_page = page_size(panel,(c.w as u32,c.h as u32));
            if panel == "launcher" && per_page == 8 {
                let list=rows(panel,query,apps,state,menu,status);
                let step=per_page;
                let first=selected/step*step;
                let pages=list.len().div_ceil(step);
                let bottom = settings.search_bottom;
                let search_y = if bottom {c.h-65} else {14};
                let top = if bottom {16} else {76};
                let available=c.h-116;
                let side = if settings.launcher_simple {16} else {172};
                c.rect(16,search_y,c.w-84,46,14,tile);
                c.symbol('\u{eb1c}',39,search_y+23,accent);
                c.text(62,search_y+14,c.w-154,if query.is_empty() {"Search applications or type / for providers"} else {query},fg);
                button(c.w-57,search_y+3,40,40,"×",false,Action::Close);
                if !settings.launcher_simple {
                    let providers=[("Applications",""),("Pinned","/pinned "),("Windows","/win "),("Calculator","/calc "),
                        ("Emoji","/emo "),("Wallpapers","/wall "),("Settings","/settings "),("Session","/session ")];
                    let stride = (available/8).min(48);
                    for (i,(label,prefix)) in providers.iter().enumerate() {
                        let active = if prefix.is_empty() {!query.starts_with('/')} else {query.starts_with(prefix.trim())};
                        button(16,top+i as i32*stride,140,stride-5,label,active,Action::Provider(prefix));
                    }
                }
                let grid = settings.launcher_grid && list.iter().all(|(_,a)|matches!(a,Action::Launch(_)));
                if list.is_empty() {
                    let tip=if query.starts_with("/calc") {"Enter an expression, for example 12 * (7 + 3)"}
                        else if query.starts_with("/pinned") {"Add applications in Settings → Launcher"}
                        else {"No matching results"};
                    c.text(side+12,top+34,c.w-side-36,tip,muted);
                }
                let width=c.w-side-16;
                for (index,(label,action)) in list.into_iter().enumerate().skip(first).take(step) {
                    let slot=(index-first) as i32;
                    if grid && let Action::Launch(i)=action {
                        let x=side+slot%4*(width/4);
                        let y=top+slot/4*(available/2);
                        let w=width/4-6;
                        let h=available/2-8;
                        c.rect(x,y,w,h,16,if selected==index {accent}else{tile});
                        let size=(w-20).min(h-48).min(64);
                        if let Some(icon)=apps[i].icon() { c.icon(icon,x+(w-size)/2,y+(h-size-28)/2,size,1.); }
                        c.text(x+10,y+h-34,w-20,&label,if selected==index {bg}else{fg});
                        hits.push(Hit{x,y,w,h,action:Action::Launch(i)});
                    } else {
                        let stride=available/step as i32;
                        let y=top+slot*stride;
                        c.rect(side,y,width,stride-5,11,if selected==index {accent}else{tile});
                        let mut inset=14;
                        if let Action::Launch(i)=&action && let Some(icon)=apps[*i].icon() {
                            let size=(stride-11).min(32);
                            c.icon(icon,side+10,y+(stride-5-size)/2,size,1.);
                            inset=size+22;
                        }
                        c.text(side+inset,y+(stride-23)/2,width-inset-14,&label,if selected==index {bg}else{fg});
                        hits.push(Hit{x:side,y,w:width,h:stride-5,action});
                    }
                }
                let footer = if bottom { c.h-95 } else { c.h-33 };
                c.text(22,footer,c.w-180,"↑ ↓   Select     Enter   Open     Esc   Close",muted);
                if pages>1 {
                    c.text(c.w-102,footer,80,&format!("{} / {pages}",first/step+1),fg);
                    for (x,label,delta) in [(c.w-144,"‹",-1),(c.w-48,"›",1)] {
                        c.rect(x,footer-3,30,24,8,tile);
                        c.text(x+10,footer,18,label,fg);
                        hits.push(Hit{x,y:footer-3,w:30,h:24,action:Action::Page(delta)});
                    }
                }
                return;
            }
            if panel == "calendar" {
                let Some(month) = calendar::Month::current(status.month) else {
                    c.text(24, 21, c.w - 48, "Calendar unavailable", fg);
                    return;
                };
                c.text(22, 21, c.w - 276, &month.title, fg);
                button(c.w - 244, 12, 40, 34, "‹", false, Action::Month(-1));
                button(c.w - 198, 12, 86, 34, "Today", false, Action::Month(0));
                button(c.w - 106, 12, 40, 34, "›", false, Action::Month(1));
                button(c.w - 54, 12, 38, 34, "×", false, Action::Close);
                month.grid(c,16,67,c.w-32,((c.h-128)/6).clamp(20,46),
                    [fg,muted,accent,settings.color("mOnPrimary",0xff14243a)]);
                c.text(24, c.h - 29, c.w - 48, "← →   Month       Home   Today       Esc   Close", muted);
                return;
            }
            if panel == "notice" {
                button(16, 12, 160, 34, "‹  Notifications", true, Action::Open("notifications"));
                button(c.w - 54, 12, 38, 34, "×", false, Action::Close);
                if let Some((title, body)) = &status.detail {
                    c.text(24, 65, c.w - 48, title, accent);
                    c.paragraph(24, 99, c.w - 48, c.h - 124, body, fg);
                }
                return;
            }
            let title=match panel{
                "monitor"=>"Monitor", "system"=>"System", "bluetooth"=>"Bluetooth", "network"=>"Network",
                "dock-context"=>"Application actions", "session"=>"Session", "confirm-session"=>"Confirm session action",
                "themes"=>"Search themes and palettes", "wallpapers"=>"Search wallpapers",
                "notifications"=>"Notifications", "bar"=>"Top bar","dmenu"=>menu.map_or("Choose",|m|m.prompt.as_str()),"settings"=>"Search desktop settings","launcher"=>"Search apps    /calc    /emo    /win    /wall    /settings","windows"=>"Windows","sound"=>"Sound, brightness and media",_=>"Control center"};
            let left = if is_settings(panel) {
                button(16, 12, 38, 34, "‹", false, Action::Back);
                66
            } else { 24 };
            if let Some(device) = devices::Panel::for_panel(panel).filter(|_|panel!="control-center") {
                let value = &status.devices[device as usize];
                c.text(left, 10, c.w - left - 68, device.title(), fg);
                c.text(left, 31, c.w - left - 68, if value.is_empty() { "Checking…" } else { value }, accent);
            } else {
                c.text(left,21,c.w-left-68,if query.is_empty(){title}else{query},fg);
            }
            button(c.w-54,12,38,34,"×",false,Action::Close);
            let dashboard = matches!(panel, "control-center" | "sound") && c.h >= 400;
            if dashboard {
                let width = (c.w - 48) / 3;
                for (i, (label, value)) in status.tiles(panel == "sound").iter().enumerate() {
                    let x = 16 + i as i32 * (width + 8);
                    c.rect(x, 56, width, 51, 11, tile);
                    c.text(x + 10, 64, width - 16, label, fg);
                    if let Some(value) = value {
                        meter(c, x + 10, 93, width - 20, *value, bg, accent);
                    }
                }
            }
            let list=rows(panel,query,apps,state,menu,status);
            if panel == "notifications" && status.history.is_empty() {
                c.text(26, 125, c.w - 52, "No notifications yet", muted);
            }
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
                if panel == "control-center" {
                    let width = (c.w - 40) / 2;
                    let top = if dashboard { 116 } else { 60 };
                    let stride = (c.h - top - 32) / 5;
                    let x = 16 + (i % 2) as i32 * (width + 8);
                    let y = top + (i / 2) as i32 * stride;
                    let label = match &action {
                        Action::Open("sound") if width < 210 => "Audio & display".into(),
                        Action::Command(v) if v["cmd"] == "cycle-keyboard-layout" => "Keyboard layout".into(),
                        Action::Command(v) if v["cmd"] == "set-layout" => "Tiling layout".into(),
                        Action::Toggle(radio) => {
                            let index = *radio as usize;
                            let value = if status.switching[index] {
                                "Changing…"
                            } else {
                                match status.radios[index] {
                                    Some(true) => "On",
                                    Some(false) => "Off",
                                    None if width < 210 => "—",
                                    None => "Unavailable",
                                }
                            };
                            format!("{label}    {value}")
                        }
                        Action::Message("notification-dnd-toggle") =>
                            format!("Do Not Disturb    {}", if status.dnd { "On" } else { "Off" }),
                        _ => label,
                    };
                    button(x, y, width, stride - 7, &label, i == selected, action);
                } else {
                    let current = current(&action, &label, settings, status);
                    let label = if current { format!("✓   {label}") } else { label };
                    let top = if dashboard { 116 } else { 60 };
                    let stride = ((c.h - top - 32) / 7).clamp(24, 45);
                    button(16, top + (i % per_page) as i32 * stride, c.w - 32, stride - 5, &label, i == selected, action);
                }
            }
            let hint = if pages > 1 {
                if c.w < 440 { "Enter  Select    Esc  Close" } else { "↑ ↓   Move     Enter   Select     Esc   Close" }
            } else if c.w < 440 {
                "Arrows   Move    Enter   Select    Esc   Close"
            } else if panel == "control-center" {
                "← ↑ ↓ →   Navigate       Enter   Select       Esc   Close"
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
fn bar_targets_the_clicked_monitor(){
    let state=json!({"outputs":[{"name":"DP-2","active":1,"occupied":[false,true]}]});
    let mut hits=vec![];
    let settings=Settings::from_values(&toml::Value::Table(Default::default())).unwrap();
    Canvas::paint(&mut vec![0;1024*38*4],1024,38,1,|c|{
        draw(c,Kind::Bar,"DP-2",&settings,&state,&[],None,"",0,"12:00",None,None,&Status::default(),&mut hits);
    });
    let hit=hits.iter().find(|h|h.contains(118,10)).unwrap();
    assert!(matches!(&hit.action,Action::Command(v) if v["output"]=="DP-2" && v["index"]==1));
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
    for (kind,w,h) in [(Kind::Background,640,360), (Kind::Dock,470,60), (Kind::Panel,480,408), (Kind::Toast,340,84)] {
        let mut pixels = vec![0; (w*h*4) as usize];
        let mut hits = Vec::new();
        Canvas::paint(&mut pixels,w,h,1,|canvas| {
            draw(canvas,kind,"DP-1",&settings,&Value::Null,&[],Some("control-center"),"",0,"12:00",Some(&toast),None,&Status::default(),&mut hits);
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
    let mut hits = vec![];
    for (kind, width, height, x, y) in [
        (Kind::Panel, 480, 408, 39, 125),
        (Kind::Dock, dock::width(1) as i32, 60, 105, 28),
    ] {
        hits.clear();
        let mut pixels = vec![0; (width * height * 4) as usize];
        Canvas::paint(&mut pixels, width, height, 1, |c| {
            draw(c, kind, "DP-1", &settings, &state, &apps, Some("launcher"), "", 8,
                "12:00", None, None, &Status::default(), &mut hits);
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
            assert_eq!(hits.len(), 3);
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
    let settings = Settings::from_values(&toml::Value::Table(Default::default())).unwrap();
    let state = json!({"outputs":[{"name":"DP-1","layout":"scrolling","active":0,"occupied":vec![true;9]}]});
    let mut status = Status::default();
    status.cpu = Some(100);
    status.memory = Some(100);
    status.battery = Some(100);
    for w in [160, 320, 421, 640, 641, 960, 1280, 1698] {
        let mut hits = Vec::new();
        Canvas::paint(&mut vec![0; (w*38*4) as usize], w, 38, 1, |canvas| {
            draw(canvas, Kind::Bar, "DP-1", &settings, &state, &[], None, "", 0,
                "Mon  Dec 21    21:56", None, None, &status, &mut hits);
        });
        hits.sort_by_key(|h| h.x);
        assert!(hits.iter().all(|h| h.x >= 0 && h.x + h.w <= w));
        assert!(hits.windows(2).all(|pair| pair[0].x + pair[0].w <= pair[1].x), "width {w}");
        if w > 420 {
            assert!(hits.iter().any(|h| h.contains(w / 2, 15) && matches!(h.action, Action::Open("calendar"))));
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
        draw(canvas, Kind::Osd, "", &settings, &Value::Null, &[], None, "", 0, "",
            None, None, &status, &mut vec![]);
    });
    let sample = |x: usize| &pixels[(48*304+x)*4..(48*304+x+1)*4];
    assert_eq!(sample(100), 0xff99d9d4u32.to_ne_bytes());
    assert_eq!(sample(200), 0xff30354bu32.to_ne_bytes());
}

#[test]
fn control_center_grid_keeps_all_actions_visible_and_navigable() {
    let settings = Settings::from_values(&toml::from_str("theme.builtin='Tokyo-Night'").unwrap()).unwrap();
    let mut status = Status::default();
    status.cpu = Some(12);
    status.memory = Some(36);
    status.uptime = Some(139);
    status.radios = [Some(true), None];
    let list = rows("control-center", "", &[], &Value::Null, None, &status);
    assert_eq!(list.len(), page_size("control-center",(480,408)));
    for n in 0..=6 {
        for i in 0..n.max(1) {
            for key in [xkb::Keysym::Left,xkb::Keysym::Right,xkb::Keysym::Up,xkb::Keysym::Down] {
                assert!(grid_move(i,key,n)<n.max(1));
            }
        }
    }
    assert_eq!(grid_move(0, xkb::Keysym::Down, list.len()), 2);
    assert_eq!(grid_move(2, xkb::Keysym::Right, list.len()), 3);
    assert_eq!(grid_move(1, xkb::Keysym::Up, list.len()), 9);
    for (width, height) in [(480, 408), (360, 325)] {
        let mut pixels = vec![0; (width * height * 4) as usize];
        let mut hits = vec![];
        Canvas::paint(&mut pixels, width, height, 1, |c| {
            draw(c, Kind::Panel, "", &settings, &Value::Null, &[], Some("control-center"), "",
                0, "", None, None, &status, &mut hits);
        });
        assert_eq!(hits.len(), 11);
        assert!(matches!(hits[3].action, Action::Toggle(Radio::Wifi)));
        assert!(matches!(hits[4].action, Action::Toggle(Radio::Bluetooth)));
        for h in &hits {
            assert!(h.x >= 0 && h.y >= 0 && h.x + h.w <= width && h.y + h.h <= height - 32);
            let center = (h.x + h.w / 2, h.y + h.h / 2);
            assert_eq!(hits.iter().filter(|other| other.contains(center.0, center.1)).count(), 1);
        }

    }
}

#[test]
fn settings_panels_have_non_overlapping_controls_and_searchable_rows() {
    let settings = Settings::from_values(&toml::from_str("theme.builtin='Tokyo-Night'").unwrap()).unwrap();
    let mut status = Status::default();
    status.remember("Build finished", "All checks passed.");
    status.remember("Calendar", "Design review in 15 minutes");
    status.detail = status.history.front().cloned();
    status.devices = ["balanced".into(), "50%".into(), "Music   Artist — Title".into()];
    status.browser = settings.browse("themes");
    for panel in ["settings", "themes", "notifications", "notice", "keyboard", "bar", "media", "power", "wallpapers"] {
        if panel == "wallpapers" { status.browser.clear(); }
        for (width, height) in [(480,408), (360,325)] {
            let mut data = vec![0; (width * height * 4) as usize];
            let mut hits = Vec::new();
            Canvas::paint(&mut data, width, height, 1, |c| {
                draw(c, Kind::Panel, "", &settings, &Value::Null, &[], Some(panel), "",
                    0, "", None, None, &status, &mut hits);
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
            draw(c, Kind::Panel, "DP-1", &settings, &Value::Null, &apps, Some("launcher"), "", selected,
                "", None, None, &Status::default(), &mut hits);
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
