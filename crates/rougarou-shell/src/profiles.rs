//! Profiles: what the desktop does, in one plain file each, to switch between and to keep in git.
//! How it looks is for styles and saved looks, and what belongs to this computer stays on it.
use super::{
    Result, Shell,
    preferences::{Change, bars::tidy, catalog},
    settings::{self, built_in, merge},
    styles::{at, leaves, visual},
};
use crate::config::{
    editor::{self, Editor, effective, put},
    shortcuts::portable,
};
use std::{fs, io::ErrorKind, path::PathBuf};
use toml::{Table, Value};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    /// How things look, which styles and saved looks change.
    Look,
    /// What the desktop does, which goes into profiles.
    Function,
    /// What belongs to this computer, such as its monitors, or decides who may do what on it.
    Local,
}

/// What a setting is about. Those of the compositor are under `rougarou`.
pub fn part(path: &[String]) -> Part {
    use Part::*;
    // One value in place of a table would lose all that is in it.
    if at(built_in(), path).is_some_and(Value::is_table) {
        return Local;
    }
    let path: Vec<&str> = path.iter().map(String::as_str).collect();
    match path[..] {
        ["rougarou", ref path @ ..] => match path {
            ["bindings" | "window_rules" | "scratchpads" | "autostart" | "session", ..]
            | ["layout", "tab_grouping"]
            | ["overview", "scratchpad_position"] => Function,
            ["input", "touch_monitor" | "tablet_monitor", ..] => Local,
            ["input", ..] => Function,
            ["appearance" | "animations" | "layout" | "overview" | "theme" | "colors", ..] => Look,
            _ => Local,
        },
        ["bar", _, "actions", _, ..] | ["bar", _, "dead_zone", "actions", _, ..] | ["dock", "pinned"] => Function,
        ["bar", _, "monitor", ..] | ["dock", "monitor", ..] => Local,
        ["theme" | "wallpaper" | "bar" | "bar_presets" | "dock" | "desktop_icons" | "accessibility"
        | "desktop_widgets" | "lockscreen_widgets", ..] => Look,
        ["widget", _, key, ..] => if visual(key) { Look } else { Function },
        ["control_center", "width"] | ["shell", "launcher", "width"] | ["shell", "window_switcher", "style"] => Look,
        ["widget"] | ["widget", _] | ["location" | "storage", ..]
        | ["osd" | "notification" | "lockscreen", "monitors", ..]
        | ["lockscreen", "allow_empty_password", ..]
        | ["shell", "avatar_path" | "setup_wizard_enabled" | "clipboard_read_command", ..]
        | ["brightness", "ignore_mmids", ..]
        | ["system", "monitor", "cpu_temp_sensor_path", ..] => Local,
        ["osd" | "notification" | "lockscreen", key, ..] => {
            let looks = ["background_", "border", "blur", "offset_", "position", "tint_", "transition"];
            let same = ["edge_smoothness", "orientation", "scale", "wallpaper", "width"];
            if looks.iter().any(|start| key.starts_with(start)) || same.contains(&key) { Look } else { Function }
        }
        ["shell", "animation" | "app_icon_color" | "app_icon_colorize" | "button_borders" | "card_borders" | "corner_radius_scale"
        | "font_family" | "input_borders" | "panel" | "password_style" | "popup_borders" | "popup_shadows"
        | "screen_corners" | "settings_window_translucent" | "shadow" | "surface_style", ..] => Look,
        // One that Rougarou doesn't know would be ignored without a word.
        [top, ..] if built_in().get(top).is_some() => Function,
        _ => Local,
    }
}

/// The compositor's sections that are for profiles as a whole.
const WHOLE: [&str; 5] = ["autostart", "bindings", "scratchpads", "session", "window_rules"];
/// And those that only are in part.
const PARTLY: [&str; 3] = ["input", "layout", "overview"];

fn functional(doc: &Value) -> Vec<Vec<String>> {
    let mut paths = vec![];
    leaves(doc.as_table().unwrap_or(&Table::new()), &[], &mut paths);
    paths.retain(|path| part(path) == Part::Function);
    paths
}

