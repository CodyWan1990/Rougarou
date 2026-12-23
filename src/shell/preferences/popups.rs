//! What opens over the page: lists of choices, the colour picker and sheets with settings of their own.
use super::super::{draw::Rect, style::{self, *}, ui::Action, view::{Variant, View}};
use super::{Act, Page, catalog::{self, Control, Kind, Row, tr}, controls::{SMALL, TALL, act}, store};
use std::{path::{Path as File, PathBuf}, rc::Rc};
use toml::Value;

pub type Pick = Rc<dyn Fn(&str) -> Act>;

#[derive(Clone, Default)]
pub struct Item { pub value: String, pub label: String, pub note: String, pub glyph: String, pub swatches: Vec<u32> }

impl Item {
    pub fn new(value: &str, label: &str) -> Self { Self { value: value.into(), label: label.into(), ..Self::default() } }
}

#[derive(Clone)]
pub enum Ask {
    /// Choices below the control they belong to.
    Menu { at: Rect, items: Vec<Item>, chosen: String, pick: Pick },
    /// Choices to search, in the middle of the window. `free` takes what was typed as one of them.
    Search { title: String, items: Vec<Item>, chosen: String, pick: Pick, free: bool },
    /// Hue, saturation and value, 0–1.
    Color { hsv: [f64; 3], pick: Pick },
    Sheet(Sheet),
}

#[derive(Clone)]
pub enum Sheet { Widget(String), Entry(Control), Group, Export }

/// An open popup, with its search text, highlighted choice and scroll position.
pub struct Open { pub ask: Ask, pub query: String, pub selected: usize, pub scroll: f64 }

impl Ask {
    pub fn menu(at: Rect, items: Vec<Item>, chosen: &str, pick: Pick) -> Self { Self::Menu { at, items, chosen: chosen.into(), pick } }

    pub fn search(title: &str, items: Vec<Item>, chosen: &str, pick: Pick) -> Self {
        Self::Search { title: title.into(), items, chosen: chosen.into(), pick, free: false }
    }

    pub fn color(start: u32, pick: Pick) -> Self { Self::Color { hsv: hsv(start), pick } }

    /// Every glyph of the font, by name.
    pub fn glyphs(pick: Pick) -> Self {
        let items = style::glyphs().iter().map(|name| Item { glyph: name.clone(), ..Item::new(name, name) }).collect();
        Self::search(tr("settings.session-actions.glyph-label"), items, "", pick)
    }

    /// The folder `now` is in, or the one it names.
    pub fn files(now: &str, folder: bool, pick: Pick) -> Self {
        let start = super::super::settings::expand(now);
        let home = std::env::home_dir().unwrap_or("/".into());
        let dir = if now.is_empty() { home } else if start.is_dir() { start } else { start.parent().filter(|p| p.is_dir()).map(File::to_path_buf).unwrap_or(home) };
        Self::folder(dir, folder, pick)
    }

    fn folder(dir: PathBuf, folder: bool, pick: Pick) -> Self {
        let mut entries: Vec<_> = std::fs::read_dir(&dir).into_iter().flatten().flatten()
            .filter_map(|e| Some((!e.path().is_dir(), e.file_name().into_string().ok()?)))
            .filter(|(file, name)| !name.starts_with('.') && !(folder && *file)).collect();
        entries.sort_by_key(|(file, name)| (*file, name.to_lowercase()));
        let item = |name: &str, glyph: &str, label: &str| Item { glyph: glyph.into(), ..Item::new(name, label) };
        let mut items = vec![];
        if folder { items.push(item(".", "check", "Use this folder")); }
        if dir.parent().is_some() { items.push(item("..", "folder-up", "..")); }
        items.extend(entries.iter().map(|(file, name)| item(name, if *file { "file" } else { "folder" }, name)));
        let title = format!("{}  ·  {}", tr(if folder { "settings.controls.path-browse.folder-title" } else { "settings.controls.path-browse.file-title" }), dir.display());
        Self::search(&title, items, "", Rc::new(move |name| {
            let path = match name { "." => dir.clone(), ".." => dir.parent().unwrap_or(&dir).to_path_buf(), name => dir.join(name) };
            if name != "." && path.is_dir() { Act::Ask(Self::folder(path, folder, pick.clone())) } else { pick(&path.to_string_lossy()) }
        }))
    }
}

