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
