use super::{App, Settings, ui::Action};
use serde_json::{Value, json};

pub const STEP: i32 = 54;
pub const ENDS: i32 = 176;

pub struct Item<'a> {
    pub app: Option<usize>,
    pub windows: Vec<&'a Value>,
}

impl Item<'_> {
    pub fn action(&self) -> Action {
        let focused = self.windows.iter().position(|w| w["focused"] == true);
        if self.windows.is_empty() {
            return Action::Launch(self.app.expect("only a pinned app has no windows"));
        }
        let target = focused.map_or(0, |i| (i + 1) % self.windows.len());
        let cmd = if focused.is_some() && self.windows.len() == 1 {
            "minimize-window"
        } else {
            "focus-window"
        };
        Action::Command(json!({"cmd":cmd,"id":self.windows[target]["id"]}))
    }
}

pub fn items<'a>(settings: &Settings, apps: &[App], windows: &'a [Value], output: &str) -> Vec<Item<'a>> {
    let mut items = Vec::new();
    for pin in &settings.pinned {
        if let Some(i) = App::find(apps, pin)
            && !items.iter().any(|entry: &Item| entry.app == Some(i))
        {
            items.push(Item { app: Some(i), windows: vec![] });
        }
    }
    if settings.show_running {
        for window in windows.iter().filter(|w| !settings.active_monitor_only || w["output"] == output) {
            let id = window["app_id"].as_str().unwrap_or_default();
            let app = App::find(apps, id);
            let existing = items.iter_mut().find(|item| {
                if app.is_some() {
                    item.app == app
                } else {
                    !id.is_empty() && item.windows.first().is_some_and(|w| w["app_id"] == id)
                }
            });
            if let Some(item) = existing {
                item.windows.push(window);
            } else {
                items.push(Item { app, windows: vec![window] });
            }
        }
    }
    items
}

pub fn width(count: usize) -> u32 {
    (ENDS + STEP * count.min(16) as i32) as u32
}

#[test]
fn pins_merge_with_running_windows_but_private_windows_stay_separate() {
    let mut settings = Settings::from_values(&toml::from_str(
        "dock.pinned=['kitty.desktop', 'Kitty', 'missing']"
    ).unwrap()).unwrap();
    let apps = [App::fixture("kitty")];
    let windows = [
        json!({"id":2,"app_id":"Kitty","output":"DP-1","focused":true}),
        json!({"id":3,"app_id":"kitty","output":"DP-2"}),
        json!({"id":4,"app_id":"","output":"DP-1"}),
        json!({"id":5,"app_id":"","output":"DP-1"}),
    ];
    let entries = items(&settings, &apps, &windows, "DP-1");
    assert_eq!(entries.len(), 3);
    assert!(matches!(entries[0].action(), Action::Command(v) if v["id"] == 3));
    settings.active_monitor_only = true;
    let local = items(&settings, &apps, &windows, "DP-1");
    assert!(matches!(local[0].action(), Action::Command(v) if v["cmd"] == "minimize-window"));
    settings.show_running = false;
    let pins = items(&settings, &apps, &windows, "DP-1");
    assert_eq!(pins.len(), 1);
    assert!(matches!(pins[0].action(), Action::Launch(0)));
    assert_eq!(width(3) - width(1), (2 * STEP) as u32);
}

pub fn menu(item: &Item<'_>, settings: &Settings, apps: &[App]) -> Vec<(String,Action)> {
    let mut rows = vec![];
    if let Some(index) = item.app && let Some(app) = apps.get(index) {
        rows.push((format!("Launch {}",app.name),Action::Launch(index)));
        let pinned = settings.pinned.iter().any(|pin|App::find(apps,pin)==Some(index));
        rows.push((if pinned {"Unpin from dock"} else {"Pin to dock"}.into(),Action::Pin(app.id.clone())));
    }
    for window in &item.windows {
        let name = super::ui::window_name(window);
        rows.push((format!("Show · {name}"),Action::Command(json!({"cmd":"focus-window","id":window["id"]}))));
        if window["minimized"] != true {
            rows.push((format!("Minimize · {name}"),Action::Command(json!({"cmd":"minimize-window","id":window["id"]}))));
        }
        rows.push((format!("Close · {name}"),Action::Command(json!({"cmd":"close-window","id":window["id"]}))));
    }
    rows
}

pub fn toggle_pin(pins:&[String], id:&str) -> Vec<String> {
    let mut updated = pins.to_vec();
    updated.retain(|pin| !pin.trim_end_matches(".desktop").eq_ignore_ascii_case(id));
    if updated.len() == pins.len() { updated.push(id.to_owned()); }
    updated
}

#[test]
fn context_actions_target_individual_windows_and_keep_unknown_pins() {
    let settings = Settings::from_values(&toml::from_str("dock.pinned=['unknown','Demo.desktop']").unwrap()).unwrap();
    let apps = [App::fixture("demo")];
    let windows = [json!({"id":9,"app_id":"demo","minimized":true})];
    let entries = items(&settings,&apps,&windows,"DP-1");
    let rows = menu(&entries[0],&settings,&apps);
    assert_eq!(rows.len(),4);
    assert!(matches!(&rows[3].1,Action::Command(cmd) if cmd["cmd"]=="close-window" && cmd["id"]==9));
    assert_eq!(toggle_pin(&settings.pinned,"demo"),["unknown"]);
    assert_eq!(toggle_pin(&[],"demo"),["demo"]);
}
