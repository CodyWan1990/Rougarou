//! The clipboard history panel.
use super::*;
use draw::Rect;
use history::{Entry, Store};
use std::sync::Arc;
use style::{FONT_BODY, FONT_CAPTION, FONT_TITLE, SPACE_MD, SPACE_SM, SPACE_XS};
use ui::{Action, Hit};
use view::{Variant, View};

pub const SIZE: (f64, f64) = (720., 560.);
const PAD: f64 = 14.;
const BUTTON: f64 = 32.;
const FIELD: f64 = 38.;
const THUMB: f64 = 40.;

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Row(usize),
    Copy,
    Edit,
    Pin,
    Delete,
    ReallyDelete,
    Clear,
    KeepPinned,
    ClearAll,
    Cancel,
}

#[derive(Default)]
pub struct Panel {
    selected: usize,
    scroll: [f64; 2],
    /// How far each side can scroll, from the last time it was drawn.
    limits: std::cell::Cell<[f64; 2]>,
    /// The heights of the visible list and of one row, which depends on the font.
    view: std::cell::Cell<(f64, f64)>,
    clearing: bool,
    deleting: Option<u64>,
    image: Option<(u64, Option<draw::Icon>)>,
    cursor: bool,
}

fn ago(at: Instant) -> String {
    match at.elapsed().as_secs() / 60 {
        0 => "just now".into(),
        n @ 1..60 => format!("{n} min ago"),
        n @ 60..1440 => format!("{} hr ago", n / 60),
        n @ 1440..2880 => format!("{} day ago", n / 1440),
        n => format!("{} days ago", n / 1440),
    }
}

fn size(bytes: usize) -> String {
    let (mut value, mut unit) = (bytes as f64, 0);
    while value >= 1024. && unit < 3 {
        value /= 1024.;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", ["B", "KB", "MB", "GB"][unit])
    }
}

/// `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb(…)` and `rgba(…)`.
fn css(text: &str) -> Option<u32> {
    let text = text.trim();
    if let Some(hex) = text.strip_prefix('#') {
        return if hex.len() <= 4 {
            style::parse_hex(&format!(
                "#{}",
                hex.chars().flat_map(|c| [c, c]).collect::<String>()
            ))
        } else {
            style::parse_hex(text)
        };
    }
    let inner = text
        .strip_prefix("rgba(")
        .or(text.strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let n: Vec<f64> = inner
        .split(',')
        .map(|s| s.trim().parse().ok())
        .collect::<Option<_>>()?;
    let ([r, g, b] | [r, g, b, _]) = n[..] else {
        return None;
    };
    let byte = |v: f64| v.clamp(0., 255.).round() as u8;
    Some(u32::from_be_bytes([
        byte(n.get(3).unwrap_or(&1.) * 255.),
        byte(r),
        byte(g),
        byte(b),
    ]))
}

/// What a copied text is, and the glyph for it.
fn kind(text: &str) -> (&'static str, &'static str) {
    let text = text.trim();
    let one = !text.contains(char::is_whitespace);
    let code = ["{", "}", ";", "=>", "()", "</"].iter().filter(|s| text.contains(**s)).count();
    match () {
        _ if css(text).is_some() => ("Color", "palette"),
        _ if one && (text.starts_with("http://") || text.starts_with("https://")) => ("Link", "link"),
        _ if one
            && text.split_once('@').is_some_and(|(a, b)| {
                !a.is_empty() && b.contains('.') && !b.contains(['@', '/', ':'])
            }) =>
        {
            ("Email address", "mail")
        }
        _ if !text.contains('\n') && (text.starts_with("~/") || one && text.len() > 1 && text.starts_with('/')) => {
            ("Path", "folder")
        }
        _ if text.contains(|c: char| c.is_ascii_digit())
            && text.chars().all(|c| c.is_ascii_digit() || " +-.,:/()".contains(c)) =>
        {
            ("Number", "hash")
        }
        _ if code > 1 => ("Code", "code"),
        _ => ("Text", "file-text"),
    }
}

fn matches(store: &Store, query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    store
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.title.to_lowercase().contains(&query))
        .map(|(i, _)| i)
        .collect()
}

