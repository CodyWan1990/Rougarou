use super::*;
use ui::Action;
use std::sync::OnceLock;

struct Expression<'a>(&'a [u8]);

impl Expression<'_> {
    fn space(&mut self) {
        while self.0.first().is_some_and(u8::is_ascii_whitespace) { self.0 = &self.0[1..]; }
    }

    fn parse(&mut self, minimum: u8, depth: usize) -> Option<f64> {
        if depth > 32 { return None; }
        self.space();
        let mut left = match *self.0.first()? {
            b'(' => {
                self.0 = &self.0[1..];
                let inner = self.parse(0,depth+1)?;
                self.0 = self.0.strip_prefix(b")")?;
                inner
            }
            sign @ (b'-'|b'+') => {
                self.0 = &self.0[1..];
                self.parse(3,depth+1)? * if sign == b'-' { -1. } else { 1. }
            }
            _ => {
                let len = self.0.iter().take_while(|b| b.is_ascii_digit() || **b == b'.').count();
                let value = std::str::from_utf8(&self.0[..len]).ok()?.parse::<f64>().ok()?;
                self.0 = &self.0[len..];
                value
            }
        };
        loop {
            self.space();
            let Some(&op) = self.0.first() else { break };
            let power = match op { b'+'|b'-' => 1, b'*'|b'/'|b'%' => 2, b'^' => 3, _ => break };
            if power < minimum { break; }
            self.0 = &self.0[1..];
            let right = self.parse(power + u8::from(op != b'^'),depth+1)?;
            left = match op {
                b'+' => left+right, b'-' => left-right, b'*' => left*right,
                b'/' => left/right, b'%' => left%right, _ => left.powf(right),
            };
        }
        left.is_finite().then_some(left)
    }
}

fn calculate(text: &str) -> Option<String> {
    let mut expr = Expression(text.as_bytes());
    let answer = expr.parse(0,0)?;
    expr.0.is_empty().then(|| answer.to_string())
}

fn score(text: &str, query: &str) -> Option<usize> {
    let text = text.to_lowercase();
    if text == query { return Some(0); }
    if let Some(index) = text.find(query) { return Some(1+index); }
    let mut rest = text.as_str();
    let mut skipped = 0;
    for ch in query.chars() {
        let i = rest.find(ch)?;
        skipped += i;
        rest = &rest[i+ch.len_utf8()..];
    }
    Some(1000+skipped)
}

#[derive(serde::Deserialize)]
struct Emoji { emoji: String, name: String, keywords: Vec<String>, category: String }

