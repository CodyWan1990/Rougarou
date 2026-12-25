//! Turning applications and open windows into scratchpads, for the overview's shelf and the settings.
use super::{Result, apps::App, preferences::on_path};
use serde_json::Value as Json;
use toml::Value;

pub type Change = (Vec<String>, Option<Value>);

/// What a new scratchpad starts and which windows it takes.
#[derive(Debug, Clone, PartialEq)]
pub struct Pad {
    pub name: String,
    pub command: Vec<String>,
    pub app_id: String,
}

impl Pad {
    /// One for an application, or for the window with the id `window` when it is one of them.
    pub fn new(app: &App, window: Option<&str>, taken: &[String]) -> Result<Self> {
        let name = free_name(&app.name, taken);
        let slug: String = name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let (command, own) = app.command_as(&slug)?;
        let app_id = match (own, window) {
            (Some(id), _) => id,
            (_, Some(id)) => id.into(),
            _ => app.window_id(),
        };
        Ok(Self {
            name,
            command,
            app_id,
        })
    }

    /// One for a window no installed application is known for.
    pub fn of_window(app_id: &str, taken: &[String]) -> Result<Self> {
        let program = [app_id.to_string(), app_id.to_lowercase()].into_iter().find(|p| !p.is_empty() && !p.contains('/') && on_path(p))
            .ok_or("Rougarou can't tell which app this window is from. Pick the app from the list below instead.")?;
        Ok(Self {
            name: free_name(app_id, taken),
            command: vec![program],
            app_id: app_id.into(),
        })
    }

    pub fn changes(&self) -> Vec<Change> {
        let at = |key: &str| vec!["scratchpads".into(), self.name.clone(), key.into()];
        vec![
            (at("command"), Some(self.command.clone().into())),
            (at("app_id"), Some(self.app_id.clone().into())),
        ]
    }
}

/// A name no other scratchpad has. A dot would split it in the settings.
fn free_name(wish: &str, taken: &[String]) -> String {
    let wish = wish.replace('.', " ");
    let wish = match wish.trim().trim_start_matches('_') {
        "" => "Scratchpad",
        name => name,
    };
    let free = |name: &String| !taken.iter().any(|t| t.eq_ignore_ascii_case(name));
    std::iter::once(wish.to_string())
        .chain((2..).map(|n| format!("{wish} {n}")))
        .find(free)
        .unwrap()
}

/// The scratchpads of the configuration, by name.
pub fn configured(doc: &Value) -> Vec<(String, Value)> {
    doc.get("scratchpads")
        .and_then(Value::as_table)
        .into_iter()
        .flatten()
        .map(|(name, pad)| (name.clone(), pad.clone()))
        .collect()
}

/// The scratchpad other than `name` that already takes windows with this id.
pub fn owner<'a>(pads: &'a [(String, Value)], name: &str, app_id: &str) -> Option<&'a str> {
    pads.iter()
        .find(|(other, pad)| {
            other != name
                && pad
                    .get("app_id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| id.eq_ignore_ascii_case(app_id))
        })
        .map(|(name, _)| name.as_str())
}

pub fn taken_by(owner: &str) -> String {
    format!(
        "\"{owner}\" already takes this app's windows. Remove it first, or give one of them a window ID of its own."
    )
}

/// The application a scratchpad starts, which its own window id may not tell.
pub fn app_of(apps: &[App], app_id: &str, command: &[String]) -> Option<usize> {
    App::for_window(apps, app_id).or_else(|| {
        command
            .iter()
            .rev()
            .filter(|word| !word.starts_with('-'))
            .find_map(|word| {
                let program = word.rsplit('/').next()?;
                App::find(apps, program).or_else(|| apps.iter().position(|a| a.runs(program)))
            })
    })
}

/// How well a search fits a name: the smaller the better.
pub fn fit(query: &str, texts: &[&str]) -> Option<u8> {
    let query = query.trim().to_lowercase();
    texts
        .iter()
        .enumerate()
        .filter_map(|(i, text)| {
            let text = text.to_lowercase();
            let how = if text.starts_with(&query) {
                0
            } else if text
                .split(|c: char| !c.is_alphanumeric())
                .any(|word| word.starts_with(&query))
            {
                1
            } else if text.contains(&query) {
                2
            } else {
                return None;
            };
            Some(how * 2 + u8::from(i > 0))
        })
        .min()
}

/// The windows on the workspaces that can become scratchpads.
pub fn windows(state: &Json) -> impl Iterator<Item = &Json> {
    super::ui::windows(state).iter().filter(|w| {
        w["app_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty() && id != super::SETTINGS_ID)
    })
}

#[test]
fn names_are_free_and_can_be_written() {
    let taken = ["Notes".to_string(), "notes 2".into()];
    assert_eq!(free_name("Notes", &taken), "Notes 3");
    assert_eq!(free_name("org.gnome.Files", &taken), "org gnome Files");
    assert_eq!(free_name("__rougarou", &[]), "rougarou");
    assert_eq!(free_name(" . ", &[]), "Scratchpad");
}

#[test]
fn searches_put_the_start_of_the_name_first() {
    assert!(fit("fi", &["Firefox", "x"]) < fit("fi", &["Text", "firefox"]));
    assert!(fit("web", &["The Web"]) < fit("web", &["cobweb"]));
    assert_eq!(fit("zz", &["Firefox", "firefox"]), None);
}

#[test]
fn one_window_id_belongs_to_one_scratchpad() {
    let doc: Value = toml::from_str("[scratchpads.Chat]\ncommand=['x']\napp_id='Discord'").unwrap();
    let pads = configured(&doc);
    assert_eq!(owner(&pads, "New", "discord"), Some("Chat"));
    assert_eq!(owner(&pads, "Chat", "discord"), None);
    assert_eq!(owner(&pads, "New", "steam"), None);
}
