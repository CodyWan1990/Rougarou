use super::*;
use ui::{Action, Hit};

const TABS: &[(&str,&str,usize)] = &[
    ("control-center","Home",0), ("network","Network",1), ("bluetooth","Bluetooth",1),
    ("sound","Audio",2), ("monitor","Display",2), ("media","Media",3),
    ("notifications","Notifications",4), ("calendar","Calendar",5),
    ("system","Resources",6), ("power","Power",6),
];
const GROUPS: [&str;7]=["Home","Connections","Sound & Display","Media","Notifications","Calendar","System"];

#[derive(Debug,Clone,PartialEq,serde::Deserialize)]
#[serde(default)]
pub struct Config {
    pub sidebar:String,
    pub sidebar_section:String,
    pub width:i32,
    pub show_shortcut_labels:bool,
    pub show_session_button:bool,
    pub hidden_tabs:Vec<String>,
    pub shortcuts:Vec<toml::Table>,
}

impl Default for Config {
    fn default()->Self {
        Self { sidebar:"compact".into(),sidebar_section:"none".into(),width:700,
            show_shortcut_labels:true,show_session_button:true,hidden_tabs:vec![],
            shortcuts:["wifi","bluetooth","caffeine","nightlight","notification","power_profile"]
                .map(|id|toml::Table::from_iter([("type".into(),id.into())])).to_vec() }
    }
}

impl Config {
    pub fn read(v:Option<&toml::Value>)->std::io::Result<Self> {
        let Some(v)=v else {return Ok(Self::default())};
        let cfg:Self=v.clone().try_into().map_err(std::io::Error::other)?;
        if !(600..=1200).contains(&cfg.width) {return Err(std::io::Error::other("Control Center width must be 600 to 1200"));}
        if [&cfg.sidebar,&cfg.sidebar_section].iter().any(|s|!matches!(s.as_str(),"full"|"compact"|"none")) {
            return Err(std::io::Error::other("Choose full, compact or none for the Control Center sidebar"));
        }
        if cfg.shortcuts.iter().any(|s|s.get("type").and_then(toml::Value::as_str).is_none_or(str::is_empty)) {
            return Err(std::io::Error::other("Each shortcut needs a type"));
        }
        Ok(cfg)
    }
}

pub fn tab(panel:&str) -> Option<usize> {
    TABS.iter().position(|(id,_,_)| *id == panel)
}

fn visible(id:&str,settings:&Settings)->bool {
    if id=="control-center" {return true;}
    let key=if id=="sound" {"audio"} else {id};
    (id!="system" || settings.monitor) && !settings.center.hidden_tabs.iter().any(|s|s==key)
}

pub fn cycle(panel:&str, backwards:bool,settings:&Settings) -> Option<&'static str> {
    let i=tab(panel)?;
    (1..=TABS.len()).map(|n|TABS[(i+if backwards {TABS.len()-n} else {n})%TABS.len()].0)
        .find(|id|visible(id,settings))
}

pub fn shortcuts(settings:&Settings,status:&Status)->Vec<(String,Action)> {
    settings.center.shortcuts.iter().filter_map(|sc| {
        let (label,action)=match sc.get("type")?.as_str()? {
            "wifi"=>("Wi-Fi",Action::Toggle(Radio::Wifi)),
            "bluetooth"=>("Bluetooth",Action::Toggle(Radio::Bluetooth)),
            "nightlight"=>("Night Light",Action::Message("nightlight-toggle")),
            "notification"=>("DND",Action::Message("notification-dnd-toggle")),
            "dark_mode"=>("Dark Mode",Action::Message("theme-toggle")),
            "caffeine"=>("Caffeine",Action::Message("caffeine-toggle")),
            "audio"=>("Audio",Action::Message("volume-mute")),
            "mic_mute"=>("Microphone",Action::Message("mic-mute")),
            "media"=>("Media",Action::Message("media toggle")),
            "power_profile"=> {
                let profile=status.devices[devices::Panel::Power as usize].as_str();
                (match profile { "balanced"=>"Balanced","performance"=>"Performance","power-saver"=>"Power saver",_=>"Power profile" },Action::Message("power-cycle next"))
            }
            "system" if settings.monitor=>("System",Action::Open("system")),
            "keyboard_layout"=>("Keyboard",Action::Command(json!({"cmd":"cycle-keyboard-layout"}))),
            "wallpaper"=>("Wallpaper",Action::Open("wallpapers")),
            "session"=>("Session",Action::Open("session")),
            _=>return None,
        };
        Some((label.into(),action))
    }).take(6).collect()
}