pub fn results(query: &str, apps: &[App], state: &Value, status: &Status) -> Vec<(String, Action)> {
    let q = query.trim();
    let (provider, arg) = q.split_once(' ').unwrap_or((q, ""));
    let arg = arg.trim();
    let browser=&status.launcher;
    if let Some((i,_))=browser.menu && let Some(app)=apps.get(i) {
        let pin=if browser.pins.contains(&i) {"Unpin from launcher"} else {"Pin to launcher"};
        return vec![(format!("Launch {}",app.name),Action::Launch(i)),(pin.into(),Action::LauncherPin(i)),
            ("Back to results".into(),Action::DismissMenu)];
    }
    if (q.is_empty() && matches!(browser.view.as_str(),"recent"|"pinned")) || matches!(provider,"/recent"|"/pinned") {
        let ids=if provider=="/recent" || q.is_empty() && browser.view=="recent" {&browser.recent} else {&browser.pins};
        return ids.iter().copied().filter(|&i|score(&apps[i].name,arg).is_some())
            .map(|i|(apps[i].name.clone(),Action::Launch(i))).collect();
    }
    match provider {
        "/" => return PROVIDERS.iter().map(|&(name,prefix,_)|(name.into(),Action::PickProvider(prefix))).collect(),
        "/session" => return super::session::actions(status.direct).into_iter().filter(|(name,_)|name.to_lowercase().contains(arg)).collect(),
        "/win" => return ui::rows("windows",arg,&[],state,None,status).into_iter()
            .filter(|(name,_)| name.to_lowercase().contains(arg)).collect(),
        "/wall" => {
            let mut choices=ui::browser_rows("wallpapers",arg,&status.browser);
            if browser.sort {
                choices.sort_by_key(|(_,action)|match action {
                    Action::Run(cmd,_)=>std::cmp::Reverse(cmd.strip_prefix("wallpaper-set ")
                        .and_then(|path|browser.wallpaper_counts.get(path)).copied().unwrap_or(0)),
                    _=>std::cmp::Reverse(u64::MAX),
                });
            }
            return choices;
        }
        "/emo" => {
            static EMOJI: OnceLock<Vec<Emoji>> = OnceLock::new();
            let all = EMOJI.get_or_init(|| serde_json::from_slice(include_bytes!("../../assets/shell/emoji.json")).unwrap_or_default());
            return all.iter().filter(|e| e.name.contains(arg) || e.emoji == arg || e.category.contains(arg)
                || e.keywords.iter().any(|word| word.contains(arg)))
                .map(|e| (format!("{}    {}",e.emoji,e.name),Action::Copy(e.emoji.clone()))).collect();
        }
        "/settings" => return ui::rows("settings",arg,&[],state,None,status),
        _ => {}
    }
    let mut rows = vec![];
    let explicit = provider == "/calc" || q.starts_with('=');
    let math = if provider == "/calc" { arg } else { q.trim_start_matches('=') };
    if (explicit || math.contains(['+', '-', '*', '/', '%', '^'])) && let Some(answer) = calculate(math) {
        rows.push((format!("= {answer}    ·    Copy result"),Action::Copy(answer)));
    }
    if explicit { return rows; }
    let mut matches = apps.iter().enumerate().filter_map(|(i,a)| {
        if q.is_empty() && browser.category.is_some() && browser.category!=a.category {return None;}
        let rank = if q.is_empty() { 0 } else {
            score(&a.name,q).into_iter().chain(score(&a.id,q)).min()?
        };
        let pin=if browser.simple && q.is_empty() && browser.category.is_none() {
            browser.pins.iter().position(|&p|p==i).unwrap_or(usize::MAX)
        } else {0};
        let usage=if browser.sort {browser.counts.get(i).copied().unwrap_or(0)} else {0};
        Some((pin,rank,std::cmp::Reverse(usage),i))
    }).collect::<Vec<_>>();
    matches.sort_unstable();
    rows.extend(matches.into_iter().map(|(_,_,_,i)| (apps[i].name.clone(),Action::Launch(i))));
    rows
}

#[test]
fn providers_copy_math_and_emoji_without_interpreting_commands() {
    assert_eq!(calculate(" 4 * (2 + 3) - 2^3^2"), Some("-492".into()));
    for input in ["1/0","1+2x","(3+","exec(1)","4 4","2^9999"] { assert_eq!(calculate(input), None); }
    let result = results("/emo smile",&[],&Value::Null,&Status::default());
    assert!(result.iter().any(|(_,a)| matches!(a,Action::Copy(s) if s == "😀")));
    let apps = [App::fixture("File Manager"),App::fixture("fm")];
    let rows = results("fm",&apps,&Value::Null,&Status::default());
    assert!(matches!(rows.as_slice(), [(_,Action::Launch(1)),(_,Action::Launch(0))]));
}

#[derive(Clone,Debug,PartialEq,serde::Deserialize)]
#[serde(default)]
pub struct Options {
    pub default_view:String,
    pub categories:bool,
    pub category_icons_only:bool,
    pub show_settings_button:bool,
    pub show_session_button:bool,
    pub show_icons:bool,
    pub track_usage:bool,
    pub sort_by_usage:bool,
}

impl Default for Options {
    fn default()->Self {
        Self {default_view:"all".into(),categories:true,category_icons_only:false,
            show_settings_button:true,show_session_button:true,show_icons:true,track_usage:true,sort_by_usage:true}
    }
}

impl Options {
    pub fn read(value:Option<&toml::Value>)->std::io::Result<Self> {
        let Some(v)=value else {return Ok(Self::default())};
        let opts:Self=v.clone().try_into().map_err(std::io::Error::other)?;
        if !matches!(opts.default_view.as_str(),"all"|"recent"|"pinned"|"categories") {
            return Err(std::io::Error::other("Choose all, recent, pinned or categories"));
        }
        Ok(opts)
    }
}

