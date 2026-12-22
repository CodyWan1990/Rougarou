use super::{Result, Settings};
use crate::config::editor::{self, Editor};
use toml::Value;

pub struct Field {
    pub key: String,
    pub label: String,
    pub value: Option<Value>,
    pub example: Value,
    pub connector: Option<String>,
}

pub struct Draft {
    pub index: usize,
    pub text: String,
    pub error: String,
}

fn display(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), String::from)
}

impl Field {
    pub fn text(&self) -> String { self.value.as_ref().map(display).unwrap_or_default() }
    pub fn hint(&self) -> String { display(&self.example) }

    fn parse(&self, text: &str) -> Result<Option<Value>> {
        if text.trim().is_empty() { return Ok(None); }
        let value = if self.example.is_str() { Value::String(text.into()) } else {
            let mut doc: toml::Table = toml::from_str(&format!("value = {text}"))?;
            if doc.len() != 1 { return Err("Enter one value".into()); }
            doc.remove("value").ok_or("Missing value")?
        };
        if self.example.type_str() != value.type_str() && !(self.example.is_float() && value.is_integer()) {
            return Err(format!("Expected {}", self.example.type_str()).into());
        }
        if self.key == "shell.launcher.search_position" && !matches!(text,"top" | "bottom") {
            return Err("Choose top or bottom".into());
        }
        if (self.key == "dock.position" || self.key.starts_with("bar.") && self.key.ends_with(".position"))
            && !matches!(text,"top" | "bottom" | "left" | "right") {
            return Err("Choose top, bottom, left or right".into());
        }
        if self.key=="shell.launcher.default_view" && !matches!(text,"recent"|"pinned"|"all"|"categories") {
            return Err("Choose recent, pinned, all or categories".into());
        }
        if self.key == "shell.launcher.layout" && !matches!(text,"simple" | "full") {
            return Err("Choose simple or full".into());
        }
        if self.key == "theme.mode" && !matches!(text,"auto" | "dark" | "light") {
            return Err("Choose auto, dark or light".into());
        }
        if self.key.ends_with(".style") && !matches!(text, "none" | "capsule" | "pill" | "box" | "underline") {
            return Err("Choose none, capsule, pill, box or underline".into());
        }
        if matches!(self.key.as_str(),"location.sunrise" | "location.sunset") && super::light::minute(text).is_none() {
            return Err("Use HH:MM in 24-hour time".into());
        }
        Ok(Some(value))
    }

    pub fn save(&self, editor: Option<&mut Editor>, text: &str) -> Result<()> {
        let value = self.parse(text)?;
        if let Some(editor) = editor {
            if let Some(name) = &self.connector {
                let mut monitors = editor.document.get("monitors").and_then(Value::as_array).cloned().unwrap_or_default();
                let index = monitors.iter().position(|v| v.get("connector").and_then(Value::as_str) == Some(name))
                    .unwrap_or_else(|| {
                        monitors.push(Value::Table(toml::Table::from_iter([("connector".into(), name.clone().into())])));
                        monitors.len()-1
                    });
                editor::set(&mut monitors[index], &self.key, value)?;
                if monitors[index].as_table().is_some_and(|t| t.len() == 1) { monitors.remove(index); }
                return editor.save("monitors", Some(Value::Array(monitors)));
            }
            editor.save(&self.key, value)
        } else {
            super::settings::save(&[(&self.key, value.ok_or("Enter a value")?)])
        }
    }
}

fn collect(fields: &mut Vec<Field>, prefix: &str, example: &Value, doc: &Value, connector: Option<&str>) {
    if let Some(table) = example.as_table() {
        for (key, child) in table {
            let path = if prefix.is_empty() { key.clone() } else { format!("{prefix}.{key}") };
            collect(fields, &path, child, doc, connector);
        }
    } else {
        let mut label = prefix.replace('.', " · ").replace('_', " ");
        label[..1].make_ascii_uppercase();
        if let Some(name) = connector { label = format!("{name} · {label}"); }
        fields.push(Field { key: prefix.into(), label, value: editor::get(doc, prefix).cloned(),
            example: example.clone(), connector: connector.map(String::from) });
    }
}

