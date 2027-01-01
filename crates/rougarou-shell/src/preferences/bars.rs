//! Saved bars: `bar_presets.NAME` holds a bar's `settings` and those of the `widgets` on it.
use super::super::{
    Status, bar, settings,
    style::{self, *},
    styles, tray,
    view::{Variant, View},
    welcome,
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

    /// The styles of the welcome screen: one to pick, and then to say yes to twice. Returns where they end.
    pub(super) fn desktops(&self, v: &mut View, [x, mut y, w]: [f64; 3]) -> f64 {
        const NAME: f64 = 34.;
        let all = styles::all();
        let ids = |style: &styles::Style| [1, 2].map(|n| format!("style {} {n}", style.id));
        let picked = all.iter().find(|style| ids(style).iter().any(|id| self.confirm.as_ref() == Some(id)));
        let (status, tray) = (Status::default(), tray::Tray::idle());
        let wall = v.settings.lead("");
        let columns = if w >= 560. { all.len() } else { 2 };
        let card = ((w - (columns - 1) as f64 * SPACE_MD) / columns as f64).floor();
        let picture = (card / 1.6).floor();
        for (i, style) in all.iter().enumerate() {
            let at = [x + (i % columns) as f64 * (card + SPACE_MD), y + (i / columns) as f64 * (picture + NAME + SPACE_MD)];
            let rect = [at[0], at[1], card, picture + NAME];
            let (on, round) = (picked.is_some_and(|p| p.id == style.id), v.settings.radius(10.));
            let role = |name| v.settings.role(name);
            let desk = self.styles.iter().find(|desk| desk.style.is_some_and(|s| s.id == style.id));
            let tint = if on { 0.2 } else if v.over(rect) { 0.1 } else { 0. };
            v.c.fill(rect, [round; 4], style::mix(role("surface_variant"), role("error"), tint));
            if let Some(desk) = desk {
                let live = bar::Bar {
                    output: "",
                    settings: v.settings,
                    state: &serde_json::Value::Null,
                    apps: &[],
                    status: &status,
                    tray: &tray,
                    weather: None,
                    pictures: None,
                    pointer: None,
                };
                desk.draw(v, [at[0], at[1], card, picture], [round, round, 0., 0.], &wall, &self.pictures, &live);
            }
            v.c.border(rect, [round; 4], if on { 2. } else { 1. }, role(if on { "error" } else { "outline" }));
            let (from, middle) = (at[0] + SPACE_MD, at[1] + picture + NAME / 2.);
            let mut room = card - 2. * SPACE_MD;
            if desk.is_some_and(|desk| desk.on) {
                v.c.glyph(style::glyph("check"), FONT_BODY, at[0] + card - SPACE_MD - 7., middle, role("primary"));
                room -= FONT_BODY + SPACE_XS;
            }
            v.text(&style.name, (FONT_BODY, 700), from, middle, room, role("on_surface"));
            // Picked again, it is taken back.
            let [once, _] = ids(style);
            let pick = if on { Act::Nothing } else { Act::Confirm(once, Rc::new(Act::Nothing)) };
            v.hits.push(bar::hit(rect, act(pick)));
        }
        y += all.len().div_ceil(columns) as f64 * (picture + NAME + SPACE_MD);
        if let Some(style) = picked {
            let (c, settings) = (v.c, v.settings);
            y = v.behind(
                |v| self.reset(v, style, ids(style), [x + SPACE_LG, y + SPACE_LG, w - 2. * SPACE_LG]) + SPACE_LG,
                |end| {
                    let (rect, round, red) = ([x, y, w, end - y], [settings.radius(10.); 4], settings.role("error"));
                    c.fill(rect, round, style::alpha(red, 0.1));
                    c.border(rect, round, 1., style::alpha(red, 0.6));
                },
            ) + SPACE_MD;
        } else {
            let text = "Pick one to see what it would change. Nothing happens until you say yes twice.";
            let high = v.height(FONT_BODY);
            v.c.glyph(style::glyph("alert-triangle"), FONT_TITLE, x + 8., y + high / 2., v.settings.role("error"));
            v.text(text, (FONT_BODY, 400), x + 24., y + high / 2., w - 24., v.settings.role("on_surface_variant"));
            y += high + SPACE_MD;
        }
        if self.looks.undo {
            let label = "Undo the last change";
            let wide = v.wide("arrow-back-up", label);
            let run = act(Act::Look(looks::Act::Undo));
            v.wide_button([x, y, wide, TALL], "arrow-back-up", label, Variant::Default, run);
            y += TALL + SPACE_MD;
        }
        y - SPACE_MD
    }

    /// What resetting to a style does, and the yes that is asked for next. Returns where it ends.
    fn reset(&self, v: &mut View, style: &'static styles::Style, [once, twice]: [String; 2], [x, mut y, w]: [f64; 3]) -> f64 {
        let role = |name| v.settings.role(name);
        let high = v.height(FONT_TITLE);
        v.c.glyph(style::glyph("alert-triangle"), 20., x + 10., y + high / 2., role("error"));
        let title = format!("Reset to {}?", style.name);
        v.text(&title, (FONT_TITLE, 700), x + 20. + SPACE_MD, y + high / 2., w - 20. - SPACE_MD, role("on_surface"));
        y += high + SPACE_SM;
        let about = v.c.block(v.font(FONT_BODY, 400), &style.about, w, 4);
        v.c.write(&about, x, y, role("on_surface"));
        y += about.h + SPACE_MD;
        let two = w >= 480.;
        let each = if two { ((w - SPACE_LG) / 2.).floor() } else { w };
        let (mut at, mut end) = ((x, y), y);
        for (glyph, title, text, color) in [
            ("refresh", "Replaced", "Your bar and the widgets on it, the dock, how windows are arranged, gaps, effects, animations and colors.", "error"),
            ("shield-check", "Stays", welcome::KEPT, "primary"),
        ] {
            let high = v.height(FONT_BODY);
            v.c.glyph(style::glyph(glyph), FONT_TITLE, at.0 + 8., at.1 + high / 2., role(color));
            v.text(title, (FONT_BODY, 700), at.0 + 24., at.1 + high / 2., each - 24., role("on_surface"));
            let text = v.c.block(v.font(FONT_CAPTION, 400), text, each - 24., 10);
            v.c.write(&text, at.0 + 24., at.1 + high + SPACE_XS, role("on_surface_variant"));
            let bottom = at.1 + high + SPACE_XS + text.h;
            end = end.max(bottom);
            at = if two { (x + each + SPACE_LG, y) } else { (x, bottom + SPACE_MD) };
        }
        y = end + SPACE_LG;
        let last = Act::Confirm(twice.clone(), Rc::new(Act::Look(looks::Act::Style(&style.id))));
        let first = format!("Yes, reset to {}", style.name);
        let wide = v.wide("", &first);
        // The last yes is not where the first one was: clicks in a hurry end up on the way out.
        let cancel = ("Cancel", Variant::Outline, Act::Nothing);
        let buttons = if self.confirm.as_ref() == Some(&twice) {
            [cancel, ("Yes, I'm sure", Variant::Destructive, last)]
        } else {
            [(&*first, Variant::Destructive, Act::Confirm(once, Rc::new(last))), cancel]
        };
        let mut at = x;
        for (label, variant, run) in buttons {
            let wide = if at > x { v.wide("", label) } else { wide };
            v.wide_button([at, y, wide, TALL], "", label, variant, act(run));
            at += wide + SPACE_SM;
        }
        y + TALL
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