const CATEGORIES: &[(&str,&str,char)]=&[
    ("Internet","Network",'\u{eb54}'), ("Multimedia","AudioVideo;Audio;Video",'\u{ed46}'),
    ("Development","Development",'\u{ea77}'), ("Games","Game",'\u{f1d2}'),
    ("Graphics","Graphics",'\u{eb0a}'), ("Office","Office",'\u{ea46}'),
    ("Education","Education;Science",'\u{ecf7}'), ("System","System",'\u{eb20}'),
    ("Utilities","Utility;Settings",'\u{eb40}'),
];

pub fn category(tokens:&str)->Option<usize> {
    tokens.split(';').find_map(|token|CATEGORIES.iter().position(|(_,keys,_)|keys.split(';').any(|k|k==token)))
}

const PROVIDERS:&[(&str,&str,char)]=&[
    ("Windows","/win ",'\u{eb2d}'),("Calculator","/calc ",'\u{eb80}'),
    ("Emoji","/emo ",'\u{eaf7}'),("Wallpapers","/wall ",'\u{eb0a}'),
    ("Settings","/settings ",'\u{eb20}'),("Session","/session ",'\u{eb0d}'),
];

#[derive(Default)]
pub struct Browser {
    pub hint:Option<&'static str>,
    pub view:String,
    pub category:Option<usize>,
    pub menu:Option<(usize,usize)>,
    pins:Vec<usize>,
    recent:Vec<usize>,
    counts:Vec<u64>,
    wallpaper_counts:std::collections::HashMap<String,u64>,
    simple:bool,
    sort:bool,
}

fn document(path:&std::path::Path)->std::io::Result<serde_json::Map<String,Value>> {
    match std::fs::read(path) {
        Ok(data)=>Ok(serde_json::from_slice(&data)?),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(Default::default()),
        Err(e)=>Err(e),
    }
}

fn record_in(dir:&std::path::Path,provider:&str,id:&str)->std::io::Result<()> {
    let counts=dir.join("usage_counts.json");
    let recent=dir.join("recently_used.json");
    let mut usage=document(&counts)?;
    let mut history=document(&recent)?;
    let entries=usage.entry(provider).or_insert_with(||json!({})).as_object_mut()
        .ok_or_else(||std::io::Error::other("Invalid frequency data"))?;
    let count=entries.entry(id).or_insert(json!(0));
    *count=json!(count.as_u64().ok_or_else(||std::io::Error::other("Invalid usage count"))?.saturating_add(1));
    let ids=history.entry(provider).or_insert_with(||json!([])).as_array_mut()
        .ok_or_else(||std::io::Error::other("Invalid recent history"))?;
    if ids.iter().any(|v|!v.is_string()) {return Err(std::io::Error::other("Invalid recent item"));}
    ids.retain(|v|v!=id);
    ids.insert(0,json!(id));
    ids.truncate(20);
    crate::config::editor::write(&counts,&serde_json::to_string_pretty(&usage)?)?;
    crate::config::editor::write(&recent,&serde_json::to_string_pretty(&history)?)
}

pub fn record(provider:&str,id:&str) {
    if let Err(e)=settings::root("STATE",".local/state").and_then(|dir|record_in(&dir,provider,id)) {
        tracing::warn!(%e,"Could not save launcher history");
    }
}

impl Browser {
    pub fn open(settings:&Settings,apps:&[App])->Self {
        let mut browser=Self {view:if settings.launcher_simple {"all".into()} else {settings.launcher.default_view.clone()},..Self::default()};
        browser.configure(settings,apps);
        browser
    }

    pub fn configure(&mut self,settings:&Settings,apps:&[App]) {
        self.pins=settings.launcher_pins.iter().filter_map(|id|App::find(apps,id)).collect();
        self.simple=settings.launcher_simple;
        self.sort=settings.launcher.track_usage && settings.launcher.sort_by_usage;
        self.recent.clear();
        self.counts.clear();
        self.wallpaper_counts.clear();
        if settings.launcher.track_usage && let Ok(dir)=settings::root("STATE",".local/state") {
            self.load(&dir,apps);
        }
        if (self.simple && self.view!="recent") || (self.view=="pinned" && self.pins.is_empty()) ||
            (self.view=="recent" && self.recent.is_empty()) ||
            (self.view=="categories" && !apps.iter().any(|a|a.category.is_some())) {
            self.view="all".into();
        }
        if self.simple && !settings.launcher.categories {self.category=None;self.view="all".into();}
    }

