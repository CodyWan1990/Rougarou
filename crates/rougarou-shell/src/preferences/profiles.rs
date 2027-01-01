//! The page with the user's profiles.
use super::super::{
    profiles::{self, Plan},
    style::*,
    view::{Variant, View},
};
use super::{
    Act, Effect, Page,
    bars::tidy,
    controls::{TALL, act},
    looks,
};
use std::rc::Rc;

/// The field for a new one's name.
pub const NAME: &str = "profile-name";

/// Each profile, and what using it would do.
pub type Profiles = Vec<(String, Result<Plan, String>)>;

pub(super) fn read() -> Profiles {
    let names = profiles::all();
    if names.is_empty() {
        return vec![];
    }
    let now = profiles::now().map_err(|err| err.to_string());
    let plan = |name: String| {
        let plan = now.as_ref().map_err(Clone::clone).and_then(|now| profiles::open(&name, now).map_err(|err| err.to_string()));
        (name, plan)
    };
    names.into_iter().map(plan).collect()
}

impl Page {
    pub(super) fn keep_profile(&mut self, name: Option<String>) -> Option<Effect> {
        let new = name.is_none();
        let name = name.unwrap_or_else(|| {
            let typed = self.pending.as_ref().filter(|(id, _)| id == NAME);
            tidy(typed.map_or("", |(_, name)| name))
        });
        if name.is_empty() {
            return self.run(Act::Fail("Give the profile a name first.".into()));
        }
        if new && let Some(name) = profiles::all().into_iter().find(|n| n.to_lowercase() == name.to_lowercase()) {
            return self.run(Act::Fail(format!(
                "There is a profile called {name} already. Press Update beside it to replace it."
            )));
        }
        let done = profiles::save(&name);
        if new && done.is_ok() {
            self.pending = None;
        }
        self.profiles = read();
        self.notice = Some(match done {
            Ok(file) => (true, format!("Saved as {}", file.display())),
            Err(err) => (false, err.to_string()),
        });
        None
    }

    pub(super) fn drop_profile(&mut self, name: &str) {
        self.notice = profiles::delete(name).err().map(|err| (false, err.to_string()));
        self.profiles = read();
    }

