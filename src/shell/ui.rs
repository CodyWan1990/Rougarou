use super::*;

pub fn page_size(panel: &str) -> usize {
    if panel == "control-center" { 10 } else { 7 }
}

#[derive(Clone)]
pub enum Action{
    Toggle(Radio),Month(i32),Open(&'static str),Close,Choose(usize),Launch(usize),Command(Value),Message(&'static str),Dismiss,
}
pub struct Hit{x:i32,y:i32,w:i32,h:i32,pub action:Action}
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
fn array(v:&Value)->&[Value]{v.as_array().map(Vec::as_slice).unwrap_or_default()}
fn initial(label: &str) -> String {
    label.chars().next().unwrap_or('?').to_uppercase().collect()
}

fn window_name(w: &Value) -> String {
    ["title", "app_id"].iter()
        .find_map(|k| w[*k].as_str().filter(|s| !s.is_empty()))
        .map(str::to_owned)
        .unwrap_or_else(|| format!("Window {}", w["id"]))
}
fn rows(panel:&str,query:&str,apps:&[App],state:&Value,menu:Option<&menu::Menu>)->Vec<(String,Action)>{
    let query=query.to_lowercase();
    let mut rows=vec![];
    match panel{
        "dmenu"=>if let Some(menu)=menu {
            for (i,item) in menu.items.iter().enumerate() {
                if item.to_lowercase().contains(&query) {
                    rows.push((item.clone(),Action::Choose(i)));
                }
            }
        },
        "launcher"=>for (i,app) in apps.iter().enumerate(){
            if app.name.to_lowercase().contains(&query)||app.id.to_lowercase().contains(&query){
                rows.push((app.name.clone(),Action::Launch(i)))
            }
        },
        "windows"=>for w in array(&state["windows"]){
            rows.push((window_name(w),Action::Command(json!({"cmd":"focus-window","id":w["id"]}))))
        },
        "settings"=>for (name,cmd) in [("Show or hide dock","dock-toggle"),("Show or hide top bar","bar-toggle"),("Switch light / dark appearance","theme-toggle"),("Reload settings from disk","config-reload")]{
            if name.to_lowercase().contains(&query){rows.push((name.into(),Action::Message(cmd)))}
        },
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
            Action::Open(name)=>if self.panel.as_deref()==Some(name){self.close()}else{self.open(name,"",output)},
            Action::Close=>self.close(),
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
            Action::Message(cmd)=>{
                let result=self.message(cmd);
                if result.starts_with("error:"){self.notify("Settings".into(),result)}
            }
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
        let count = rows(panel, &self.query, &self.apps, &self.snapshot, menu).len();
        let per_page = page_size(panel);
        let last_page = count.saturating_sub(1) / per_page;
        let page = (self.selected / per_page).saturating_add_signed(pages).min(last_page);
        if page != self.selected / per_page {
            self.selected = (page * per_page + self.selected % per_page).min(count.saturating_sub(1));
            self.redraw();
        }
    }

    pub fn key(&mut self,key:xkb::Keysym,text:String){
        let Some(panel)=self.panel.as_deref() else{return};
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
        let choices=rows(panel,&self.query,&self.apps,&self.snapshot,self.menu.as_ref().map(|(menu,_)|menu));
        match key{
            xkb::Keysym::Escape=>self.close(),
            xkb::Keysym::Left | xkb::Keysym::Right | xkb::Keysym::Up | xkb::Keysym::Down if panel == "control-center" => {
                self.selected = grid_move(self.selected, key, choices.len());
            }
            xkb::Keysym::Page_Up => self.scroll_panel(-1),
            xkb::Keysym::Page_Down => self.scroll_panel(1),
            xkb::Keysym::Up|xkb::Keysym::ISO_Left_Tab=>self.selected=self.selected.checked_sub(1).unwrap_or(choices.len().saturating_sub(1)),
            xkb::Keysym::Down|xkb::Keysym::Tab=>self.selected=(self.selected+1)%choices.len().max(1),
            xkb::Keysym::Return|xkb::Keysym::KP_Enter=>if let Some((_,action))=choices.get(self.selected){self.activate(action.clone(),None)},
            xkb::Keysym::BackSpace=>{self.query.pop();self.selected=0},
            _ if matches!(panel,"launcher"|"settings"|"dmenu") && !text.chars().any(char::is_control) && self.query.len()<256=>{
                self.query.push_str(&text);self.selected=0;
            }
            _=>()
        }
        self.redraw();
    }
}
// Code points from the shell's bundled Tabler font.
fn symbol(action: &Action) -> Option<char> {
    Some(match action {
        Action::Toggle(Radio::Wifi) => '\u{eb52}',
        Action::Toggle(Radio::Bluetooth) => '\u{ea37}',
        Action::Open("sound") | Action::Message("volume-up") => '\u{eb51}',
        Action::Open("calendar") => '\u{ea53}',
        Action::Open("windows") => '\u{eb2d}',
        Action::Open("settings") => '\u{eb20}',
        Action::Message("notification-dnd-toggle") => '\u{ece9}',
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

fn grid_move(selected: usize, key: xkb::Keysym, count: usize) -> usize {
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
        c.text(x + inset, y + (h-18)/2, w-inset-6, label, text_color);
        hits.push(Hit { x, y, w, h, action });
    };
    let output=array(&state["outputs"]).iter().find(|o|o["name"]==name);

    match kind{
        Kind::Background=>{
            c.rect(0,0,c.w,c.h,0,0xff1c243c);
            if !settings.wallpaper.as_ref().is_some_and(|p|c.wallpaper(p)){
                c.wallpaper(&settings::asset("paw2-default-bg.png"));
            }
        }
        Kind::Bar=>{
            c.rect(0,0,c.w,c.h,0,bg);
            if c.w >= 184 {
                button(8, 5, 58, 28, "PAW", true, Action::Open("launcher"));
            }
            if let Some(o)=output{
                let mut x=76;
                for (i,taken) in array(&o["occupied"]).iter().enumerate(){
                    let active=o["active"]==i;
                    if x+32>c.w/2-90{break}
                    button(x,5,31,28,&(i+1).to_string(),active,Action::Command(json!({"cmd":"focus-workspace","output":name,"index":i})));
                    if *taken==true{c.rect(x+13,30,6,2,1,if active{bg}else{accent})}
                    x+=35;
                }
                if let Some(w)=windows.iter().find(|w|w["focused"]==true && w["output"]==name){
                    c.text(x+10,10,c.w/2-x-106,&window_name(w),muted);
                }
                if c.w>640{button(c.w-228,5,110,28,o["layout"].as_str().unwrap_or("Layout"),false,Action::Command(json!({"cmd":"set-layout","output":name})))}
            }
            if c.w > 420 {
                button(c.w/2 - 88, 5, 176, 28, clock, panel == Some("calendar"), Action::Open("calendar"));
            }
            let mut right = c.w - 236;
            let mut metrics = Vec::new();
            if let Some(n) = status.battery { metrics.push(format!("BAT  {n}%")); }
            if let Some(n) = status.memory { metrics.push(format!("RAM  {n}%")); }
            if let Some(n) = status.cpu { metrics.push(format!("CPU  {n}%")); }
            for label in metrics {
                right -= 104;
                if right < c.w / 2 + 100 { break; }
                button(right, 5, 98, 28, &label, false, Action::Open("control-center"));
            }
            let controls = if status.dnd { "DND on" } else { "Controls" };
            if c.w >= 110 {
                button(c.w-110, 5, 102, 28, controls, panel == Some("control-center"), Action::Open("control-center"));
            }
        }
        Kind::Dock => {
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
                let cell = (c.w - 32) / 7;
                let row = ((c.h - 128) / 6).clamp(20, 46);
                for (i, day) in ["Mon","Tue","Wed","Thu","Fri","Sat","Sun"].iter().enumerate() {
                    c.text(16 + i as i32 * cell + cell/2 - 14, 67, cell, day, muted);
                }
                for day in 1..=month.days {
                    let index = month.first + day - 1;
                    let x = 16 + index % 7 * cell + cell/2;
                    let y = 98 + index / 7 * row;
                    let today = month.today == Some(day);
                    if today { c.rect(x - 18, y, 36, row-2, 9, accent); }
                    let color = if today { settings.color("mOnPrimary", 0xff14243a) } else { fg };
                    c.text(x - if day < 10 {4} else {8}, y + (row-20)/2, 30, &day.to_string(), color);
                }
                c.text(24, c.h - 29, c.w - 48, "← →   Month       Home   Today       Esc   Close", muted);
                return;
            }
            let title=match panel{"dmenu"=>menu.map_or("Choose",|m|m.prompt.as_str()),"settings"=>"Search desktop settings","launcher"=>"Search applications","windows"=>"Windows","sound"=>"Sound, brightness and media",_=>"Control center"};
            c.text(24,21,c.w-92,if query.is_empty(){title}else{query},fg);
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
            let list=rows(panel,query,apps,state,menu);
            if list.is_empty(){c.text(24,84,c.w-48,"No results",muted)}
            let per_page = page_size(panel);
            let pages = list.len().div_ceil(per_page);
            if pages > 1 {
                let counter = format!("{} / {pages}", selected / per_page + 1);
                c.text(c.w - 90, c.h - 29, 80, &counter, muted);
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
                    let (top, stride) = if dashboard { (116, 37) } else { (60, 45) };
                    button(16, top + (i % per_page) as i32 * stride, c.w - 32, stride - 5, &label, i == selected, action);
                }
            }
            let hint = if c.w < 440 {
                "Arrows   Move    Enter   Select    Esc   Close"
            } else if panel == "control-center" {
                "← ↑ ↓ →   Navigate       Enter   Select       Esc   Close"
            } else {
                "↑ ↓   Navigate       Enter   Select       Esc   Close"
            };
            c.text(24, c.h-29, c.w - if pages > 1 { 120 } else { 42 }, hint, muted);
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
                c.text(18,15,c.w-36,title,fg);
                c.text(18,44,c.w-36,body,muted);
                hits.push(Hit{x:0,y:0,w:c.w,h:c.h,action:Action::Dismiss});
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
    let results = rows("dmenu", "SEC", &[], &Value::Null, Some(&menu));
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
    let list = rows("control-center", "", &[], &Value::Null, None);
    assert_eq!(list.len(), page_size("control-center"));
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
