//! Saved bars: `bar_presets.NAME` holds a bar's `settings` and those of the `widgets` on it.
use super::super::{
    bar, settings,
    style::*,
    styles,
    view::{Variant, View},
};
use super::{
    Act, Change, Effect, Page, catalog,
    controls::{TALL, act},
    looks,
};
use std::rc::Rc;
use toml::{Table, Value};

/// The field for a new one's name.
pub const NAME: &str = "bar-preset-name";
const LONGEST: usize = 40;

fn at(name: &str) -> Vec<String> {
    vec!["bar_presets".into(), name.into()]
}

pub fn tidy(name: &str) -> String {
    name.trim().chars().take(LONGEST).collect()
}

/// Whether the bar is like this saved one. Settings that are newer than it count as their defaults.
pub fn worn(preset: &Value, now: Option<&Value>) -> bool {
    let built_in = |key: &str, id: &str| settings::built_in().get(key)?.get(id).cloned();
    let widgets: Table = preset
        .get("widgets")
        .and_then(Value::as_table)
        .into_iter()
        .flat_map(Table::keys)
        .filter_map(|id| Some((id.clone(), built_in("widget", id)?)))
        .collect();
    let mut full = Table::from_iter([("widgets".into(), widgets.into())]);
    full.extend(built_in("bar", "default").map(|bar| ("settings".into(), bar)));
    let mut full = Value::Table(full);
    settings::merge(&mut full, preset.clone());
    now == Some(&full)
}

/// What to save for the bar to become this one, its widgets included.
pub fn changes(preset: &Value, bar_id: &str) -> Option<Vec<Change>> {
    let bar = preset.get("settings").filter(|b| b.is_table())?;
    let widgets = settings::widgets_on(bar).into_iter().map(|id| {
        let own = preset.get("widgets").and_then(|w| w.get(id)).cloned();
        (vec!["widget".into(), id.into()], own)
    });
    Some(
        std::iter::once((vec!["bar".into(), bar_id.into()], Some(bar.clone())))
            .chain(widgets)
            .collect(),
    )
}

impl Page {
    fn bar_now(&self) -> Option<Value> {
        settings::bar_in(
            &self.store.own(&[])?,
            &format!("bar.{}", catalog::bar(&self.store)),
        )
    }

    /// Another saved bar with this name.
    fn bar_named(&self, name: &str, but: Option<&str>) -> bool {
        self.store
            .table("bar_presets")
            .keys()
            .any(|n| Some(n.as_str()) != but && n.to_lowercase() == name.to_lowercase())
    }

    pub(super) fn keep_bar(&mut self, name: Option<String>) -> Option<Effect> {
        let new = name.is_none();
        let name = name.unwrap_or_else(|| {
            let typed = self.pending.as_ref().filter(|(id, _)| id == NAME);
            tidy(typed.map_or("", |(_, name)| name))
        });
        if name.is_empty() {
            return self.run(Act::Fail("Give the preset a name first.".into()));
        }
        if new && self.bar_named(&name, None) {
            return self.run(Act::Fail(format!(
                "There is a preset called {name} already. Press Update beside it to replace it."
            )));
        }
        let now = self.bar_now()?;
        if new {
            self.pending = None;
        }
        self.save(vec![(at(&name), Some(now))])
    }

    pub(super) fn use_bar(&mut self, name: &str) -> Option<Effect> {
        let changes = self
            .store
            .own(&at(name))
            .and_then(|preset| changes(&preset, catalog::bar(&self.store)));
        match changes {
            Some(changes) => self.save(changes),
            None => self.run(Act::Fail(format!("The preset {name} holds no bar."))),
        }
    }

    pub(super) fn name_bar(&mut self, old: &str, name: &str) -> Option<Effect> {
        let name = tidy(name);
        if name.is_empty() || name == old {
            return None;
        }
        if self.bar_named(&name, Some(old)) {
            return self.run(Act::Fail(format!(
                "There is a preset called {name} already."
            )));
        }
        if !self.store.made_here(&at(old)) {
            return self.run(Act::Fail(
                "This preset comes with Rougarou or from a file of yours. Save the bar under a new name instead.".into(),
            ));
        }
        let preset = self.store.own(&at(old))?;
        self.save(vec![(at(old), None), (at(&name), Some(preset))])
    }

