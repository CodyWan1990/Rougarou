//! Grouped settings, navigation and contextual help.
use super::super::{
    bar,
    draw::Rect,
    style::{self, *},
    view::{Variant, View},
};
use super::{
    Act, Page,
    catalog::{self, Control, Row, tr},
    controls::{SMALL, TALL, act},
    page::key,
};
use std::rc::Rc;

const PAD: f64 = 12.;
const GAP: f64 = 8.;
/// What "Not active yet" takes.
const NOTE: f64 = 16.;
pub const IDLE: &str = "Not active yet";

/// What pointing at a part of the page explains.
pub struct Tip {
    pub at: Rect,
    pub title: String,
    pub text: String,
}

/// The groups of a page, by section: their names and first rows.
pub type Groups<'a> = [(&'a str, &'a str, Vec<&'a [&'a Row]>)];

impl Page {
    /// The group a page shows: the one that was chosen, or else its first.
    pub fn tab(&self, groups: &Groups) -> String {
        let mut all = groups.iter().flat_map(|s| &s.2).map(|g| key(g[0]));
        let first = all.next().unwrap_or_default();
        self.tabs
            .get(&self.page)
            .filter(|id| **id == first || all.any(|g| g == **id))
            .cloned()
            .unwrap_or(first)
    }

    pub fn everything(&self) -> bool {
        self.store.on("shell.settings_expand_all_groups")
    }

    /// The groups to choose from, a line for each section. Returns where they end.
    pub fn tab_row(&self, v: &mut View, groups: &Groups, [x, mut y, w]: [f64; 3]) -> f64 {
        if groups.iter().map(|s| s.2.len()).sum::<usize>() < 2 {
            return y;
        }
        let settings = v.settings;
        let (now, all, accent) = (
            self.tab(groups),
            self.everything(),
            settings.role("primary"),
        );
        let widest = if groups.len() > 1 {
            groups
                .iter()
                .map(|g| {
                    v.c.line(
                        v.font(FONT_CAPTION, 400),
                        &catalog::heading(g.2[0][0], &self.nav).0,
                        None,
                    )
                    .w
                })
                .fold(0., f64::max)
        } else {
            0.
        };
        for (_, _, list) in groups {
            let mut left = x;
            // A page made of several sections says which one a line is about.
            if groups.len() > 1 {
                let name = catalog::heading(list[0][0], &self.nav).0;
                v.text(
                    &name,
                    (FONT_CAPTION, 400),
                    x,
                    y + SMALL / 2.,
                    w,
                    settings.role("on_surface_variant"),
                );
                left += widest + SPACE_MD;
            }
            let start = left;
            for group in list {
                let id = key(group[0]);
                let line = v.c.line(
                    v.font(FONT_CAPTION, 700),
                    &self.named(&group[0].group),
                    None,
                );
                let wide = line.w + FONT_BODY + SPACE_SM + 2. * SPACE_MD;
                if left > start && left + wide > x + w {
                    (left, y) = (start, y + SMALL + SPACE_XS);
                }
                let rect = [left, y, wide, SMALL];
                let on = !all && id == now;
                let ink = settings.role(if on { "primary" } else { "on_surface" });
                v.tab(rect, on);
                v.c.glyph(
                    style::glyph(super::keys::emblem(&group[0].group).unwrap_or("settings")),
                    FONT_BODY,
                    left + SPACE_MD + FONT_BODY / 2.,
                    y + SMALL / 2.,
                    if on {
                        accent
                    } else {
                        settings.role("on_surface_variant")
                    },
                );
                v.c.write(
                    &line,
                    left + SPACE_MD + FONT_BODY + SPACE_SM,
                    y + (SMALL - line.h) / 2.,
                    ink,
                );
                v.hits.push(bar::hit(rect, act(Act::Tab(id))));
                left += wide + SPACE_XS;
            }
            y += SMALL + SPACE_XS;
        }
        y + SPACE_SM
    }

    /// Where the page explains things: room for two lines.
    pub fn reserve(&self, v: &View, [x, y, w]: [f64; 3], area: Rect, hint: String) -> f64 {
        let high = 2. * v.height(FONT_CAPTION);
        self.told.replace((([x, y, w, high], area), hint));
        y + high + SPACE_SM
    }

    /// Explains what is under `at`, on the line kept for it, or at the bottom while that is out of view.
    pub fn explain(&self, v: &View, at: Option<(f64, f64)>) {
        let (settings, told) = (v.settings, self.told.borrow());
        let ((line, area), hint) = &*told;
        let mut line = *line;
        if area[2] <= 0. {
            return;
        }
        let tips = self.tips.borrow();
        let tip = at
            .filter(|(x, y)| super::super::draw::inside(*area, *x, *y))
            .and_then(|(x, y)| tips.iter().find(|t| super::super::draw::inside(t.at, x, y)));
        let (title, text) = tip.map_or(("", hint.as_str()), |t| (&t.title, &t.text));
        let out = line[1] < area[1] || line[1] + line[3] > area[1] + area[3];
        if out {
            if tip.is_none() {
                return;
            }
            line[1] = area[1] + area[3] - line[3] - SPACE_SM;
            let back = [
                line[0] - PAD,
                line[1] - SPACE_SM,
                line[2] + 2. * PAD,
                line[3] + 2. * SPACE_SM,
            ];
            let round = [settings.radius(8.); 4];
            v.c.fill(back, round, settings.role("surface") | 0xff00_0000);
            v.c.border(back, round, 1., style::alpha(settings.role("primary"), 0.6));
        }
        let [x, y, w, h] = line;
        let (quiet, accent) = (
            settings.role("on_surface_variant"),
            settings.role("primary"),
        );
        v.c.glyph(
            style::glyph("info-circle"),
            FONT_TITLE,
            x + FONT_TITLE / 2.,
            y + h / 4.,
            accent,
        );
        let mut from = x + FONT_TITLE + SPACE_SM;
        if !title.is_empty() {
            from += v.text(
                title,
                (FONT_CAPTION, 700),
                from,
                y + h / 4.,
                w * 0.5,
                settings.role("on_surface"),
            ) + SPACE_MD;
        }
        let words = v.c.block(v.font(FONT_CAPTION, 400), text, x + w - from, 2);
        v.c.write(&words, from, y, quiet);
    }

    pub fn tip(&self, at: Rect, row: &Row) {
        let mut text = row.note.clone();
        let mut add = |more: &str| {
            if !text.is_empty() {
                text += "  ·  ";
            }
            text += more;
        };
        if catalog::idle(&row.path) {
            add(IDLE);
        }
        if row.path.len() > 2
            && super::store::inherited(&row.path).is_some()
            && self.store.own(&row.path).is_none()
        {
            add(tr("settings.badges.inherited"));
        }
        if row.advanced {
            add(tr("settings.badges.advanced"));
        }
        self.tips.borrow_mut().push(Tip {
            at,
            title: row.title.clone(),
            text,
        });
    }

    /// Shared rows keep the visible order identical to the keyboard order.
    pub fn board(&self, v: &mut View, rows: &[&Row], [x, y, w]: [f64; 3]) -> f64 {
        let mut at = y;
        let mut rest = rows;
        while let Some((row, tail)) = rest.split_first() {
            let count = rest
                .iter()
                .take_while(|r| self.size(v, r).is_some())
                .count();
            if count == 0 {
                at = self.broad(v, row, [x, at, w]) + GAP;
                rest = tail;
                continue;
            }
            let (run, tail) = rest.split_at(count);
            rest = tail;
            let c = v.c;
            let settings = v.settings;
            let start = at;
            at = v.behind(
                |v| {
                    let mut top = start + SPACE_XS;
                    for row in run {
                        if top > start + SPACE_XS {
                            c.fill(
                                [x + SPACE_LG, top, w - 2. * SPACE_LG, 1.],
                                [0.; 4],
                                style::alpha(settings.role("outline"), 0.6),
                            );
                        }
                        let first = v.hits.len();
                        let end = self.row(v, row, x + SPACE_LG, top + SPACE_SM, w - 2. * SPACE_LG)
                            + SPACE_SM;
                        let rect = [x + SPACE_XS, top, w - 2. * SPACE_XS, end - top];
                        self.tip(rect, row);
                        let hot = v.over(rect);
                        if row.control == Control::Toggle
                            && let Some(hit) = v.hits[first..].last_mut()
                            && matches!(hit.action, super::ui::Action::Settings(Act::Set(_)))
                        {
                            if hot {
                                c.fill(
                                    rect,
                                    [settings.radius(8.); 4],
                                    style::alpha(settings.role("primary"), 0.07),
                                );
                            }
                            *hit = bar::hit(rect, hit.action.clone());
                        }
                        top = end;
                    }
                    top + SPACE_XS
                },
                |end| {
                    let rect = [x, start, w, end - start];
                    let round = [settings.radius(14.); 4];
                    c.fill(
                        rect,
                        round,
                        style::alpha(settings.role("surface_variant"), 0.58),
                    );
                    if settings.shell.card_borders {
                        c.border(rect, round, 1., settings.role("outline"));
                    }
                },
            ) + GAP;
        }
        if rows.is_empty() { y } else { at - GAP }
    }

    /// How high a card's control is.
    pub fn tall(&self, v: &View, row: &Row) -> f64 {
        // What an action is about goes below it.
        if row.control == Control::Gesture && self.bound(&row.path).1 {
            return 2. * TALL + SPACE_XS;
        }
        self.size(v, row).map_or(TALL, |s| s.1)
    }

    /// Whether a card has to say itself that it does nothing.
    pub fn marked(&self, row: &Row) -> bool {
        !self.idle.get() && catalog::idle(&row.path)
    }

    /// The button that brings back a setting's default. Returns its width.
    pub fn undo(&self, v: &mut View, row: &Row, right: f64, y: f64, side: f64) -> f64 {
        if !self.changed(row) {
            return 0.;
        }
        let id = row.path.join(".");
        let sure = self.confirm.as_ref() == Some(&id);
        let label = if sure {
            tr("settings.actions.reset")
        } else {
            ""
        };
        let wide = if sure {
            v.button_width("arrow-back-up", label)
        } else {
            side
        };
        // Some settings are kept in two places.
        let also = match &row.control {
            Control::Range { high, .. } => Some(high.clone()),
            Control::AutoHide => {
                let mut p = row.path.clone();
                if let Some(l) = p.last_mut() {
                    *l = "smart_auto_hide".into();
                }
                Some(p)
            }
            _ => None,
        };
        let changes = std::iter::once(row.path.clone())
            .chain(also)
            .map(|p| (p, None))
            .collect();
        v.tool(
            [right - wide, y, wide, side],
            "arrow-back-up",
            FONT_BODY,
            label,
            if sure {
                Variant::Destructive
            } else {
                Variant::Ghost
            },
            Some(act(Act::Confirm(id, Rc::new(Act::Set(changes))))),
        );
        wide
    }

    /// The name of a card, its undo button and what is wrong with it. Returns how far down the rest starts.
    pub fn title(&self, v: &mut View, row: &Row, [x, y, w]: [f64; 3], lines: i32) -> f64 {
        let settings = v.settings;
        let dead = catalog::idle(&row.path);
        let room = w - self.undo(v, row, x + w + 6., y - 4., 26.);
        let mut from = x;
        if self.changed(row) {
            v.c.fill([x, y + 6., 6., 6.], [3.; 4], settings.role("primary"));
            from += 12.;
        }
        let ink = style::alpha(settings.role("on_surface"), if dead { 0.6 } else { 1. });
        let words = v.c.block(
            v.font(FONT_CAPTION, 700),
            &row.title,
            x + room - from,
            lines,
        );
        v.c.write(&words, from, y, ink);
        let mut end = y + v.height(FONT_CAPTION);
        if self.marked(row) {
            v.text(
                IDLE,
                (FONT_MINI, 400),
                x,
                end + NOTE / 2.,
                w,
                settings.role("on_surface_variant"),
            );
            end += NOTE;
        }
        end
    }

    /// A card as wide as the page, for lists and the like. Returns where it ends.
    fn broad(&self, v: &mut View, row: &Row, [x, y, w]: [f64; 3]) -> f64 {
        let (settings, c) = (v.settings, v.c);
        let end = v.behind(
            |v| {
                let mut at = y + PAD;
                if !row.title.is_empty() {
                    at = self.title(v, row, [x + PAD, at, w - 2. * PAD], 1) + SPACE_SM;
                }
                // The button that adds keys goes after them.
                let after = if matches!(row.control, Control::PadKeys | Control::Keys) {
                    SMALL
                } else {
                    0.
                };
                self.block(v, row, x + PAD, at, w - 2. * PAD - after) + PAD
            },
            |end| {
                let round = [settings.radius(10.); 4];
                c.fill(
                    [x, y, w, end - y],
                    round,
                    style::alpha(settings.role("surface_variant"), 0.42),
                );
                if settings.shell.card_borders {
                    c.border([x, y, w, end - y], round, 1., settings.role("outline"));
                }
            },
        );
        self.tip([x, y, w, end - y], row);
        end
    }
}
