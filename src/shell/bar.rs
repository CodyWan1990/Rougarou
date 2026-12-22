use super::*;
use ui::{Action, Hit};

pub const DEFAULT: [&[&str];3] = [
    &["control-center","workspaces","paw2_layout","launcher","active_window"],
    &["clock"],
    &["media","volume","spacer","wallpaper","notifications","spacer","settings"],
];

struct Widget<'a> {
    id: &'a str,
    width: i32,
    text: String,
    action: Action,
    active: bool,
    occupied: bool,
    alert: bool,
}

fn lane<'a>(ids: &'a [String], settings: &Settings, output: &str, state: &Value, clock: &str, status: &Status) -> Vec<Widget<'a>> {
    let mut widgets = vec![];
    let monitor = state["outputs"].as_array().and_then(|list| list.iter().find(|o|o["name"]==output));
    let windows = state["windows"].as_array().map(Vec::as_slice).unwrap_or_default();
    for id in ids {
        let config = settings.widgets.get(id);
        let option = |key: &str| config.and_then(|v|v.get(key)).and_then(toml::Value::as_str);
        let kind = option("type").unwrap_or(id);
        let (width,text,action) = match kind {
            "workspaces" => {
                if let Some(o) = monitor {
                    for (i,busy) in o["occupied"].as_array().into_iter().flatten().enumerate() {
                        widgets.push(Widget { id, width: 31, text: (i+1).to_string(), active: o["active"]==i,
                            occupied: *busy == true, alert: status.alerts.contains(&i),
                            action: Action::Command(json!({"cmd":"focus-workspace","index":i,"output":output})) });
                    }
                }
                continue;
            }
            "taskbar" | "active_window" => {
                for w in windows.iter().filter(|w| w["output"] == output && (kind == "taskbar" || w["focused"] == true)) {
                    widgets.push(Widget {id, width:130, text:ui::window_name(w), active:w["focused"] == true, occupied:false, alert:false,
                        action:Action::Command(json!({"cmd":"focus-window","id":w["id"]}))});
                }
                continue;
            }
            "clock" => (176,clock.to_owned(),Action::Open("calendar")),
            "control-center" => (62,String::new(),Action::Open("control-center")),
            "launcher" => (36,String::new(),Action::Open("launcher")),
            "settings" => (36,String::new(),Action::Open("settings")),
            "wallpaper" => (36,String::new(),Action::Open("wallpapers")),
            "media" => (36,String::new(),Action::Open("media")),
            "themes" => (36,String::new(),Action::Open("themes")),
            "theme_mode" => (36,String::new(),Action::Message("theme-toggle")),
            "paw2_layout" => (102,monitor.and_then(|m|m["layout"].as_str()).unwrap_or("Layout").into(),
                Action::Command(json!({"cmd":"set-layout","output":output}))),
            "notifications" => {
                if status.history.is_empty() && config.and_then(|v|v.get("hide_when_no_unread")).and_then(toml::Value::as_bool)==Some(true) { continue; }
                (72,format!("{} {}",if status.dnd { "DND" } else { "New" },status.history.len()),Action::Open("notifications"))
            }
            "keyboard_layout" => (85,state["keyboard"]["layout"].as_str().unwrap_or("Layout").into(),Action::Message("keyboard-layout-cycle")),
            "lock_keys" => {
                let keys: Vec<_> = [("caps_lock","Caps"),("num_lock","Num"),("scroll_lock","Scroll")].into_iter()
                    .filter_map(|(k,l)| (state["keyboard"][k] == true).then_some(l)).collect();
                if keys.is_empty() { continue; }
                (105,keys.join(" "),Action::Open("settings"))
            }
            "caffeine" => (85,if status.caffeine {"Awake"} else {"Caffeine"}.into(),Action::Message("caffeine-toggle")),
            "session" => (36,String::new(),Action::Open("session")),
            "screenshot" => (97,"Screenshot".into(),Action::Message("screenshot-region")),
            "nightlight" => (95,"Night light".into(),Action::Message("nightlight-force-toggle")),
            "volume" | "brightness" => {
                let i = if kind == "volume" {0} else {2};
                let label = if i == 0 { "Vol" } else { "Light" };
                let value = status.levels[i].map_or_else(|| "—".into(),Level::label);
                (95,format!("{label} {value}"),Action::Open("sound"))
            }
            "network" | "bluetooth" => (85,if kind == "network" {"Network"} else {"Bluetooth"}.into(),Action::Open("control-center")),
            "power_profile" => (36,String::new(),Action::Open("power")),
            "battery" => if let Some(n)=status.battery { (88,format!("Bat {n}%"),Action::Open("power")) } else {continue},
            "sysmon" => (145,format!("CPU {}%   RAM {}%",status.cpu.unwrap_or(0),status.memory.unwrap_or(0)),Action::Open("control-center")),
            "text" => (120,option("text").unwrap_or(id).into(),Action::Open("settings")),
            "spacer" => (8,String::new(),Action::Close),
            _ => continue,
        };
        widgets.push(Widget { id,width,text,action,active:false,occupied:false,alert:false });
    }
    widgets
}