    /// A line to save the bar, and one for each that was saved. Returns where they end.
    pub(super) fn bar_presets(&self, v: &mut View, [x, mut y, w]: [f64; 3]) -> f64 {
        let label = "Save this bar";
        let wide = v.wide("plus", label);
        let typed = self.pending.as_ref().filter(|(id, _)| id == NAME);
        self.input(
            v,
            NAME,
            [x, y, w - wide - SPACE_SM, TALL],
            typed.map_or("", |(_, name)| name),
            "Name of a new preset",
            FONT_BODY,
            Rc::new(|t| Act::Pending(NAME.into(), t.trim().into())),
        );
        v.wide_button(
            [x + w - wide, y, wide, TALL],
            "plus",
            label,
            Variant::Primary,
            act(Act::KeepBar(None)),
        );
        let presets = self.store.table("bar_presets");
        let now = self.bar_now();
        let kept = presets.values().any(|p| worn(p, now.as_ref()));
        for (name, preset) in &presets {
            y += TALL + SPACE_SM;
            let mut end = x + w;
            let on = worn(preset, now.as_ref());
            let using = Act::UseBar(name.clone());
            // From the right. What would lose something asks to be pressed again.
            for (what, glyph, label, sure, run) in [
                (
                    "delete",
                    "trash",
                    "",
                    Some("Delete it?"),
                    // The one that comes with Rougarou, or with a file of the user's, stays.
                    self.store
                        .made_here(&at(name))
                        .then(|| Act::Table(vec!["bar_presets".into()], name.clone())),
                ),
                (
                    "update",
                    "refresh",
                    "Update",
                    Some("Replace with this bar?"),
                    (!on).then(|| Act::KeepBar(Some(name.clone()))),
                ),
                (
                    "use",
                    "check",
                    if on { "In use" } else { "Use" },
                    (!kept).then_some("Lose the unsaved bar?"),
                    (!on).then_some(using),
                ),
            ] {
                let id = format!("bar-preset {what} {name}");
                let asked = self.confirm.as_ref() == Some(&id);
                let label = sure.filter(|_| asked).unwrap_or(label);
                let wide = v.button_width(glyph, label).max(TALL);
                end -= wide;
                v.tool(
                    [end, y, wide, TALL],
                    glyph,
                    FONT_BODY,
                    label,
                    if asked {
                        Variant::Destructive
                    } else if what == "delete" {
                        Variant::Ghost
                    } else {
                        Variant::Default
                    },
                    run.map(|run| {
                        act(if sure.is_some() {
                            Act::Confirm(id, Rc::new(run))
                        } else {
                            run
                        })
                    }),
                );
                end -= SPACE_SM;
            }
            let old = name.clone();
            self.input(
                v,
                &format!("bar-preset.{name}"),
                [x, y, end - x, TALL],
                name,
                "Name",
                FONT_BODY,
                Rc::new(move |t| Act::NameBar(old.clone(), t.into())),
            );
        }
        y + TALL
    }

    /// The styles of the welcome screen, each to tick and then to say yes to twice. Returns where they end.
    pub(super) fn desktops(&self, v: &mut View, [x, mut y, w]: [f64; 3]) -> f64 {
        let tall = v.height(FONT_BODY) + v.height(FONT_CAPTION) + SPACE_SM;
        for style in styles::all() {
            let [once, twice] = [1, 2].map(|n| format!("style {} {n}", style.id));
            let last = Act::Confirm(twice.clone(), Rc::new(Act::Look(looks::Act::Style(&style.id))));
            let ask = Act::Confirm(once.clone(), Rc::new(last.clone()));
            let yes = match &self.confirm {
                Some(id) if *id == once => Some((format!("Yes, reset to {}", style.name), ask.clone())),
                Some(id) if *id == twice => Some(("Yes, I'm sure".into(), last)),
                _ => None,
            };
            let (middle, ticked) = (y + tall / 2., yes.is_some());
            let mut end = x + w;
            if let Some((label, run)) = yes {
                if self.confirm.as_ref() == Some(&twice) {
                    // Where the first yes was, for clicks in a hurry.
                    let wide = v.button_width("", &format!("Yes, reset to {}", style.name));
                    end -= wide;
                    let rect = [end, middle - TALL / 2., wide, TALL];
                    v.button(rect, "", "Cancel", Variant::Outline, act(Act::Nothing));
                    end -= SPACE_SM;
                }
                let wide = v.button_width("", &label);
                end -= wide;
                let rect = [end, middle - TALL / 2., wide, TALL];
                v.button(rect, "", &label, Variant::Destructive, act(run));
                end -= SPACE_MD;
            }
            v.tick(x, middle, ticked);
            let from = x + 20. + SPACE_MD;
            for (text, font, at, role) in [
                (&style.name, (FONT_BODY, 700), v.height(FONT_BODY) / 2., "on_surface"),
                (&style.about, (FONT_CAPTION, 400), tall - SPACE_SM - v.height(FONT_CAPTION) / 2., "on_surface_variant"),
            ] {
                let ink = v.settings.role(role);
                v.text(text, font, from, y + SPACE_XS + at, end - from, ink);
            }
            // Ticked again, it is taken back, also before the yes shows.
            let tick = if ticked { Act::Nothing } else { Act::Confirm(once, Rc::new(Act::Nothing)) };
            v.hits.push(bar::hit([x, y, end - x, tall], act(tick)));
            y += tall + SPACE_SM;
        }
        y - SPACE_SM
    }
}