    fn load(&mut self,dir:&std::path::Path,apps:&[App]) {
        if let Ok(history)=document(&dir.join("recently_used.json"))
            && let Some(ids)=history.get("Applications").and_then(Value::as_array) {
            self.recent=ids.iter().take(20).filter_map(|v|apps.iter().position(|a|v==&a.path)).collect();
        }
        if let Ok(usage)=document(&dir.join("usage_counts.json")) {
            if let Some(counts)=usage.get("Applications") {
                self.counts=apps.iter().map(|a|counts.get(&a.path).and_then(Value::as_u64).unwrap_or(0)).collect();
            }
            if let Some(counts)=usage.get("Wallpaper").and_then(Value::as_object) {
                self.wallpaper_counts=counts.iter().filter_map(|(path,n)|Some((path.clone(),n.as_u64()?))).collect();
            }
        }
    }
}

fn find_launch(rows:&[(String,Action)],index:usize)->usize {
    rows.iter().position(|(_,a)|matches!(a,Action::Launch(i) if *i==index)).unwrap_or(0)
}

impl Shell {
    pub fn app_menu(&mut self,index:usize) {
        if self.status.launcher.menu.is_none() {
            self.status.launcher.menu=Some((index,self.selected));
            self.selected=0;
            self.redraw();
        }
    }

    pub fn save_launcher(&mut self,key:&str,value:toml::Value) {
        let current=results(&self.query,&self.apps,&self.snapshot,&self.status).get(self.selected)
            .and_then(|(_,a)|if let Action::Launch(i)=a {Some(*i)} else {None});
        if let Err(err)=settings::save(&[(key,value)]) {
            self.notify("Launcher".into(),err.to_string());
            return;
        }
        self.status.launcher.menu=None;
        let reply=self.message("config-reload");
        if reply.starts_with("error:") {self.notify("Launcher".into(),reply);return;}
        if let Some(i)=current {
            self.selected=find_launch(&results(&self.query,&self.apps,&self.snapshot,&self.status),i);
        }
        self.redraw();
    }
}

pub fn hint(action:&Action,settings:&Settings)->Option<&'static str> {
    Some(match action {
        Action::Browse(_,Some(index))=>CATEGORIES[*index].0,
        Action::Browse("pinned",_)=>"Pinned applications",
        Action::Browse("recent",_)=>"Recently used",
        Action::Browse("categories",_)=>"Categories",
        Action::Browse(..)=>"All applications",
        Action::Provider("/")=>"Providers",
        Action::Provider("/settings ")=>"Search desktop settings",
        Action::Tab("settings")=>"Open Settings",
        Action::Tab("session")=>"Session actions",
        Action::LauncherToggle("shell.launcher.app_grid")=>if settings.launcher_grid {"List view"} else {"Grid view"},
        Action::LauncherToggle(_)=>if settings.launcher.sort_by_usage {"Alphabetical order"} else {"Sort by frequency"},
        _=>return None,
    })
}

pub fn grid(query:&str,list:&[(String,Action)])->bool {
    (query=="/" || !query.starts_with('/') || query.starts_with("/pinned")) &&
        list.iter().all(|(_,a)|matches!(a,Action::Launch(_)|Action::PickProvider(_)))
}