impl Open {
    pub fn new(ask: Ask) -> Self {
        let selected = match &ask { Ask::Menu { items, chosen, .. } | Ask::Search { items, chosen, .. } => items.iter().position(|i| i.value == *chosen).unwrap_or(0), _ => 0 };
        let row = if let Ask::Menu { .. } = ask { SMALL } else { TALL + SPACE_XS };
        Self { ask, query: String::new(), selected, scroll: (selected as f64 - 3.).max(0.) * row }
    }

    /// The choices left after searching.
    pub fn items(&self) -> Vec<Item> {
        match &self.ask {
            Ask::Menu { items, .. } => items.clone(),
            Ask::Search { items, free, .. } => {
                let query = self.query.trim().to_lowercase();
                let mut left: Vec<_> = items.iter().filter(|i| query.split_whitespace().all(|word| [&i.label, &i.value, &i.note].iter().any(|t| t.to_lowercase().contains(word)))).cloned().collect();
                // Names that start with what was typed are the likeliest.
                if !query.is_empty() { left.sort_by_key(|i| !i.label.to_lowercase().starts_with(&query)); }
                if *free && !query.is_empty() && !left.iter().any(|i| i.value == self.query.trim()) { left.push(Item::new(self.query.trim(), self.query.trim())); }
                left
            }
            _ => vec![],
        }
    }

    pub fn pick(&self, value: &str) -> Act {
        match &self.ask { Ask::Menu { pick, .. } | Ask::Search { pick, .. } | Ask::Color { pick, .. } => pick(value), Ask::Sheet(_) => Act::Nothing }
    }

    pub fn searches(&self) -> bool { matches!(self.ask, Ask::Search { .. }) }
}

pub fn hsv(color: u32) -> [f64; 3] {
    let [r, g, b] = [16, 8, 0].map(|s| f64::from(color >> s & 255) / 255.);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let range = max - min;
    let hue = if range == 0. { 0. } else if max == r { ((g - b) / range).rem_euclid(6.) } else if max == g { (b - r) / range + 2. } else { (r - g) / range + 4. };
    [hue / 6., if max == 0. { 0. } else { range / max }, max]
}

pub fn rgb([h, s, v]: [f64; 3]) -> u32 {
    let part = |n: f64| { let k = (n + h * 6.) % 6.; v - v * s * k.min(4. - k).clamp(0., 1.) };
    [5., 3., 1.].iter().fold(255, |all, n| all << 8 | (part(*n) * 255.).round() as u32)
}

