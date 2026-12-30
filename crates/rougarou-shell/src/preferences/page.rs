//! The window's layout: header, sidebar, groups and rows.
use super::super::{
    bar,
    draw::Rect,
    motion,
    style::{self, *},
    view::{self, Variant, View},
};
use super::{
    Act, Page,
    catalog::{self, Control, Row, tr},
    controls::{SMALL, TALL, act},
    displays, keys, looks,
    store::Path,
};
use std::rc::Rc;

const SIDE: f64 = 236.;
pub(super) const DIVIDER: f64 = SPACE_LG + SIDE + SPACE_MD;
/// The most search results shown.
const MOST: usize = 50;

/// Where the choice of groups is.
pub const TABS: &str = "tabs";

pub fn key(row: &Row) -> String {
    format!("{}|{}", row.section, row.group)
}

/// Says once for a whole group that it does nothing. Returns where to go on.
fn resting(v: &mut View, x: f64, y: f64, w: f64) -> f64 {
    let settings = v.settings;
    let banner = [x, y, w, 36.];
    v.c.fill(
        banner,
        [settings.radius(8.); 4],
        style::alpha(settings.role("on_surface_variant"), 0.1),
    );
    v.c.glyph(
        style::glyph("info-circle"),
        FONT_TITLE,
        x + 20.,
        y + 18.,
        settings.role("on_surface_variant"),
    );
    v.text(
        "These settings are saved but don’t take effect yet.",
        (FONT_CAPTION, 700),
        x + 38.,
        y + 18.,
        w - 50.,
        settings.role("on_surface"),
    );
    y + 44.
}

pub const ONLY_CHANGED: &str = "Only what was changed is shown";

impl Page {
    pub fn shown(&self) -> Vec<&Row> {
        let query = self.query.trim().to_lowercase();
        let all = self.advanced() || self.searching() || self.changed_only;
        self.rows
            .iter()
            .filter(|row| {
                if query.is_empty() {
                    row.page == self.page
                } else {
                    row.matches(&query)
                }
            })
            .filter(|row| all || !row.advanced)
            .filter(|row| !self.changed_only || self.changed(row))
            .filter(|row| row.visible(&self.store))
            .collect()
    }

    pub fn advanced(&self) -> bool {
        self.store.on("shell.settings_show_advanced")
    }