pub fn draw(c:&Canvas,settings:&Settings,apps:&[App],state:&Value,status:&Status,query:&str,
            selected:usize,hits:&mut Vec<ui::Hit>,colors:[u32;5]) {
    let [bg,fg,muted,tile,accent]=colors;
    let ink=settings.color("mOnPrimary",bg);
    let opts=&settings.launcher;
    let browser=&status.launcher;
    let simple=settings.launcher_simple;
    let bottom=!simple && settings.search_bottom;
    let toolbar=if bottom {c.h-62} else {14};
    let mut top=if bottom {14} else {72};
    let mut right=c.w-16;
    let mut tool=|glyph,action,active| {
        right-=42;
        c.rect(right,toolbar+2,42,42,14,if active {accent}else{tile});
        c.symbol(glyph,right+21,toolbar+23,if active {ink}else{fg});
        hits.push(ui::Hit{x:right,y:toolbar+2,w:42,h:42,action});
        right-=8;
    };
    tool('\u{eb55}',Action::Close,false);
    if !simple && opts.show_session_button {tool('\u{eb0d}',Action::Tab("session"),false);}
    if !simple && opts.show_settings_button {tool('\u{eb20}',Action::Tab("settings"),false);}
    let left=if simple {16} else {
        c.rect(16,toolbar+1,44,44,22,accent);
        c.symbol('\u{eb4d}',38,toolbar+23,ink);
        hits.push(ui::Hit{x:16,y:toolbar+1,w:44,h:44,action:Action::Provider("/settings ")});
        70
    };
    c.rect(left,toolbar,right-left,46,16,tile);
    c.symbol('\u{eb1c}',left+22,toolbar+23,accent);
    let prompt=if right-left<380 {"Search apps or type /"} else {"Search applications or type / for providers"};
    c.text(left+44,toolbar+14,right-left-56,if query.is_empty() {prompt} else {query},if query.is_empty(){muted}else{fg});
    let list=results(query,apps,state,status);
    let view=if query.starts_with('/') {"providers"} else if !query.is_empty() {"all"}
        else if browser.view.is_empty() {"all"} else {&browser.view};
    let categories:Vec<_>=CATEGORIES.iter().enumerate().filter(|(i,_)|apps.iter().any(|a|a.category==Some(*i))).collect();
    if !simple {
        let mut tabs=vec![];
        if !browser.recent.is_empty() {tabs.push(("Recent","recent",'\u{ebea}'));}
        if !browser.pins.is_empty() {tabs.push(("Pinned","pinned",'\u{f68d}'));}
        tabs.push(("All","all",'\u{ebb6}'));
        if !categories.is_empty() {tabs.push(("Categories","categories",'\u{10096}'));}
        tabs.push(("Providers","providers",'\u{f6d7}'));
        let mut limit=c.w-16;
        for (key,glyph) in [("shell.launcher.app_grid",if settings.launcher_grid {'\u{eb6b}'} else {'\u{edba}'}),
            ("shell.launcher.sort_by_usage",if opts.sort_by_usage {'\u{ef18}'} else {'\u{fd96}'})] {
            if key.ends_with("sort_by_usage") && (!opts.track_usage || !matches!(view,"all"|"categories")) {continue;}
            limit-=38;
            c.rect(limit,top,38,36,12,tile);
            c.symbol(glyph,limit+19,top+18,fg);
            hits.push(ui::Hit{x:limit,y:top,w:38,h:36,action:Action::LauncherToggle(key)});
            limit-=8;
        }
        let span=((limit-16)/tabs.len() as i32).min(134);
        for (i,(label,id,glyph)) in tabs.into_iter().enumerate() {
            let x=16+i as i32*span;
            let active=view==id;
            let color=if active {ink}else{fg};
            c.rect(x,top,span-6,36,12,if active {accent}else{tile});
            if c.w<680 || span<98 {c.symbol(glyph,x+(span-6)/2,top+18,color);}
            else {c.centered(x+2,top+9,span-10,label,color);}
            let action=if id=="providers" {Action::Provider("/")} else {Action::Browse(id,None)};
            hits.push(ui::Hit{x,y:top,w:span-6,h:36,action});
        }
        top+=44;
    }
    if query.is_empty() && (simple && opts.categories || view=="categories") && !categories.is_empty() {
        let mut chips=vec![("All",'\u{ebb6}',if simple {"all"} else {"categories"},None)];
        if simple && !browser.recent.is_empty() {chips.push(("Recent",'\u{ebea}',"recent",None));}
        chips.extend(categories.iter().map(|(i,(name,_,glyph))|(*name,*glyph,"categories",Some(*i))));
        let span=((c.w-32)/chips.len() as i32).min(126);
        for (i,(name,glyph,id,cat)) in chips.into_iter().enumerate() {
            let x=16+i as i32*span;
            let active=browser.category==cat && (id=="recent")== (view=="recent");
            c.rect(x,top,span-5,30,11,if active {accent}else{tile});
            let color=if active {ink}else{fg};
            if span<104 || opts.category_icons_only {c.symbol(glyph,x+(span-5)/2,top+15,color);}
            else {c.centered(x+1,top+6,span-7,name,color);}
            hits.push(ui::Hit{x,y:top,w:span-5,h:30,action:Action::Browse(id,cat)});
        }
        top+=38;
    }
    let footer=if bottom {toolbar-31} else {c.h-33};
    let available=footer-top-5;
    let step=ui::page_size("launcher",(c.w as u32,c.h as u32));
    let first=selected/step*step;
    let pages=list.len().div_ceil(step);
    let grid=settings.launcher_grid && grid(query,&list);
    let options=matches!(list.get(selected),Some((_,Action::Launch(_))));
    if list.is_empty() {
        c.centered(20,top+available/2-10,c.w-40,if query.starts_with("/calc") {"Try /calc 12 * (7 + 3)"} else {"No matching results"},muted);
    }
    for (index,(label,action)) in list.into_iter().enumerate().skip(first).take(step) {
        let slot=(index-first) as i32;
        let (x,y,w,h)=if grid {
            let col=(c.w-26)/4;
            (16+slot%4*col,top+slot/4*(available/2),col-6,available/2-6)
        } else {
            let stride=(available/step as i32).min(51);
            (16,top+slot*stride,c.w-32,stride-4)
        };
        let active=selected==index;
        let text=if active {ink} else {fg};
        c.rect(x,y,w,h,if grid {16} else {10},if active {accent}else{tile});
        let size=if grid {(h-41).min(66)} else {(h-4).min(32)};
        let cx=if grid {x+w/2} else {x+15+size/2};
        let cy=y+if grid {(h-25)/2} else {h/2};
        let icon=match action {
            Action::Launch(i) if opts.show_icons=> {
                if let Some(icon)=apps[i].icon() {c.icon(icon,cx-size/2,cy-size/2,size,1.);}
                else {c.symbol('\u{ebb6}',cx,cy,text);}
                true
            }
            Action::PickProvider(prefix)=> {
                if let Some((_,_,glyph))=PROVIDERS.iter().find(|(_,p,_)|*p==prefix) {c.symbol(*glyph,cx,cy,text);}
                true
            }
            _=>false,
        };
        let pinned=matches!(action,Action::Launch(i) if browser.pins.contains(&i));
        if pinned { c.symbol('\u{f68d}',x+w-18,if grid {y+18} else {cy},text); }
        if grid {c.centered(x+6,if icon {y+h-30} else {y+h/2-9},w-12,&label,text);}
        else {
            let inset=if icon {size+26} else {14};
            let room=w-inset-if pinned {40} else {15};
            if let Action::Launch(i)=action && h>=36 && !apps[i].subtitle.is_empty() && browser.menu.is_none() {
                c.text(x+inset,cy-18,room,&label,text);
                c.text(x+inset,cy,room,&apps[i].subtitle,if active {ink}else{muted});
            } else { c.text(x+inset,y+(h-18)/2,room,&label,text); }
        }
        hits.push(ui::Hit{x,y,w,h,action});
    }
    let keys=if browser.menu.is_some() {"Enter   Select     Esc   Back"}
        else if options {"Enter   Open     Shift+Enter   Options     Esc   Close"} else {"Enter   Select     Esc   Close"};
    c.text(20,footer,c.w-178,browser.hint.unwrap_or(keys),muted);
    if pages>1 {
        c.centered(c.w-118,footer,68,&format!("{} / {pages}",first/step+1),fg);
        for (x,label,delta) in [(c.w-152,"‹",-1),(c.w-46,"›",1)] {
            c.rect(x,footer-3,30,24,8,tile);
            c.centered(x,footer,30,label,fg);
            hits.push(ui::Hit{x,y:footer-3,w:30,h:24,action:Action::Page(delta)});
        }
    }
}