    /// A line to save a profile, and one for each there is with what it would do below. Returns where they end.
    pub(super) fn profiles(&self, v: &mut View, [x, mut y, w]: [f64; 3]) -> f64 {
        let note = |v: &View, text: &str, role: &str, y: f64| {
            let block = v.c.block(v.font(FONT_CAPTION, 400), text, w, 10_000);
            v.c.write(&block, x, y, v.settings.role(role));
            y + block.h + SPACE_SM
        };
        let label = "Save my settings";
        let wide = v.wide("plus", label);
        let typed = self.pending.as_ref().filter(|(id, _)| id == NAME);
        self.input(
            v,
            NAME,
            [x, y, w - wide - SPACE_SM, TALL],
            typed.map_or("", |(_, name)| name),
            "Name of a new profile",
            FONT_BODY,
            Rc::new(|t| Act::Pending(NAME.into(), t.trim().into())),
        );
        v.wide_button([x + w - wide, y, wide, TALL], "plus", label, Variant::Primary, act(Act::KeepProfile(None)));
        y += TALL + SPACE_SM;
        y = note(
            v,
            "Commands are saved the way you wrote them. Before you share a profile, check that no password is in one.",
            "on_surface_variant",
            y,
        );
        let kept = self.profiles.iter().any(|(_, plan)| plan.as_ref().is_ok_and(|p| p.changes.is_empty()));
        for (name, plan) in &self.profiles {
            let on = plan.as_ref().is_ok_and(|p| p.changes.is_empty());
            let using = format!("profile use {name}");
            let open = self.confirm.as_ref() == Some(&using);
            let run = Act::Look(looks::Act::Profile(name.clone()));
            let ask = Act::Confirm(using, Rc::new(run));
            let mut end = x + w;
            for (what, glyph, label, sure, run) in [
                ("delete", "trash", "", Some("Delete it?"), Some(Act::DropProfile(name.clone()))),
                (
                    "update",
                    "refresh",
                    "Update",
                    Some("Replace with my settings?"),
                    // Also when in use, as the user's own files may say more by now.
                    Some(Act::KeepProfile(Some(name.clone()))),
                ),
                (
                    "use",
                    if open { "x" } else { "check" },
                    if on { "In use" } else if open { "Cancel" } else { "Use" },
                    None,
                    (!on && plan.is_ok()).then(|| if open { Act::Nothing } else { ask.clone() }),
                ),
            ] {
                let id = format!("profile {what} {name}");
                let asked = sure.is_some() && self.confirm.as_ref() == Some(&id);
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
                    run.map(|run| act(if sure.is_some() { Act::Confirm(id, Rc::new(run)) } else { run })),
                );
                end -= SPACE_SM;
            }
            v.text(name, (FONT_BODY, 700), x, y + TALL / 2., end - x, v.settings.role("on_surface"));
            y += TALL + SPACE_SM;
            let plan = match plan {
                Ok(plan) => plan,
                Err(err) => {
                    y = note(v, err, "error", y);
                    continue;
                }
            };
            if !plan.ignored.is_empty() {
                let text = format!("Not for a profile, so left alone: {}", plan.ignored.join(", "));
                y = note(v, &text, "on_surface_variant", y);
            }
            if !open {
                continue;
            }
            if !kept {
                y = note(v, "The settings you have now are in no profile yet. Save them first if you want to come back to them.", "error", y);
            }
            for (title, runs) in [("These can run programs:", true), ("Other changes:", false)] {
                let lines: Vec<_> = plan.lines.iter().filter(|line| line.runs == runs).collect();
                if lines.is_empty() {
                    continue;
                }
                y = note(v, title, "on_surface_variant", y);
                for line in lines {
                    y = note(v, &line.text, "on_surface", y);
                }
            }
            let label = format!("Yes, use {name}");
            let wide = v.wide("check", &label);
            v.wide_button([x, y, wide, TALL], "check", &label, Variant::Primary, act(ask));
            y += TALL + SPACE_MD;
        }
        let mut at = x;
        for (glyph, label, run) in [
            ("folder", "Open folder", (!self.profiles.is_empty()).then_some(Act::OpenProfiles)),
            ("arrow-back-up", "Undo the last change", self.looks.undo.then(|| Act::Look(looks::Act::Undo))),
        ] {
            if let Some(run) = run {
                let wide = v.wide(glyph, label);
                v.wide_button([at, y, wide, TALL], glyph, label, Variant::Default, act(run));
                at += wide + SPACE_SM;
            }
        }
        if at > x { y + TALL } else { y - SPACE_SM }
    }
}

#[test]
fn a_profile_shows_what_it_runs_before_it_is_used() {
    use super::super::{draw::Canvas, settings::Settings, ui::{self, Action}};
    let line = |text: &str, runs| profiles::Line { text: text.into(), runs };
    let plan = Plan {
        changes: vec![(vec!["hooks".into()], None)],
        lines: vec![line(&"hooks.started: not set → a long command ".repeat(9), true), line("dock.pinned: [] → not set", false)],
        ignored: vec!["theme.mode".into()],
    };
    let mut page = Page {
        profiles: vec![("In use".into(), Ok(Plan::default())), ("Torn".into(), Err("line 3".into())), ("Work".into(), Ok(plan))],
        ..Page::default()
    };
    let mut press = || {
        let (mut data, mut hits, mut end) = (vec![0; 600 * 900 * 4], vec![], 0.);
        let settings = Settings::read("");
        Canvas::paint(&mut data, 600, 900, 1, |c| {
            let v = &mut View { c, settings: &settings, pointer: None, hits: &mut hits };
            end = page.profiles(v, [0., 0., 600.]);
        });
        ui::assert_separate(&hits, 600, 900);
        let uses: Vec<Act> = hits
            .into_iter()
            .filter_map(|h| match h.action {
                Action::Settings(act @ Act::Confirm(..)) if matches!(&act, Act::Confirm(id, _) if id.starts_with("profile use")) => Some(act),
                _ => None,
            })
            .collect();
        // Only what can be used has a button for it.
        assert_eq!(uses.len(), 1);
        (page.run(uses[0].clone()), end)
    };
    let (first, short) = press();
    assert!(first.is_none());
    let (second, long) = press();
    assert!(long > short + 100.);
    assert!(matches!(second, Some(Effect::Look(looks::Act::Profile(name))) if name == "Work"));
}