impl Panel {
    fn row(&self, v: &mut View, entry: &Entry, rect: Rect, index: usize) {
        let (settings, [x, y, w, h]) = (v.settings, rect);
        let (chosen, hot) = (self.selected == index, v.over(rect));
        if settings.shell.panel.list_item_background {
            v.c.fill(
                rect,
                [settings.radius(6.); 4],
                style::alpha(
                    settings.role("surface_variant"),
                    0.42 * settings.shell.panel.card(),
                ),
            );
        }
        let (ink, tint) = v.pick(rect, chosen, hot);
        let (middle, lead) = (y + h / 2., x + SPACE_SM);
        if let Some((thumb, (iw, ih))) = &entry.thumb {
            // Fills its square, cropping the longer side.
            let full = THUMB * f64::from((*iw).max(*ih)) / f64::from((*iw).min(*ih).max(1));
            let (cx, r) = (lead + THUMB / 2., [lead, middle - THUMB / 2., THUMB, THUMB]);
            v.c.clip(r, [settings.radius(3.); 4], || {
                v.c.picture(thumb, cx - full / 2., middle - full / 2., full, 1.)
            });
        } else if let Some(color) = css(&entry.title).filter(|_| !entry.is_image()) {
            let side = (THUMB * 0.82).round();
            v.c.fill(
                [
                    (lead + (THUMB - side) / 2.).floor(),
                    (middle - side / 2.).floor(),
                    side,
                    side,
                ],
                [settings.radius(3.); 4],
                color,
            );
        } else {
            let (glyph, role) = if entry.is_image() {
                ("photo", "secondary")
            } else {
                (kind(&entry.title).1, "primary")
            };
            v.badge(
                [lead, middle - THUMB / 2., THUMB],
                glyph,
                if chosen { tint } else { settings.role(role) },
                false,
            );
        }
        let left = lead + THUMB + SPACE_MD;
        let room = x + w - SPACE_SM - left - if entry.pinned { 16. + SPACE_MD } else { 0. };
        let title = v.c.line(
            v.font(FONT_BODY, 600),
            &entry.title.split_whitespace().collect::<Vec<_>>().join(" "),
            Some(room),
        );
        let meta = v.c.line(
            v.font(FONT_CAPTION, 400),
            &format!("{}  •  {}", ago(entry.at), size(entry.data.len())),
            Some(room),
        );
        let heights = [
            v.c.height(v.font(FONT_BODY, 600)),
            v.c.height(v.font(FONT_CAPTION, 400)),
        ];
        let top = (middle - (heights[0] + heights[1]) / 2.).floor();
        v.c.write(
            &title,
            left,
            top + (heights[0] - title.h) / 2.,
            ink,
        );
        v.c.write(
            &meta,
            left,
            top + heights[0] + (heights[1] - meta.h) / 2.,
            if chosen { style::alpha(ink, 0.8) } else { settings.role("on_surface_variant") },
        );
        if entry.pinned {
            v.c.glyph(
                style::glyph("pin"),
                16.,
                x + w - SPACE_SM - 8.,
                middle,
                if chosen { tint } else { settings.role("primary") },
            );
        }
    }