pub fn compositor(page: &str, doc: &Value, snapshot: &serde_json::Value) -> Vec<Field> {
    let mut fields = vec![];
    if page == "paw2-displays" {
        let example: Value = toml::from_str("resolution=[1920,1080]\nrefresh=60.0\nposition=[0,0]\nscale=1.0\ntransform='normal'\nvrr='automatic'\nfocus_at_startup=false").unwrap();
        let monitors = doc.get("monitors").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let mut names = std::collections::BTreeSet::new();
        for monitor in monitors { if let Some(name) = monitor.get("connector").and_then(Value::as_str) { names.insert(name); } }
        for output in snapshot["outputs"].as_array().into_iter().flatten() {
            if let Some(name) = output["name"].as_str() { names.insert(name); }
        }
        let empty = Value::Table(Default::default());
        for name in names {
            let saved = monitors.iter().find(|v| v.get("connector").and_then(Value::as_str) == Some(name)).unwrap_or(&empty);
            let mut visible = saved.clone();
            let current = snapshot["outputs"].as_array().into_iter().flatten().find(|o|o["name"]==name)
                .and_then(|o|o["modes"].as_array()).and_then(|modes|modes.iter().find(|m|m["current"]==true));
            if let Some(mode) = current && let Some(table) = visible.as_table_mut() {
                if let (Some(w),Some(h)) = (mode["width"].as_i64(),mode["height"].as_i64()) {
                    table.entry("resolution").or_insert(Value::Array(vec![w.into(),h.into()]));
                }
                if let Some(hz) = mode["refresh"].as_f64() { table.entry("refresh").or_insert(hz.into()); }
            }
            collect(&mut fields, "", &example, &visible, Some(name));
        }
    } else {
        let effective = editor::effective(doc).ok();
        let doc = effective.as_ref().unwrap_or(doc);
        let example: Value = toml::from_str(include_str!("../../EXAMPLE.toml")).unwrap();
        let groups: &[&str] = if page == "effects" { &["animations", "appearance", "overview"] }
            else { &["input", "layout", "backend"] };
        for group in groups { collect(&mut fields, group, &example[*group], doc, None); }
        let extras = if page == "effects" {
            "appearance.shadow=true\nappearance.overview_shadows=true\nappearance.window_blur=true\nappearance.shell_blur=true\nappearance.shell_blur_radius=8\nappearance.window_blur_radius=8"
        } else {
            "theme.cursor_theme='Adwaita'\ntheme.cursor_size=24\ntheme.icon_theme='Adwaita'\ntheme.gtk_theme='Adwaita'\ntheme.qt_style='Fusion'\ntheme.titlebar_font='Sans'\ntheme.font='Sans 11'"
        };
        collect(&mut fields, "", &toml::from_str(extras).unwrap(), doc, None);
    }
    fields
}