#[test]
fn a_saved_bar_brings_back_its_settings_and_all_its_widgets() {
    let read = |text: &str| toml::from_str::<Value>(text).unwrap();
    let all = |user: &Value| settings::all(user.clone());
    let mut user = read(
        "[bar.main]\nthickness=50\nstart=['mine','group:g']\n[[bar.main.capsule_group]]\nid='g'\nmembers=['cpu']\n[bar.main.monitor.DP-1]\nend=['other']\n[widget]\nmine.type='clock'\ncpu.color='primary'\nother.type='date'",
    );
    let now = |user: &Value| settings::bar_in(&all(user), "bar.main").unwrap();
    let saved = now(&user);
    let widgets = saved["widgets"].as_table().unwrap();
    assert!(
        ["mine", "cpu", "other"]
            .iter()
            .all(|id| widgets.contains_key(*id))
    );
    assert!(worn(&saved, Some(&now(&user))));

    for (key, value) in [
        ("bar.main", read("thickness=20\nposition='left'")),
        ("widget.cpu.color", "error".into()),
        ("widget.other.type", "clock".into()),
    ] {
        crate::config::editor::set(&mut user, key, Some(value)).unwrap();
    }
    assert!(!worn(&saved, Some(&now(&user))));
    for (path, value) in changes(&saved, "main").unwrap() {
        crate::config::editor::put(&mut user, &path, value).unwrap();
    }
    assert!(worn(&saved, Some(&now(&user))));
    assert_eq!(user["widget"]["cpu"]["color"].as_str(), Some("primary"));

    // One from before a setting existed still counts as the bar in use.
    let mut older = saved.clone();
    older["settings"]
        .as_table_mut()
        .unwrap()
        .remove("widget_spacing");
    assert!(worn(&older, Some(&now(&user))));
    assert!(changes(&read("widgets={}"), "main").is_none());
}

#[test]
fn the_built_in_bar_can_be_gone_back_to() {
    let read = |text: &str| toml::from_str::<Value>(text).unwrap();
    let mut user = read("");
    let own = |user: &Value| {
        let all = settings::all(user.clone());
        let now = settings::bar_in(&all, "bar.default");
        (all["bar_presets"]["Default"].clone(), now)
    };
    let (preset, now) = own(&user);
    assert!(worn(&preset, now.as_ref()));
    crate::config::editor::set(
        &mut user,
        "bar.default.start",
        Some(read("a=['cpu']")["a"].clone()),
    )
    .unwrap();
    let (preset, now) = own(&user);
    assert!(!worn(&preset, now.as_ref()));
    for (path, value) in changes(&preset, "default").unwrap() {
        crate::config::editor::put(&mut user, &path, value).unwrap();
    }
    assert!(worn(&preset, own(&user).1.as_ref()));
    // One saved in its place counts alone, whatever the built-in one had on it.
    let mine = read("bar_presets.Default={settings={start=['cpu']},widgets={}}");
    assert_eq!(own(&mine).0, mine["bar_presets"]["Default"]);
}