    /// A question with its buttons, right-aligned. Returns the height it took.
    fn confirm(
        &self,
        v: &mut View,
        [x, y, w, _]: Rect,
        title: &str,
        text: &str,
        buttons: &[(&str, &str, Variant, Act)],
    ) -> f64 {
        let error = v.settings.role("error");
        let title =
            v.c.line(v.font(FONT_BODY, 700), title, Some(w - 2. * SPACE_SM));
        let text =
            v.c.line(v.font(FONT_CAPTION, 400), text, Some(w - 2. * SPACE_SM));
        let h = 2. * SPACE_SM + title.h + text.h + BUTTON + 2. * SPACE_XS;
        let round = [v.settings.radius(3.); 4];
        v.c.fill([x, y, w, h], round, style::alpha(error, 0.1));
        v.c.border([x, y, w, h], round, 1., style::alpha(error, 0.5));
        v.c.write(&title, x + SPACE_SM, y + SPACE_SM, error);
        v.c.write(
            &text,
            x + SPACE_SM,
            y + SPACE_SM + title.h + SPACE_XS,
            v.settings.role("on_surface_variant"),
        );
        let mut right = x + w - SPACE_SM;
        for (glyph, label, variant, act) in buttons.iter().rev() {
            let width = v.button_width(glyph, label);
            v.button(
                [right - width, y + h - SPACE_SM - BUTTON, width, BUTTON],
                glyph,
                label,
                *variant,
                Action::Clip(act.clone()),
            );
            right -= width + SPACE_SM;
        }
        h
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        c: &Canvas,
        body: Rect,
        settings: &Settings,
        store: &Store,
        query: &str,
        opacity: f64,
        pointer: Option<(f64, f64)>,
        hits: &mut Vec<Hit>,
    ) {
        let mut v = View {
            c,
            settings,
            pointer,
            hits,
        };
        let shown = matches(store, query);
        let entry = shown.get(self.selected).map(|i| &store.entries[*i]);
        let deleting = entry.is_some_and(|e| self.deleting == Some(e.id));
        let clearing = self.clearing && !store.entries.is_empty();
        let (primary, soft) = (
            settings.role("primary"),
            settings.role("on_surface_variant"),
        );
        let [x, mut y, w, h] = [
            body[0] + PAD,
            body[1] + PAD,
            body[2] - 2. * PAD,
            body[3] - 2. * PAD,
        ];
        let bottom = y + h;
        if clearing {
            let (pinned, loose) = (
                store.entries.iter().any(|e| e.pinned),
                store.entries.iter().any(|e| !e.pinned),
            );
            let text = match (pinned, loose) {
                (false, _) => "This removes every entry from clipboard history.",
                (_, false) => "Every entry is pinned. Use Clear everything to remove them all.",
                _ => "Choose whether pinned items should be kept.",
            };
            let mut buttons = vec![("", "Cancel", Variant::Ghost, Act::Cancel)];
            if pinned && loose {
                buttons.push(("", "Keep pinned", Variant::Default, Act::KeepPinned));
            }
            buttons.push((
                "trash",
                "Clear everything",
                Variant::Destructive,
                Act::ClearAll,
            ));
            y += self.confirm(
                &mut v,
                [x, y, w, 0.],
                "Clear clipboard history?",
                text,
                &buttons,
            ) + SPACE_SM;
        }
        if deleting {
            y += self.confirm(
                &mut v,
                [x, y, w, 0.],
                "Delete clipboard item?",
                "This removes the selected item from clipboard history.",
                &[
                    ("", "Cancel", Variant::Ghost, Act::Cancel),
                    (
                        "trash",
                        "Delete item",
                        Variant::Destructive,
                        Act::ReallyDelete,
                    ),
                ],
            ) + SPACE_SM;
        }

        // The list takes two fifths of the width, the preview the rest.
        let side = (w - SPACE_SM) * 0.4;
        let (left, inner) = (x + SPACE_SM, side - 2. * SPACE_SM);
        let head = y + SPACE_SM + BUTTON / 2.;
        v.badge(
            [left, head - BUTTON / 2., BUTTON],
            "clipboard",
            primary,
            true,
        );
        let from = left + BUTTON + SPACE_SM;
        v.text(
            "Clipboard",
            (FONT_TITLE, 700),
            from,
            head,
            left + inner - BUTTON - SPACE_SM - from,
            settings.role("on_surface"),
        );
        if !store.entries.is_empty() {
            v.button(
                [
                    (left + inner - BUTTON).round(),
                    head - BUTTON / 2.,
                    BUTTON,
                    BUTTON,
                ],
                if clearing { "warning" } else { "trash" },
                "",
                Variant::Destructive,
                Action::Clip(Act::Clear),
            );
        }
        let field = [left, head + BUTTON / 2. + SPACE_SM, inner, FIELD];
        v.field(field, query, "Filter clipboard…", opacity, self.cursor);
        let top = field[1] + FIELD + SPACE_SM;
        let list = [left, top, inner, (bottom - SPACE_SM - top).max(0.)];
        let row_height = (c.height(v.font(FONT_BODY, 600)) + c.height(v.font(FONT_CAPTION, 400)))
            .max(THUMB)
            .ceil()
            + 2. * SPACE_XS;
        let pitch = row_height + SPACE_XS;
        let length = shown.len() as f64 * pitch - SPACE_XS;
        let bar = if length > list[3] { 6. + SPACE_SM } else { 0. };
        let scroll = self.scroll[0].min((length - list[3]).max(0.));
        self.view.set((list[3], row_height));
        if shown.is_empty() {
            let (title, text) = if store.entries.is_empty() {
                ("Nothing copied yet", "What you copy is kept here.")
            } else {
                ("No matches", "Try other words.")
            };
            v.blank(list, "clipboard", title, text);
        }
        let mut rows = vec![];
        c.clip(list, [0.; 4], || {
            let first = (scroll / pitch) as usize;
            let mut inside = View {
                c,
                settings,
                pointer: pointer.filter(|_| v.over(list)),
                hits: &mut rows,
            };
            for (i, entry) in shown
                .iter()
                .enumerate()
                .skip(first)
                .take((list[3] / pitch) as usize + 2)
            {
                let row = [
                    left,
                    top + i as f64 * pitch - scroll,
                    inner - bar,
                    row_height,
                ];
                self.row(&mut inside, &store.entries[*entry], row, i);
                let (from, to) = (row[1].max(top), (row[1] + row_height).min(top + list[3]));
                if to > from {
                    inside.hits.push(bar::hit(
                        [row[0], from, row[2], to - from],
                        Action::Clip(Act::Row(i)),
                    ));
                }
            }
        });
        v.hits.append(&mut rows);
        v.scrollbar([left + inner - 6., top, 6., list[3]], length, scroll);

        let left = x + side + SPACE_SM + SPACE_SM;
        let inner = x + w - SPACE_SM - left;
        let mut buttons = vec![];
        if let Some(entry) = entry {
            buttons.push(("copy", Variant::Default, Action::Clip(Act::Copy)));
            if entry.is_image()
                && !settings
                    .shell
                    .clipboard_image_action_command
                    .trim()
                    .is_empty()
            {
                buttons.push(("photo-edit", Variant::Default, Action::Clip(Act::Edit)));
            }
            buttons.push(if entry.pinned {
                ("unpin", Variant::Primary, Action::Clip(Act::Pin))
            } else {
                ("pin", Variant::Default, Action::Clip(Act::Pin))
            });
            buttons.push((
                if deleting { "warning" } else { "trash" },
                Variant::Destructive,
                Action::Clip(Act::Delete),
            ));
        }
        if settings.shell.show_close_buttons {
            buttons.push(("close", Variant::Default, Action::Close));
        }
        let mut right = left + inner;
        for (glyph, variant, action) in buttons.into_iter().rev() {
            v.button(
                [(right - BUTTON).round(), head - BUTTON / 2., BUTTON, BUTTON],
                glyph,
                "",
                variant,
                action,
            );
            right -= BUTTON + SPACE_SM;
        }
        v.text(
            match entry {
                Some(e) if e.is_image() => "Image",
                Some(e) => kind(&String::from_utf8_lossy(&e.data[..e.data.len().min(8000)])).0,
                None => "Preview",
            },
            (FONT_TITLE, 700),
            left,
            head,
            right - left,
            settings.role("on_surface"),
        );
        let meta = entry
            .map(|e| {
                format!(
                    "{}  •  {}{}",
                    ago(e.at),
                    size(e.data.len()),
                    e.thumb
                        .as_ref()
                        .map_or(String::new(), |(_, (w, h))| format!("  •  {w}x{h}"))
                )
            })
            .unwrap_or_default();
        let line = c.line(v.font(FONT_CAPTION, 400), &meta, Some(inner));
        let top = head + BUTTON / 2. + SPACE_SM;
        let height = c.height(v.font(FONT_CAPTION, 400)).max(line.h);
        c.write(&line, left, top + (height - line.h) / 2., soft);

        let top = top + height + SPACE_SM;
        let card = [left, top, inner, (bottom - SPACE_SM - top).max(0.)];
        // A clipboard: the sheet that is chosen on top of the others, held by the clip.
        v.card(card, opacity);
        let round = settings.radius(6.);
        let sheet = [left + 12., top + 18., inner - 24., (card[3] - 34.).max(0.)];
        let paper = settings.role("surface");
        for back in (1..shown.len().min(3)).rev() {
            let step = 4. * back as f64;
            let at = [sheet[0] + step, sheet[1] + step, sheet[2] - 2. * step, sheet[3]];
            c.fill(at, [round; 4], style::mix(paper, soft, 0.16 * back as f64));
        }
        c.fill(sheet, [round; 4], paper);
        c.border(sheet, [round; 4], 1., settings.role("outline"));
        let cx = left + inner / 2.;
        c.fill([cx - 14., top + 1., 28., 16.], [8., 8., 0., 0.], soft);
        art::disc(c, cx, top + 9., 4., settings.role("surface_variant"));
        c.fill([cx - 34., top + 12., 68., 13.], [4.; 4], primary);
        let area = [
            sheet[0] + PAD,
            sheet[1] + PAD + 4.,
            sheet[2] - 2. * PAD,
            (sheet[3] - 2. * PAD - 4.).max(0.),
        ];
        let mut limit = 0.;
        c.clip(area, [0.; 4], || match entry {
            None => {
                c.write(
                    &c.block(
                        v.font(FONT_BODY, 400),
                        "What you point at shows here in full.",
                        area[2],
                        4,
                    ),
                    area[0],
                    area[1],
                    soft,
                );
            }
            Some(e) if e.is_image() => {
                if let Some((_, Some(image))) = self.image.as_ref().filter(|(id, _)| *id == e.id) {
                    let (iw, ih) = image.size();
                    let height = 280_f64.min((area[3] - SPACE_MD).max(180.));
                    let fit = (area[2] / f64::from(iw)).min(height / f64::from(ih))
                        * f64::from(iw.max(ih));
                    c.picture(
                        image,
                        area[0] + (area[2] - fit) / 2.,
                        area[1] + (height - fit) / 2.,
                        fit,
                        1.,
                    );
                }
            }
            Some(e) => {
                let mut at = area[1];
                let swatch = css(&e.title).map(|color| (color, [area[0], at, area[2], 80.]));
                if swatch.is_some() {
                    at += 80. + SPACE_SM;
                }
                let cut = e.data.len() > 8000;
                let text = String::from_utf8_lossy(&e.data[..e.data.len().min(8000)])
                    .trim_end_matches('\u{fffd}')
                    .replace('\t', "    ");
                let room = area[2] - 6. - SPACE_SM;
                let mut block = c.block(v.font(FONT_BODY, 400), &text, area[2], 200);
                let note = c.line(v.font(FONT_CAPTION, 400), "… truncated", None);
                let extra = at - area[1] + if cut { SPACE_SM + note.h } else { 0. };
                // Only text that scrolls gives up room for the scrollbar.
                if block.h + extra > area[3] {
                    block = c.block(v.font(FONT_BODY, 400), &text, room, 200);
                }
                limit = (block.h + extra - area[3]).max(0.);
                let offset = self.scroll[1].min(limit);
                if let Some((color, [x, y, w, h])) = swatch {
                    c.fill([x, y - offset, w, h], [settings.radius(6.); 4], color);
                }
                c.write(&block, area[0], at - offset, settings.role("on_surface"));
                if cut {
                    c.write(&note, area[0], at + block.h + SPACE_SM - offset, soft);
                }
            }
        });
        v.scrollbar(
            [area[0] + area[2] - 6., area[1], 6., area[3]],
            area[3] + limit,
            self.scroll[1].min(limit),
        );
        self.limits.set([(length - list[3]).max(0.), limit]);
    }