impl Page {
    /// Draws the topmost popup over the page. Its hits come first, then one that closes it.
    pub fn popup(&self, v: &mut View, open: &Open, w: f64, h: f64) {
        let settings = v.settings;
        let frame = |v: &View, rect: Rect| {
            let round = [settings.radius(6.); 4];
            v.c.shadow(rect, round, 16., (0., 4.), 0x60000000);
            v.c.fill(rect, round, settings.role("surface") | 0xff00_0000);
            v.c.border(rect, round, 1., settings.role("outline"));
        };
        let card;
        match &open.ask {
            Ask::Menu { at, chosen, .. } => {
                let items = open.items();
                let tall = items.len().min(6) as f64 * SMALL + 2. * SPACE_XS;
                let below = at[1] + at[3] + SPACE_XS;
                let top = if below + tall <= h { below } else { (at[1] - SPACE_XS - tall).max(SPACE_XS) };
                let widest = items.iter().map(|i| v.c.line(v.font(FONT_BODY, 400), &i.label, None).w).fold(0., f64::max);
                let wide = (widest + 2. * SPACE_SM + 2. * SPACE_XS + if items.iter().any(|i| !i.swatches.is_empty()) { 24. } else { 0. } + if items.len() > 6 { 14. } else { 0. }).clamp(at[2], w - 2. * SPACE_SM);
                card = [at[0].min(w - wide - SPACE_SM), top, wide, tall];
                frame(v, card);
                let area = [card[0] + SPACE_XS, top + SPACE_XS, wide - 2. * SPACE_XS, tall - 2. * SPACE_XS];
                let limit = v.scroll(area, open.scroll, items.len() > 6, |v, x, mut y, w| {
                    for (i, item) in items.iter().enumerate() {
                        self.choice(v, [x, y, w, SMALL], item, i == open.selected, item.value == *chosen, act(Act::Pick(item.value.clone())));
                        y += SMALL;
                    }
                    y
                });
                self.limits.borrow_mut()[2] = limit;
            }
            Ask::Search { title, chosen, .. } => {
                let (wide, tall) = (420f64.min(w - 32.), 380f64.min(h - 32.));
                card = [(w - wide) / 2., (h - tall) / 2., wide, tall];
                frame(v, card);
                let (left, room) = (card[0] + SPACE_SM, wide - 2. * SPACE_SM);
                let mut y = self.header(v, [left, card[1] + SPACE_SM, room], title, None);
                let hint = tr("settings.controls.app-picker.placeholder").split(' ').next().unwrap_or("Search");
                v.c.fill([left, y, room, TALL], [settings.radius(6.); 4], settings.role("surface_variant"));
                v.c.border([left, y, room, TALL], [settings.radius(6.); 4], 2., settings.role("primary"));
                let ink = settings.role("on_surface");
                let used = if open.query.is_empty() { v.text(hint, (FONT_BODY, 400), left + SPACE_SM, y + TALL / 2., room, style::alpha(ink, 0.6)); 0. }
                    else { v.text(&open.query, (FONT_BODY, 400), left + SPACE_SM, y + TALL / 2., room - 2. * SPACE_SM, ink) };
                v.c.fill([left + SPACE_SM + used, y + TALL / 2. - 9., 1.25, 18.], [0.; 4], settings.role("primary"));
                y += TALL + SPACE_SM;
                let items = open.items();
                let area = [left, y, room, card[1] + tall - SPACE_SM - y];
                let each = |item: &Item| if item.note.is_empty() { TALL } else { 44. };
                let full: f64 = items.iter().map(|i| each(i) + SPACE_XS).sum();
                if items.is_empty() { v.text(tr("settings.window.no-results"), (FONT_BODY, 400), left + SPACE_SM, y + TALL / 2., room, settings.role("on_surface_variant")); }
                let limit = v.scroll(area, open.scroll, full > area[3], |v, x, mut y, w| {
                    for (i, item) in items.iter().enumerate() {
                        let tall = each(item);
                        // Long lists, such as the glyphs, are only laid out where they show.
                        if y + tall > area[1] && y < area[1] + area[3] {
                            self.choice(v, [x, y, w, tall], item, i == open.selected, item.value == *chosen, act(Act::Pick(item.value.clone())));
                        }
                        y += tall + SPACE_XS;
                    }
                    y
                });
                self.limits.borrow_mut()[2] = limit;
            }
            Ask::Color { hsv, .. } => {
                let (wide, tall) = (300., 336.);
                card = [(w - wide) / 2., ((h - tall) / 2.).max(0.), wide, tall];
                frame(v, card);
                let (left, room) = (card[0] + SPACE_SM, wide - 2. * SPACE_SM);
                let y = self.header(v, [left, card[1] + SPACE_SM, room], tr("settings.dialogs.color-picker.title"), None);
                let area = [left, y, room, 180.];
                v.c.gradient(area, [0.; 4], false, &[(0., 0xffff_ffff), (1., rgb([hsv[0], 1., 1.]))]);
                v.c.gradient(area, [0.; 4], true, &[(0., 0), (1., 0xff00_0000)]);
                let dot = [left + hsv[1] * room - 7., y + (1. - hsv[2]) * 180. - 7., 14., 14.];
                v.c.fill(dot, [7.; 4], rgb(*hsv));
                v.c.border(dot, [7.; 4], 2., 0xffff_ffff);
                v.hits.push(super::super::bar::hit(area, act(Act::Tint(area, false))));
                let bar = [left, y + 180. + SPACE_SM, room, 18.];
                let stops: Vec<_> = (0..=6).map(|i| (f64::from(i) / 6., rgb([f64::from(i % 6) / 6., 1., 1.]))).collect();
                v.c.gradient(bar, [settings.radius(6.); 4], false, &stops);
                v.c.border([left + hsv[0] * room - 3., bar[1] - 2., 6., 22.], [3.; 4], 2., 0xffff_ffff);
                v.hits.push(super::super::bar::hit(bar, act(Act::Tint(bar, true))));
                let line = bar[1] + 18. + SPACE_SM;
                let color = rgb(*hsv);
                v.c.fill([left, line, TALL, TALL], [settings.radius(6.); 4], color);
                let hex = format!("#{:06x}", color & 0xff_ffff);
                self.input(v, "color", [left + TALL + SPACE_SM, line, 110., TALL], &hex, "", FONT_BODY, Rc::new(|t: &str| Act::Hex(t.into())));
                let label = tr("common.actions.apply");
                let button = v.wide("", label);
                v.wide_button([left + room - button, line, button, TALL], "", label, Variant::Primary, act(Act::Pick(hex)));
            }
            Ask::Sheet(sheet) => card = self.sheet(v, sheet, open, w, h, &frame),
        }
        v.hits.push(super::super::bar::hit(card, act(Act::Nothing)));
        v.hits.push(super::super::bar::hit([0., 0., w, h], act(Act::Dismiss)));
    }