/// The part of these values that does something, with the compositor's sections whole, as undoing puts them back whole.
pub fn working(values: &[Change]) -> Vec<Change> {
    let mut out = vec![];
    for (path, value) in values {
        let partly = path[0] == "rougarou" && PARTLY.contains(&path[1].as_str());
        if partly || part(path) == Part::Function {
            out.push((path.clone(), value.clone()));
        } else if let Some(value @ Value::Table(table)) = value {
            let mut paths = vec![];
            leaves(table, path, &mut paths);
            // Clicks on the bar of one monitor are for this computer only, but still somebody's work.
            let clicks = |path: &[String]| path[0] == "bar" && path.iter().any(|k| k == "actions");
            paths.retain(|path| part(path) == Part::Function || clicks(path));
            for leaf in paths {
                let value = at(value, &leaf[path.len()..]).cloned();
                out.push((leaf, value));
            }
        }
    }
    out
}

/// The name of the bar that shows, which is one of two.
fn bar_of(user: &Value) -> &'static str {
    let has = |id| user.get("bar").is_some_and(|bars| bars.get(id).is_some());
    if !has("default") && has("main") { "main" } else { "default" }
}

/// Leaves only this bar, under another name.
fn with_bar(doc: &Value, from: &str, to: &str) -> Value {
    let mut doc = doc.clone();
    if let Some(Value::Table(bars)) = doc.get_mut("bar") {
        let bar = bars.remove(from);
        bars.clear();
        bars.extend(bar.map(|bar| (to.into(), bar)));
    }
    doc
}

/// What goes into a profile, from the user's settings and the compositor's.
fn taken(user: &Value, windows: &Value) -> Result<Value> {
    // Always under the usual name, as it is for whichever bar is there where it gets used.
    let mut all = with_bar(user, bar_of(user), "default");
    put(&mut all, &["rougarou"], Some(windows.clone()))?;
    let mut out = Value::Table(Table::new());
    // Also an empty one, as that is what the user has then.
    for section in WHOLE {
        if let Some(value) = windows.get(section) {
            let value = if section == "bindings" { portable(value)? } else { value.clone() };
            put(&mut all, &["rougarou", section], None)?;
            put(&mut out, &["rougarou", section], Some(value))?;
        }
    }
    for path in functional(&all) {
        let value = at(&all, &path).cloned();
        put(&mut out, &path, value)?;
    }
    Ok(out)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    /// Whether it may run a program.
    pub runs: bool,
}

/// What using a profile does.
#[derive(Default)]
pub struct Plan {
    pub changes: Vec<Change>,
    /// The same to read, with what may run programs first.
    pub lines: Vec<Line>,
    /// What is in the file but not for a profile.
    pub ignored: Vec<String>,
}

/// Text with what could make it read as something else written out, such as marks that turn its direction.
fn plain(text: &str) -> String {
    let hidden = |c: char| c.is_control() || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    text.chars().map(|c| if hidden(c) { c.escape_unicode().to_string() } else { c.into() }).collect()
}

fn line(path: &[String], old: Option<&Value>, new: Option<&Value>) -> Line {
    let say = |v: Option<&Value>| v.map_or("not set".into(), Value::to_string);
    let runs = path.iter().any(|k| {
        // Some only switch on what was there to run already.
        ["commands", "autostart", "hooks", "actions", "hot_corners", "idle", "power", "restore_apps"].contains(&k.as_str())
            || k.ends_with("command")
            || k.starts_with("run")
    }) || new.is_some_and(|v| v.to_string().contains("command"));
    let name = path.strip_prefix(&["rougarou".to_string()]).unwrap_or(path).join(".");
    Line { text: plain(&format!("{name}: {} → {}", say(old), say(new))), runs }
}