pub fn secondary(action:&Action)->Option<Action> {
    Some(match action {
        Action::Toggle(Radio::Wifi)=>Action::Tab("network"),
        Action::Toggle(Radio::Bluetooth)=>Action::Tab("bluetooth"),
        Action::Message("nightlight-toggle")=>Action::Message("nightlight-force-toggle"),
        Action::Message("notification-dnd-toggle")=>Action::Tab("notifications"),
        Action::Message("volume-mute"|"mic-mute")=>Action::Tab("sound"),
        Action::Message("media toggle")=>Action::Tab("media"),
        Action::Message("power-cycle next")=>Action::Tab("power"),
        _=>return None,
    })
}

pub fn wide(w:i32,h:i32) -> bool { w>=600 && h>=492 }

impl Shell {
    pub fn switch_tab(&mut self, panel:&str) {
        if self.panel.as_deref()==Some(panel) { return; }
        let from=self.panel.as_deref().and_then(tab);
        self.status.slide=if tab(panel)>from {1} else {-1};
        self.status.drag=None;
        self.selected=0;
        self.query.clear();
        self.status.month=0;
        self.panel=Some(panel.into());
        if let Some(s)=self.surfaces.iter_mut().find(|s|s.kind==Kind::Panel) {
            s.hits.clear();
            s.entered=Some(Instant::now());
        }
        self.probe_panel(panel);
        self.redraw();
    }

    pub fn probe_panel(&mut self,panel:&str) {
        if let Some(index)=tab(panel) {self.status.pages[TABS[index].2]=Some(TABS[index].0);}
        if panel=="control-center" && self.settings.center.shortcuts.iter().any(|s|s.get("type").and_then(toml::Value::as_str)==Some("power_profile")) {
            self.request_device(devices::Panel::Power,"",None);
        }
        if matches!(panel,"control-center"|"network"|"bluetooth") { self.refresh_radios(); }
        if matches!(panel,"sound"|"monitor") { services::Job::refresh(&mut self.jobs); }
        if let Some(device)=devices::Panel::for_panel(panel) { self.request_device(device,"",None); }
    }
}