    /// A popup's title and close button. Returns where its contents start.
    fn header(&self, v: &mut View, [x, y, w]: [f64; 3], title: &str, trash: Option<Act>) -> f64 {
        v.button([x + w - SMALL, y, SMALL, SMALL], "close", "", Variant::Default, act(Act::Dismiss));
        let mut room = w - SMALL - SPACE_SM;
        if let Some(trash) = trash {
            room -= SMALL + SPACE_SM;
            let sure = self.confirm.as_deref() == Some("trash");
            v.button([x + room + SPACE_SM, y, SMALL, SMALL], if sure { "check" } else { "trash" }, "", Variant::Destructive, act(Act::Confirm("trash".into(), Rc::new(trash))));
        }
        v.text(title, (FONT_BODY, 700), x, y + SMALL / 2., room, v.settings.role("on_surface"));
        y + SMALL + SPACE_SM
    }

    fn choice(&self, v: &mut View, rect @ [x, y, w, h]: Rect, item: &Item, selected: bool, chosen: bool, action: Action) {
        let settings = v.settings;
        let hot = v.over(rect);
        let round = [settings.radius(3.); 4];
        if hot || selected { v.c.fill(rect, round, settings.role(if hot { "hover" } else { "primary" })); }
        else if chosen { v.c.fill(rect, round, style::alpha(settings.role("primary"), 0.16)); }
        let ink = settings.role(if hot { "on_hover" } else if selected { "on_primary" } else { "on_surface" });
        let mut left = x + SPACE_SM;
        if !item.glyph.is_empty() {
            v.c.glyph(style::glyph(&item.glyph), 16., left + 8., y + h / 2., ink);
            left += 16. + SPACE_SM;
        }
        if let [color] = item.swatches[..] {
            v.c.fill([left, y + h / 2. - 7., 14., 14.], [7.; 4], color);
            v.c.border([left, y + h / 2. - 7., 14., 14.], [7.; 4], 1.5, settings.role("outline"));
            left += 14. + SPACE_SM;
        }
        let mut right = x + w - SPACE_SM;
        if item.swatches.len() > 1 {
            for color in item.swatches.iter().rev() {
                right -= 18.;
                v.c.fill([right, y + h / 2. - 8., 18., 16.], [0.; 4], *color);
            }
            right -= SPACE_SM;
        }
        if item.note.is_empty() {
            v.text(&item.label, (FONT_BODY, 400), left, y + h / 2., right - left, ink);
        } else {
            v.text(&item.label, (FONT_BODY, 700), left, y + h / 2. - 9., right - left, ink);
            v.text(&item.note, (FONT_CAPTION, 400), left, y + h / 2. + 10., right - left, style::alpha(ink, 0.75));
        }
        v.hits.push(super::super::bar::hit(rect, action));
    }