/// `hand` is from the user's own files and `saved` from Settings, `windows` is the compositor's and `base` the same without what Settings saved.
/// What the profile says nothing about goes back to the user's own files, or to the default.
fn plan(profile: &Value, hand: &Value, saved: &Value, windows: &Value, base: &Value) -> Result<Plan> {
    let mut plan = Plan::default();
    let mut user = hand.clone();
    merge(&mut user, saved.clone());
    let bar = bar_of(&user);
    let (file, source) = (profile, bar_of(profile));
    let profile = &with_bar(file, source, bar);
    // Widgets are filled in with what is built in, so a style that writes that out changes nothing. Others, such as `idle`, are not.
    let filled = |path: &[String]| at(built_in(), path).filter(|_| path[0] == "widget");
    let wanted = functional(profile);
    for path in wanted.iter().filter(|path| path[0] != "rougarou") {
        let (old, new) = (at(&user, path), at(profile, path));
        if old.or(filled(path)) != new {
            plan.changes.push((path.clone(), new.filter(|_| at(hand, path) != new).cloned()));
            plan.lines.push(line(path, old, new));
        }
    }
    for path in functional(saved) {
        // A widget of the user's own is on a bar, and bars stay.
        // The first one of these has no type, and is nothing until the user fills it in.
        let blank = path[0] == "widget" && ["custom_button", "text"].contains(&path[1].as_str());
        let made = path[0] == "widget"
            && at(built_in(), &path[..2]).is_none()
            && (blank || !catalog::widgets().iter().any(|(id, ..)| *id == path[1]))
            && (path[2] == "type"
                || !wanted.iter().any(|other| other.starts_with(&path[..2]))
                    && (blank || at(&user, &path[..2]).is_some_and(|w| w.get("type").is_some())));
        let (old, new) = (at(saved, &path), at(hand, &path));
        let other = path[0] == "bar" && path[1] != bar;
        if at(profile, &path).is_none() && !made && !other && old != new.or(filled(&path)) {
            plan.lines.push(line(&path, old, new));
            plan.changes.push((path, None));
        }
    }

    let empty = Value::Table(Table::new());
    for section in WHOLE.into_iter().chain(PARTLY) {
        let path = ["rougarou", section].map(String::from);
        let tidy = |v: Option<&Value>| -> Result<Value> {
            let v = v.unwrap_or(&empty);
            if section == "bindings" { portable(v) } else { Ok(v.clone()) }
        };
        let (now, base) = (tidy(windows.get(section))?, tidy(base.get(section))?);
        let own = at(profile, &path);
        if own.is_some_and(|own| !own.is_table()) {
            return Err(format!("rougarou.{section} is not a table of settings.").into());
        }
        let want = if PARTLY.contains(&section) {
            // Only a part of these is for profiles.
            let mut want = now.clone();
            let mut all = vec![];
            for doc in [Some(&now), Some(&base), own].into_iter().flatten().filter_map(Value::as_table) {
                leaves(doc, &path, &mut all);
            }
            for leaf in all.iter().filter(|leaf| part(leaf) == Part::Function) {
                let value = at(profile, leaf).or_else(|| at(&base, &leaf[2..]));
                put(&mut want, &leaf[2..], value.cloned())?;
            }
            want
        } else if own.is_some() {
            tidy(own)?
        } else {
            base.clone()
        };
        if want == now {
            continue;
        }
        let mut all = vec![];
        for doc in [&now, &want].into_iter().filter_map(Value::as_table) {
            leaves(doc, &path, &mut all);
        }
        all.sort();
        all.dedup();
        let told = plan.lines.len();
        for leaf in all {
            let (old, new) = (at(&now, &leaf[2..]), at(&want, &leaf[2..]));
            if old != new {
                plan.lines.push(line(&leaf, old, new));
            }
        }
        if plan.lines.len() == told {
            plan.lines.push(line(&path, Some(&now), Some(&want)));
        }
        plan.changes.push((path.to_vec(), (want != base).then_some(want)));
    }
    plan.lines.sort_by_key(|line| !line.runs);
    let mut all = vec![];
    leaves(file.as_table().ok_or("A profile is a table of settings.")?, &[], &mut all);
    let used = |path: &[String]| match path {
        [top, id, rest @ ..] if top == "bar" => {
            id == source && wanted.contains(&[&[top.clone(), bar.into()], rest].concat())
        }
        _ => wanted.iter().any(|used| used == path),
    };
    plan.ignored = all.iter().filter(|path| !used(path)).map(|path| plain(&path.join("."))).collect();
    Ok(plan)
}