pub fn draw(c:&Canvas, panel:&str, settings:&Settings, status:&Status, selected:usize,
            clock:&str, background:&wallpaper::Background, hits:&mut Vec<Hit>, progress:f64) {
    let active=tab(panel).unwrap();
    let bg=settings.color("mSurface",0xff191c2b);
    let tile=settings.color("mSurfaceVariant",0xff30354b);
    let fg=settings.color("mOnSurface",0xfff2f5ff);
    let muted=settings.color("mOnSurfaceVariant",0xffaab3ce);
    let accent=settings.color("mPrimary",0xff99d9d4);
    let ink=settings.color("mOnPrimary",0xff14243a);
    let config=&settings.center;
    let mode=if status.section_open {&config.sidebar_section} else {&config.sidebar};
    let side=match mode.as_str() {"none"=>0,"full" if c.w>=690=>196,_=>68};
    let x=if side==0 {18} else {side+30};
    let w=c.w-x-18;
    let group=TABS[active].2;
    let pages:Vec<_>=TABS.iter().filter(|(id,_,_)|*id==panel || visible(id,settings)).collect();
    c.rect(0,0,c.w,c.h,24,bg);
    if side>0 {
        c.rect(12,12,side,c.h-24,18,tile);
        let mut y=22;
        for (i,&title) in GROUPS.iter().enumerate() {
            let mut options=pages.iter().filter(|t|t.2==i).map(|t|t.0);
            let Some(first)=options.next() else {continue};
            let id=options.find(|&id|Some(id)==status.pages[i]).unwrap_or(first);
            if i==1 || i==4 {
                c.rect(32,y+5,side-40,1,0,muted);
                y+=14;
            }
            let glyph=match i {
                0=>'\u{eac1}',1=>'\u{eb52}',2=>'\u{eb51}',3=>'\u{ea8b}',4=>'\u{ea35}',5=>'\u{ea53}',_=>'\u{ea87}',
            };
            let color=if group==i {ink} else {fg};
            if group==i {c.rect(20,y,side-16,48,14,accent);}
            c.symbol(glyph,46,y+24,color);
            if side>68 {c.text(67,y+15,side-63,title,color);}
            hits.push(Hit{x:20,y,w:side-16,h:48,action:Action::Tab(id)});
            y+=55;
        }
    }
    c.heading(x+4,21,w-144,GROUPS[group],accent);
    if group==0 && config.show_session_button {
        c.rect(x+w-130,14,38,38,14,tile);
        c.symbol('\u{ea38}',x+w-111,33,fg);
        hits.push(Hit{x:x+w-130,y:14,w:38,h:38,action:Action::Tab("session")});
    }
    for (dx,id,ch) in [(84,"settings",'\u{eb20}'),(38,"close",'\u{eb55}')] {
        let left=x+w-dx;
        c.rect(left,14,38,38,14,tile);
        c.symbol(ch,left+19,33,fg);
        hits.push(Hit{x:left,y:14,w:38,h:38,action:if id=="close" {Action::Close} else {Action::Tab(id)}});
    }
    let segments:Vec<_>=pages.into_iter().filter(|t|t.2==group).collect();
    let mut top=66;
    if segments.len()>1 {
        let width=w/segments.len() as i32;
        c.rect(x,top,w,38,14,tile);
        for (i,&(id,title,_)) in segments.into_iter().enumerate() {
            let left=x+i as i32*width;
            if id==panel {c.rect(left+3,top+3,width-6,32,12,accent);}
            c.centered(left+6,top+10,width-12,title,if id==panel {ink}else{fg});
            hits.push(Hit{x:left,y:top,w:width,h:38,action:Action::Tab(id)});
        }
        top+=48;
    }
    let fixed=hits.len();
    let offset=(w as f64*(1.-progress)*status.slide as f64).round() as i32;
    c.slide(x,top,w,offset,0.7+0.3*progress,|| {
        let list=if panel=="control-center" {shortcuts(settings,status)} else {ui::rows(panel,"",&[],&Value::Null,None,status)};
        if panel=="control-center" {
            let banner=(c.h/4).min(156);
            c.rect(x,top,w,banner,18,tile);
            background.card(c,x,top,w,banner);
            c.rect(x,top,w,banner,18,0x88000000);
            let mid=top+banner/2;
            c.rect(x+20,mid-34,68,68,34,accent);
            c.symbol('\u{eb4d}',x+54,mid,ink);
            let user=std::env::var("USER").unwrap_or_else(|_|"Desktop".into());
            c.heading(x+106,mid-34,w-124,&user,0xffffffff);
            c.text(x+106,mid-4,w-124,concat!("paw-MAX   ·   ",env!("CARGO_PKG_VERSION")),0xffffffff);
            let stats=status.tiles(false).map(|(label,_)|label).join("     ");
            c.text(x+106,mid+19,w-124,&stats,0xffeeeeee);
            hits.push(Hit{x,y:top,w,h:banner,action:Action::Tab("wallpapers")});
            top+=banner+12;
            let cols=if list.len()<=2 {1} else {2};
            let left=if list.is_empty() {w} else if cols==1 {(w-12)*2/3} else {(w-12)*2/5};
            let right=x+left+12;
            let stride=(c.h-top-14)/5;
            let media=stride*3-8;
            c.rect(x,top,left,media,18,tile);
            c.symbol('\u{ea8b}',x+28,top+28,accent);
            c.text(x+49,top+19,left-60,"Media",fg);
            let track=&status.devices[devices::Panel::Media as usize];
            c.paragraph(x+18,top+58,left-36,media-68,if status.player.is_empty() {"No active player"} else {track},muted);
            hits.push(Hit{x,y:top,w:left,h:media,action:Action::Tab("media")});
            let y=top+stride*3;
            c.rect(x,y,left,stride*2-8,18,tile);
            let (date,time)=clock.rsplit_once(' ').unwrap_or(("",clock));
            c.heading(x+18,y+stride-34,left-36,time,accent);
            c.text(x+18,y+stride,left-36,date.trim(),fg);
            hits.push(Hit{x,y,w:left,h:stride*2-8,action:Action::Tab("calendar")});
            let width=(w-left-12-(cols-1)*8)/cols;
            let rows=(list.len() as i32+cols-1)/cols;
            let stride=(stride*5)/rows.max(2);
            for (i,(label,action)) in list.into_iter().enumerate() {
                let x=right+i as i32%cols*(width+8);
                let y=top+i as i32/cols*stride;
                let h=stride-8;
                let on=match action {
                    Action::Toggle(r)=>status.radios[r as usize]==Some(true),
                    Action::Message("notification-dnd-toggle")=>status.dnd,
                    Action::Message("caffeine-toggle")=>status.caffeine,
                    Action::Message("nightlight-toggle")=>settings.night.iter().any(|b|*b),
                    Action::Message("theme-toggle")=>!settings.light,
                    Action::Message("volume-mute")=>status.levels[0].is_some_and(|v|v.muted),
                    Action::Message("mic-mute")=>status.levels[1].is_some_and(|v|v.muted),
                    _=>false,
                };
                if selected==i {c.rect(x,y,width,h,15,if on {fg}else{accent});}
                c.rect(x+2,y+2,width-4,h-4,13,if on {accent} else {tile});
                let glyph=ui::symbol(&action).unwrap_or('\u{eb20}');
                c.symbol(glyph,x+width/2,y+h/2-if config.show_shortcut_labels {13}else{0},if on {ink}else{accent});
                if config.show_shortcut_labels {
                    c.centered(x+4,y+h/2+4,width-8,&label,if on {ink}else{fg});
                }
                hits.push(Hit{x,y,w:width,h,action});
            }
            return;
        }
        if panel=="media" {
            let height=c.h-top-24;
            c.rect(x,top,w,height,18,tile);
            let mid=x+w/2;
            let cover=(height-248).clamp(94,180);
            c.rect(mid-cover/2,top+22,cover,cover,18,bg);
            c.symbol('\u{ea8b}',mid,top+22+cover/2,accent);
            let player=&status.player;
            let text=&status.devices[devices::Panel::Media as usize];
            let title=text.strip_prefix(player).unwrap_or(text).trim();
            c.centered(x+18,top+cover+40,w-36,if player.is_empty() {"No active player"} else {player},accent);
            c.centered(x+18,top+cover+68,w-36,title,fg);
            for (i,(label,action)) in list.into_iter().enumerate() {
                let (left,y,width,h)=if i<4 {
                    (mid+[-58,-122,6,70][i],top+height-142,52,52)
                } else {
                    (mid+if i==4 {-166} else {6},top+height-68,160,42)
                };
                let color=if i==selected {ink} else {fg};
                c.rect(left,y,width,h,h/2,if i==selected {accent} else {bg});
                if i<4 && let Some(ch)=ui::symbol(&action) {
                    c.symbol(ch,left+width/2,y+h/2,color);
                } else {
                    c.centered(left+4,y+h/2-9,width-8,&label,color);
                }
                hits.push(Hit{x:left,y,w:width,h,action});
            }
            return;
        }
        if panel=="calendar" {
            if let Some(month)=calendar::Month::current(status.month) {
                c.text(x+8,top+10,w-210,&month.title,fg);
                for (dx,label,n,width) in [(178,"‹",-1,40),(132,"Today",0,80),(46,"›",1,40)] {
                    c.rect(x+w-dx,top,width,36,12,tile);
                    c.text(x+w-dx+15,top+9,width-20,label,fg);
                    hits.push(Hit{x:x+w-dx,y:top,w:width,h:36,action:Action::Month(n)});
                }
                month.grid(c,x,top+58,w,(c.h-top-108)/6,[fg,muted,accent,ink]);
            }
            return;
        }
        if matches!(panel,"sound"|"monitor"|"system") {
            for (i,(label,value)) in status.tiles(panel!="system").into_iter().enumerate() {
                if (panel=="sound" && i==2) || (panel=="monitor" && i!=2) {continue;}
                let y=top+if panel=="monitor" {0} else {i as i32*45};
                c.rect(x,y,w,39,12,tile);
                c.text(x+14,y+10,168,&label,fg);
                let start=x+186;
                let width=w-208;
                c.rect(start,y+16,width,7,3,bg);
                if let Some(n)=value {
                    let fill=width*n.clamp(0,100)/100;
                    c.rect(start,y+16,fill.max(6),7,3,accent);
                    if panel!="system" {
                        c.rect(start+fill-7,y+12,14,14,7,accent);
                        hits.push(Hit{x:start,y,w:width,h:39,action:Action::Slider(i)});
                    }
                }
            }
            top+=match panel {"monitor"=>50,"sound"=>95,_=>140};
        } else if let Some(device)=devices::Panel::for_panel(panel) {
            let text=&status.devices[device as usize];
            c.rect(x,top,w,78,16,tile);
            c.paragraph(x+18,top+15,w-36,52,if text.is_empty() {"Checking…"} else {text},fg);
            top+=90;
        }
        let page=ui::page_size(panel,(c.w as u32,c.h as u32));
        let stride=((c.h-top-48)/page as i32).min(62);
        let first=selected/page*page;
        let pages=list.len().div_ceil(page);
        for (i,(label,action)) in list.into_iter().enumerate().skip(first).take(page) {
            let y=top+(i-first) as i32*stride;
            let tint=if i==selected {ink}else{fg};
            c.rect(x,y,w,stride-5,12,if i==selected {accent}else{tile});
            if let Some(ch)=ui::symbol(&action) {c.symbol(ch,x+24,y+(stride-5)/2,tint);}
            let current=ui::current(&action,&label,settings,status);
            c.text(x+48,y+(stride-23)/2,w-94,&label,tint);
            if current { c.text(x+w-36,y+(stride-23)/2,24,"✓",tint); }
            hits.push(Hit{x,y,w,h:stride-5,action});
        }
        if pages>1 {
            c.text(x+w-118,c.h-36,72,&format!("{} / {pages}",first/page+1),muted);
            for (dx,label,n) in [(164,"‹",-1),(40,"›",1)] {
                c.rect(x+w-dx,c.h-44,40,32,10,tile);
                c.text(x+w-dx+15,c.h-37,20,label,fg);
                hits.push(Hit{x:x+w-dx,y:c.h-44,w:40,h:32,action:Action::Page(n)});
            }
        }
        c.text(x+4,c.h-36,w-178,"Tab   Switch section      Esc   Close",muted);
    });
    if offset!=0 { hits.truncate(fixed); }
}