    /// Scrolls the list just far enough to show the chosen row.
    fn reveal(&mut self) {
        let (view, row) = self.view.get();
        let top = self.selected as f64 * (row + SPACE_XS);
        self.scroll[0] = self.scroll[0].min(top).max(top + row - view).max(0.);
    }
}

impl Shell {
    fn clip_entry(&self) -> Option<usize> {
        matches(&self.history.store, &self.query)
            .get(self.clip.selected)
            .copied()
    }

    fn clip_select(&mut self, index: usize) {
        self.clip.selected = index;
        self.clip.deleting = None;
        self.clip.scroll[1] = 0.;
        self.clip_changed();
    }

    /// Starts the panel over, for when it opens or its filter changes.
    pub fn clip_reset(&mut self) {
        self.clip = Panel::default();
        self.clip_changed();
    }

    /// Fits the panel to the entries there are now.
    pub fn clip_changed(&mut self) {
        let all = &self.history.store.entries;
        let last = all.iter().max_by_key(|e| e.at).filter(|e| !e.is_image());
        let clips = (all.len(), last.and_then(|e| css(&e.title)));
        if self.status.clips != clips {
            self.status.clips = clips;
            self.bar_status_dirty = true;
        }
        if self.panel.as_deref() != Some("clipboard") {
            return;
        }
        let count = matches(&self.history.store, &self.query).len();
        self.clip.selected = self.clip.selected.min(count.saturating_sub(1));
        let entry = self
            .clip_entry()
            .map(|i| &self.history.store.entries[i])
            .filter(|e| e.is_image());
        if self.clip.image.as_ref().map(|(id, _)| *id) != entry.map(|e| e.id) {
            if let Some(entry) = entry {
                let id = entry.id;
                let data = entry.data.clone();
                self.clip.image = Some((id, None));
                self.work(
                    move || history::decode(&data, 1200).map(|(image, _)| image),
                    move |shell, image| {
                        if shell.clip.image.as_ref().map(|(cur, _)| *cur) == Some(id) {
                            shell.clip.image = Some((
                                id,
                                image.and_then(|img| draw::Icon::from_image(&img)),
                            ));
                            shell.panel_dirty();
                        }
                    },
                );
            } else {
                self.clip.image = None;
            }
        }
        self.redraw();
    }

