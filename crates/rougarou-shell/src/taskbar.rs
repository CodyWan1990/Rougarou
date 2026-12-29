//! What the taskbar widget shows, and what its windows do when they are clicked.
use super::*;
use bar::{Options, options};
use dock::Item;
use popup::Row;
use ui::{Action, window_name};

/// A window on the taskbar, or all of one application, with what its clicks do.
#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub widget: String,
    pub app: Option<usize>,
    pub windows: Vec<u64>,
    /// Whether a click on the focused window minimizes it.
    pub minimizes: bool,
    /// Whether several windows are listed, instead of taking turns.
    pub lists: bool,
    pub middle: String,
}

pub fn items<'a>(o: &Options, apps: &[App], state: &'a Value, output: &str) -> Vec<Item<'a>> {
    let all = o.on("show_all_outputs", false);
    let current = o.on("only_active_workspace", false);
    let minimized = o.on("only_minimized", false);
    let group = o.on("group_apps", false);
    let hidden = o.get("hidden_workspaces").and_then(toml::Value::as_array);
    let monitors = state["outputs"].as_array();
    let app = |w: &Value| App::for_window(apps, w["app_id"].as_str().unwrap_or_default());
    let mut windows: Vec<&Value> = ui::windows(state)
        .iter()
        .filter(|w| all || w["output"] == output)
        .filter(|w| !minimized || w["minimized"] == true)
        .filter(|w| {
            let left_out = w["workspace"].as_u64().is_some_and(|i| {
                let name = (i + 1).to_string();
                current || hidden.is_some_and(|h| h.iter().any(|n| n.as_str() == Some(&name)))
            });
            let here = |m: &Value| m["name"] == w["output"] && m["active"] == w["workspace"];
            !left_out || monitors.is_some_and(|all| all.iter().any(here))
        })
        .collect();
    let title = |w: &Value| window_name(w).to_lowercase();
    match o.str("sort") {
        "title" => windows.sort_by_cached_key(|w| title(w)),
        "app" => windows.sort_by_cached_key(|w| {
            let id = w["app_id"].as_str().unwrap_or_default();
            let name = app(w).map_or(id, |i| &apps[i].name);
            (name.to_lowercase(), title(w))
        }),
        "desktop" => (),
        // Every window gets a higher number than the one before it, and keeps it while it is minimized.
        _ => windows.sort_by_key(|w| w["id"].as_u64()),
    }

    let mut items: Vec<Item> = vec![];
    for w in windows {
        let (app, id) = (app(w), w["app_id"].as_str().unwrap_or_default());
        match items.iter_mut().find(|item| group && item.holds(app, id)) {
            Some(item) => item.windows.push(w),
            None => items.push(Item { app, windows: vec![w] }),
        }
    }
    items
}

/// What a click on a task does, unless it opens a list.
fn click(item: &Item, task: &Task, middle: bool) -> Option<Action> {
    let all = |cmd: &str, windows: &mut dyn Iterator<Item = &&Value>| {
        let list: Vec<_> = windows.map(|w| json!({"cmd":cmd,"id":w["id"]})).collect();
        (!list.is_empty()).then_some(Action::Commands(list))
    };
    match task.middle.as_str() {
        "close" if middle => all("close-window", &mut item.windows.iter()),
        "minimize" if middle => all(
            "minimize-window",
            &mut item.windows.iter().filter(|w| w["minimized"] != true),
        ),
        _ if middle => item.app.map(Action::Launch),
        _ => match item.windows.as_slice() {
            // It closed a moment ago.
            [] => None,
            [w] if w["focused"] == true && !task.minimizes => None,
            _ => Some(item.action()),
        },
    }
}

/// Rows to choose one of several windows from.
fn list(item: &Item) -> Vec<Row> {
    let row = |w: &&Value| {
        let run = Action::Command(json!({"cmd":"focus-window","id":w["id"]}));
        Row {
            glyph: match () {
                _ if w["focused"] == true => "check",
                _ if w["minimized"] == true => "minus",
                _ => "app-window",
            },
            ..Row::text(&window_name(w), Some(run))
        }
    };
    item.windows.iter().map(row).collect()
}

/// The menu of a window's titlebar: `asked` is what the compositor said about it.
pub fn window_menu(asked: &Value, state: &Value, apps: &[App]) -> Vec<Row> {
    let id = &asked["id"];
    let Some(window) = ui::windows(state).iter().find(|w| w["id"] == *id) else {
        return vec![];
    };
    let row = |label: &str, glyph, command| Row {
        glyph,
        ..Row::text(label, Some(Action::Command(command)))
    };
    let change = |label: &str, glyph, action: &str| {
        row(label, glyph, json!({"cmd":"window-action","id":id,"action":action}))
    };
    let mut rows = vec![
        row("Minimize", "minus", json!({"cmd":"minimize-window","id":id})),
        if asked["maximized"] == true {
            change("Restore", "copy", "maximize")
        } else {
            change("Maximize", "square", "maximize")
        },
    ];
    match asked["floating"].as_bool() {
        Some(true) => rows.push(change("Tile", "layout-columns", "float")),
        Some(false) => rows.push(change("Float", "app-window", "float")),
        None => (),
    }
    rows.extend([change("Fullscreen", "arrows-maximize", "fullscreen"), Row::rule()]);
    if let Some(app) = App::for_window(apps, window["app_id"].as_str().unwrap_or_default()) {
        let own = apps[app].actions().into_iter();
        let own = own.map(|(action, name)| Row::text(&name, Some(Action::AppAction(app, action))));
        let before = rows.len();
        rows.extend(own);
        if rows.len() > before {
            rows.push(Row::rule());
        }
    }
    rows.push(row("Close", "x", json!({"cmd":"close-window","id":id})));
    rows
}