    fn sheet(&self, v: &mut View, sheet: &Sheet, open: &Open, w: f64, h: f64, frame: &dyn Fn(&View, Rect)) -> Rect {
        let draft = self.store.draft.as_ref();
        let (title, trash) = match sheet {
            Sheet::Widget(id) => (catalog::widget(&self.store, id).0, None),
            Sheet::Group => (tr("settings.entities.widget.group.title").into(), None),
            Sheet::Export => (tr("settings.export-config.title").into(), None),
            Sheet::Entry(control) => (draft.map(|d| super::controls::summary(control, &(d.table.get("name").map(store::text).unwrap_or_default(), d.table.clone()))).unwrap_or_default(),
                draft.filter(|d| d.index.is_some()).map(|_| Act::Remove)),
        };
        let rows = match sheet {
            Sheet::Widget(id) => catalog::widget_rows(&self.store, id),
            Sheet::Group => groups(),
            Sheet::Entry(control) => entry(control, draft.is_some_and(|d| d.index.is_none())),
            Sheet::Export => vec![],
        };
        let adding = draft.is_some_and(|d| d.index.is_none()) && matches!(sheet, Sheet::Entry(_));
        let foot = if adding { TALL + SPACE_SM } else { 0. };
        let body = |v: &mut View, x: f64, mut y: f64, w: f64| {
            if let Sheet::Export = sheet {
                for (key, full) in [("merged-user", false), ("full-effective", true)] {
                    let label = tr("settings.export-config.export");
                    let button = v.wide("", label);
                    let note = v.c.block(v.font(FONT_CAPTION, 400), tr(&format!("settings.export-config.{key}-description")), w - button - SPACE_MD, 5);
                    let line = v.height(FONT_BODY);
                    v.text(tr(&format!("settings.export-config.{key}-title")), (FONT_BODY, 700), x, y + line / 2., w - button, v.settings.role("on_surface"));
                    v.c.write(&note, x, y + line + SPACE_XS, v.settings.role("on_surface_variant"));
                    v.wide_button([x + w - button, y, button, TALL], "", label, Variant::Default, act(Act::Export(full)));
                    y += line + SPACE_XS + note.h + SPACE_MD;
                }
                return y;
            }
            if let Sheet::Widget(id) = sheet { y = self.widget_tools(v, id, x, y, w); }
            let widget = matches!(sheet, Sheet::Widget(_));
            let (mut last, mut open) = ("", true);
            for row in rows.iter().filter(|r| r.visible(&self.store) && (!r.advanced || self.store.on("shell.settings_show_advanced")) && !(widget && self.changed_only && !self.changed(r))) {
                if row.group != last && !row.group.is_empty() {
                    y += SPACE_SM;
                    if !last.is_empty() { v.rule([x, y, w, 1.]); y += 1. + SPACE_XS; }
                    let height = v.height(FONT_CAPTION);
                    v.text(tr(&format!("settings.entities.widget.settings.groups.{}", row.group)), (FONT_CAPTION, 700), x, y + height / 2., w, v.settings.role("secondary"));
                    // One row for each gesture, and seldom needed.
                    open = row.group != "actions" || self.flipped.contains(&format!("{}|actions", self.page));
                    if row.group == "actions" {
                        v.c.glyph(style::glyph(if open { "chevron-up" } else { "chevron-down" }), FONT_BODY, x + w - FONT_BODY / 2., y + height / 2., v.settings.role("on_surface_variant"));
                        v.hits.push(super::super::bar::hit([x, y - SPACE_XS, w, height + 2. * SPACE_XS], act(Act::Group("actions".into(), false))));
                    }
                    y += height + SPACE_XS;
                    last = &row.group;
                }
                if open { y = self.row(v, row, x, y, w) + if widget { SPACE_XS } else { SPACE_SM }; }
            }
            if let Sheet::Widget(id) = sheet { y = self.widget_reset(v, id, x, y, w); }
            y
        };
        // As tall as its contents, up to the window's height.
        let wide = if matches!(sheet, Sheet::Export) { 560. } else { (w * 0.75).clamp(640., 820.) }.min(w - 48.);
        let (pad, room) = (12. + SPACE_SM, wide - 2. * (12. + SPACE_SM));
        let (mut natural, mut unused) = (0., vec![]);
        v.c.clip([0.; 4], [0.; 4], || natural = body(&mut View { c: v.c, settings: v.settings, pointer: None, hits: &mut unused }, 0., 0., room));
        let around = 2. * pad + SMALL + SPACE_SM + foot;
        let tall = (natural + around).min(h - 48.);
        let card = [(w - wide) / 2., (h - tall) / 2., wide, tall];
        v.c.fill([0., 0., w, h], [0.; 4], style::alpha(v.settings.role("shadow"), 0.38));
        frame(v, card);
        let left = card[0] + pad;
        let y = self.header(v, [left, card[1] + pad, room], &title, trash);
        let area = [left, y, room, tall - around];
        let limit = v.scroll(area, open.scroll, natural > area[3] + 0.5, body);
        self.limits.borrow_mut()[2] = limit;
        if adding {
            let label = tr("settings.entities.widget.instance.create-save");
            let button = v.wide("", label);
            v.wide_button([left + room - button, card[1] + tall - pad - TALL, button, TALL], "", label, Variant::Primary, act(Act::Add));
        }
        card
    }
}