    /// Blinks the text cursor.
    pub fn poll_clip(&mut self) {
        if self.panel.as_deref() != Some("clipboard") {
            return;
        }
        let Some(s) = self.panel_surface() else {
            return;
        };
        let on = s.entered.is_none_or(caret);
        if self.clip.cursor != on {
            self.clip.cursor = on;
            self.panel_dirty();
        }
    }

    pub fn clip_scroll(&mut self, x: f64, pixels: f64) {
        let Some(s) = self.panel_surface() else {
            return;
        };
        let Some((place, ..)) = &s.place else { return };
        let side = usize::from(x > place.body[0] + PAD + (place.body[2] - 2. * PAD) * 0.4);
        self.clip.scroll[side] =
            (self.clip.scroll[side] + pixels).clamp(0., self.clip.limits.get()[side]);
        self.panel_dirty();
    }

    pub fn clip_act(&mut self, act: Act) {
        let confirm = self.settings.shell.clipboard_confirm_clear_history;
        let entry = self.clip_entry();
        match act {
            Act::Row(i) if i != self.clip.selected => return self.clip_select(i),
            Act::Row(_) | Act::Copy => {
                let Some(i) = entry else { return };
                let (mime, data, image) = (
                    self.history.store.entries[i].mime,
                    self.history.store.entries[i].data.clone(),
                    self.history.store.entries[i].is_image(),
                );
                let copied = self.history.copy(mime, data, &self.qh);
                if copied {
                    self.history.store.promote(i);
                } else {
                    self.notify("Clipboard".into(), "Could not copy this entry".into());
                }
                self.close();
                if copied {
                    self.paste(&self.settings.shell.clipboard_auto_paste.clone(), image);
                }
                return;
            }
            Act::Edit => {
                let Some(i) = entry else { return };
                let result = edit(
                    &self.settings.shell.clipboard_image_action_command,
                    &self.history.store.entries[i],
                );
                self.close();
                if let Err(e) = result {
                    self.notify("Clipboard".into(), e.to_string());
                }
                return;
            }
            Act::Pin => {
                if let Some(i) = entry {
                    let id = self.history.store.entries[i].id;
                    self.history.store.pin(i);
                    let shown = matches(&self.history.store, &self.query);
                    self.clip.selected = shown
                        .iter()
                        .position(|i| self.history.store.entries[*i].id == id)
                        .unwrap_or(0);
                    self.clip.reveal();
                }
            }
            Act::Delete | Act::ReallyDelete => {
                if let Some(i) = entry {
                    let (id, pinned) = (
                        self.history.store.entries[i].id,
                        self.history.store.entries[i].pinned,
                    );
                    self.clip.clearing = false;
                    if act == Act::ReallyDelete || !confirm && !pinned {
                        self.history.store.entries.remove(i);
                        self.clip.deleting = None;
                    } else {
                        self.clip.deleting = if self.clip.deleting == Some(id) {
                            None
                        } else {
                            Some(id)
                        };
                    }
                }
            }
            Act::Clear if confirm => {
                self.clip.deleting = None;
                self.clip.clearing = !self.clip.clearing;
            }
            Act::Clear | Act::KeepPinned | Act::ClearAll => {
                if act == Act::ClearAll {
                    self.history.store.entries.clear();
                } else {
                    self.history.store.clear_unpinned();
                }
                (self.clip.clearing, self.clip.deleting) = (false, None);
                if self.history.store.entries.is_empty() {
                    return self.close();
                }
            }
            Act::Cancel => (self.clip.clearing, self.clip.deleting) = (false, None),
        }
        self.clip_changed();
    }