pub fn folder() -> Result<PathBuf> {
    // Beside the compositor's files, so that one folder has it all.
    Ok(settings::root("CONFIG", ".config")?.with_file_name("profiles"))
}

fn file(name: &str) -> Result<PathBuf> {
    if name.is_empty() || name != tidy(name) || name.starts_with('.') || name.contains(|c: char| c == '/' || c.is_control()) {
        return Err("A profile needs a name of up to 40 characters, without a slash and not starting with a dot.".into());
    }
    Ok(folder()?.join(format!("{name}.toml")))
}

pub fn all() -> Vec<String> {
    let mut names: Vec<String> = folder()
        .and_then(|dir| Ok(fs::read_dir(dir)?))
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| Some(entry.file_name().to_str()?.strip_suffix(".toml")?.to_owned()))
        .filter(|name| file(name).is_ok())
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// The compositor's settings with what is on and off in `PARTLY` spelled out, as a section that leaves one out means the default and not
/// what another file says.
fn spelled_out(mut windows: Value) -> Result<Value> {
    // Only these, for the user's own files may need what Settings saved to be valid.
    let some = PARTLY.iter().filter_map(|name| Some((name.to_string(), windows.get(name)?.clone())));
    let full = effective(&Table::from_iter(some).into())?;
    for section in PARTLY {
        let mut paths = vec![];
        if let Some(Value::Table(table)) = full.get(section) {
            leaves(table, &["rougarou", section].map(String::from), &mut paths);
        }
        for path in paths.iter().filter(|path| part(path) == Part::Function) {
            put(&mut windows, &path[1..], at(&full, &path[1..]).cloned())?;
        }
    }
    Ok(windows)
}

/// Keeps the settings there are now. One with this name is replaced.
pub fn save(name: &str) -> Result<PathBuf> {
    let file = file(name)?;
    let user = settings::read_values(None)?;
    // What the shell refuses is not in effect, and must not replace a profile that works.
    settings::Settings::from_values(&user)?;
    let doc = taken(&user, &spelled_out(Editor::open()?.document)?)?;
    // A link into a folder with dotfiles stays one.
    let target = if file.is_symlink() { fs::canonicalize(&file)? } else { file.clone() };
    editor::write(&target, &toml::to_string_pretty(&doc)?)?;
    Ok(file)
}

pub fn delete(name: &str) -> Result<()> {
    Ok(fs::remove_file(file(name)?)?)
}

/// What a profile is compared with: the user's own shell settings, the saved ones, and the compositor's with and without those.
pub struct Now([Value; 4]);

pub fn now() -> Result<Now> {
    let (hand, saved) = settings::layers()?;
    let windows = Editor::open()?;
    let base = spelled_out(windows.base()?)?;
    Ok(Now([hand, saved, spelled_out(windows.document)?, base]))
}

pub fn open(name: &str, Now([hand, saved, windows, base]): &Now) -> Result<Plan> {
    let text = fs::read_to_string(file(name)?).map_err(|err| match err.kind() {
        ErrorKind::NotFound => format!("There is no profile called {name}."),
        _ => format!("{name}: {err}"),
    })?;
    let doc: Value = toml::from_str(&text).map_err(|err| format!("{name}: {err}"))?;
    plan(&doc, hand, saved, windows, base).map_err(|err| format!("{name}: {err}").into())
}

impl Shell {
    /// `seen` is what the user said yes to.
    pub fn use_profile(&mut self, name: &str, seen: Option<&[Line]>) -> Result<()> {
        let plan = open(name, &now()?)?;
        if seen.is_some_and(|seen| seen != plan.lines) {
            return Err(format!("{name} or your settings changed since. Look at what it does again.").into());
        }
        if plan.changes.is_empty() {
            return Ok(());
        }
        self.restyle(&plan.changes, None, vec![])
    }

