use super::*;

#[derive(Clone)]
#[allow(clippy::enum_variant_names)]
pub enum Action {
    /// A bar widget, by its id.
    Widget(String),
    /// A tray item, one of its submenus, or an entry of its menu.
    Tray(String),
    TrayMenu(String, i32),
    TrayClick(String, i32),
    /// An extra action from an application's desktop file.
    AppAction(usize, String),
    Shot(shot::Act),
    Shelf(shelf::Act),
    Picker(picker::Act),
    Welcome(welcome::Act),
    Commands(Vec<Value>),
    Clip(clipboard::Act),
    Tab(&'static str),
    Center(center::Act),
    Browse(&'static str, Option<usize>),
    LauncherToggle(&'static str),
    LauncherPin(usize),
    PickProvider(&'static str),
    Provider(&'static str),
    Invoke(u64, Option<usize>),
    /// An item of the dock, in the bar.
    Dock(usize),
    /// An application to pin to, or take from, the dock of an output.
    Pin(String, String),
    Task(taskbar::Task),
    Session(usize),
    Den(den::Act),
    Auth(auth::Act),
    Window(u64),
    Lock(lock::Act),
    Copy(String),
    Settings(preferences::Act),
    Run(String),
    Back,
    Page(isize),
    Toggle(Radio),
    Open(&'static str),
    Close,
    Choose(usize),
    Launch(usize),
    Command(Value),
    Message(&'static str),
    Dismiss(u64),
    /// Sends what was typed under a notification.
    Answer(u64),
    Desk(desk::Act),
}
pub struct Hit {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) w: i32,
    pub(super) h: i32,
    pub action: Action,
}
impl Hit {
    pub fn rect(&self) -> draw::Rect {
        [self.x, self.y, self.w, self.h].map(f64::from)
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}
pub fn clock() -> String {
    style::date("%a  %b %d    %H:%M", style::now())
}
/// The plain lists: what a bar and a keyboard backlight can be told to do.
pub fn is_plain(panel: &str) -> bool {
    matches!(panel, "bar" | "keyboard")
}

/// The open windows in a snapshot.
pub fn windows(state: &Value) -> &[Value] {
    array(&state["windows"])
}
fn array(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

pub(super) fn window_name(w: &Value) -> String {
    ["title", "app_id"]
        .iter()
        .find_map(|k| w[*k].as_str().filter(|s| !s.is_empty()))
        .map(str::to_owned)
        .unwrap_or_else(|| format!("Window {}", w["id"]))
}
pub(super) fn rows(
    panel: &str,
    query: &str,
    apps: &[App],
    state: &Value,
    menu: Option<&menu::Menu>,
    status: &Status,
) -> Vec<(String, Action)> {
    if panel == "den" {
        // What it hands to other programs keeps its capitals.
        return den::results(query, apps, state, status);
    }
    let query = query.to_lowercase();
    let mut rows: Vec<(String, Action)> = vec![];
    match panel {
        "dmenu" => {
            if let Some(menu) = menu {
                for (i, item) in menu.items.iter().enumerate() {
                    if item.to_lowercase().contains(&query) {
                        rows.push((item.clone(), Action::Choose(i)));
                    }
                }
            }
        }
        "launcher" => return launcher::results(&query, apps, state, status),
        "settings" => {
            rows.extend([
                (
                    "Appearance, themes and color palettes".into(),
                    Action::Open("themes"),
                ),
                ("Wallpapers".into(), Action::Open("wallpapers")),
                (
                    "Effects, shadows and blur".into(),
                    Action::Open("effects"),
                ),
                (
                    "Animations of workspaces, windows, shell and wallpaper".into(),
                    Action::Open("animations"),
                ),
                ("Dock and pinned applications".into(), Action::Open("dock")),
                ("Launcher".into(), Action::Open("launcher")),
                (
                    "Compositor, input and layouts".into(),
                    Action::Open("rougarou"),
                ),
                (
                    "Displays and monitors".into(),
                    Action::Open("rougarou-displays"),
                ),
                (
                    "System, indicators and night light".into(),
                    Action::Open("system"),
                ),
                ("Notifications".into(), Action::Open("notifications")),
                ("Top bar".into(), Action::Open("bar")),
                ("Control Center".into(), Action::Open("control-center")),
                ("Media player".into(), Action::Open("media")),
                (
                    "Keyboard & Shortcuts · Keybinds".into(),
                    Action::Open("rougarou-shortcuts"),
                ),
                ("Keyboard backlight".into(), Action::Open("keyboard")),
                ("Power profiles".into(), Action::Open("power")),
                ("Show or hide dock".into(), Action::Message("dock-toggle")),
                ("Show or hide top bar".into(), Action::Message("bar-toggle")),
                (
                    "Switch light / dark appearance".into(),
                    Action::Message("theme-toggle"),
                ),
                (
                    "Do Not Disturb".into(),
                    Action::Message("notification-dnd-toggle"),
                ),
                ("On-screen indicators".into(), Action::Message("osd-toggle")),
                (
                    "Reload settings from disk".into(),
                    Action::Message("config-reload"),
                ),
            ]);
            rows.retain(|(name, _)| name.to_lowercase().contains(&query));
        }
        "bar" => rows.extend([
            ("Show or hide top bar".into(), Action::Message("bar-toggle")),
            (
                "Keep visible".into(),
                Action::Message("bar-auto-hide-set off"),
            ),
            (
                "Hide when pointer leaves".into(),
                Action::Message("bar-auto-hide-set on"),
            ),
            (
                "Hide on occupied workspaces".into(),
                Action::Message("bar-auto-hide-set smart"),
            ),
            (
                "Reserve space for the bar".into(),
                Action::Message("bar-reserve-toggle"),
            ),
            ("Use top layer".into(), Action::Message("bar-layer-set top")),
            (
                "Use overlay layer".into(),
                Action::Message("bar-layer-set overlay"),
            ),
        ]),
        "keyboard" => rows.extend([
            (
                "Increase keyboard backlight".into(),
                Action::Message("keyboard-backlight-up"),
            ),
            (
                "Decrease keyboard backlight".into(),
                Action::Message("keyboard-backlight-down"),
            ),
            (
                "Toggle keyboard backlight".into(),
                Action::Message("keyboard-backlight-toggle"),
            ),
            (
                "Set to 50%".into(),
                Action::Message("keyboard-backlight-set 50"),
            ),
            (
                "Set to 100%".into(),
                Action::Message("keyboard-backlight-set 100"),
            ),
        ]),
        _ => (),
    }
    rows
}

impl Shell {
    /// Saves the pins of the dock on `output` where it takes them from.
    pub fn save_pins(&mut self, output: &str, pins: Vec<String>) {
        let mut path = vec!["dock".to_string()];
        path.extend(self.settings.docks.pins(output));
        match settings::edit(&[(path, Some(pins.into()))]) {
            Ok(()) => {
                self.message("config-reload");
            }
            Err(e) => self.notify("Dock".into(), e.to_string()),
        }
    }

    pub fn activate(&mut self, action: Action, output: Option<WlOutput>) {
        match action {
            // Settings shows these itself.
            Action::Widget(_) | Action::Tray(_) | Action::Task(_) => (),
            Action::Dock(i) => {
                let Some(name) = output.as_ref().map(|o| output_name(&self.outputs, o)) else {
                    return;
                };
                let windows = windows(&self.snapshot);
                let items = dock::items(&self.settings, &self.apps, windows, &name);
                if let Some(action) = items.get(i).map(dock::Item::action) {
                    self.activate(action, output);
                }
            }
            Action::TrayMenu(id, entry) => self.tray.open(&id, entry),
            Action::TrayClick(id, entry) => self.tray.click(&id, entry),
            Action::AppAction(i, name) => {
                let Some(app) = self.apps.get(i) else { return };
                app.launch_action(&name, &self.settings.shell);
                if self.browsing() {
                    if self.settings.launcher.track_usage {
                        launcher::record("Applications", &app.path);
                    }
                    self.close();
                }
            }
            Action::Commands(list) => {
                for cmd in list {
                    self.control.action(cmd);
                }
            }
            Action::Lock(act) => self.lock_act(act),
            Action::Clip(act) => self.clip_act(act),
            Action::Tab(id) if center::tab(id).is_some() => self.switch_tab(id),
            Action::Tab(id) => self.open(id, "", output),
            Action::Center(act) => self.center_act(act),
            Action::Browse(view, category) => {
                self.query.clear();
                self.status.launcher.show(view.into(), category, &self.apps);
                self.selected = 0;
                self.redraw();
            }
            Action::LauncherPin(i) => {
                let Some(app) = self.apps.get(i) else { return };
                let mut pins = self.settings.launcher_pins.clone();
                pins.retain(|id| App::find(&self.apps, id) != Some(i));
                if pins.len() == self.settings.launcher_pins.len() {
                    pins.push(format!("{}.desktop", app.id));
                }
                self.save_launcher("shell.launcher.pinned", pins.into());
            }
            Action::LauncherToggle(key) => {
                let old = if key == "shell.launcher.app_grid" {
                    self.settings.launcher_grid
                } else {
                    self.settings.launcher.sort_by_usage
                };
                self.save_launcher(key, (!old).into());
            }
            Action::PickProvider(prefix) | Action::Provider(prefix) => {
                self.query = self.status.launcher.typed(prefix);
                self.selected = 0;
                self.launcher_typed();
                self.redraw();
            }
            Action::Pin(id, output) => {
                let pins = dock::toggle_pin(&self.settings.docks.get(&output).pinned, &id);
                self.close();
                self.save_pins(&output, pins);
            }
            Action::Auth(act) => self.auth_act(act),
            Action::Session(i) => self.session_act(i),
            Action::Den(act) => self.den_act(act),
            Action::Shot(act) => self.shot_act(act),
            Action::Shelf(act) => self.shelf_act(act),
            Action::Picker(act) => self.picker_act(act),
            Action::Welcome(act) => self.welcome_act(act),
            Action::Window(id) => self.switcher_pick(Some(id)),
            Action::Copy(text) => {
                let data = std::sync::Arc::new(text.into_bytes());
                if self.history.copy(history::TEXT[0], data, &self.qh) {
                    self.close();
                    self.paste(&self.settings.launcher.auto_paste.clone(), false);
                } else {
                    self.notify("Clipboard".into(), "Could not copy this".into());
                }
            }
            Action::Settings(act) => self.preference_act(act),
            Action::Open(page)
                if self.browsing()
                    && self.status.launcher.target(&self.query).0 == "/settings" =>
            {
                self.open_preferences(page)
            }
            Action::Open(
                page @ ("rougarou-shortcuts" | "rougarou-displays" | "themes" | "wallpapers"),
            ) => self.open_preferences(page),
            Action::Open(page)
                if self.panel.as_deref().and_then(center::tab).is_some()
                    && center::tab(page).is_some()
                    && self.panel.as_deref() != Some(page) =>
            {
                self.switch_tab(page)
            }
            Action::Open(name) => {
                if self.panel.as_deref() == Some(name) {
                    self.close()
                } else {
                    self.open(name, "", output)
                }
            }
            Action::Close => self.close(),
            Action::Back => self.open("settings", "", output),
            Action::Page(n) => {
                let page = self.status.launcher.shown.get().1.max(1);
                self.selected = self.selected.saturating_add_signed(n * page as isize);
                self.clamp_selected();
                self.redraw();
            }
            Action::Toggle(radio) => self.request_radio(radio, Request::Toggle, None),
            Action::Choose(index) => {
                if let Some((_, mut stream)) = self.menu.take() {
                    let _ = write!(stream, "{index}");
                }
                self.close();
            }
            Action::Launch(i) => {
                let track = self.browsing() && self.settings.launcher.track_usage;
                self.close();
                if self.launch(i)
                    && track
                    && let Some(app) = self.apps.get(i)
                {
                    launcher::record("Applications", &app.path);
                }
            }
            Action::Command(cmd) => {
                self.close();
                self.control.action(cmd)
            }
            Action::Run(cmd) => {
                let result = self.message(&cmd);
                if result.starts_with("error:") {
                    self.notify("Appearance".into(), result);
                } else if self.browsing()
                    && let Some(path) = cmd.strip_prefix("wallpaper-set ")
                {
                    if self.settings.launcher.track_usage {
                        launcher::record("Wallpaper", path);
                    }
                    self.close();
                }
            }
            Action::Message(cmd) => self.command(cmd, output),
            Action::Invoke(key, index) => {
                self.invoke_notice(key, index);
            }
            Action::Dismiss(key) => self.dismiss_toast(key, 2),
            Action::Answer(key) => self.answer(key),
            Action::Desk(act) => self.desk_act(act),
        }
    }
    fn clamp_selected(&mut self) {
        let count = rows(
            self.panel.as_deref().unwrap_or_default(),
            &self.query,
            &self.apps,
            &self.snapshot,
            self.menu.as_ref().map(|(menu, _)| menu),
            &self.status,
        )
        .len();
        self.selected = self.selected.min(count.saturating_sub(1));
    }

    pub fn key(&mut self, key: xkb::Keysym, text: String) {
        if self.capture.shot.is_some() {
            return self.shot_key(key, &text);
        }
        let Some(panel) = self.panel.as_deref() else {
            return;
        };
        if center::tab(panel).is_some() {
            return self.center_key(key, text);
        }
        if panel == "clipboard" {
            return self.clip_key(key, text);
        }
        if panel == auth::PANEL {
            return self.auth_key(key, &text);
        }
        if panel == "session" {
            return self.session_key(key);
        }
        if panel == "windows" {
            return self.switcher_key(key);
        }
        if picker::is(Some(panel)) {
            return self.picker_key(key);
        }
        if panel == welcome::PANEL {
            return self.welcome_key(key);
        }
        if panel == "den" && self.den_key(key) {
            return;
        }
        let Some(panel) = self.panel.as_deref() else {
            return;
        };
        let choices = rows(
            panel,
            &self.query,
            &self.apps,
            &self.snapshot,
            self.menu.as_ref().map(|(menu, _)| menu),
            &self.status,
        );
        match key {
            xkb::Keysym::Escape => self.close(),
            xkb::Keysym::Return | xkb::Keysym::KP_Enter
                if self.browsing()
                    && self.keys.as_ref().is_some_and(|k| {
                        k.mod_name_is_active(xkb::MOD_NAME_SHIFT, xkb::STATE_MODS_EFFECTIVE)
                    })
                    && let Some((_, Action::Launch(i))) = choices.get(self.selected) =>
            {
                let index = *i;
                let at = self
                    .surfaces
                    .iter()
                    .find(|s| s.kind == Kind::Panel)
                    .and_then(|s| {
                        s.hits
                            .iter()
                            .find(|h| matches!(h.action,Action::Launch(n) if n==index))
                    })
                    .map(|h| (f64::from(h.x) + 36., f64::from(h.y + h.h) - 4.));
                if let Some(at) = at {
                    self.app_menu(index, at);
                }
            }
            xkb::Keysym::Left | xkb::Keysym::Right | xkb::Keysym::Up | xkb::Keysym::Down
                if self.browsing() && self.status.launcher.shown.get().0 > 1 =>
            {
                let across = self.status.launcher.shown.get().0 as isize;
                let delta = match key {
                    xkb::Keysym::Up => -across,
                    xkb::Keysym::Down => across,
                    xkb::Keysym::Left => -1,
                    _ => 1,
                };
                self.selected = frame::step(Some(self.selected), delta, choices.len()).unwrap_or(0);
            }
            xkb::Keysym::Page_Up => return self.activate(Action::Page(-1), None),
            xkb::Keysym::Page_Down => return self.activate(Action::Page(1), None),
            xkb::Keysym::Up | xkb::Keysym::ISO_Left_Tab => {
                self.selected = self
                    .selected
                    .checked_sub(1)
                    .unwrap_or(choices.len().saturating_sub(1))
            }
            xkb::Keysym::Down | xkb::Keysym::Tab => {
                self.selected = (self.selected + 1) % choices.len().max(1)
            }
            xkb::Keysym::Return | xkb::Keysym::KP_Enter => {
                if let Some((_, action)) = choices.get(self.selected) {
                    self.activate(action.clone(), None)
                }
            }
            xkb::Keysym::BackSpace if self.query.is_empty() && is_plain(panel) => {
                self.activate(Action::Back, None)
            }
            xkb::Keysym::BackSpace => {
                self.query.pop();
                self.selected = 0
            }
            _ if matches!(panel, "launcher" | "den" | "settings" | "dmenu")
                && !text.chars().any(char::is_control)
                && self.query.len() < 256 =>
            {
                self.query.push_str(&text);
                self.selected = 0;
                // Searching always covers everything.
                if panel == "launcher" {
                    self.status.launcher.view = "all".into();
                    self.status.launcher.category = None;
                }
            }
            _ => (),
        }
        if self.browsing() {
            self.launcher_typed();
        }
        self.redraw();
    }
}
/// Whether a row of the bar's list is how things are now.
pub(super) fn current(action: &Action, settings: &Settings) -> bool {
    use settings::AutoHide;
    let Action::Message(cmd) = action else {
        return false;
    };
    match *cmd {
        "bar-layer-set overlay" => settings.bar_overlay,
        "bar-layer-set top" => !settings.bar_overlay,
        "bar-auto-hide-set on" => settings.bar_hide == AutoHide::On,
        "bar-auto-hide-set smart" => settings.bar_hide == AutoHide::Smart,
        "bar-auto-hide-set off" => settings.bar_hide == AutoHide::Off,
        "bar-reserve-toggle" => settings.bar_reserve,
        _ => false,
    }
}

/// Every target is on the surface and none covers another.
#[cfg(test)]
pub fn assert_separate(hits: &[Hit], w: i32, h: i32) {
    for (i, a) in hits.iter().enumerate() {
        assert!(
            a.x >= 0 && a.y >= 0 && a.w > 0 && a.h > 0 && a.x + a.w <= w && a.y + a.h <= h,
            "{:?}",
            a.rect()
        );
        for b in &hits[..i] {
            assert!(
                a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y,
                "{:?} over {:?}",
                a.rect(),
                b.rect()
            );
        }
    }
}

#[test]
fn filtered_menu_returns_original_index() {
    let menu = menu::Menu {
        prompt: "Choose".into(),
        items: vec!["first".into(), "Second".into(), "third".into()],
    };
    let results = rows(
        "dmenu",
        "SEC",
        &[],
        &Value::Null,
        Some(&menu),
        &Status::default(),
    );
    assert_eq!(results.len(), 1);
    assert!(matches!(results[0].1, Action::Choose(1)));
}

#[test]
fn dock_icons_keep_their_targets() {
    let apps: Vec<_> = (0..9).map(|i| App::fixture(&format!("app{i}"))).collect();
    let settings = Settings::read("dock.pinned=['app8']");
    let windows = [json!({"app_id":"app8","id":42,"focused":true,"output":"DP-1"})];
    let place = dock::place(&settings, "DP-1", 1, 0.);
    let (width, height) = (place.size.0 as i32, place.size.1 as i32);
    let (x, y) = ((place.body[0] + 22.) as i32, (place.body[1] + 22.) as i32);
    let (mut hits, mut pixels) = (vec![], vec![0; (width * height * 4) as usize]);
    Canvas::paint(&mut pixels, width, height, 1, |c| {
        dock::Dock {
            output: "DP-1",
            settings: &settings,
            windows: &windows,
            apps: &apps,
            pointer: None,
            drag: None,
        }
        .draw(c, &place, &mut Default::default(), &mut hits);
    });
    let colors: std::collections::HashSet<_> = (x - 9..x + 9)
        .map(|column| &pixels[((y * width + column) * 4) as usize..][..4])
        .collect();
    assert!(colors.len() > 2, "expected icon detail");
    assert_eq!(hits.len(), 1);
    assert!(
        hits[0].contains(x, y)
            && matches!(&hits[0].action, Action::Command(v) if v["id"] == 42 && v["cmd"] == "minimize-window")
    );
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
        let mut widgets: Vec<_> = hits
            .iter()
            .filter(|h| matches!(h.action, Action::Widget(_)))
            .collect();
        widgets.sort_by_key(|h| h.x);
        assert!(hits.iter().all(|h| h.x >= 0 && h.x + h.w <= w));
        // Hover pills of neighbours without a capsule may touch, but the centre never loses its clock.
        if w > 640 {
            let clock = hits.iter().find(|h| h.contains(w / 2, 15)).unwrap();
            assert!(
                matches!(&clock.action, Action::Widget(id) if id == "clock"),
                "width {w}"
            );
        }
    }
}

#[test]
fn plain_panels_have_non_overlapping_controls_and_searchable_rows() {
    let settings = Settings::read("theme.builtin='Tokyo-Night'");
    let mut status = Status::default();
    status.devices = ["balanced".into(), "50%".into(), String::new()];
    for (panel, count) in [("keyboard", 5), ("bar", 7)] {
        let mut hits = Vec::new();
        Canvas::paint(&mut vec![0; 560 * 500 * 4], 560, 500, 1, |c| {
            launcher::View {
                apps: &[],
                state: &Value::Null,
                status: &status,
                panel,
                query: "",
                selected: 0,
                menu: None,
                opacity: 1.,
                pictures: &Default::default(),
            }
            .draw(
                &mut view::View {
                    c,
                    settings: &settings,
                    pointer: None,
                    hits: &mut hits,
                },
                [0., 0., 560., 500.],
                &mut Default::default(),
            )
        });
        let has = |f: fn(&Action) -> bool| hits.iter().filter(|h| f(&h.action)).count();
        assert_eq!(has(|a| matches!(a, Action::Close)), 1);
        assert_eq!(has(|a| matches!(a, Action::Back)), 1);
        assert_eq!(has(|a| matches!(a, Action::Message(_))), count);
        assert_separate(&hits, 560, 500);
    }
    let result = rows("settings", "POWER", &[], &Value::Null, None, &status);
    assert!(matches!(result.as_slice(), [(_, Action::Open("power"))]));
}