    pub fn clip_key(&mut self, key: xkb::Keysym, text: String) {
        use xkb::Keysym as Key;
        let count = matches(&self.history.store, &self.query).len();
        let (view, row) = self.clip.view.get();
        let page = (view / (row + SPACE_XS)).max(1.) as isize;
        let step = match key {
            Key::Up => -1,
            Key::Down => 1,
            Key::Page_Up => -page,
            Key::Page_Down => page,
            Key::Escape => return self.close(),
            Key::Return | Key::KP_Enter => return self.clip_act(Act::Copy),
            Key::Delete => {
                let id = self.clip_entry().map(|i| self.history.store.entries[i].id);
                return self.clip_act(if id.is_some() && self.clip.deleting == id {
                    Act::ReallyDelete
                } else {
                    Act::Delete
                });
            }
            _ => {
                if key == Key::BackSpace {
                    if self.query.pop().is_none() {
                        return;
                    }
                } else if !text.is_empty() && !text.chars().any(char::is_control) {
                    self.query.push_str(&text);
                } else {
                    return;
                }
                return self.clip_reset();
            }
        };
        if count == 0 {
            return;
        }
        self.clip_select(
            self.clip
                .selected
                .saturating_add_signed(step)
                .min(count - 1),
        );
        self.clip.reveal();
    }
}