    pub fn profile_message(&mut self, verb: &str, name: &str) -> Result<String> {
        let mut reply = match verb {
            "profile-save" => save(name)?.display().to_string(),
            "profile-use" => {
                self.use_profile(name, None)?;
                "ok".into()
            }
            _ => {
                let plan = open(name, &now()?)?;
                let ignored = plan.ignored.iter().map(|path| format!("not for a profile: {path}"));
                let lines: Vec<_> = plan.lines.into_iter().map(|line| line.text).chain(ignored).collect();
                if lines.is_empty() { "in use".into() } else { lines.join("\n") }
            }
        };
        reply.push('\n');
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str) -> Value {
        toml::from_str(text).unwrap()
    }

    /// The settings after a plan: the saved ones, and the compositor's.
    fn after(plan: &Plan, saved: &Value, windows: &Value, base: &Value) -> (Value, Value) {
        let (mut saved, mut windows) = (saved.clone(), windows.clone());
        for (path, value) in &plan.changes {
            if path[0] == "rougarou" {
                let value = value.as_ref().or_else(|| at(base, &path[1..]));
                put(&mut windows, &path[1..], value.cloned()).unwrap();
            } else {
                put(&mut saved, path, value.clone()).unwrap();
            }
        }
        (saved, windows)
    }