/// The windows of a task that are still there.
fn found<'a>(task: &Task, state: &'a Value) -> Item<'a> {
    let windows = ui::windows(state);
    let find = |id: &u64| windows.iter().find(|w| w["id"].as_u64() == Some(*id));
    Item { app: task.app, windows: task.windows.iter().filter_map(find).collect() }
}

pub fn tooltip(
    settings: &Settings,
    state: &Value,
    output: &str,
    task: &Task,
) -> Option<String> {
    let o = options(settings, &task.widget).0;
    if !o.on("show_tooltip", settings.bars.get(output).show_tooltip) {
        return None;
    }
    let item = found(task, state);
    let names: Vec<_> = item.windows.iter().map(|w| window_name(w)).collect();
    Some(names.join("\n"))
}

impl Shell {
    /// A mouse button on a task: left, right or middle.
    pub fn press_task(
        &mut self,
        surface: &wayland_client::protocol::wl_surface::WlSurface,
        at: (f64, f64),
        button: u32,
        task: &Task,
    ) {
        let item = found(task, &self.snapshot);
        let rows = match button {
            0x111 => dock::menu(&item, &self.settings, &self.apps, None),
            0x110 if task.lists && item.windows.len() > 1 => list(&item),
            _ => {
                if let Some(action) = click(&item, task, button == 0x112) {
                    self.activate(action, None);
                }
                return;
            }
        };
        if !rows.is_empty() {
            self.open_menu(surface, at, style::GLYPH, style::SPACE_MD, 240., rows, None);
        }
    }
}

#[cfg(test)]
fn sample() -> (Vec<App>, Value) {
    let apps = ["kitty", "editor"].map(App::fixture).into();
    let window = |id: u64, app: &str, title: &str, space: u64, minimized: bool| {
        json!({"id":id,"app_id":app,"title":title,"output":"DP-1","workspace":space,"focused":id==5,"minimized":minimized})
    };
    let state = json!({"outputs":[{"name":"DP-1","active":0}],"windows":[
        window(5, "kitty", "Shell", 0, false),
        window(2, "other", "Beta", 0, false),
        window(3, "kitty", "Alpha", 1, false),
        window(1, "", "", 0, false),
        window(4, "", "", 0, true)]});
    (apps, state)
}

#[test]
fn windows_are_sorted_grouped_and_filtered() {
    let (apps, state) = sample();
    // The windows of each task, by number.
    let show = |text: &str| -> Vec<Vec<u64>> {
        let table: toml::Table = toml::from_str(text).unwrap();
        items(&Options(Some(&table)), &apps, &state, "DP-1")
            .iter()
            .map(|item| item.windows.iter().filter_map(|w| w["id"].as_u64()).collect())
            .collect()
    };
    let flat = |text: &str| show(text).concat();
    assert_eq!(show(""), [[1], [2], [3], [4], [5]]);
    assert_eq!(flat("sort='desktop'"), [5, 2, 3, 1, 4]);
    assert_eq!(flat("sort='title'"), [3, 2, 5, 1, 4]);
    assert_eq!(flat("sort='app'"), [1, 4, 3, 5, 2]);
    // What is private is never thrown together.
    assert_eq!(show("group_apps=true"), [vec![1], vec![2], vec![3, 5], vec![4]]);
    assert_eq!(flat("only_minimized=true"), [4]);
    assert_eq!(flat("only_active_workspace=true"), [1, 2, 4, 5]);
    assert_eq!(flat("hidden_workspaces=['2']"), [1, 2, 4, 5]);
}

#[test]
fn a_window_menu_fits_its_window() {
    let (apps, state) = sample();
    let labels = |asked: Value| -> Vec<String> {
        window_menu(&asked, &state, &apps).into_iter().map(|row| row.label).collect()
    };
    assert_eq!(
        labels(json!({"id":2,"maximized":false,"floating":false})),
        ["Minimize", "Maximize", "Float", "Fullscreen", "", "Close"]
    );
    // Everything floats in the floating layout.
    assert_eq!(
        labels(json!({"id":2,"maximized":true,"floating":null})),
        ["Minimize", "Restore", "Fullscreen", "", "Close"]
    );
    assert!(labels(json!({"id":99})).is_empty(), "it has closed since");
}

#[test]
fn clicks_do_what_is_set() {
    let (_, state) = sample();
    let act = |windows: &[u64], minimizes, middle: Option<&str>| {
        let task = Task {
            widget: "taskbar".into(),
            app: Some(0),
            windows: windows.into(),
            minimizes,
            lists: true,
            middle: middle.unwrap_or_default().into(),
        };
        match click(&found(&task, &state), &task, middle.is_some()) {
            Some(Action::Command(v)) => format!("{} {}", v["cmd"].as_str().unwrap(), v["id"]),
            Some(Action::Commands(v)) => format!("{} x{}", v[0]["cmd"].as_str().unwrap(), v.len()),
            Some(Action::Launch(_)) => "launch".into(),
            None => String::new(),
            _ => "something else".into(),
        }
    };
    assert_eq!(act(&[], true, None), "");
    assert_eq!(act(&[2], true, None), "focus-window 2");
    assert_eq!(act(&[5], true, None), "minimize-window 5");
    assert_eq!(act(&[5], false, None), "");
    assert_eq!(act(&[5, 3], false, None), "focus-window 3");
    assert_eq!(act(&[2, 4], true, Some("close")), "close-window x2");
    assert_eq!(act(&[2, 4], true, Some("minimize")), "minimize-window x1");
    assert_eq!(act(&[4], true, Some("minimize")), "");
    assert_eq!(act(&[2], true, Some("launch")), "launch");
    // One that has closed since is not asked for anything.
    assert_eq!(act(&[99], true, Some("close")), "");
}
