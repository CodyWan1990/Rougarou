use super::*;

pub fn page_size(_: &str) -> usize {
    7
}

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
    Pin(String),
    Session(usize),
    Window(u64),
    Lock(lock::Act),
    Copy(String),
    Settings(preferences::Act),
    Run(String),
    Read,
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
pub fn is_settings(panel: &str) -> bool {
    matches!(
        panel,
        "settings" | "bar" | "keyboard" | "media" | "power" | "notifications"
    )
}

/// The open windows in a snapshot.
pub fn windows(state: &Value) -> &[Value] {
    array(&state["windows"])
}
fn array(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn initial(label: &str) -> String {
    label.chars().next().unwrap_or('?').to_uppercase().collect()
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
        "windows" => {
            for w in windows(state) {
                rows.push((
                    window_name(w),
                    Action::Command(json!({"cmd":"focus-window","id":w["id"]})),
                ))
            }
        }
        "settings" => {
            rows.extend([
                (
                    "Appearance, themes and color palettes".into(),
                    Action::Open("themes"),
                ),
                ("Wallpapers".into(), Action::Open("wallpapers")),
                (
                    "Effects, shadows, blur and animations".into(),
                    Action::Open("effects"),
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
        "notifications" => {
            let mode = if status.dnd { "On" } else { "Off" };
            rows.push((
                format!("Do Not Disturb    {mode}"),
                Action::Message("notification-dnd-toggle"),
            ));
            if !status.history.is_empty() {
                rows.push((
                    "Clear history".into(),
                    Action::Message("notification-clear-history"),
                ));
            }
            for n in &status.history {
                rows.push((format!("{}    {}", n.title, n.body), Action::Read));
            }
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
        "media" => rows.extend([
            ("Play or pause".into(), Action::Message("media toggle")),
            ("Previous track".into(), Action::Message("media previous")),
            ("Next track".into(), Action::Message("media next")),
            ("Stop playback".into(), Action::Message("media stop")),
            (
                "Previous player".into(),
                Action::Message("media previous-player"),
            ),
            ("Next player".into(), Action::Message("media next-player")),
        ]),
        "power" => rows.extend([
            (
                format!(
                    "Keep awake    {}",
                    if status.caffeine { "On" } else { "Off" }
                ),
                Action::Message("caffeine-toggle"),
            ),
            (
                "Toggle forced night light".into(),
                Action::Message("nightlight-force-toggle"),
            ),
            (
                "Power saver".into(),
                Action::Message("power-set power-saver"),
            ),
            ("Balanced".into(), Action::Message("power-set balanced")),
            (
                "Performance".into(),
                Action::Message("power-set performance"),
            ),
            (
                "Next available profile".into(),
                Action::Message("power-cycle next"),
            ),
        ]),
        _ => (),
    }
    rows
}

impl Shell {
    pub fn activate(&mut self, action: Action, output: Option<WlOutput>) {
        match action {
            // Settings shows these itself.
            Action::Widget(_) | Action::Tray(_) | Action::Read => (),
            Action::TrayMenu(id, entry) => self.tray.open(&id, entry),
            Action::TrayClick(id, entry) => self.tray.click(&id, entry),
            Action::AppAction(i, name) => {
                let Some(app) = self.apps.get(i) else { return };
                app.launch_action(&name, &self.settings.shell);
                if self.panel.as_deref() == Some("launcher") {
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
            Action::Pin(id) => {
                let pins = dock::toggle_pin(&self.settings.docks.base.pinned, &id);
                self.close();
                match settings::save(&[("dock.pinned", toml::Value::from(pins))]) {
                    Ok(()) => {
                        self.message("config-reload");
                    }
                    Err(e) => self.notify("Dock".into(), e.to_string()),
                }
            }
            Action::Session(i) => self.session_act(i),
            Action::Shot(act) => self.shot_act(act),
            Action::Shelf(act) => self.shelf_act(act),
            Action::Window(id) => self.switcher_pick(Some(id)),
            Action::Copy(text) => match self.copy_selection(text) {
                Ok(()) => {
                    self.close();
                    self.paste(&self.settings.launcher.auto_paste.clone(), false);
                }
                Err(err) => self.notify("Clipboard".into(), err.to_string()),
            },
            Action::Settings(act) => self.preference_act(act),
            Action::Open(page)
                if self.panel.as_deref() == Some("launcher")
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
            Action::Back => {
                let target = match self.panel.as_deref() {
                    Some("settings") => "control-center",
                    _ => "settings",
                };
                self.open(target, "", output);
            }
            Action::Page(n) => {
                let page = self.page_rows();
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
                let track =
                    self.panel.as_deref() == Some("launcher") && self.settings.launcher.track_usage;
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
                } else if self.panel.as_deref() == Some("launcher")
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
        }
    }
    /// How many results a page holds.
    fn page_rows(&self) -> usize {
        let panel = self.panel.as_deref().unwrap_or_default();
        if matches!(panel, "launcher" | "dmenu") {
            return self.status.launcher.shown.get().1.max(1);
        }
        page_size(panel)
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
        if panel == "session" {
            return self.session_key(key);
        }
        if panel == "windows" {
            return self.switcher_key(key);
        }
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
                if panel == "launcher"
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
                if panel == "launcher" && self.status.launcher.shown.get().0 > 1 =>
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
            xkb::Keysym::BackSpace if self.query.is_empty() && is_settings(panel) => {
                self.activate(Action::Back, None)
            }
            xkb::Keysym::BackSpace => {
                self.query.pop();
                self.selected = 0
            }
            _ if matches!(panel, "launcher" | "settings" | "dmenu")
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
        if self.panel.as_deref() == Some("launcher") {
            self.launcher_typed();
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
        Action::Open("rougarou") => '\u{eb2d}',
        Action::Open("rougarou-displays") => '\u{ea87}',
        Action::Open("system") => '\u{eb20}',
        Action::Open("dock") | Action::Message("dock-toggle") => '\u{ead8}',
        Action::Message("osd-toggle") => '\u{eb51}',
        Action::Message("bar-toggle") | Action::Open("bar") => '\u{ead7}',
        Action::Open("media") => '\u{ea8b}',
        Action::Open("rougarou-shortcuts") | Action::Open("keyboard") => '\u{ebd6}',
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

pub(super) fn current(action: &Action, settings: &Settings, status: &Status) -> bool {
    match action {
        Action::Message("bar-layer-set overlay") => settings.bar_overlay,
        Action::Message("bar-layer-set top") => !settings.bar_overlay,
        Action::Message("bar-auto-hide-set on") => settings.bar_hide == settings::AutoHide::On,
        Action::Message("bar-auto-hide-set smart") => {
            settings.bar_hide == settings::AutoHide::Smart
        }
        Action::Message("bar-auto-hide-set off") => settings.bar_hide == settings::AutoHide::Off,
        Action::Message("bar-reserve-toggle") => settings.bar_reserve,
        Action::Run(cmd) if cmd.starts_with("wallpaper-set ") => settings
            .wallpaper
            .as_deref()
            .is_some_and(|p| p.to_str() == cmd.strip_prefix("wallpaper-set ")),
        Action::Message(cmd) if cmd.starts_with("power-set ") => {
            cmd.strip_prefix("power-set ")
                == Some(status.devices[devices::Panel::Power as usize].as_str())
        }
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
/// One of the plain panels without a design of their own.
pub fn draw(
    c: &Canvas,
    settings: &Settings,
    state: &Value,
    apps: &[App],
    panel: Option<&str>,
    query: &str,
    selected: usize,
    menu: Option<&menu::Menu>,
    status: &Status,
    hits: &mut Vec<Hit>,
) {
    let (bg, fg, muted) = (
        settings.role("surface"),
        settings.role("on_surface"),
        settings.role("on_surface_variant"),
    );
    let accent = settings.role("primary");
    let windows = windows(state);
    let v = view::View {
        c,
        settings,
        pointer: None,
        hits,
    };
    let mut button = |x: i32, y: i32, w: i32, h: i32, label: &str, active, action: Action| {
        let rect = [x, y, w, h].map(f64::from);
        c.fill(
            rect,
            [settings.radius(6.); 4],
            style::alpha(settings.role("surface_variant"), 0.55),
        );
        v.pick(rect, active, false);
        let mut inset = 10;
        if w >= 194
            && let Some(glyph) = symbol(&action)
            && c.symbol(glyph, x + 23, y + h / 2, accent)
        {
            inset = 43;
        }
        let app = match &action {
            Action::Launch(i) => apps.get(*i),
            Action::Command(cmd) if cmd["cmd"] == "focus-window" => windows
                .iter()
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
        v.text(
            label,
            (style::FONT_BODY, if active { 700 } else { 500 }),
            (x + inset).into(),
            (y + h / 2).into(),
            (w - inset - 6).into(),
            fg,
        );
        v.hits.push(Hit { x, y, w, h, action });
    };

    let panel = panel.unwrap_or("");
    c.fill(
        [0., 0., c.w.into(), c.h.into()],
        [settings.radius(12.); 4],
        bg,
    );
    let per_page = page_size(panel);
    let title = match panel {
        "bar" => "Top bar",
        "dmenu" => menu.map_or("Choose", |m| m.prompt.as_str()),
        "settings" => "Search desktop settings",
        "launcher" => "Search apps    /calc    /emo    /win    /wall    /settings",
        "windows" => "Windows",
        _ => "",
    };
    let left = if is_settings(panel) {
        button(16, 12, 38, 34, "‹", false, Action::Back);
        66
    } else {
        24
    };
    if let Some(device) = devices::Panel::for_panel(panel) {
        let value = &status.devices[device as usize];
        c.text(left, 10, c.w - left - 68, device.title(), fg);
        c.text(
            left,
            31,
            c.w - left - 68,
            if value.is_empty() {
                "Checking…"
            } else {
                value
            },
            accent,
        );
    } else {
        c.text(
            left,
            21,
            c.w - left - 68,
            if query.is_empty() { title } else { query },
            fg,
        );
    }
    button(c.w - 54, 12, 38, 34, "×", false, Action::Close);
    let list = rows(panel, query, apps, state, menu, status);
    if list.is_empty() {
        c.text(24, 84, c.w - 48, "No results", muted)
    }
    let pages = list.len().div_ceil(per_page);
    if pages > 1 {
        let counter = format!("{} / {pages}", selected / per_page + 1);
        button(c.w - 145, c.h - 32, 33, 26, "‹", false, Action::Page(-1));
        c.text(c.w - 104, c.h - 28, 53, &counter, muted);
        button(c.w - 49, c.h - 32, 33, 26, "›", false, Action::Page(1));
    }
    for (i, (label, action)) in list
        .into_iter()
        .enumerate()
        .skip(selected / per_page * per_page)
        .take(per_page)
    {
        let current = current(&action, settings, status);
        let label = if current {
            format!("✓   {label}")
        } else {
            label
        };
        let stride = ((c.h - 92) / 7).clamp(24, 45);
        button(
            16,
            60 + (i % per_page) as i32 * stride,
            c.w - 32,
            stride - 5,
            &label,
            i == selected,
            action,
        );
    }
    let hint = if pages > 1 {
        if c.w < 440 {
            "Enter  Select    Esc  Close"
        } else {
            "↑ ↓   Move     Enter   Select     Esc   Close"
        }
    } else if c.w < 440 {
        "Arrows   Move    Enter   Select    Esc   Close"
    } else {
        "↑ ↓   Navigate       Enter   Select       Esc   Close"
    };
    v.text(
        hint,
        (style::FONT_CAPTION, 400),
        24.,
        f64::from(c.h - 19),
        f64::from(c.w - if pages > 1 { 176 } else { 42 }),
        muted,
    );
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
fn settings_panels_have_non_overlapping_controls_and_searchable_rows() {
    let settings = Settings::read("theme.builtin='Tokyo-Night'");
    let mut status = Status::default();
    status.remember("Build finished", "All checks passed.");
    status.remember("Calendar", "Design review in 15 minutes");
    status.devices = [
        "balanced".into(),
        "50%".into(),
        "Music   Artist — Title".into(),
    ];
    for panel in ["settings", "keyboard", "bar"] {
        for (width, height) in [(480, 408), (360, 325)] {
            let mut data = vec![0; (width * height * 4) as usize];
            let mut hits = Vec::new();
            Canvas::paint(&mut data, width, height, 1, |c| {
                draw(
                    c,
                    &settings,
                    &Value::Null,
                    &[],
                    Some(panel),
                    "",
                    0,
                    None,
                    &status,
                    &mut hits,
                );
            });
            assert!(hits.iter().any(|h| matches!(h.action, Action::Close)));
            assert!(
                hits.iter()
                    .any(|h| matches!(h.action, Action::Back | Action::Open("notifications")))
            );
            for (i, a) in hits.iter().enumerate() {
                assert!(a.x >= 0 && a.y >= 0 && a.x + a.w <= width && a.y + a.h <= height);
                for b in &hits[..i] {
                    assert!(
                        a.x + a.w <= b.x
                            || b.x + b.w <= a.x
                            || a.y + a.h <= b.y
                            || b.y + b.h <= a.y,
                        "overlapping controls on {panel} at {width}"
                    );
                }
            }
        }
    }
    let result = rows("settings", "POWER", &[], &Value::Null, None, &status);
    assert!(matches!(result.as_slice(), [(_, Action::Open("power"))]));
}