#[test]
fn center_sections_fit_all_sidebar_layouts_and_wrap() {
    let settings=Settings::from_values(&toml::from_str("theme.builtin='Tokyo-Night'").unwrap()).unwrap();
    assert_eq!(cycle("power",false,&settings),Some("control-center"));
    assert_eq!(cycle("control-center",true,&settings),Some("power"));
    let mut status=Status::default();
    status.cpu=Some(12);
    status.memory=Some(42);
    status.uptime=Some(121);
    status.radios=[Some(true),Some(false)];
    status.levels=[Some(Level{percent:68,muted:false});3];
    for i in 0..12 {status.remember("Update",&i.to_string());}
    let bg=wallpaper::Background::default();
    for &(panel,_,_) in TABS {
        for (w,h,mode) in [(600,492,"compact"),(700,492,"full"),(884,602,"none")] {
            let mut settings=settings.clone();
            settings.center.sidebar=mode.into();
            let mut pixels=vec![0;(w*h*4) as usize];
            let mut hits=vec![];
            Canvas::paint(&mut pixels,w,h,1,|c| {
                draw(c,panel,&settings,&status,0,"Tue  Dec 22    19:08",&bg,&mut hits,1.);
            });
            if panel=="control-center" {
                assert_eq!(hits.iter().filter(|h|matches!(h.action,Action::Toggle(_))).count(),2);
                assert!(hits.iter().any(|h|matches!(h.action,Action::Tab("session"))));
            }
            if panel=="sound" {
                assert!(hits.iter().any(|h|matches!(h.action,Action::Tab("monitor"))));
                assert_eq!(hits.iter().filter(|h|matches!(h.action,Action::Slider(_))).count(),2);
            }
            assert!(hits.iter().any(|hit|matches!(hit.action,Action::Close)));
            for (i,a) in hits.iter().enumerate() {
                assert!(a.x>=0 && a.y>=0 && a.w>0 && a.h>0 && a.x+a.w<=w && a.y+a.h<=h,"{panel}");
                for b in &hits[..i] {
                    assert!(a.x+a.w<=b.x || b.x+b.w<=a.x || a.y+a.h<=b.y || b.y+b.h<=a.y,"{panel} at {w}");
                }
            }
        }
    }
}