    /// Says how many settings among `rows` were changed that are not shown. Returns where to go on.
    pub fn kept_back<'a>(
        &self,
        v: &mut View,
        rows: impl Iterator<Item = &'a Row>,
        [x, y, w]: [f64; 3],
    ) -> f64 {
        let count = rows
            .filter(|r| r.advanced && r.visible(&self.store) && self.changed(r))
            .count();
        if self.advanced() || self.changed_only || count == 0 {
            return y;
        }
        let text = format!(
            "{count} advanced setting{} changed",
            if count == 1 { "" } else { "s" }
        );
        self.filtered(v, &text, "Show", act(Act::ChangedOnly), [x, y, w])
    }

    /// A quiet line about what is shown, with a button that does something about it.
    pub fn filtered(&self, v: &mut View, text: &str, label: &str, action: super::super::ui::Action, [x, y, w]: [f64; 3]) -> f64 {
        let (settings, middle) = (v.settings, y + SMALL / 2.);
        let wide = v.button_width("", label);
        let glyph = style::glyph("adjustments");
        let ink = settings.role("on_surface_variant");
        v.c.glyph(glyph, FONT_BODY, x + FONT_BODY / 2., middle, ink);
        let from = FONT_BODY + SPACE_SM;
        let long = v.text(text, (FONT_CAPTION, 400), x + from, middle, w - from - wide, ink);
        v.button(
            [x + from + long + SPACE_SM, y, wide, SMALL],
            "",
            label,
            Variant::Default,
            action,
        );
        y + SMALL + SPACE_SM
    }

    pub fn searching(&self) -> bool {
        !self.query.trim().is_empty()
    }

    /// Whether a group's rows show: the first group of a page does unless it was closed.
    pub fn opened(&self, group: &str, first: bool) -> bool {
        (first || self.store.on("shell.settings_expand_all_groups"))
            != self.flipped.contains(&format!("{}|{group}", self.page))
    }

    /// How large the window's contents are drawn.
    pub fn zoom(&self) -> f64 {
        self.store
            .key("accessibility.ui_scale")
            .as_ref()
            .and_then(super::store::number)
            .unwrap_or(1.)
            .clamp(0.5, 2.5)
    }

    pub fn draw(&self, v: &mut View, w: f64, h: f64) {
        let settings = v.settings;
        v.c.skin.set(super::super::view::skin(settings, "settings"));
        let fade = if self.store.on("shell.settings_window_translucent") {
            0.8
        } else {
            1.
        };
        v.c.fill(
            [0., 0., w, h],
            [0.; 4],
            style::alpha(settings.role("surface"), fade),
        );
        let covered = self.covered();
        let mut under = vec![];
        let pointer = v.pointer.filter(|_| !covered);
        self.tips.borrow_mut().clear();
        self.told.take();
        self.main(
            &mut View {
                c: v.c,
                settings,
                pointer,
                hits: &mut under,
            },
            w,
            h,
        );
        let ring = self
            .ring
            .filter(|_| !covered)
            .and_then(|i| under.get(i))
            .map(|hit| {
                let [x, y, w, h] = hit.rect();
                (x + w / 2., y + h / 2.)
            });
        self.explain(
            &View {
                c: v.c,
                settings,
                pointer,
                hits: &mut vec![],
            },
            ring.or(pointer),
        );
        match self.asks.split_last().filter(|_| covered) {
            Some((open, below)) => {
                for open in below {
                    self.popup(
                        &mut View {
                            c: v.c,
                            settings,
                            pointer: None,
                            hits: &mut under,
                        },
                        open,
                        w,
                        h,
                    );
                }
                self.popup(v, open, w, h);
            }
            None => v.hits.append(&mut under),
        }
        if let Some(rect) = self.ring.and_then(|i| v.hits.get(i)).map(|hit| hit.rect()) {
            v.c.border(
                [rect[0] - 3., rect[1] - 3., rect[2] + 6., rect[3] + 6.],
                [settings.radius(7.); 4],
                4.,
                settings.role("surface"),
            );
            v.c.border(
                [rect[0] - 2., rect[1] - 2., rect[2] + 4., rect[3] + 4.],
                [settings.radius(6.); 4],
                2.,
                settings.role("secondary"),
            );
        }
    }

    pub(super) fn progress(&self, settings: &super::Settings) -> f64 {
        self.switched.map_or(1., |start| {
            motion::ease_out(start, 150., settings.animation_speed, settings.animations)
        })
    }

    fn main(&self, v: &mut View, w: f64, h: f64) {
        let settings = v.settings;
        let (left, right, mut y) = (SPACE_LG, w - SPACE_LG, SPACE_MD);
        let middle = y + TALL / 2.;
        let split = DIVIDER;
        let accent = settings.role("primary");
        v.c.fill(
            [0., 0., split, h],
            [0.; 4],
            style::alpha(settings.role("surface_variant"), 0.72),
        );
        v.c.gradient(
            [0., 0., split, h],
            [0.; 4],
            true,
            &[
                (0., style::alpha(accent, 0.10)),
                (0.6, style::alpha(accent, 0.02)),
            ],
        );
        v.c.fill(
            [split, 0., 1., h],
            [0.; 4],
            style::alpha(settings.role("outline"), 0.65),
        );
        v.badge([left, middle - SMALL / 2., SMALL], "settings", accent, true);
        v.text(
            tr("settings.window.title"),
            (FONT_HEADER, 700),
            left + SMALL + SPACE_MD,
            middle,
            SIDE - SMALL - SPACE_MD,
            settings.role("on_surface"),
        );
        let search = [left, y + TALL + SPACE_SM, SIDE, TALL];
        self.input(
            v,
            "search",
            search,
            &self.query,
            tr("settings.window.search-placeholder"),
            FONT_BODY,
            Rc::new(|_| Act::Nothing),
        );
        if !self.query.is_empty() {
            let clear = [left + SIDE - TALL, search[1], TALL, TALL];
            v.hits.insert(0, bar::hit(clear, act(Act::Clear)));
            v.c.glyph(
                style::glyph("close"),
                FONT_BODY,
                clear[0] + TALL / 2.,
                clear[1] + TALL / 2.,
                settings.role("on_surface_variant"),
            );
        }
        let nav = search[1] + TALL + SPACE_MD;
        self.sidebar(v, [left, nav, SIDE, h - nav - SPACE_MD]);
        let mut end = right;
        for (glyph, button) in [
            ("close", Variant::Default),
            ("more-vertical", Variant::Ghost),
        ] {
            if glyph == "close" && !settings.shell.show_close_buttons {
                continue;
            }
            let rect = [end - SMALL, middle - SMALL / 2., SMALL, SMALL];
            v.button(
                rect,
                glyph,
                "",
                button,
                act(if glyph == "close" {
                    Act::Close
                } else {
                    Act::More(rect)
                }),
            );
            end -= SMALL + SPACE_SM;
        }

        let mine: Vec<_> = self
            .rows
            .iter()
            .filter(|r| r.page == self.page && !r.path.is_empty() && self.store.overridden(&r.path))
            .map(|r| (r.path.clone(), None))
            .collect();
        let resets = !self.searching() && !mine.is_empty();
        let wide = |label: &str| {
            v.c.line(v.font(FONT_BODY, 400), tr(label), None).w + 40. + SPACE_SM + SPACE_MD
        };
        let filters = wide("settings.badges.advanced") + wide("settings.window.filter-overridden");
        let reset = ["settings.window.reset-page", "settings.window.reset-page-confirm"]
            .map(|key| v.button_width("", tr(key)))
            .into_iter()
            .fold(0., f64::max)
            + SPACE_MD;
        let start = split + SPACE_LG + SPACE_MD;
        let heading = self
            .rows
            .iter()
            .filter(|r| r.page == self.page)
            .min_by_key(|r| self.page.split([':', '/']).next() != Some(&r.section));
        let (name, glyph) = if self.searching() {
            ("Search results".to_string(), "search")
        } else {
            heading.map_or_else(
                || (String::new(), "settings"),
                |row| catalog::heading(row, &self.nav),
            )
        };
        // Keep the filters in place across pages and when Reset appears.
        let title = self
            .nav
            .iter()
            .filter(|n| n.level == 1)
            .map(|n| v.c.line(v.font(22., 700), &n.label, None).w)
            .fold(0., f64::max);
        let wrap = end - start < title + TALL + SPACE_MD + filters + reset;
        let extra = if wrap { TALL + SPACE_XS } else { 0. };
        v.c.gradient(
            [split + 1., 0., w - split - 1., TALL + 2. * SPACE_MD + extra],
            [0.; 4],
            false,
            &[
                (0., style::alpha(accent, 0.11)),
                (0.72, style::alpha(accent, 0.)),
            ],
        );
        v.badge(
            [start - SPACE_XS, middle - SMALL / 2., SMALL],
            glyph,
            accent,
            false,
        );
        v.text(
            &name,
            (22., 700),
            start + TALL,
            middle,
            end - start - TALL - if wrap { 0. } else { filters + reset },
            settings.role("on_surface"),
        );
        if wrap {
            y += extra;
            end = right;
        }
        let middle = y + TALL / 2.;
        if resets {
            let sure = self.confirm.as_deref() == Some("page");
            let label = tr(if sure {
                "settings.window.reset-page-confirm"
            } else {
                "settings.window.reset-page"
            });
            let wide = v.button_width("", label);
            end -= wide;
            let variant = if sure {
                Variant::Destructive
            } else {
                Variant::Ghost
            };
            v.button(
                [end, middle - SMALL / 2., wide, SMALL],
                "",
                label,
                variant,
                act(Act::Confirm("page".into(), Rc::new(Act::Set(mine)))),
            );
            end -= SPACE_MD;
        }
        if end - start < filters {
            y += TALL + SPACE_XS;
            end = right;
        }
        let middle = y + TALL / 2.;
        let (advanced, key) = (self.advanced(), super::store::path("shell.settings_show_advanced"));
        for (label, on, run) in [
            ("settings.window.filter-overridden", self.changed_only, Act::ChangedOnly),
            ("settings.badges.advanced", advanced, super::controls::set(&key, !advanced)),
        ] {
            end -= v.toggle(end, middle, false, on, Some(act(run))) + SPACE_SM;
            let line = v.c.line(v.font(FONT_BODY, 400), tr(label), None);
            end -= line.w;
            if let Some(hit) = v.hits.last_mut() {
                hit.w += hit.x - end.round() as i32;
                hit.x = end.round() as i32;
            }
            let ink = settings.role("on_surface_variant");
            v.c.write(&line, end, middle - line.h / 2., ink);
            end -= SPACE_MD;
        }
        y += TALL + SPACE_MD;
        v.c.fill(
            [split, y - 1., w - split, 1.],
            [0.; 4],
            style::alpha(settings.role("outline"), 0.65),
        );
        let left = split + SPACE_MD;
        if let Some((good, text)) = &self.notice {
            let role = settings.role(if *good { "primary" } else { "error" });
            let note = v.c.block(
                v.font(FONT_CAPTION, 700),
                text,
                right - left - SMALL - 3. * SPACE_SM,
                3,
            );
            let rect = [left, y, right - left, note.h.max(SMALL) + 2. * SPACE_XS];
            v.c.fill(rect, [settings.radius(6.); 4], style::alpha(role, 0.14));
            v.c.border(rect, [settings.radius(6.); 4], 1., style::alpha(role, 0.45));
            v.c.write(&note, left + SPACE_SM, y + (rect[3] - note.h) / 2., role);
            v.button(
                [
                    right - SMALL - SPACE_SM,
                    y + (rect[3] - SMALL) / 2.,
                    SMALL,
                    SMALL,
                ],
                "close",
                "",
                Variant::Ghost,
                act(Act::Quiet),
            );
            y += rect[3] + SPACE_MD;
        }
        if !self.searching() {
            let mine = self.rows.iter().filter(|r| r.page == self.page);
            let top = y + SPACE_XS;
            let at = [start, top, right - start];
            let end = if self.changed_only {
                self.filtered(v, ONLY_CHANGED, "Show all", act(Act::ChangedOnly), at)
            } else {
                self.kept_back(v, mine, at)
            };
            y = if end > top { end } else { y };
        }
        let tall = h - SPACE_LG - y;
        v.c.transition(0.72 + 0.28 * self.progress(settings), || {
            self.content(v, [left, y, right - left, tall]);
        });
    }

    fn sidebar(&self, v: &mut View, area: Rect) {
        let settings = v.settings;
        let heading = v.height(FONT_CAPTION) + 2. * SPACE_XS + 2.;
        let family = self.page.split('/').next();
        let visible = self
            .nav
            .iter()
            .enumerate()
            .filter(|(_, n)| {
                n.level < 3 || self.advanced() && n.page.split('/').next() == family
            });
        let mut full = 6.;
        let reveal = self.reveal_page.take();
        for (i, item) in visible.clone() {
            if reveal && item.page == self.page && item.level > 0 {
                let top = (full + SMALL + 6. - area[3]).max(0.);
                self.side.set(self.side.get().clamp(top.min(full), full));
            }
            full += if item.level == 0 {
                heading + if i > 0 { SPACE_SM + 1. } else { 0. }
            } else {
                SMALL + 2.
            };
        }
        full += 6.;
        self.side.set(self.side.get().min((full - area[3]).max(0.)));
        let limit = v.scroll(area, self.side.get(), full > area[3], |v, x, y, w| {
            let (x, mut y, w) = (x + 6., y + 6., w - 12.);
            for (i, item) in visible {
                if item.level == 0 {
                    if i > 0 {
                        y += SPACE_SM;
                        v.rule([x, y, w, 1.]);
                        y += 1.;
                    }
                    let line =
                        v.c.line(v.font(FONT_CAPTION, 700), &item.label, Some(w - 20.));
                    let top = SPACE_XS;
                    v.c.write(&line, x + 10., y + top, settings.role("primary"));
                    y += top + line.h + SPACE_XS + 2.;
                    continue;
                }
                let rect = [x, y, w, SMALL];
                let on = !self.searching() && item.page == self.page;
                let hot = v.over(rect);
                let (ink, icon) = v.pick(rect, on, hot);
                let (pad, size, gap, weight) = if item.level == 1 {
                    (10., 18., 6., if on { 700 } else { 500 })
                } else {
                    (SPACE_LG, FONT_CAPTION, SPACE_XS, 400)
                };
                v.c.glyph(
                    style::glyph(item.glyph),
                    size,
                    x + pad + size / 2.,
                    y + SMALL / 2.,
                    icon,
                );
                let from = x + pad + size + gap;
                v.text(
                    &item.label,
                    (FONT_CAPTION, weight),
                    from,
                    y + SMALL / 2.,
                    x + w - from - 6.,
                    ink,
                );
                v.hits.push(bar::hit(
                    rect,
                    act(if item.level == 3 {
                        Act::NewMonitor(item.page.trim_end_matches('/').into())
                    } else {
                        Act::Page(item.page.clone())
                    }),
                ));
                y += SMALL + 2.;
            }
            y + 6.
        });
        self.limits.borrow_mut()[1] = limit;
    }

    fn content(&self, v: &mut View, [x, mut y, w, h]: Rect) {
        if self.page == looks::PAGE && !self.searching() && !self.changed_only {
            return self.studio(v, [x, y, w, h]);
        }
        let settings = v.settings;
        let bottom = y + h;
        let all = self.shown();
        let rows = if self.searching() {
            &all[..all.len().min(MOST)]
        } else {
            &all[..]
        };
        // What the page is made of: its sections, each with its groups.
        let mut sections: Vec<(&str, &str, Vec<&[&Row]>)> = vec![];
        for group in
            rows.chunk_by(|a, b| (&a.page, &a.section, &a.group) == (&b.page, &b.section, &b.group))
        {
            let (page, section) = (group[0].page.as_str(), group[0].section.as_str());
            match sections
                .last_mut()
                .filter(|s| (s.0, s.1) == (page, section))
            {
                Some(s) => s.2.push(group),
                None => sections.push((page, section, vec![group])),
            }
        }
        let title = |v: &View, row: &Row, x: f64, y: f64| {
            let (text, glyph) = catalog::heading(row, &self.nav);
            let (height, ink) = (v.height(FONT_HEADER), settings.role("primary"));
            v.c.glyph(
                style::glyph(glyph),
                FONT_HEADER,
                x + FONT_HEADER / 2.,
                y + height / 2.,
                ink,
            );
            v.text(
                &text,
                (FONT_HEADER, 700),
                x + FONT_HEADER + SPACE_SM,
                y + height / 2.,
                w - FONT_HEADER - SPACE_SM,
                settings.role("on_surface"),
            );
            height
        };
        // Past some width a page only gets emptier: there its picture goes beside the cards, or it stays in the middle.
        let plain = !self.searching() && self.page != keys::PAGE;
        let full = w - 2. * SPACE_LG;
        let beside = plain && full >= 1240. && h >= 560. && self.pictured();
        let room = if self.page == keys::PAGE && !self.searching() {
            full
        } else {
            full.min(if beside { 1760. } else { 1080. })
        };
        let inset = x + SPACE_LG + (full - room) / 2.;
        // The section the page is named after goes first.
        if plain {
            sections
                .sort_by_key(|(page, section, _)| page.split([':', '/']).next() != Some(section));
        }
        let open: Vec<_> = sections
            .iter()
            .flat_map(|(_, _, groups)| groups.iter().map(|g| key(g[0])))
            .enumerate()
            .filter(|(i, group)| self.opened(group, *i == 0))
            .map(|(_, group)| group)
            .collect();
        if rows.is_empty() {
            let middle = y + (bottom - y) / 2.;
            for (key, size, weight, at) in [
                ("settings.window.no-results", FONT_BODY, 700, -10.),
                ("settings.window.no-results-hint", FONT_CAPTION, 400, 12.),
            ] {
                let line = v.c.line(v.font(size, weight), tr(key), Some(w));
                v.c.write(
                    &line,
                    x + (w - line.w) / 2.,
                    middle + at - line.h / 2.,
                    settings.role(if weight == 700 {
                        "on_surface"
                    } else {
                        "on_surface_variant"
                    }),
                );
            }
            self.limits.borrow_mut()[0] = 0.;
            return;
        }
        y += SPACE_SM;
        let area = [x, y, w, bottom - y];
        let offset = self.scroll;
        self.tops.borrow_mut().clear();
        let limit = v.scroll(area, offset, self.long.get(), |v, _, mut y, w| {
            let start = y;
            // The scroll bar takes some room.
            let (mut x, mut w) = (inset, room.min(w - 2. * SPACE_LG));
            if self.searching() && all.len() > MOST {
                let line = v.height(FONT_CAPTION);
                v.text(
                    &catalog::fill(
                        "settings.window.search-truncated",
                        "count",
                        &MOST.to_string(),
                    ),
                    (FONT_CAPTION, 400),
                    x,
                    y + line / 2.,
                    w,
                    settings.role("on_surface_variant"),
                );
                y += line + SPACE_SM;
            }
            if !self.searching() {
                y = self.offline(v, x, y, w);
                y = self.management(v, x, y, w);
            }
            y += SPACE_SM;
            if plain {
                let (now, all) = (self.tab(&sections), self.everything());
                let top = y;
                let wide = if beside { (w * 0.42).floor() } else { w };
                // Beside the cards it stays in view while they scroll.
                let at = if beside { y.max(area[1] + SPACE_LG) } else { y };
                let (end, said) = if self.page == "rougarou-displays" && !self.outputs.is_empty() {
                    (self.arrangement(v, x, at, wide) + SPACE_SM, String::new())
                } else {
                    self.stage(v, [x, at, wide], area[3] - 4. * SPACE_LG, beside, &now)
                };
                if beside {
                    (x, w) = (
                        x + wide + SPACE_LG + SPACE_SM,
                        w - wide - SPACE_LG - SPACE_SM,
                    );
                } else {
                    y = end;
                }
                self.tops.borrow_mut().push((TABS.into(), y - start));
                y = self.tab_row(v, &sections, [x, y, w]);
                y = self.reserve(
                    v,
                    [x, y, w],
                    area,
                    if said.is_empty() {
                        "Point at a setting to see what it does.".into()
                    } else {
                        said
                    },
                );
                for group in sections.iter().flat_map(|s| &s.2) {
                    let id = key(group[0]);
                    if !all && id != now {
                        continue;
                    }
                    self.tops.borrow_mut().push((id, y - start));
                    if all && (group.len() > 1 || self.named(&group[0].group) != group[0].title) {
                        let line = v.height(FONT_TITLE);
                        v.text(
                            &self.named(&group[0].group),
                            (FONT_TITLE, 700),
                            x,
                            y + SPACE_SM + line / 2.,
                            w,
                            settings.role("on_surface"),
                        );
                        y += line + 2. * SPACE_SM;
                    }
                    // One line for all of them.
                    self.idle.set(group.iter().all(|r| r.idle));
                    if self.idle.get() {
                        y = resting(v, x, y, w);
                    }
                    y = self.figure_of(v, group, [x, y, w]) + SPACE_LG;
                    self.idle.set(false);
                }
                return if beside { y.max(top + end - at) } else { y };
            }
            if !self.searching() && self.page == keys::PAGE {
                y = self.keyboard(v, x, y, w) + SPACE_LG;
                self.tops
                    .borrow_mut()
                    .push((keys::END.into(), y - start - area[3]));
            }
            for (i, (_, _, groups)) in sections.iter().enumerate() {
                if i > 0 || self.searching() {
                    y += if i > 0 {
                        SPACE_LG + SPACE_XS + SPACE_LG
                    } else {
                        0.
                    };
                    y += title(v, groups[0][0], x, y) + SPACE_SM;
                }
                for group in groups {
                    let id = key(group[0]);
                    self.tops.borrow_mut().push((id.clone(), y - start));
                    let on = self.searching() || open.contains(&id);
                    y = self.group(v, group, &id, on, x, y, w) + SPACE_SM;
                }
            }
            y + SPACE_SM
        });
        self.long.set(limit > 0.);
        self.limits.borrow_mut()[0] = limit;
    }

    #[allow(clippy::too_many_arguments)]
    fn group(
        &self,
        v: &mut View,
        rows: &[&Row],
        id: &str,
        open: bool,
        x: f64,
        y: f64,
        w: f64,
    ) -> f64 {
        let settings = v.settings;
        let c = v.c;
        v.behind(
            |v| {
                // The card's own padding and that of its header.
                let pad = SPACE_LG;
                let (left, room, mut at) = (x + pad, w - 2. * pad, y + pad);
                let line = v.height(FONT_TITLE) + 2. * SPACE_XS;
                let head = [x, y, w, line + 2. * pad];
                let ink = settings.role(if v.over(head) && !self.searching() {
                    "primary"
                } else {
                    "on_surface"
                });
                let mut from = left;
                let mut end = left + room - 24.;
                if let Some(glyph) = keys::emblem(&rows[0].group) {
                    let (side, accent) = (line + SPACE_XS, settings.role("primary"));
                    c.fill(
                        [left, at + (line - side) / 2., side, side],
                        [settings.radius(6.); 4],
                        style::alpha(accent, 0.16),
                    );
                    c.glyph(
                        style::glyph(glyph),
                        FONT_TITLE,
                        left + side / 2.,
                        at + line / 2.,
                        accent,
                    );
                    from += side + SPACE_MD;
                    if let Some((bound, all)) = self.bound_count(rows) {
                        let count = c.line(
                            v.font(FONT_CAPTION, 400),
                            &format!("{bound} of {all}"),
                            None,
                        );
                        end -= count.w + SPACE_SM;
                        c.write(
                            &count,
                            end,
                            at + (line - count.h) / 2.,
                            settings.role("on_surface_variant"),
                        );
                    }
                }
                v.text(
                    &self.named(&rows[0].group),
                    (FONT_TITLE, 700),
                    from,
                    at + line / 2.,
                    end - from - SPACE_SM,
                    ink,
                );
                if !self.searching() {
                    v.c.glyph(
                        style::glyph(if open { "chevron-up" } else { "chevron-down" }),
                        FONT_BODY,
                        left + room - FONT_BODY / 2.,
                        at + line / 2.,
                        ink,
                    );
                    v.hits.push(bar::hit(head, act(Act::Group(id.into()))));
                }
                at += line;
                if open {
                    at += SPACE_MD;
                    c.fill(
                        [left, at - SPACE_XS, room, 1.],
                        [0.; 4],
                        style::alpha(settings.role("outline"), 0.55),
                    );
                    at += SPACE_SM;
                    // Applications stand side by side instead of in rows.
                    let cards = matches!(rows[0].control, Control::App(_));
                    if cards {
                        at = self.app_cards(v, rows, left, at, room) + SPACE_SM;
                    }
                    let rows = if cards { &[] } else { rows };
                    if !rows.is_empty() && rows.iter().all(|r| r.idle) {
                        at = resting(v, left, at, room);
                        self.idle.set(true);
                    }
                    // In a narrow window, controls end at the card's edge.
                    c.clip([left - 12., at - 2., room + 24., 1e5], [0.; 4], || {
                        for run in rows.chunk_by(|a, b| {
                            keys::numbered(&a.title).is_some_and(|n| {
                                keys::numbered(&b.title).is_some_and(|m| n.0 == m.0)
                            }) && a.path.is_empty()
                                && b.path.is_empty()
                        }) {
                            for row in run {
                                if let Control::Shortcut(i) = row.control {
                                    let mut tops = self.tops.borrow_mut();
                                    let group = tops
                                        .iter()
                                        .rev()
                                        .find(|(name, _)| name == id)
                                        .map_or(0., |t| t.1);
                                    // With something of what is before it in view.
                                    tops.push((
                                        format!("shortcut.{i}"),
                                        (group + at - y - 3. * SPACE_LG).max(0.),
                                    ));
                                }
                                if run.len() > 1 {
                                    continue;
                                }
                                if matches!(
                                    row.control,
                                    Control::Shortcut(_) | Control::Keys | Control::PadKeys
                                ) {
                                    at = self.key_row(v, row, left, at, room) + 2.;
                                    continue;
                                }
                                at = self.row(v, row, left, at, room) + SPACE_SM;
                            }
                            if run.len() > 1 {
                                at = self.key_grid(
                                    v,
                                    keys::numbered(&run[0].title).map_or("", |n| n.0),
                                    run,
                                    left,
                                    at,
                                    room,
                                ) + SPACE_SM;
                            }
                        }
                    });
                    self.idle.set(false);
                    at -= SPACE_SM;
                }
                at + pad
            },
            |end| view::card(c, settings, [x, y, w, end - y], 12., 0.68),
        )
    }

    /// The heading of a group. A display goes by the name it advertises.
    pub fn named(&self, group: &str) -> String {
        let shown = group
            .strip_prefix("rougarou-output:")
            .and_then(|name| self.outputs.iter().find(|o| o.name == name))
            .filter(|o| !o.model.is_empty());
        shown.map_or_else(
            || catalog::group(group),
            |o| format!("{}  ·  {}", o.model, o.name),
        )
    }

    /// A small label with a tint. Returns its width.
    pub fn badge(
        &self,
        v: &View,
        key: &str,
        role: &str,
        strength: f64,
        x: f64,
        middle: f64,
    ) -> f64 {
        let ink = v.settings.role(role);
        let line = v.c.line(v.font(FONT_CAPTION, 700), tr(key), None);
        let wide = line.w + 2. * SPACE_XS;
        v.c.fill(
            [x, middle - line.h / 2., wide, line.h],
            [v.settings.radius(3.); 4],
            style::alpha(ink, strength),
        );
        v.c.write(&line, x + SPACE_XS, middle - line.h / 2., ink);
        wide
    }

    /// A button that asks to be pressed again.
    pub fn sure(&self, v: &mut View, rect: Rect, label: &str, path: &Path, run: Act) {
        let id = path.join(".");
        let sure = self.confirm.as_ref() == Some(&id);
        v.button(
            rect,
            "",
            label,
            if sure {
                Variant::Destructive
            } else {
                Variant::Ghost
            },
            act(Act::Confirm(id, Rc::new(run))),
        );
    }

    /// Whether a setting was changed, by this window or, for a shortcut, by the config files.
    pub fn changed(&self, row: &Row) -> bool {
        match &row.control {
            Control::Shortcut(i) => self
                .keys
                .as_ref()
                .and_then(|k| k.rows.get(*i))
                .is_some_and(|entry| entry.own && entry.keys != entry.defaults),
            // Each lane says so itself.
            Control::Lanes => false,
            _ => !row.path.is_empty() && row.path[0] != "#" && self.store.overridden(&row.path),
        }
    }

    /// A setting: its name and note, and the control on the right or below. Returns where it ended.
    pub fn row(&self, v: &mut View, row: &Row, x: f64, y: f64, w: f64) -> f64 {
        let settings = v.settings;
        let size = self.size(v, row);
        let changed = self.changed(row);
        let id = row.path.join(".");
        let sure = changed && self.confirm.as_ref() == Some(&id);
        let undo = if sure {
            v.button_width("arrow-back-up", tr("settings.actions.reset"))
        } else {
            SMALL
        };
        let tools = size.map_or(0., |s| s.0)
            + if changed {
                undo + if size.is_some() { SPACE_SM } else { 0. }
            } else {
                0.
            };
        let monitor = row.path.len() > 2 && super::store::inherited(&row.path).is_some();
        let own = self.store.own(&row.path).is_some();
        let badges = [
            (
                row.advanced,
                "settings.badges.advanced",
                "on_surface_variant",
                0.12,
            ),
            (monitor && own, "settings.badges.monitor", "secondary", 0.15),
            (
                monitor && !own,
                "settings.badges.inherited",
                "on_surface_variant",
                0.12,
            ),
        ];
        let extra: f64 = badges
            .iter()
            .filter(|b| b.0)
            .map(|b| {
                v.c.line(v.font(FONT_CAPTION, 700), tr(b.1), None).w + 2. * SPACE_XS + SPACE_SM
            })
            .sum();
        let beside = w - tools - SPACE_MD;
        let stack = tools > 0.
            && beside < (v.c.line(v.font(FONT_BODY, 700), &row.title, None).w + extra).max(180.);
        let room = if stack || tools == 0. { w } else { beside };
        let title = v.c.block(
            v.font(FONT_BODY, 700),
            &row.title,
            (room - extra).max(1.),
            3,
        );
        let note = match (self.marked(row), row.note.is_empty()) {
            (true, true) => {
                Some(v.c.line(v.font(FONT_CAPTION, 400), super::cards::IDLE, Some(room)))
            }
            (true, false) => Some(v.c.block(
                v.font(FONT_CAPTION, 400),
                &format!("{} · {}", super::cards::IDLE, row.note),
                room,
                5,
            )),
            (false, false) => Some(v.c.block(v.font(FONT_CAPTION, 400), &row.note, room, 5)),
            _ => None,
        };
        let copy = title.h + note.as_ref().map_or(0., |n| SPACE_XS + n.h);
        let controls = size.map_or(if changed { SMALL } else { 0. }, |s| s.1.max(TALL));
        let tall = if stack {
            copy + SPACE_SM + controls
        } else {
            copy.max(controls)
        };
        let top = y + 2. + if stack { 0. } else { (tall - copy) / 2. };
        let middle = top + v.height(FONT_BODY) / 2.;
        v.c.write(&title, x, top, settings.role("on_surface"));
        let mut left = x + title.w;
        for (on, key, role, strength) in badges {
            if on {
                left += SPACE_SM;
                left += self.badge(v, key, role, strength, left, middle);
            }
        }
        if let Some(note) = note {
            v.c.write(
                &note,
                x,
                top + title.h + SPACE_XS,
                settings.role("on_surface_variant"),
            );
        }
        let centre = y
            + 2.
            + if stack {
                tall - controls / 2.
            } else if size.is_some() {
                tall / 2.
            } else {
                SMALL / 2.
            };
        let at = x + (w - tools).max(0.);
        if changed {
            v.c.fill(
                [x - 9., middle - 2.5, 5., 5.],
                [2.5; 4],
                settings.role("primary"),
            );
            self.undo(v, row, at + undo, centre - SMALL / 2., SMALL);
        }
        if let Some((wide, high)) = size {
            let wide = wide.min((w - (tools - wide)).max(0.));
            self.control(v, row, [x + w - wide, centre - high / 2., wide, high]);
            return y + tall + 4.;
        }
        self.block(v, row, x, y + tall + 2. + SPACE_XS, w) + SPACE_XS
    }

    /// Says what offline mode takes away from a page.
    fn offline(&self, v: &mut View, x: f64, y: f64, w: f64) -> f64 {
        let key = match self.page.as_str() {
            page @ ("launcher" | "security" | "calendar") => page,
            _ => return y,
        };
        if !self.store.on("shell.offline_mode") {
            return y;
        }
        let settings = v.settings;
        let mut lines = vec![
            ("title".to_string(), FONT_BODY, 700),
            (key.into(), FONT_CAPTION, 400),
        ];
        if key != "security" {
            lines.push(("disable-hint".into(), FONT_CAPTION, 400));
        }
        let tall = lines
            .iter()
            .map(|(_, size, _)| v.height(*size) + SPACE_XS)
            .sum::<f64>()
            - SPACE_XS
            + 2. * SPACE_SM;
        let (ink, round) = (settings.role("error"), [settings.radius(6.); 4]);
        v.c.fill([x, y, w, tall], round, style::alpha(ink, 0.1));
        v.c.border([x, y, w, tall], round, 1., style::alpha(ink, 0.5));
        let mut top = y + SPACE_SM;
        for (key, size, weight) in lines {
            let line = v.height(size);
            v.text(
                tr(&format!("settings.window.offline-mode-notice.{key}")),
                (size, weight),
                x + SPACE_SM,
                top + line / 2.,
                w - 2. * SPACE_SM,
                settings.role("on_surface"),
            );
            top += line + SPACE_XS;
        }
        y + tall + SPACE_SM
    }

    /// Lets go of the settings of one monitor, if they were made here.
    fn management(&self, v: &mut View, x: f64, y: f64, w: f64) -> f64 {
        if !self.page.contains('/') {
            return y;
        }
        let path = catalog::root(&self.page);
        if !self.store.made_here(&path) {
            return y;
        }
        let settings = v.settings;
        let (tall, round, ink) = (
            SMALL + 2. * SPACE_SM,
            [settings.radius(6.); 4],
            settings.role("secondary"),
        );
        v.c.fill([x, y, w, tall], round, style::alpha(ink, 0.1));
        v.c.border([x, y, w, tall], round, 1., style::alpha(ink, 0.45));
        let middle = y + tall / 2.;
        v.c.glyph(
            style::glyph("settings"),
            FONT_BODY,
            x + SPACE_MD + FONT_BODY / 2.,
            middle,
            ink,
        );
        let id = path.join(".");
        let sure = self.confirm.as_ref() == Some(&id);
        let label = tr("settings.entities.monitor-override.delete");
        let wide = v.button_width("", label);
        self.sure(
            v,
            [x + w - SPACE_MD - wide, middle - SMALL / 2., wide, SMALL],
            label,
            &path,
            Act::DropMonitor(path.clone()),
        );
        let text = if sure {
            catalog::fill(
                "settings.entities.monitor-override.delete-confirm-title",
                "name",
                path.last().map_or("", String::as_str),
            ) + "  "
                + tr("settings.entities.monitor-override.delete-confirm-desc")
        } else {
            tr("settings.entities.monitor-override.management").into()
        };
        let from = x + SPACE_MD + FONT_BODY + SPACE_SM;
        v.text(
            &text,
            (FONT_BODY, 700),
            from,
            middle,
            w - wide - from + x - 2. * SPACE_MD,
            settings.role("on_surface"),
        );
        y + tall + SPACE_SM
    }

    /// Where a group starts in the page, once it has been drawn.
    pub fn top(&self, group: &str) -> Option<f64> {
        self.tops
            .borrow()
            .iter()
            .find(|(id, _)| id == group)
            .map(|(_, y)| *y)
    }

    /// Shows a display's own settings.
    pub fn show_display(&mut self) {
        let Some(name) = &self.chosen else { return };
        self.tabs.insert(self.page.clone(), displays::group(name));
    }

    /// Whether something that starts folded away was opened.
    pub fn unfolded(&self, group: &str) -> bool {
        self.flipped.contains(&format!("{}|{group}", self.page))
    }

    pub fn flip(&mut self, group: &str) {
        let id = format!("{}|{group}", self.page);
        if !self.flipped.remove(&id) {
            self.flipped.insert(id);
        }
    }
}
