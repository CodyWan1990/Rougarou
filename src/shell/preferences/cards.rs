//! A page's settings as a board of cards, one group at a time.
use super::super::{bar, draw::Rect, style::{self, *}, view::{Variant, View}};
use super::{Act, Page, catalog::{self, Control, Kind, Row, tr}, controls::{SMALL, TALL, act}, page::key};
use std::rc::Rc;

const PAD: f64 = 12.;
const GAP: f64 = 8.;
/// The narrowest a column gets.
const COLUMN: f64 = 185.;
const HIGH: f64 = 86.;
/// What "Not working yet" takes.
const NOTE: f64 = 16.;
pub const IDLE: &str = "Not working yet";

/// What pointing at a part of the page explains.
pub struct Tip { pub at: Rect, pub title: String, pub text: String }

/// The groups of a page, by section: their names and first rows.
pub type Groups<'a> = [(&'a str, &'a str, Vec<&'a [&'a Row]>)];

impl Page {
    /// The group a page shows: the one that was chosen, or else its first.
    pub fn tab(&self, groups: &Groups) -> String {
        let mut all = groups.iter().flat_map(|s| &s.2).map(|g| key(g[0]));
        let first = all.next().unwrap_or_default();
        self.tabs.get(&self.page).filter(|id| **id == first || all.any(|g| g == **id)).cloned().unwrap_or(first)
    }

    pub fn everything(&self) -> bool { self.store.on("shell.settings_expand_all_groups") }

    /// The groups to choose from, a line for each section. Returns where they end.
    pub fn tab_row(&self, v: &mut View, groups: &Groups, [x, mut y, w]: [f64; 3]) -> f64 {
        if groups.iter().map(|s| s.2.len()).sum::<usize>() < 2 { return y; }
        let settings = v.settings;
        let (now, all, accent) = (self.tab(groups), self.everything(), settings.role("primary"));
        for (_, _, list) in groups {
            let mut left = x;
            // A page made of several sections says which one a line is about.
            if groups.len() > 1 {
                let name = catalog::heading(list[0][0], &self.nav).0;
                let widest = groups.iter().map(|g| v.c.line(v.font(FONT_CAPTION, 400), &catalog::heading(g.2[0][0], &self.nav).0, None).w).fold(0., f64::max);
                v.text(&name, (FONT_CAPTION, 400), x, y + SMALL / 2., w, settings.role("on_surface_variant"));
                left += widest + SPACE_MD;
            }
            let start = left;
            for group in list {
                let id = key(group[0]);
                let line = v.c.line(v.font(FONT_CAPTION, 700), &self.named(&group[0].group), None);
                let wide = line.w + FONT_BODY + SPACE_XS + 2. * SPACE_MD;
                if left > start && left + wide > x + w { (left, y) = (start, y + SMALL + SPACE_XS); }
                let rect = [left, y, wide, SMALL];
                let (on, hot, round) = (!all && id == now, v.over(rect), [settings.radius(SMALL / 2.); 4]);
                let ink = settings.role(if on { "on_primary" } else { "on_surface" });
                if on { v.c.fill(rect, round, accent); } else {
                    v.c.fill(rect, round, if hot { style::alpha(accent, 0.16) } else { style::alpha(settings.role("surface_variant"), 0.4) });
                    if hot { v.c.border(rect, round, 1., style::alpha(accent, 0.6)); }
                }
                v.c.glyph(style::glyph(super::keys::emblem(&group[0].group).unwrap_or("settings")), FONT_BODY, left + SPACE_MD + FONT_BODY / 2., y + SMALL / 2., if on { ink } else { accent });
                v.c.write(&line, left + SPACE_MD + FONT_BODY + SPACE_XS, y + (SMALL - line.h) / 2., ink);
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
        if area[2] <= 0. { return; }
        let tips = self.tips.borrow();
        let tip = at.filter(|(x, y)| super::super::draw::inside(*area, *x, *y)).and_then(|(x, y)| tips.iter().find(|t| super::super::draw::inside(t.at, x, y)));
        let (title, text) = tip.map_or(("", hint.as_str()), |t| (&t.title, &t.text));
        let out = line[1] < area[1] || line[1] + line[3] > area[1] + area[3];
        if out {
            if tip.is_none() { return; }
            line[1] = area[1] + area[3] - line[3] - SPACE_SM;
            let back = [line[0] - PAD, line[1] - SPACE_SM, line[2] + 2. * PAD, line[3] + 2. * SPACE_SM];
            let round = [settings.radius(8.); 4];
            v.c.fill(back, round, settings.role("surface") | 0xff00_0000);
            v.c.border(back, round, 1., style::alpha(settings.role("primary"), 0.6));
        }
        let [x, y, w, h] = line;
        let (quiet, accent) = (settings.role("on_surface_variant"), settings.role("primary"));
        v.c.glyph(style::glyph("info-circle"), FONT_TITLE, x + FONT_TITLE / 2., y + h / 4., accent);
        let mut from = x + FONT_TITLE + SPACE_SM;
        if !title.is_empty() { from += v.text(title, (FONT_CAPTION, 700), from, y + h / 4., w * 0.5, settings.role("on_surface")) + SPACE_MD; }
        let words = v.c.block(v.font(FONT_CAPTION, 400), text, x + w - from, 2);
        v.c.write(&words, from, y, quiet);
    }

    pub fn tip(&self, at: Rect, row: &Row) {
        let mut text = row.note.clone();
        let mut add = |more: &str| { if !text.is_empty() { text += "  ·  "; } text += more; };
        if catalog::idle(&row.path) { add(IDLE); }
        if row.path.len() > 2 && super::store::inherited(&row.path).is_some() && self.store.own(&row.path).is_none() { add(tr("settings.badges.inherited")); }
        if row.advanced { add(tr("settings.badges.advanced")); }
        self.tips.borrow_mut().push(Tip { at, title: row.title.clone(), text });
    }

    /// How wide a card's control has to be at least. `None` takes a line of its own.
    fn needs(&self, v: &View, row: &Row) -> Option<f64> {
        let own = self.size(v, row)?.0;
        Some(match &row.control {
            Control::Toggle | Control::Number { .. } | Control::Color(_) => 0.,
            Control::Slider { .. } => 240.,
            Control::Search { .. } | Control::Time(_) | Control::Gesture => 200.,
            Control::Text { kind: Kind::Plain, .. } => 200.,
            Control::Text { .. } => 260.,
            Control::Pick { options, joined: false } => options.iter().map(|(_, label)| v.c.line(v.font(FONT_BODY, 400), label, None).w).fold(0., f64::max) + 2. * SPACE_MD + FONT_BODY + SPACE_XS,
            _ => own,
        })
    }

    /// Cards for `rows`. Returns where they end.
    pub fn board(&self, v: &mut View, rows: &[&Row], [x, mut y, w]: [f64; 3]) -> f64 {
        let across = (((w + GAP) / (COLUMN + GAP)) as usize).clamp(1, 4);
        let each = (w - (across - 1) as f64 * GAP) / across as f64;
        let wide = |span: usize| span as f64 * (each + GAP) - GAP;
        let spans: Vec<Option<usize>> = rows.iter().map(|row| {
            let needs = self.needs(v, row)?;
            Some((1..across).find(|n| wide(*n) - 2. * PAD >= needs).unwrap_or(across))
        }).collect();
        let mut left: Vec<usize> = (0..rows.len()).collect();
        while !left.is_empty() {
            let first = left.remove(0);
            let Some(span) = spans[first] else { y = self.broad(v, rows[first], [x, y, w]) + GAP; continue };
            let (mut line, mut free) = (vec![(first, span)], across - span);
            // What still fits comes up, though not past a card that takes a line of its own.
            while let Some(at) = left.iter().take_while(|i| spans[**i].is_some()).position(|i| spans[*i].is_some_and(|s| s <= free)) {
                let i = left.remove(at);
                line.push((i, spans[i].unwrap_or(1)));
                free -= spans[i].unwrap_or(1);
            }
            if let Some(card) = line.iter_mut().rev().find(|(_, span)| *span > 1) { card.1 += free; }
            let high = line.iter().map(|(i, _)| self.high(v, rows[*i])).fold(0., f64::max);
            let mut from = x;
            for (i, span) in line {
                self.small(v, rows[i], [from, y, wide(span), high]);
                from += wide(span) + GAP;
            }
            y += high + GAP;
        }
        y - if rows.is_empty() { 0. } else { GAP }
    }

    fn high(&self, v: &View, row: &Row) -> f64 {
        HIGH + self.tall(v, row) - TALL + if self.marked(row) { NOTE } else { 0. }
    }

    /// How high a card's control is.
    pub fn tall(&self, v: &View, row: &Row) -> f64 {
        // What an action is about goes below it.
        if row.control == Control::Gesture && self.bound(&row.path).1 { return 2. * TALL + SPACE_XS; }
        self.size(v, row).map_or(TALL, |s| s.1)
    }

    /// Whether a card has to say itself that it does nothing.
    pub fn marked(&self, row: &Row) -> bool { !self.idle.get() && catalog::idle(&row.path) }

    /// The button that brings back a setting's default. Returns its width.
    pub fn undo(&self, v: &mut View, row: &Row, right: f64, y: f64, side: f64) -> f64 {
        if !self.changed(row) { return 0.; }
        let id = row.path.join(".");
        let sure = self.confirm.as_ref() == Some(&id);
        let label = if sure { tr("settings.actions.reset") } else { "" };
        let wide = if sure { v.button_width("arrow-back-up", label) } else { side };
        // Some settings are kept in two places.
        let also = match &row.control {
            Control::Range { high, .. } => Some(high.clone()),
            Control::AutoHide => { let mut p = row.path.clone(); if let Some(l) = p.last_mut() { *l = "smart_auto_hide".into(); } Some(p) }
            _ => None,
        };
        let changes = std::iter::once(row.path.clone()).chain(also).map(|p| (p, None)).collect();
        v.tool([right - wide, y, wide, side], "arrow-back-up", FONT_BODY, label, if sure { Variant::Destructive } else { Variant::Ghost }, Some(act(Act::Confirm(id, Rc::new(Act::Set(changes))))));
        wide
    }

    /// The name of a card, its undo button and what is wrong with it. Returns how far down the rest starts.
    pub fn title(&self, v: &mut View, row: &Row, [x, y, w]: [f64; 3], lines: i32) -> f64 {
        let settings = v.settings;
        let dead = catalog::idle(&row.path);
        let room = w - self.undo(v, row, x + w + 6., y - 4., 26.);
        let mut from = x;
        if self.changed(row) { v.c.fill([x, y + 6., 6., 6.], [3.; 4], settings.role("primary")); from += 12.; }
        let ink = style::alpha(settings.role("on_surface"), if dead { 0.6 } else { 1. });
        let words = v.c.block(v.font(FONT_CAPTION, 700), &row.title, x + room - from, lines);
        v.c.write(&words, from, y, ink);
        let mut end = y + v.height(FONT_CAPTION);
        if self.marked(row) {
            v.text(IDLE, (FONT_MINI, 400), x, end + NOTE / 2., w, settings.role("on_surface_variant"));
            end += NOTE;
        }
        end
    }

    fn small(&self, v: &mut View, row: &Row, rect @ [x, y, w, h]: Rect) {
        let (settings, hot) = (v.settings, v.over(rect));
        let accent = settings.role("primary");
        let on = row.control == Control::Toggle && !catalog::idle(&row.path) && self.store.get(&row.path).and_then(|v| v.as_bool()) == Some(true);
        let round = [settings.radius(10.); 4];
        v.c.fill(rect, round, if on { style::alpha(accent, if hot { 0.28 } else { 0.18 }) } else { style::alpha(settings.role("surface_variant"), if hot { 0.7 } else { 0.42 }) });
        if on || hot { v.c.border(rect, round, 1., style::alpha(accent, if hot { 0.8 } else { 0.45 })); }
        else if settings.shell.card_borders { v.c.border(rect, round, 1., settings.role("outline")); }
        if let Control::Color(_) = row.control {
            // An edge in the colour itself.
            let now = self.store.get(&row.path).map(|c| super::store::text(&c)).unwrap_or_default();
            if let Some(color) = settings.spec(&now) { v.c.clip(rect, round, || v.c.fill([x, y, 5., h], [0.; 4], color)); }
        }
        self.tip(rect, row);
        let inner = [x + PAD, y + 11., w - 2. * PAD];
        self.title(v, row, inner, if row.control == Control::Toggle { 2 } else { 1 });
        let tall = self.tall(v, row);
        if row.control != Control::Toggle { return self.control(v, row, [inner[0], y + h - 11. - tall, inner[2], tall]); }
        let middle = y + h - 11. - 12.;
        let set = self.store.get(&row.path).and_then(|v| v.as_bool()) == Some(true);
        v.text(tr(if set { "common.states.on" } else { "common.states.off" }), (FONT_CAPTION, 400), inner[0], middle, inner[2] - 48., if on { accent } else { settings.role("on_surface_variant") });
        let before = v.hits.len();
        self.control(v, row, [inner[0], middle - TALL / 2., inner[2], TALL]);
        // All of the card is the switch, unless it is locked.
        if let Some(hit) = v.hits.get(before) { let run = hit.action.clone(); v.hits.push(bar::hit(rect, run)); }
    }

    /// A card as wide as the page, for lists and the like. Returns where it ends.
    fn broad(&self, v: &mut View, row: &Row, [x, y, w]: [f64; 3]) -> f64 {
        let (settings, c) = (v.settings, v.c);
        let end = c.behind(|| {
            let mut at = y + PAD;
            if !row.title.is_empty() { at = self.title(v, row, [x + PAD, at, w - 2. * PAD], 1) + SPACE_SM; }
            // The button that adds keys goes after them.
            let after = if matches!(row.control, Control::PadKeys | Control::Keys) { SMALL } else { 0. };
            self.block(v, row, x + PAD, at, w - 2. * PAD - after) + PAD
        }, |end| {
            let round = [settings.radius(10.); 4];
            c.fill([x, y, w, end - y], round, style::alpha(settings.role("surface_variant"), 0.42));
            if settings.shell.card_borders { c.border([x, y, w, end - y], round, 1., settings.role("outline")); }
        });
        self.tip([x, y, w, end - y], row);
        end
    }
}