/// Runs the user's image command, with the image on its input or at `{path}`.
fn edit(command: &str, entry: &Entry) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let dir = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set")?;
    let path = std::path::Path::new(&dir).join(format!(
        "rougarou-clipboard-{}-{}.{}",
        std::process::id(),
        entry.id,
        entry.mime.trim_start_matches("image/")
    ));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&path)?;
    file.write_all(&entry.data)?;
    let quoted = format!("'{}'", path.display().to_string().replace('\'', r"'\''"));
    let stdin = if command.contains("{path}") && !command.contains("{stdin}") {
        std::process::Stdio::null()
    } else {
        std::fs::File::open(&path)?.into()
    };
    let mut child = std::process::Command::new("sh")
        .arg("-c")
        .arg(command.replace("{path}", &quoted).replace("{stdin}", "-"))
        .stdin(stdin)
        .spawn()?;
    let cleanup = path.clone();
    std::thread::spawn(move || {
        let _ = child.wait();
        let _ = std::fs::remove_file(cleanup);
    });
    Ok(())
}

/// Copies text given on the command line.
pub fn text(shell: &Shell, text: &str) -> bool {
    shell
        .history
        .copy("text/plain;charset=utf-8", Arc::new(text.into()), &shell.qh)
}

#[test]
fn labels_colours_and_geometry_match_the_original() {
    assert_eq!(
        (size(24), size(1536), size(5 << 20)),
        ("24 B".into(), "1.5 KB".into(), "5.0 MB".into())
    );
    assert_eq!(
        (ago(Instant::now()).as_str(), css("#f80"), css(" #ff8800 ")),
        ("just now", Some(0xffff8800), Some(0xffff8800))
    );
    assert_eq!(
        (
            css("#11223380"),
            css("rgba(1, 2, 3, 0.5)"),
            css("#12"),
            css("#nothex"),
            css("rgb(1,2)")
        ),
        (Some(0x80112233), Some(0x80010203), None, None, None)
    );
    let kinds = [
        ("https://a.org/x?y=1", "Link"),
        ("me@a.org", "Email address"),
        ("~/My Files/a.txt", "Path"),
        ("+47 22 33 44", "Number"),
        ("fn a() {\n}", "Code"),
        ("#ff8800", "Color"),
        ("Bring milk; and eggs", "Text"),
    ];
    for (text, name) in kinds {
        assert_eq!(kind(text).0, name, "{text}");
    }
    let settings = Settings::read("");
    let p = frame::place(&settings, "", "clipboard", (1698, 1382), SIZE, None);
    assert_eq!(
        (
            f64::from(p.margin[3]) + p.body[0],
            f64::from(p.margin[0]) + p.body[1]
        ),
        (489., 411.)
    );
}