pub fn draw(c:&Canvas, output:&str, settings:&Settings, state:&Value, clock:&str, status:&Status, hits:&mut Vec<Hit>, colors:[u32;5]) {
    let [bg,fg,_muted,tile,accent] = colors;
    let lanes = settings.lanes.each_ref().map(|ids| lane(ids,settings,output,state,clock,status));
    let width = |items: &[Widget]| items.iter().map(|item|item.width+4).sum::<i32>().saturating_sub(4).max(0);
    let center = if c.w > 420 { width(&lanes[1]).min(c.w-16) } else { 0 };
    let left_edge = (c.w-center)/2;
    let right_edge = left_edge+center;
    let mut left = 8;
    for (index,items) in lanes.iter().enumerate() {
        let (mut x,limit) = match index {
            0 => (8,if center > 0 {left_edge-4} else {c.w-8}),
            1 => (left_edge,right_edge),
            _ => ((c.w-8-width(items)).max(if center > 0 { right_edge+4 } else { left }),c.w-8),
        };
        for item in items {
            let w = item.width;
            if x+w > limit { continue; }
            if matches!(item.action,Action::Close) { x+=w+4; continue; }
            let style = settings.widgets.get(item.id).and_then(|v|v.get("style")).and_then(toml::Value::as_str).unwrap_or("none");
            let selected = item.active;
            let ink = if selected { settings.color("mOnPrimary",bg) } else {fg};
            if selected || matches!(style,"capsule"|"pill"|"box") {
                c.rect(x,5,w,28,if style=="box" {4} else {14},if selected {accent} else {tile});
            }
            if style == "underline" { c.rect(x+3,33,w-6,2,1,accent); }
            if item.text.is_empty() {
                if let Some(ch)=ui::symbol(&item.action) { c.symbol(ch,x+w/2,19,accent); }
            } else { c.text(x+9,10,w-14,&item.text,ink); }
            if item.occupied { c.rect(x+w/2-3,29,6,2,1,if selected {ink} else {accent}); }
            if !selected && item.alert { c.rect(x+w-8,5,7,7,4,settings.color("mError",0xffff788f)); }
            hits.push(Hit{x,y:4,w,h:30,action:item.action.clone()});
            x += w+4;
        }
        if index==0 { left=x; }
    }

}

#[test]
fn configured_lanes_keep_monitor_actions_and_hide_empty_notifications() {
    let s = Settings::from_values(&toml::from_str("bar.main.start=['launcher','workspaces']\nbar.main.center=['clock']\nbar.main.end=['notifications','caffeine','volume','settings']\nwidget.notifications.hide_when_no_unread=true\nwidget.clock.style='underline'").unwrap()).unwrap();
    let state = json!({"outputs":[{"name":"DP-1","active":1,"occupied":[false,true,false]}]});
    let mut hits = vec![];
    let mut data = vec![0;1024*38*4];
    Canvas::paint(&mut data,1024,38,1,|c| ui::draw(c,Kind::Bar,"DP-1",&s,&state,&[],None,"",0,"Tue  Dec 22    19:43",None,None,&Status::default(),&mut hits));
    assert!(hits.iter().any(|h|matches!(&h.action,Action::Message("caffeine-toggle"))));
    assert!(hits.iter().any(|h|matches!(&h.action,Action::Command(cmd) if cmd["output"]=="DP-1" && cmd["index"]==2)));
    assert!(!hits.iter().any(|h|matches!(&h.action,Action::Open("notifications"))));
}