#[test]
fn original_config_controls_visibility_and_preserves_shortcut_options() {
    let settings=Settings::from_values(&toml::from_str(r#"
        [control_center]
        hidden_tabs=["home","network","audio"]
        sidebar="full"
        width=810
        shortcuts=[{type="audio"},{type="wallpaper",extra="custom"},{type="unknown"}]
    "#).unwrap()).unwrap();
    assert_eq!(cycle("power",false,&settings),Some("control-center"));
    assert_eq!(cycle("control-center",false,&settings),Some("bluetooth"));
    assert_eq!(cycle("bluetooth",false,&settings),Some("monitor"));
    let list=shortcuts(&settings,&Status::default());
    assert_eq!(list.len(),2);
    assert!(matches!(secondary(&list[0].1),Some(Action::Tab("sound"))));
    let fields=fields::shell("control-center",&settings);
    let field=fields.iter().find(|f|f.key=="control_center.shortcuts").unwrap();
    assert!(field.text().contains("custom"));
    let empty=Settings::from_values(&toml::from_str("control_center.shortcuts=[]").unwrap()).unwrap();
    assert!(shortcuts(&empty,&Status::default()).is_empty());
    for value in ["width=0","sidebar='bad'","shortcuts=[{foo=1}]"] {
        assert!(Settings::from_values(&toml::from_str(&format!("control_center.{value}")).unwrap()).is_err());
    }
}