fn plain(key: &str, title: &str, control: Control, when: &str) -> Row {
    Row::new(vec!["#".into(), key.into()], tr(title), control, when)
}

/// The settings of an entry in a list.
fn entry(control: &Control, new: bool) -> Vec<Row> {
    let command = |hint: &str| Control::Text { hint: tr(hint).into(), kind: Kind::Command };
    let line = |hint: &str| Control::Text { hint: tr(hint).into(), kind: Kind::Plain };
    let number = |max: f64| Control::Number { min: 0., max, hint: "0".into() };
    let pick = |prefix: &str, ids: &[(&str, &str)]| Control::Pick { options: ids.iter().map(|(id, key)| (Value::from(*id), { let key = format!("{prefix}.{key}"); let text = tr(&key); if text == key { id.replace('_', " ") } else { text.into() } })).collect(), joined: false };
    match control {
        Control::Session => {
            let mut custom = pick("session.actions", &[("lock", "lock"), ("logout", "logout"), ("suspend", "suspend"), ("lock_and_suspend", "lock-and-suspend"), ("reboot", "reboot"), ("shutdown", "shutdown"), ("command", "command")]);
            if let Control::Pick { options, .. } = &mut custom && let Some(last) = options.last_mut() { last.1 = tr("common.states.custom").into(); }
            let mut rows = vec![
                plain("action", "settings.session-actions.kind-section-label", custom, ""),
                plain("command", "settings.session-actions.command-label", command("settings.session-actions.command-placeholder"), "!#.action=command"),
                plain("command", "settings.session-actions.command-label", command("settings.session-actions.command-required-placeholder"), "#.action=command"),
                plain("label", "settings.session-actions.label-field", line("settings.session-actions.label-placeholder"), ""),
                plain("glyph", "settings.session-actions.glyph-label", Control::Text { hint: String::new(), kind: Kind::Glyph }, ""),
                plain("shortcut", "settings.session-actions.shortcut-label", line("settings.controls.keybind.unset-placeholder"), ""),
                plain("countdown_seconds", "settings.session-actions.countdown-seconds-label", number(3600.), ""),
                plain("variant", "settings.session-actions.variant-label", pick("settings.session-actions.variant", &["default", "primary", "secondary", "destructive", "outline", "ghost"].map(|v| (v, v))), ""),
            ];
            rows[6].note = tr("settings.session-actions.countdown-seconds-description").into();
            rows
        }
        Control::Idle => {
            let mut rows = vec![
                plain("action", "settings.idle.behavior.kind-section-label", pick("settings.idle.behavior.kind", &[("lock", "lock"), ("screen_off", "screen-off"), ("suspend", "suspend"), ("lock_and_suspend", "lock-and-suspend"), ("command", "custom")]), ""),
                plain("timeout", "settings.idle.behavior.timeout-label", number(86400.), ""),
                plain("locked_timeout", "settings.idle.behavior.locked-timeout-label", number(86400.), "#.action=screen_off"),
                plain("command", "settings.idle.behavior.command-label", command("settings.idle.behavior.command-placeholder"), "#.action=command"),
                plain("resume_command", "settings.idle.behavior.resume-command-label", command("settings.idle.behavior.resume-command-placeholder"), ""),
            ];
            if new { rows.insert(1, plain("name", "settings.idle.behavior.name-label", line("settings.idle.behavior.name-placeholder"), "")); }
            rows
        }
        _ => {
            let urgencies = ["low", "normal", "critical"].map(|u| (u.into(), tr(&format!("settings.options.notification-urgency.{u}")).into()));
            let mut rows = vec![
                plain("match", "settings.notifications.filter.match-label", line("settings.notifications.filter.match-placeholder"), ""),
                plain("match_content", "settings.notifications.filter.match-content-label", line("settings.notifications.filter.match-content-placeholder"), ""),
                plain("allowed_urgencies", "settings.notifications.filter.allowed-urgencies-label", Control::Multi(urgencies.into()), ""),
            ];
            for (key, label) in [("show_toast", "show-toast"), ("save_history", "save-history"), ("play_sound", "play-sound"), ("bypass_dnd", "bypass-dnd"), ("allow_permanent", "allow-permanent")] {
                rows.push(plain(key, &format!("settings.notifications.filter.{label}"), Control::Toggle, ""));
            }
            rows.push(plain("override_duration", "settings.notifications.filter.override-duration", Control::Number { min: 0., max: 600_000., hint: "ms".into() }, ""));
            rows
        }
    }
}