    #[test]
    fn a_profile_keeps_what_the_desktop_does_and_comes_back() {
        let hand = of("hooks.started='mine'\nshell.time_format='{:%H}'");
        let saved = of("theme.builtin='Nord'\nshell.font_family='Mine'\nshell.avatar_path='/me'\nlocation.address='Home'
            lockscreen.allow_empty_password=true\ndock.pinned=['kitty']\ndock.icon_size=9\nsystem.monitor.cpu_poll_seconds=3
            [widget.clock]\ntimezone='Asia/Tokyo'\ncolor='error'\n[widget.mine]\ntype='custom_button'\nactions.left='exec a'
            [bar.default]\nposition='left'\ndead_zone.actions.left='exec b'\n[idle.behavior.own]\naction='command'\ncommand='c'");
        let base = of("[bindings]\n[input]\nfocus_follows_mouse=true\n[window_rules]\nhand='1'");
        let windows = of("monitors=[]\n[bindings.commands]\n'Super+s'=['/opt/rougarou','msg','status']\n[input]\nfocus_follows_mouse=false\ntouch_monitor='DP-1'
            [layout]\ndefault='floating'\ntab_grouping=true\n[appearance]\ngaps=3\n[security]\nclipboard_clients=['x']\n[window_rules]\n'a.b'='2'");
        let user = |saved: &Value| {
            let mut user = hand.clone();
            merge(&mut user, saved.clone());
            user
        };
        let work = taken(&user(&saved), &windows).unwrap();
        for path in ["theme", "shell.font_family", "shell.avatar_path", "location", "lockscreen", "dock.icon_size", "widget.clock.color",
            "bar.default.position", "rougarou.monitors", "rougarou.appearance", "rougarou.security", "rougarou.input.touch_monitor", "rougarou.layout.default"] {
            assert!(editor::get(&work, path).is_none(), "{path}");
        }
        assert_eq!(work["rougarou"]["window_rules"]["a.b"].as_str(), Some("2"));
        assert_eq!(work["rougarou"]["bindings"]["commands"]["Super+s"][0].as_str(), Some("rougarou"));
        // What was just saved is in use, also after a trip through a file.
        let again = of(&toml::to_string_pretty(&work).unwrap());
        assert!(plan(&again, &hand, &saved, &windows, &base).unwrap().changes.is_empty());

        // An empty one takes back what Settings saved, but not the look, this computer's part or a widget that is on a bar.
        let none = plan(&of(""), &hand, &saved, &windows, &base).unwrap();
        let (plain, bare) = after(&none, &saved, &windows, &base);
        assert_eq!(functional(&plain), [["widget", "mine", "actions", "left"].as_slice(), &["widget", "mine", "type"]]);
        assert_eq!(plain["widget"]["clock"]["color"].as_str(), Some("error"));
        assert_eq!(plain["location"], saved["location"]);
        assert_eq!(bare["window_rules"], base["window_rules"]);
        assert_eq!(bare["input"], of("focus_follows_mouse=true\ntouch_monitor='DP-1'"));
        assert_eq!(bare["layout"], of("default='floating'"));
        assert_eq!([&bare["appearance"], &bare["monitors"]], [&windows["appearance"], &windows["monitors"]]);

        // A style or a saved bar writes the type out, which makes the clock no widget of the user's own.
        let mut styled = saved.clone();
        put(&mut styled, &["widget", "clock", "type"], Some("clock".into())).unwrap();
        let none = plan(&of(""), &hand, &styled, &windows, &base).unwrap();
        assert!(after(&none, &styled, &windows, &base).0["widget"]["clock"].get("timezone").is_none());
        // What was emptied stays empty, and a key that goes away is told.
        let (bound, cleared) = (of("[bindings.commands]\n'Super+Return'=['kitty','--single-instance']\n[scratchpads.a]\ncommand=['foot']"), of("[bindings.commands]\n[scratchpads]"));
        let none = taken(&of(""), &cleared).unwrap();
        assert!(plan(&none, &of(""), &of(""), &cleared, &bound).unwrap().changes.is_empty());
        let gone = plan(&none, &of(""), &of(""), &bound, &bound).unwrap();
        assert_eq!(after(&gone, &of(""), &bound, &bound).1, cleared);
        assert!(gone.lines.iter().any(|l| l.text.contains("Super+Return") && l.runs));

        // Clicks go to the bar that is there, as another one would take its place.
        let clicks = taken(&of("bar.default.actions.left='exec a'"), &of("")).unwrap();
        let main = of("bar.main.position='left'");
        let moved = plan(&clicks, &main, &of(""), &of(""), &of("")).unwrap();
        assert_eq!(moved.changes, [(["bar", "main", "actions", "left"].map(String::from).to_vec(), Some("exec a".into()))]);
        assert_eq!(taken(&of("bar.main.actions.left='exec a'"), &of("")).unwrap(), clicks);
        let both = plan(&of("bar.default.actions.left='a'\nbar.default.position='top'\nbar.main.actions.left='b'\nbar.default.dead_zone.actions=5"), &main, &of(""), &of(""), &of("")).unwrap();
        assert_eq!(both.ignored, ["bar.default.dead_zone.actions", "bar.default.position", "bar.main.actions.left"]);
        // A style writes out what is built in, which is no change. Another type is.
        for style in super::super::styles::all() {
            let mut styled = of("");
            for (path, value) in style.changes(&of(""), &of(""), "bar.default").into_iter().filter(|(path, _)| path[0] != "rougarou") {
                put(&mut styled, &path, value).unwrap();
            }
            assert!(plan(&of(""), &of(""), &styled, &of(""), &of("")).unwrap().changes.is_empty(), "{}", style.id);
            let saved = taken(&styled, &of("")).unwrap();
            assert!(plan(&saved, &of(""), &of(""), &of(""), &of("")).unwrap().changes.is_empty(), "{}", style.id);
        }
        assert_eq!(plan(&of(""), &of(""), &of("widget.clock.type='custom_button'"), &of(""), &of("")).unwrap().changes.len(), 1);
        // One of the widgets that come with it has no defaults, and the look of one is no mention of it.
        let tray = of("widget.tray.type='custom_button'\nwidget.tray.actions.left='a'");
        assert_eq!(plan(&of(""), &of(""), &tray, &of(""), &of("")).unwrap().changes.len(), 2);
        let mine = of("widget.mine.type='custom_button'\nwidget.mine.actions.left='a'");
        assert!(plan(&of("widget.mine.color='error'"), &of(""), &mine, &of(""), &of("")).unwrap().changes.is_empty());
        // Settings left one out that `config.toml` has on, so it is off.
        let (off, on) = (of("[bindings]\n[input]"), of("[bindings]\n[input]\nfocus_follows_mouse=true"));
        // The user's own files may use a scratchpad that Settings made.
        spelled_out(of("[bindings.scratchpads]\n'Super+F9'='notes'")).unwrap();
        let first = of("widget.custom_button.label='VPN'\nwidget.custom_button.actions.left='a'\nwidget.text.text='b'");
        assert!(plan(&of(""), &of(""), &first, &of(""), &of("")).unwrap().changes.is_empty());
        let [off, on] = [off, on].map(|doc| spelled_out(doc).unwrap());
        let kept = taken(&of(""), &off).unwrap();
        assert_eq!(kept["rougarou"]["input"]["focus_follows_mouse"].as_bool(), Some(false));
        assert!(plan(&kept, &of(""), &of(""), &off, &on).unwrap().changes.is_empty());
        // What is the built-in default may still have to be written, as not all of those count by themselves.
        let lock = of("idle.behavior.lock.enabled=true");
        assert_eq!(plan(&lock, &of(""), &of(""), &of(""), &of("")).unwrap().changes.len(), 1);

        // And the first one brings it all back.
        let back = plan(&work, &hand, &plain, &bare, &base).unwrap();
        assert!(back.lines[0].runs && !back.lines.last().unwrap().runs);
        assert!(back.lines.iter().any(|l| l.runs && l.text.contains("Super+s") && l.text.contains("status")));
        let (saved, windows) = after(&back, &plain, &bare, &base);
        assert_eq!(taken(&user(&saved), &windows).unwrap(), work);
    }

    #[test]
    fn what_undoing_would_lose_is_found_inside_looks() {
        let path = |p: &str| p.split('.').map(String::from).collect::<Vec<_>>();
        let found = working(&[
            (path("widget.clock"), Some(of("color='error'\nactions.left='exec a'"))),
            (path("rougarou.layout"), Some(of("default='floating'\ntab_grouping=true"))),
            (path("bar.default"), Some(of("position='left'\nmonitor.DP-1.dead_zone.actions.left='a'"))),
            (path("rougarou.bindings"), None),
            (path("theme.mode"), Some("light".into())),
        ]);
        let paths: Vec<_> = found.iter().map(|(path, _)| path.join(".")).collect();
        assert_eq!(paths, ["widget.clock.actions.left", "rougarou.layout", "bar.default.monitor.DP-1.dead_zone.actions.left", "rougarou.bindings"]);
    }

    #[test]
    fn a_profile_from_elsewhere_cannot_reach_the_look_or_what_is_local() {
        let empty = of("");
        let doc = of("theme.mode='light'\nnonsense.x=1\nwidget.clock=5\nbrightness=3\nsystem=3\nshell.clipboard_read_command=true\n[rougarou]\nmonitors=[{connector='x'}]
            [rougarou.security]\nclipboard_clients=['x']\n[rougarou.made_up]\na=1\n[rougarou.layout]\ndefault='monocle'");
        let plan = plan(&doc, &empty, &empty, &empty, &empty).unwrap();
        assert!(plan.changes.is_empty() && plan.lines.is_empty());
        assert_eq!(plan.ignored.len(), 10);
        assert!(super::plan(&of("rougarou.window_rules=1"), &empty, &empty, &empty, &empty).is_err());
        for (path, runs) in [("shell.session.power.shutdown", true), ("session.restore_apps", true), ("dock.pinned", false)] {
            let path: Vec<_> = path.split('.').map(String::from).collect();
            assert_eq!(line(&path, None, Some(&"x".into())).runs, runs);
        }
        assert_eq!(line(&["a".into()], None, Some(&"b\u{202e}".into())).text, "a: not set → \"b\\u{202e}\"");
        for name in ["", "..", "../x", "a/b", ".x", " x", "a\nb"] {
            assert!(file(name).is_err(), "{name}");
        }
    }
}