#[test]
fn usage_keeps_other_providers_and_rejects_damaged_history() {
    let dir=std::env::temp_dir().join(format!("paw-launch-{}",std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let apps=[App::fixture("Alpha"),App::fixture("Beta")];
    record_in(&dir,"Wallpaper","/test/image.png").unwrap();
    for index in [1,1,0] {record_in(&dir,"Applications",&apps[index].path).unwrap();}
    let mut status=Status::default();
    status.launcher.load(&dir,&apps);
    assert_eq!(status.launcher.wallpaper_counts["/test/image.png"],1);
    assert_eq!(status.launcher.recent,[0,1]);
    assert_eq!(status.launcher.counts,[1,2]);
    let first=|s:&Status|results("",&apps,&Value::Null,s)[0].0.clone();
    assert_eq!(first(&status),"Alpha");
    status.launcher.sort=true;
    assert_eq!(first(&status),"Beta");
    assert_eq!(find_launch(&results("",&apps,&Value::Null,&status),0),1);
    status.launcher.view="recent".into();
    assert_eq!(first(&status),"Alpha");
    let counts=dir.join("usage_counts.json");
    let recent=dir.join("recently_used.json");
    assert_eq!(document(&counts).unwrap()["Wallpaper"]["/test/image.png"],1);
    assert_eq!(document(&recent).unwrap()["Wallpaper"][0],"/test/image.png");
    let before=std::fs::read(&counts).unwrap();
    std::fs::write(&recent,"broken").unwrap();
    assert!(record_in(&dir,"Applications","Alpha").is_err());
    assert_eq!(std::fs::read(&counts).unwrap(),before);
    assert_eq!(std::fs::read_to_string(&recent).unwrap(),"broken");
    std::fs::remove_file(counts).unwrap();
    std::fs::remove_file(recent).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn views_respect_categories_pins_and_disabled_tracking() {
    let mut apps=[App::fixture("Alpha"),App::fixture("Beta")];
    apps[0].category=category("Other;Network;Utility;");
    apps[1].category=category("Science;");
    assert_eq!(apps[0].category,Some(0));
    assert_eq!(apps[1].category,Some(6));
    let mut status=Status::default();
    let mut settings=Settings::from_values(&toml::from_str("[shell.launcher]\ntrack_usage=false\ndefault_view='recent'\npinned=['Beta.desktop']").unwrap()).unwrap();
    status.launcher=Browser::open(&settings,&apps);
    assert_eq!(status.launcher.view,"all");
    assert!(!status.launcher.sort);
    assert_eq!(results("/pinned",&apps,&Value::Null,&status)[0].0,"Beta");
    assert_eq!(results("/",&apps,&Value::Null,&status).len(),PROVIDERS.len());
    status.launcher.category=Some(0);
    assert_eq!(results("",&apps,&Value::Null,&status).len(),1);
    assert_eq!(results("beta",&apps,&Value::Null,&status)[0].0,"Beta");
    settings.launcher_simple=true;
    status.launcher=Browser::open(&settings,&apps);
    assert_eq!(results("",&apps,&Value::Null,&status)[0].0,"Beta");
    status.launcher.menu=Some((1,0));
    assert!(matches!(results("",&apps,&Value::Null,&status)[1].1,Action::LauncherPin(1)));
}

#[test]
fn toolbar_category_and_provider_targets_fit_full_and_simple_launchers() {
    let apps:Vec<_>=CATEGORIES.iter().enumerate().map(|(i,(name,_,_))| {
        let mut app=App::fixture(name);
        app.category=Some(i);
        app.subtitle="Example application".into();
        app
    }).collect();
    let mut settings=Settings::from_values(&toml::from_str("theme.builtin='Tokyo-Night'").unwrap()).unwrap();
    let mut status=Status::default();
    status.launcher.view="categories".into();
    status.launcher.pins=vec![1,2];
    status.launcher.recent=vec![3];
    for (n,(w,h,simple,grid,query)) in [(760,500,false,true,""),(560,380,false,false,""),
        (560,500,true,false,""),(760,500,false,true,"/"),(560,380,false,true,"")].into_iter().enumerate() {
        settings.launcher_simple=simple;
        settings.launcher_grid=grid;
        let mut hits=vec![];
        let mut pixels=vec![0;(w*h*4) as usize];
        Canvas::paint(&mut pixels,w,h,1,|c|ui::draw(c,Kind::Panel,"",&settings,&Value::Null,&apps,
            Some("launcher"),query,0,"",None,None,&status,&mut hits));
        assert_eq!(hits.iter().filter(|h|matches!(h.action,Action::PickProvider(_))).count(),if query=="/" {6} else {0});
        assert_eq!(hits.iter().filter(|h|matches!(h.action,Action::Browse(_,Some(_)))).count(),if query=="/" {0} else {9});
        for (i,a) in hits.iter().enumerate() {
            assert!(a.x>=0 && a.y>=0 && a.w>0 && a.h>0 && a.x+a.w<=w && a.y+a.h<=h,"case {n}");
            for b in &hits[..i] {
                assert!(a.x+a.w<=b.x || b.x+b.w<=a.x || a.y+a.h<=b.y || b.y+b.h<=a.y,"case {n}");
            }
        }
    }
}