/// The look of a capsule that holds several widgets.
fn groups() -> Vec<Row> {
    let none = Some(tr("settings.options.theme-role.default").to_string());
    let slider = |min: f64, max: f64, step: f64| Control::Slider { min, max, step, int: false, suffix: String::new() };
    let maybe = |max: i64| Control::Maybe { min: 0, max, fallback: vec!["#".into(), "padding".into()], unset: tr("common.states.auto").into() };
    let ends = ["start", "end"].map(|e| (Value::from(e), tr(&format!("settings.options.accordion-direction.{e}")).to_string()));
    [("fill", "fill", Control::Color(None), ""), ("foreground", "foreground", Control::Color(none.clone()), ""), ("border", "border", Control::Color(none), ""),
        ("border_width", "border-width", slider(0., 8., 0.5), "#.border"), ("radius", "radius", maybe(80), ""), ("opacity", "opacity", slider(0., 1., 0.05), ""),
        ("padding", "padding", slider(0., 40., 1.), ""), ("widget_spacing", "widget-spacing", maybe(80), ""), ("accordion", "accordion", Control::Toggle, ""),
        ("accordion_direction", "accordion-direction", Control::Pick { options: ends.into(), joined: true }, "#.accordion")]
        .into_iter().map(|(key, label, control, when)| {
            let mut row = plain(key, &format!("settings.entities.widget.group.{label}"), control, when);
            row.note = tr(&format!("settings.entities.widget.group.{label}-description")).into();
            row
        }).collect()
}

/// The settings a new entry starts with.
pub fn blank(control: &Control) -> toml::Table {
    let text = match control {
        Control::Session => "action='command'\nenabled=true\ncommand='notify-send \"Session action\"'\nlabel=''\nglyph=''\nshortcut=''\ncountdown_seconds=0.0\nvariant='default'",
        Control::Idle => "action='lock'\nenabled=true\ntimeout=600.0\nlocked_timeout=0.0\ncommand=''\nresume_command=''\nname=''",
        _ => "name='filter'\nenabled=true\nmatch=''\nmatch_content=''\nshow_toast=true\nsave_history=true\nplay_sound=true\nbypass_dnd=false\nallow_permanent=true\nallowed_urgencies=[]",
    };
    toml::from_str(text).expect("a new entry")
}

/// The look a new capsule starts with.
pub fn capsule(id: &str, members: &[String]) -> toml::Table {
    let mut table: toml::Table = toml::from_str("enabled=true\nfill='surface_variant'\nopacity=1.0\npadding=6.0\naccordion=false\naccordion_direction='end'").expect("a new capsule");
    table.insert("id".into(), id.into());
    table.insert("members".into(), members.to_vec().into());
    table
}

#[test]
fn colours_survive_the_picker_and_lists_can_be_searched() {
    for color in [0xff00_0000, 0xffff_ffff, 0xffff_8800, 0xff12_ab34, 0xffbd_93f9, 0xff33_33cc] { assert_eq!(rgb(hsv(color)), color, "{color:x}"); }
    let mut open = Open::new(Ask::Search { title: String::new(), items: vec![Item::new("a", "Fira Sans"), Item::new("b", "Sans Serif")], chosen: "b".into(), pick: Rc::new(|_| Act::Nothing), free: true });
    assert_eq!(open.selected, 1);
    open.query = "sans".into();
    assert_eq!(open.items().iter().map(|i| i.label.as_str()).collect::<Vec<_>>(), ["Sans Serif", "Fira Sans", "sans"]);
    for control in [Control::Session, Control::Idle, Control::Filters] {
        let table = blank(&control);
        for row in entry(&control, true) {
            assert!(!row.title.starts_with("settings."), "{}", row.title);
            assert!(table.contains_key(&row.path[1]) || row.path[1] == "override_duration", "{}", row.path[1]);
        }
    }
    assert!(groups().iter().all(|r| !r.title.starts_with("settings.") && !r.note.starts_with("settings.")));
}