pub fn shell(page: &str, s: &Settings) -> Vec<Field> {
    let mut fields = vec![];
    let mut add = |key: &str, label: &str, value: Value| fields.push(Field {
        key: key.into(), label: label.into(), example: value.clone(), value: Some(value), connector: None,
    });
    match page {
        "control-center" => {
            let cfg=&s.center;
            add("control_center.sidebar","Home sidebar",cfg.sidebar.clone().into());
            add("control_center.sidebar_section","Direct section sidebar",cfg.sidebar_section.clone().into());
            add("control_center.width","Panel width (600–1200)",cfg.width.into());
            add("control_center.show_shortcut_labels","Show shortcut labels",cfg.show_shortcut_labels.into());
            add("control_center.show_session_button","Show session button",cfg.show_session_button.into());
            add("control_center.hidden_tabs","Hidden tabs",Value::try_from(&cfg.hidden_tabs).unwrap());
            add("control_center.shortcuts","Home shortcuts",Value::Array(cfg.shortcuts.iter().cloned().map(Value::Table).collect()));
        }
        "dock" => {
            add("dock.enabled","Show dock",s.dock.into());
            add("dock.position","Dock position",s.docks.base.position.name().into());
            add("dock.reserve_space","Reserve space",s.docks.base.reserve_space.into());
            add("dock.auto_hide","Auto hide",s.docks.base.auto_hide.into());
            add("dock.smart_auto_hide","Hide on occupied workspaces",s.docks.base.smart_auto_hide.into());
            add("dock.show_running","Show running applications",s.docks.base.show_running.into());
            add("dock.active_monitor_only","Only show local windows",s.docks.base.active_monitor_only.into());
            add("dock.pinned","Pinned application IDs",Value::try_from(&s.docks.base.pinned).unwrap());
        }
        "launcher" => {
            add("shell.launcher.layout","Launcher layout",if s.launcher_simple { "simple" } else { "full" }.into());
            add("shell.launcher.default_view","Default view (recent, pinned, all, categories)",s.launcher.default_view.clone().into());
            for (key,label,value) in [
                ("categories","Simple layout categories",s.launcher.categories),
                ("category_icons_only","Category icons only",s.launcher.category_icons_only),
                ("show_icons","Show result icons",s.launcher.show_icons),
                ("show_settings_button","Show Settings shortcut",s.launcher.show_settings_button),
                ("show_session_button","Show session shortcut",s.launcher.show_session_button),
                ("track_usage","Remember launches",s.launcher.track_usage),
                ("sort_by_usage","Sort by frequency",s.launcher.sort_by_usage),
            ] {add(&format!("shell.launcher.{key}"),label,value.into());}
            add("shell.launcher.app_grid","Application grid",s.launcher_grid.into());
            add("shell.launcher.search_position","Search position",if s.search_bottom { "bottom" } else { "top" }.into());
            add("shell.launcher.pinned","Pinned application IDs",Value::try_from(&s.launcher_pins).unwrap());
            add("shell.launcher.width","Full launcher width",(s.launcher_width as i64).into());
        }
        "bar" => {
            add(&format!("{}.position",s.bar_id),"Bar position",s.bars.base.position.name().into());
            for (i, lane) in ["start","center","end"].iter().enumerate() {
                add(&format!("{}.{lane}",s.bar_id), &format!("Widgets · {lane}"), Value::try_from(s.bars.base.lanes()[i]).unwrap());
            }
            for id in s.bars.base.lanes().into_iter().flatten().collect::<std::collections::BTreeSet<_>>() {
                if id == "spacer" || id.contains('.') || id.is_empty() { continue; }
                let style = s.widgets.get(id).and_then(|v|v.get("style")).and_then(Value::as_str).unwrap_or("none");
                add(&format!("widget.{id}.style"),&format!("{id} · Style"),style.into());
            }
        }
        "notifications" => add("notification.enable_daemon","Notification daemon (direct session)",s.daemon.into()),
        "system" => {
            add("shell.animation.enabled","Shell animations",s.animations.into());
            add("theme.mode","Theme mode (auto, dark, light)",if s.auto_mode { "auto" } else if s.light { "light" } else { "dark" }.into());
            add("system.monitor.enabled","System monitor",s.monitor.into());
            add("osd.hide_delay_ms","Indicator duration (ms)",(s.osd_delay_ms as i64).into());
            for (i, name) in ["volume_output","volume_input","brightness","keyboard_backlight"].iter().enumerate() {
                add(&format!("osd.kinds.{name}"), &format!("Show {} indicator",name.replace('_'," ")), s.osd_kinds[i].into());
            }
            add("nightlight.enabled","Night light schedule",s.night[0].into());
            add("nightlight.force","Force night light",s.night[1].into());
            add("location.custom_schedule","Use a custom schedule",s.custom_schedule.into());
            add("location.sunrise","Sunrise (HH:MM)",s.sun[0].clone().into());
            add("location.sunset","Sunset (HH:MM)",s.sun[1].clone().into());
            add("nightlight.temperature_day","Day temperature (K)",(s.kelvin[0] as i64).into());
            add("nightlight.temperature_night","Night temperature (K)",(s.kelvin[1] as i64).into());
            for (i,label) in ["Latitude","Longitude"].iter().enumerate() {
                fields.push(Field { key:format!("location.{}",label.to_lowercase()),label:label.to_string(),
                    example:Value::Float(0.),value:s.coordinates[i].map(Value::Float),connector:None });
            }
        }
        _ => {}
    }
    fields
}

#[test]
fn controls_use_compositor_defaults_and_current_monitor_modes() {
    let doc = toml::from_str("").unwrap();
    let fields = compositor("effects",&doc,&serde_json::Value::Null);
    let field = |key:&str| fields.iter().find(|f|f.key == key).unwrap();
    assert_eq!(field("appearance.gaps").text(),"0");
    assert_eq!(field("animations.enabled").text(),"false");
    assert!(field("appearance.blur").parse("42").is_err());
    assert!(field("appearance.gaps").parse("3\nextra=5").is_err());
    let outputs = serde_json::json!({"outputs":[{"name":"eDP-1","modes":[{"width":1920,"height":1080,"refresh":60.0,"current":true}]}]});
    let fields = compositor("paw2-displays",&doc,&outputs);
    assert_eq!(fields.iter().find(|f|f.key=="resolution").unwrap().text(),"[1920, 1080]");
}

#[test]
fn layout_fields_reject_unknown_choices_before_saving() {
    let settings=Settings::from_values(&Value::Table(Default::default())).unwrap();
    for (page,key,valid) in [("launcher","shell.launcher.layout","simple"), ("dock","dock.position","top"),
        ("system","theme.mode","light"), ("launcher","shell.launcher.search_position","bottom")] {
        let field=shell(page,&settings).into_iter().find(|f|f.key==key).unwrap();
        assert!(field.parse(valid).is_ok());
        assert!(field.parse("unknown").is_err());
    }
}
