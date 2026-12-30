//! The shelf beside the overview: the scratchpads, the windows put away, a search, and new scratchpads.
//!
//! The compositor says when the overview is open and where the shelf goes. It keeps the arrow keys for the
//! workspaces until something is typed or the shelf is picked, and shows what the search finds there.
use super::*;
use draw::{Icon, Rect};
use pads::Pad;
use preferences::{Recording, caps_width, draw_caps};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind};
use std::cell::{Cell, RefCell};
use style::{FONT_BODY, FONT_CAPTION, FONT_MINI, SPACE_MD, SPACE_SM, SPACE_XS};
use ui::Action;
use view::{Variant, View};

const FIELD: f64 = 36.;
const BUTTON: f64 = 32.;
const TOOL: f64 = 26.;
/// A card without a picture, and what is added for one.
const LINE: f64 = 52.;
const PICTURE: f64 = 116.;
const ROW: f64 = 44.;
/// The least width of a column of cards.
const COLUMN: f64 = 230.;
const SLOTS: usize = 9;

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Show(usize),
    Edit(usize),
    Shut(u64),
    Remove(String),
    Keep(usize),
    Release(usize),
    Add,
    Fix(String),
    Back,
    Pick(Pick),
    Record(String),
    StopRecording,
    Search,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Window(u64),
    App(usize),
}

#[derive(Default, PartialEq)]
enum Mode {
    #[default]
    Pads,
    Add,
    /** Choosing the window that is really this scratchpad's. */
    Fix(String),
}

/// A scratchpad, or a window in one of the numbered slots.
struct Entry {
    name: String,
    slot: Option<usize>,
    app_id: String,
    title: String,
    id: Option<u64>,
    app: Option<usize>,
    keys: Vec<String>,
    visible: bool,
    starting: bool,
    unmatched: bool,
}

struct Choice {
    pick: Pick,
    name: String,
    note: String,
    app: Option<usize>,
}

#[derive(Default)]
pub struct Shelf {
    entries: Vec<Entry>,
    /// From the configuration: the scratchpads and their keys.
    configured: Vec<(String, toml::Value)>,
    keys: Vec<(String, String)>,
    mode: Mode,
    query: String,
    /// Among what is listed, and after it the windows a search found.
    chosen: usize,
    scroll: f64,
    long: Cell<f64>,
    tops: RefCell<Vec<(f64, f64)>>,
    /// Removed when asked a second time.
    armed: Option<String>,
    pub recording: Option<(String, Recording)>,
    /// The one just made, which still wants a key.
    fresh: Option<String>,
    /// Whether it is good news, and the news.
    note: Option<(bool, String)>,
    /// The windows there were pictures asked for.
    asked: Vec<u64>,
}

fn overview(state: &Value) -> Option<&Value> {
    state.get("overview").filter(|o| o.is_object())
}

fn id(window: &Value) -> Option<u64> {
    window["id"].as_u64()
}

fn name_of(app: Option<&App>, app_id: &str) -> String {
    app.map_or(app_id, |a| &a.name).into()
}

impl Shelf {
    fn update(&mut self, state: &Value, apps: &[App]) {
        self.entries = state["scratchpads"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|pad| {
                let word = |key: &str| pad[key].as_str().unwrap_or_default().to_string();
                let (name, app_id) = (word("name"), word("app_id"));
                let slot = pad["slot"].as_u64().map(|n| n as usize);
                let command: Vec<String> = self
                    .configured
                    .iter()
                    .filter(|_| slot.is_none())
                    .find(|(n, _)| *n == name)
                    .and_then(|(_, pad)| pad.get("command")?.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect();
                let app = pads::app_of(apps, &app_id, &command);
                Entry {
                    keys: self
                        .keys
                        .iter()
                        .filter(|(_, n)| slot.is_none() && *n == name)
                        .map(|(key, _)| key.clone())
                        .collect(),
                    name: if slot.is_some() {
                        name_of(app.map(|i| &apps[i]), &app_id)
                    } else {
                        name
                    },
                    title: word("title"),
                    id: id(pad),
                    visible: pad["visible"] == true,
                    starting: pad["starting"] == true,
                    unmatched: pad["unmatched"] == true,
                    slot,
                    app_id,
                    app,
                }
            })
            .collect();
    }

    fn read(&mut self) {
        if let Ok(editor) = crate::config::editor::Editor::open() {
            self.configured = pads::configured(&editor.document);
        }
        if let Ok(editor) = crate::config::shortcuts::Editor::open() {
            self.keys = editor.scratchpads;
        }
    }

    /// The scratchpads the search leaves, by their place in `entries`.
    fn found(&self) -> Vec<usize> {
        let fits = |e: &Entry| {
            self.query.trim().is_empty()
                || pads::fit(&self.query, &[&e.name, &e.title, &e.app_id]).is_some()
        };
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| fits(e))
            .map(|(i, _)| i)
            .collect()
    }

    /// The windows on the workspaces the search finds.
    fn windows(&self, state: &Value, apps: &[App]) -> Vec<(u64, u8)> {
        if self.query.trim().is_empty() {
            return vec![];
        }
        pads::windows(state)
            .filter_map(|w| {
                let app_id = w["app_id"].as_str().unwrap_or_default();
                let name = name_of(App::for_window(apps, app_id).map(|i| &apps[i]), app_id);
                Some((
                    id(w)?,
                    pads::fit(
                        &self.query,
                        &[&name, w["title"].as_str().unwrap_or_default(), app_id],
                    )?,
                ))
            })
            .collect()
    }

    /// What there is to choose from for a new scratchpad: the open windows, then the applications.
    fn choices(&self, state: &Value, apps: &[App]) -> Vec<Choice> {
        let fits = |texts: &[&str]| {
            if self.query.trim().is_empty() {
                Some(0)
            } else {
                pads::fit(&self.query, texts)
            }
        };
        let mut found: Vec<(u8, Choice)> = pads::windows(state)
            .filter_map(|w| {
                let app_id = w["app_id"].as_str().unwrap_or_default();
                let app = App::for_window(apps, app_id);
                let (name, note) = (
                    name_of(app.map(|i| &apps[i]), app_id),
                    w["title"].as_str().unwrap_or_default().to_string(),
                );
                Some((
                    fits(&[&name, &note, app_id])?,
                    Choice {
                        pick: Pick::Window(id(w)?),
                        name,
                        note,
                        app,
                    },
                ))
            })
            .collect();
        // The one that was just started is the newest.
        found.sort_by_key(|(how, choice)| {
            (
                *how,
                if let (Pick::Window(id), Mode::Fix(_)) = (&choice.pick, &self.mode) {
                    u64::MAX - id
                } else {
                    0
                },
            )
        });
        if self.mode == Mode::Add {
            let mut more: Vec<_> = apps
                .iter()
                .enumerate()
                .filter(|(_, app)| !app.is_shell())
                .filter_map(|(i, app)| {
                    Some((
                        fits(&[&app.name, &app.subtitle, &app.id])?,
                        Choice {
                            pick: Pick::App(i),
                            name: app.name.clone(),
                            note: app.subtitle.clone(),
                            app: Some(i),
                        },
                    ))
                })
                .collect();
            more.sort_by_key(|(how, _)| *how);
            found.append(&mut more);
        }
        found.into_iter().map(|(_, choice)| choice).collect()
    }

    pub fn draw(
        &self,
        v: &mut View,
        (w, h): (f64, f64),
        opened: f64,
        state: &Value,
        apps: &[App],
        pictures: &[(u64, Icon)],
    ) {
        let settings = v.settings;
        let Some(place) = overview(state) else { return };
        let edge = place["edge"].as_str().unwrap_or_default();
        let sideways = matches!(edge, "top" | "bottom");
        let off = 24. * (1. - opened);
        let (dx, dy) = match edge {
            "left" => (-off, 0.),
            "top" => (0., -off),
            "bottom" => (0., off),
            _ => (off, 0.),
        };
        let c = v.c;
        c.transition(opened, || {
            c.shift(dx, dy, || {
                let round = [settings.radius(14.); 4];
                let active = place["focused"] == true || !self.query.is_empty();
                c.fill([0., 0., w, h], round, settings.role("surface"));
                c.border(
                    [0., 0., w, h],
                    round,
                    1.,
                    style::alpha(
                        settings.role(if active { "primary" } else { "outline" }),
                        0.7,
                    ),
                );
                if place["dragging"].is_u64() {
                    return self.target(v, [0., 0., w, h], place["over"] == true);
                }
                let [x, y, w, h] = [SPACE_MD, SPACE_MD, w - 2. * SPACE_MD, h - 2. * SPACE_MD];
                // Along the top or bottom the controls go beside the cards, not above and below them.
                let side = if sideways {
                    (w * 0.3).clamp(150., 260.)
                } else {
                    w
                };
                let hint = match &self.mode {
                    Mode::Pads if self.query.is_empty() => "Search windows and scratchpads",
                    Mode::Pads => "",
                    Mode::Add => "Find an app or a window",
                    Mode::Fix(_) => "Find its window",
                };
                v.field([x, y, side, FIELD], &self.query, hint, 1., active);
                v.hits
                    .push(bar::hit([x, y, side, FIELD], Action::Shelf(Act::Search)));
                let foot = if sideways {
                    y + FIELD + SPACE_SM
                } else {
                    y + h - BUTTON
                };
                let (glyph, label, act) = if self.mode == Mode::Pads {
                    ("plus", "Add an app", Act::Add)
                } else {
                    ("arrow-left", "Back", Act::Back)
                };
                v.button(
                    [x, foot, side, BUTTON],
                    glyph,
                    label,
                    Variant::Default,
                    Action::Shelf(act),
                );
                let mut bottom = if sideways { y + h } else { foot - SPACE_SM };
                if let Some((good, text)) = &self.note {
                    let block = c.block(v.font(FONT_CAPTION, 400), text, side, 5);
                    let top = if sideways {
                        foot + BUTTON + SPACE_SM
                    } else {
                        bottom - block.h
                    };
                    c.write(
                        &block,
                        x,
                        top,
                        settings.role(if *good { "primary" } else { "error" }),
                    );
                    if !sideways {
                        bottom = top - SPACE_SM;
                    }
                }
                let area = if sideways {
                    [x + side + SPACE_MD, y, w - side - SPACE_MD, h]
                } else {
                    [x, y + FIELD + SPACE_SM, w, bottom - y - FIELD - SPACE_SM]
                };
                self.tops.borrow_mut().clear();
                let limit = v.scroll(
                    area,
                    self.scroll.min(self.long.get()),
                    self.long.get() > 0.,
                    |v, x, y, w| {
                        if self.mode == Mode::Pads {
                            self.cards(v, [x, y, w], (area, sideways), active, apps, pictures)
                        } else {
                            self.list(v, [x, y, w], area, state, apps)
                        }
                    },
                );
                self.long.set(limit);
            })
        });
    }

    /// The whole shelf while a window is dragged about.
    fn target(&self, v: &mut View, [x, y, w, h]: Rect, over: bool) {
        let full = self.entries.iter().filter(|e| e.slot.is_some()).count() >= SLOTS;
        let ink = v.settings.role(if full { "error" } else { "primary" });
        let round = [v.settings.radius(14.); 4];
        if over {
            v.c.fill([x, y, w, h], round, style::alpha(ink, 0.14));
        }
        v.c.border(
            [x, y, w, h],
            round,
            2.,
            style::alpha(ink, if over { 1. } else { 0.5 }),
        );
        if full {
            v.blank(
                [x, y, w, h],
                "alert-triangle",
                "No room left",
                "All nine places are taken. Put a window back first.",
            );
        } else {
            v.blank(
                [x, y, w, h],
                "stack-push",
                "Drop it here",
                "The window goes on the shelf, and you can slide it in when you need it.",
            );
        }
    }

    fn cards(
        &self,
        v: &mut View,
        [x, y, w]: [f64; 3],
        (area, sideways): (Rect, bool),
        active: bool,
        apps: &[App],
        pictures: &[(u64, Icon)],
    ) -> f64 {
        let found = self.found();
        if found.is_empty() {
            if self.query.is_empty() {
                v.blank(area, "stack-2", "No scratchpads yet", "Add an app, or drag a window here. It then slides in over whatever you're doing.");
            } else {
                v.blank(
                    area,
                    "search",
                    "Not a scratchpad",
                    "The windows it was found in are the ones still lit up.",
                );
            }
            return y;
        }
        let columns = ((w + SPACE_SM) / (COLUMN + SPACE_SM)).floor().max(1.);
        let wide = (w - (columns - 1.) * SPACE_SM) / columns;
        let columns = columns as usize;
        let mut top = y;
        for (n, row) in found.chunks(columns).enumerate() {
            let tall = |e: &Entry| {
                if sideways {
                    area[3].min(LINE + PICTURE + 24.)
                } else if e.id.is_some() {
                    LINE + PICTURE
                } else {
                    LINE
                }
            };
            let high = row
                .iter()
                .map(|i| tall(&self.entries[*i]))
                .fold(0., f64::max);
            for (column, i) in row.iter().enumerate() {
                self.tops.borrow_mut().push((top - y, high));
                let rect = [x + column as f64 * (wide + SPACE_SM), top, wide, high];
                self.card(
                    v,
                    rect,
                    *i,
                    active && n * columns + column == self.chosen,
                    apps,
                    pictures,
                );
            }
            top += high + SPACE_SM;
        }
        top - SPACE_SM
    }

    fn card(
        &self,
        v: &mut View,
        rect @ [x, y, w, h]: Rect,
        index: usize,
        chosen: bool,
        apps: &[App],
        pictures: &[(u64, Icon)],
    ) {
        let (c, settings, entry) = (v.c, v.settings, &self.entries[index]);
        let (hot, app) = (v.over(rect), entry.app.map(|i| &apps[i]));
        let face = v.slab(rect, chosen, hot);
        // Later ones lie on top, so the card itself comes last.
        let mut hits = std::mem::take(v.hits);
        let line = y + h - LINE;
        if h > LINE {
            let view = [
                x + SPACE_XS,
                y + SPACE_XS,
                w - 2. * SPACE_XS,
                h - LINE - SPACE_XS,
            ];
            let round = [settings.radius(7.); 4];
            c.fill(view, round, style::alpha(settings.role("surface"), 0.6));
            match entry.id.and_then(|id| pictures.iter().find(|p| p.0 == id)) {
                Some((_, picture)) => c.clip(view, round, || c.fitted(picture, view)),
                None => match app.and_then(App::icon) {
                    Some(icon) => c.picture(
                        icon,
                        (view[0] + view[2] / 2. - 24.).round(),
                        (view[1] + view[3] / 2. - 24.).round(),
                        48.,
                        0.6,
                    ),
                    None => {
                        c.glyph(
                            style::glyph("app-window"),
                            40.,
                            view[0] + view[2] / 2.,
                            view[1] + view[3] / 2.,
                            settings.role("on_surface_variant"),
                        );
                    }
                },
            }
        }
        const SIDE: f64 = 28.;
        let icon = [x + SPACE_SM, line + (LINE - SIDE) / 2.];
        match app.and_then(App::icon) {
            Some(picture) => c.picture(picture, icon[0].round(), icon[1].round(), SIDE, 1.),
            None => {
                c.glyph(
                    style::glyph("app-window"),
                    SIDE * 0.8,
                    icon[0] + SIDE / 2.,
                    icon[1] + SIDE / 2.,
                    settings.role("on_surface_variant"),
                );
            }
        }
        let recording = self
            .recording
            .as_ref()
            .is_some_and(|(name, _)| entry.slot.is_none() && *name == entry.name);
        let busy = hot || chosen;
        let left = icon[0] + SIDE + SPACE_SM;
        let mut right = x + w - SPACE_SM;
        // What can be done with it, over the picture when there is one.
        if busy && !recording {
            let mut tools = vec![];
            match entry.slot {
                Some(slot) => tools.extend([
                    ("pin", Act::Keep(slot), Variant::Default),
                    ("arrow-back-up", Act::Release(slot), Variant::Default),
                ]),
                None => {
                    let armed = self.armed.as_ref() == Some(&entry.name);
                    tools.extend([
                        (
                            "trash",
                            Act::Remove(entry.name.clone()),
                            if armed {
                                Variant::Destructive
                            } else {
                                Variant::Default
                            },
                        ),
                        ("pencil", Act::Edit(index), Variant::Default),
                    ]);
                }
            }
            if let Some(id) = entry.id {
                tools.push(("x", Act::Shut(id), Variant::Default));
            }
            let above = h > LINE;
            let mut at = if above { x + w - SPACE_SM } else { right };
            for (glyph, act, variant) in tools.into_iter().rev() {
                at -= TOOL;
                v.tool(
                    [
                        at,
                        if above {
                            y + SPACE_SM
                        } else {
                            line + (LINE - TOOL) / 2.
                        },
                        TOOL,
                        TOOL,
                    ],
                    glyph,
                    FONT_BODY,
                    "",
                    if variant == Variant::Default { Variant::Outline } else { variant },
                    Some(Action::Shelf(act)),
                );
                at -= SPACE_XS;
            }
            if !above {
                right = at;
            }
        }
        let roomy = h > LINE || !busy;
        if recording {
            let label = "Press the keys";
            let wide = v.button_width("keyboard", label);
            right -= wide;
            v.button(
                [right, line + (LINE - TOOL) / 2., wide, TOOL],
                "keyboard",
                label,
                Variant::Primary,
                Action::Shelf(Act::StopRecording),
            );
            right -= SPACE_SM;
        } else if entry.slot.is_none() && roomy {
            if let Some(key) = entry.keys.first() {
                right -= caps_width(v, key);
                draw_caps(v, key, right, line + LINE / 2., false);
                right -= SPACE_SM;
            } else if busy || self.fresh.as_ref() == Some(&entry.name) {
                let wide = v.button_width("keyboard", "Set a key");
                right -= wide;
                v.button(
                    [right, line + (LINE - TOOL) / 2., wide, TOOL],
                    "keyboard",
                    "Set a key",
                    Variant::Default,
                    Action::Shelf(Act::Record(entry.name.clone())),
                );
                right -= SPACE_SM;
            }
        }
        // Windows of one app are told apart by their titles.
        let temporary = format!(
            "Temporary · {}",
            if entry.title.is_empty() {
                "hidden"
            } else {
                &entry.title
            }
        );
        let (state, ink) = match entry {
            Entry {
                unmatched: true, ..
            } => ("No new window came. Pick one", "error"),
            Entry { starting: true, .. } => ("Starting…", "primary"),
            Entry {
                slot: Some(_),
                visible: true,
                ..
            } => ("Temporary · open", "primary"),
            Entry { slot: Some(_), .. } => (temporary.as_str(), "on_surface_variant"),
            Entry { visible: true, .. } => ("Open", "primary"),
            Entry { id: Some(_), .. } => ("Hidden", "on_surface_variant"),
            _ => ("Not running", "on_surface_variant"),
        };
        v.text(
            &entry.name,
            (FONT_BODY, 600),
            left,
            line + LINE / 2. - 9.,
            right - left,
            face,
        );
        v.text(
            state,
            (FONT_MINI, 400),
            left,
            line + LINE / 2. + 9.,
            right - left,
            if chosen && ink == "on_surface_variant" { face } else { settings.role(ink) },
        );
        if entry.unmatched {
            v.hits.push(bar::hit(
                [left, line + LINE / 2., right - left, LINE / 2.],
                Action::Shelf(Act::Fix(entry.name.clone())),
            ));
        }
        v.hits.push(bar::hit(rect, Action::Shelf(Act::Show(index))));
        hits.append(v.hits);
        *v.hits = hits;
    }

    fn list(
        &self,
        v: &mut View,
        [x, y, w]: [f64; 3],
        area: Rect,
        state: &Value,
        apps: &[App],
    ) -> f64 {
        let settings = v.settings;
        let choices = self.choices(state, apps);
        if choices.is_empty() {
            let text = if self.query.is_empty() {
                "No windows are open. Start the app, then pick its window here."
            } else {
                "Nothing has that name."
            };
            v.blank(area, "search", "Nothing found", text);
            return y;
        }
        let columns = ((w + SPACE_SM) / (COLUMN + SPACE_SM)).floor().max(1.);
        let wide = (w - (columns - 1.) * SPACE_SM) / columns;
        let mut at = (0., y);
        let mut before = None;
        for (i, choice) in choices.iter().enumerate() {
            let window = matches!(choice.pick, Pick::Window(_));
            if before != Some(window) {
                if at.0 > 0. {
                    at = (0., at.1 + ROW);
                }
                v.text(
                    if window { "Open windows" } else { "Apps" },
                    (FONT_CAPTION, 700),
                    x + SPACE_XS,
                    at.1 + 12.,
                    w,
                    settings.role("on_surface_variant"),
                );
                at.1 += 26.;
                before = Some(window);
            }
            let rect = [x + at.0 * (wide + SPACE_SM), at.1, wide, ROW];
            self.tops.borrow_mut().push((at.1 - y, ROW));
            // Only what shows needs its icon.
            if at.1 + ROW > area[1] && at.1 < area[1] + area[3] {
                let chosen = i == self.chosen;
                let (ink, tint) = v.pick(rect, chosen, v.over(rect));
                let icon = [rect[0] + SPACE_SM, at.1 + (ROW - 26.) / 2.];
                match choice.app.and_then(|i| apps[i].icon()) {
                    Some(picture) => {
                        v.c.picture(picture, icon[0].round(), icon[1].round(), 26., 1.)
                    }
                    None => {
                        v.c.glyph(
                            style::glyph("app-window"),
                            22.,
                            icon[0] + 13.,
                            icon[1] + 13.,
                            tint,
                        );
                    }
                }
                let (left, room) = (icon[0] + 26. + SPACE_SM, wide - 26. - 3. * SPACE_SM);
                let shift = if choice.note.is_empty() { 0. } else { 8. };
                v.text(
                    &choice.name,
                    (FONT_BODY, 500),
                    left,
                    at.1 + ROW / 2. - shift,
                    room,
                    ink,
                );
                v.text(
                    &choice.note,
                    (FONT_MINI, 400),
                    left,
                    at.1 + ROW / 2. + 9.,
                    room,
                    if chosen { ink } else { settings.role("on_surface_variant") },
                );
                v.hits.push(bar::hit(
                    rect,
                    Action::Shelf(Act::Pick(choice.pick.clone())),
                ));
            }
            at = if at.0 + 1. < columns {
                (at.0 + 1., at.1)
            } else {
                (0., at.1 + ROW)
            };
        }
        if at.0 > 0. { at.1 + ROW } else { at.1 }
    }

    /// Scrolls to what the keyboard is on.
    fn reveal(&mut self, height: f64) {
        if let Some((top, high)) = self.tops.borrow().get(self.chosen) {
            let low = (top + high - height).max(0.).min(*top);
            self.scroll = self.scroll.clamp(low, *top);
        }
    }
}

impl Shell {
    /// Follows the overview: puts the shelf where it goes, or takes it away.
    pub fn shelf_update(&mut self) {
        let Some(place) = overview(&self.snapshot).cloned() else {
            if self.surfaces.iter().any(|s| s.kind == Kind::Shelf) {
                self.surfaces.retain(|s| s.kind != Kind::Shelf);
                self.shelf = Shelf::default();
                self.thumbs.clear();
                self.trim_pool();
            }
            return;
        };
        let name = place["output"].as_str().unwrap_or_default().to_string();
        let open = self
            .surfaces
            .iter()
            .any(|s| s.kind == Kind::Shelf && output_name(&self.outputs, &s.output) == name);
        if !open {
            let Some(output) = self
                .outputs
                .outputs()
                .find(|o| output_name(&self.outputs, o) == name)
            else {
                return;
            };
            self.surfaces.retain(|s| s.kind != Kind::Shelf);
            self.shelf = Shelf::default();
            self.shelf.read();
            self.add(output, Kind::Shelf);
        }
        self.shelf.update(&self.snapshot, &self.apps);
        let new: Vec<u64> = self
            .shelf
            .entries
            .iter()
            .filter_map(|e| e.id)
            .filter(|id| !self.shelf.asked.contains(id))
            .collect();
        if !new.is_empty() {
            self.shelf.asked.extend(&new);
            self.want_thumbs(&new);
        }
        let of = |key: &str| place[key].as_i64().unwrap_or_default() as i32;
        if let Some(s) = self.surfaces.iter_mut().find(|s| s.kind == Kind::Shelf) {
            s.layer
                .set_size(of("w").max(1) as u32, of("h").max(1) as u32);
            s.layer.set_margin(of("y"), 0, 0, of("x"));
            s.layer.commit();
            s.dirty = true;
        }
    }

    pub fn shelf_open(&self) -> bool {
        self.surfaces.iter().any(|s| s.kind == Kind::Shelf)
    }

    fn shelf_dirty(&mut self) {
        if let Some(s) = self.surfaces.iter_mut().find(|s| s.kind == Kind::Shelf) {
            s.dirty = true;
        }
    }

    /// Shows what a search finds among the windows, and picks the best of everything found.
    fn shelf_search(&mut self, best: bool) {
        let shelf = &mut self.shelf;
        if shelf.mode != Mode::Pads || shelf.query.trim().is_empty() {
            if best {
                shelf.chosen = 0;
            }
            self.control.action(json!({"cmd":"overview-matches"}));
            return;
        }
        let (cards, windows) = (shelf.found(), shelf.windows(&self.snapshot, &self.apps));
        if best {
            let fits = cards
                .iter()
                .map(|i| {
                    let e = &shelf.entries[*i];
                    pads::fit(&shelf.query, &[&e.name, &e.title, &e.app_id]).unwrap_or(u8::MAX)
                })
                .chain(windows.iter().map(|w| w.1));
            shelf.chosen = fits
                .enumerate()
                .min_by_key(|(_, how)| *how)
                .map_or(0, |(i, _)| i);
        }
        let selected = shelf
            .chosen
            .checked_sub(cards.len())
            .and_then(|i| windows.get(i))
            .map(|w| w.0);
        self.control.action(json!({"cmd":"overview-matches","windows":windows.iter().map(|w| w.0).collect::<Vec<_>>(),"selected":selected}));
    }

    fn shelf_mode(&mut self, mode: Mode) {
        if mode == Mode::Add {
            self.apps = App::reload(std::mem::take(&mut self.apps));
            self.shelf.update(&self.snapshot, &self.apps);
        }
        let shelf = &mut self.shelf;
        (
            shelf.mode,
            shelf.query,
            shelf.chosen,
            shelf.scroll,
            shelf.armed,
            shelf.note,
        ) = (mode, String::new(), 0, 0., None, None);
        self.control
            .action(json!({"cmd":"overview-focus","shelf":true}));
        self.shelf_search(true);
        self.shelf_dirty();
    }

    pub fn shelf_key(&mut self, key: xkb::Keysym, text: &str, code: xkb::Keycode) {
        use xkb::Keysym as K;
        self.shelf_dirty();
        if let Some((name, recording)) = &self.shelf.recording {
            let name = name.clone();
            if key == K::Escape {
                self.shelf.recording = None;
            } else if recording.active
                && let Some(chord) = self
                    .keys
                    .as_ref()
                    .and_then(|keys| preferences::chord(keys, code))
            {
                self.shelf_keyed(&name, chord);
            }
            return;
        }
        let place = overview(&self.snapshot).cloned().unwrap_or_default();
        let (edge, height) = (
            place["edge"].as_str().unwrap_or_default(),
            place["h"].as_f64().unwrap_or_default(),
        );
        let sideways = matches!(edge, "top" | "bottom");
        let shelf = &mut self.shelf;
        let searching = shelf.mode == Mode::Pads && !shelf.query.trim().is_empty();
        // Away from the shelf's side of the screen are the workspaces.
        let away = matches!(
            (edge, key),
            ("right", K::Left) | ("left", K::Right) | ("top", K::Down) | ("bottom", K::Up)
        );
        let by = match key {
            K::Up | K::ISO_Left_Tab => -1,
            K::Down | K::Tab => 1,
            K::Left if sideways => -1,
            K::Right if sideways => 1,
            _ => 0,
        };
        if away && shelf.mode == Mode::Pads && !searching {
            return self
                .control
                .action(json!({"cmd":"overview-focus","shelf":false}));
        }
        if by != 0 {
            let count = if shelf.mode == Mode::Pads {
                shelf.found().len() + shelf.windows(&self.snapshot, &self.apps).len()
            } else {
                shelf.choices(&self.snapshot, &self.apps).len()
            };
            if count > 0 {
                shelf.chosen = (shelf.chosen as isize + by).rem_euclid(count as isize) as usize;
            }
            // About the room the cards have, which is a little less for the controls.
            let room = if sideways {
                height - 2. * SPACE_MD
            } else {
                height - 2. * SPACE_MD - FIELD - BUTTON - 2. * SPACE_SM
            };
            shelf.reveal(room);
            (shelf.armed, shelf.note) = (None, None);
            return self.shelf_search(false);
        }
        match key {
            K::Escape if !shelf.query.is_empty() => {
                shelf.query.clear();
                shelf.scroll = 0.;
                self.shelf_search(true);
            }
            K::Escape if shelf.mode != Mode::Pads => self.shelf_mode(Mode::Pads),
            K::Escape => self.control.action(json!({"cmd":"close-overview"})),
            K::Return | K::KP_Enter => {
                let act = if shelf.mode == Mode::Pads {
                    let found = shelf.found();
                    match found.get(shelf.chosen) {
                        Some(i) => Some(Act::Show(*i)),
                        None => {
                            let window = shelf
                                .windows(&self.snapshot, &self.apps)
                                .get(shelf.chosen - found.len().min(shelf.chosen))
                                .map(|w| w.0);
                            if let Some(window) = window {
                                self.control.action(json!({"cmd":"close-overview"}));
                                self.control
                                    .action(json!({"cmd":"focus-window","id":window}));
                            }
                            None
                        }
                    }
                } else {
                    shelf
                        .choices(&self.snapshot, &self.apps)
                        .into_iter()
                        .nth(shelf.chosen)
                        .map(|c| Act::Pick(c.pick))
                };
                if let Some(act) = act {
                    self.shelf_act(act);
                }
            }
            K::Delete if shelf.mode == Mode::Pads => {
                let act = shelf
                    .found()
                    .get(shelf.chosen)
                    .map(|i| &shelf.entries[*i])
                    .map(|e| {
                        e.slot
                            .map_or_else(|| Act::Remove(e.name.clone()), Act::Release)
                    });
                if let Some(act) = act {
                    self.shelf_act(act);
                }
            }
            _ => {
                if key == K::BackSpace {
                    shelf.query.pop();
                } else if !text.is_empty()
                    && !text.chars().any(char::is_control)
                    && shelf.query.len() + text.len() <= 256
                {
                    shelf.query.push_str(text);
                } else {
                    return;
                }
                (shelf.scroll, shelf.armed, shelf.note) = (0., None, None);
                self.shelf_search(true);
            }
        }
    }

    /// Pointer events on the shelf. Returns whether this was one.
    pub fn shelf_pointer(&mut self, event: &PointerEvent) -> bool {
        let Some(s) = self
            .surfaces
            .iter_mut()
            .find(|s| s.kind == Kind::Shelf && s.layer.wl_surface() == &event.surface)
        else {
            return false;
        };
        let (x, y) = event.position;
        match event.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                (s.pointer, s.dirty) = (Some((x, y)), true)
            }
            PointerEventKind::Leave { .. } => (s.pointer, s.dirty) = (None, true),
            PointerEventKind::Axis { vertical, .. } => {
                let pixels = wayland::scroll_pixels(vertical, 56.);
                s.dirty = true;
                self.shelf.scroll = (self.shelf.scroll + pixels).clamp(0., self.shelf.long.get());
            }
            PointerEventKind::Press { button: 0x110, .. } => {
                let action = s
                    .hits
                    .iter()
                    .find(|h| h.contains(x as i32, y as i32))
                    .map(|h| h.action.clone());
                if let Some(Action::Shelf(act)) = action {
                    self.shelf_act(act);
                }
            }
            _ => (),
        }
        true
    }

    pub fn shelf_act(&mut self, act: Act) {
        if !matches!(act, Act::Record(_)) {
            self.shelf.recording = None;
        }
        if !matches!(&act, Act::Remove(name) if self.shelf.armed.as_ref() == Some(name)) {
            self.shelf.armed = None;
        }
        self.shelf.note = None;
        self.shelf_dirty();
        let close = json!({"cmd":"close-overview"});
        match act {
            Act::Search => (),
            Act::Show(i) => {
                let Some(entry) = self.shelf.entries.get(i) else {
                    return;
                };
                let command = match (entry.slot, entry.id) {
                    (Some(_), Some(id)) if entry.visible => json!({"cmd":"focus-window","id":id}),
                    (Some(slot), _) => json!({"cmd":"toggle-slot","slot":slot}),
                    _ => json!({"cmd":"show-scratchpad","name":entry.name}),
                };
                self.control.action(close);
                self.control.action(command);
            }
            Act::Edit(i) => {
                let Some(name) = self.shelf.entries.get(i).map(|e| e.name.clone()) else {
                    return;
                };
                self.control.action(close);
                self.open_preferences(&preferences::pads::context(&name));
            }
            Act::Shut(id) => self.control.action(json!({"cmd":"close-window","id":id})),
            Act::Release(slot) => self
                .control
                .action(json!({"cmd":"release-slot","slot":slot})),
            Act::Remove(name) if self.shelf.armed.is_none() => {
                self.shelf.note = Some((
                    false,
                    format!("Press again to remove \"{name}\". The app itself stays installed."),
                ));
                self.shelf.armed = Some(name);
            }
            Act::Remove(name) => {
                self.shelf.armed = None;
                let done = remove_pad(&name);
                self.shelf_saved(done, "");
            }
            Act::Add => self.shelf_mode(Mode::Add),
            Act::Fix(name) => self.shelf_mode(Mode::Fix(name)),
            Act::Back => self.shelf_mode(Mode::Pads),
            Act::Keep(slot) => {
                let Some((id, app_id)) = self
                    .shelf
                    .entries
                    .iter()
                    .find(|e| e.slot == Some(slot))
                    .and_then(|e| Some((e.id?, e.app_id.clone())))
                else {
                    return;
                };
                self.shelf_make(None, Some((id, &app_id)));
            }
            Act::Pick(pick) => {
                let window = |id: u64| {
                    ui::windows(&self.snapshot)
                        .iter()
                        .find(|w| w["id"].as_u64() == Some(id))
                        .and_then(|w| w["app_id"].as_str())
                        .map(String::from)
                };
                match (pick, &self.shelf.mode) {
                    (Pick::Window(id), Mode::Fix(name)) => {
                        let (Some(app_id), name) = (window(id), name.clone()) else {
                            return;
                        };
                        let done = match pads::owner(&self.shelf.configured, &name, &app_id) {
                            Some(owner) => Err(pads::taken_by(owner).into()),
                            None => save_pads(&[(
                                vec!["scratchpads".into(), name.clone(), "app_id".into()],
                                Some(app_id.into()),
                            )]),
                        };
                        if done.is_ok() {
                            self.control
                                .action(json!({"cmd":"give-scratchpad","name":name,"id":id}));
                            self.shelf_mode(Mode::Pads);
                        }
                        self.shelf_saved(done, "Fixed. It will be recognized from now on.");
                    }
                    (Pick::Window(id), _) => {
                        if let Some(app_id) = window(id) {
                            self.shelf_make(None, Some((id, &app_id)))
                        }
                    }
                    (Pick::App(i), _) => self.shelf_make(Some(i), None),
                }
            }
            Act::Record(name) => {
                self.control
                    .action(json!({"cmd":"overview-focus","shelf":true}));
                let surface = self
                    .surfaces
                    .iter()
                    .find(|s| s.kind == Kind::Shelf)
                    .map(|s| s.layer.wl_surface());
                if let (Some(manager), Some(seat), Some(surface)) =
                    (&self.inhibit, self.seats.seats().next(), surface)
                {
                    // A surface may hold only one inhibitor, so the old one goes first.
                    self.shelf.recording = None;
                    self.shelf.recording =
                        Some((name, Recording::start(manager, surface, &seat, &self.qh)));
                }
            }
            Act::StopRecording => (),
        }
    }

    /// Makes a scratchpad of an application, or of an open window, which then becomes its first one.
    fn shelf_make(&mut self, app: Option<usize>, window: Option<(u64, &str)>) {
        let app_id = window.map(|(_, app_id)| app_id);
        let app = app.or_else(|| App::for_window(&self.apps, app_id?));
        self.shelf.read();
        let taken: Vec<String> = self
            .shelf
            .configured
            .iter()
            .map(|(name, _)| name.clone())
            .collect();
        let made = match (app.and_then(|i| self.apps.get(i)), app_id) {
            (Some(app), id) => Pad::new(app, id, &taken),
            (None, id) => Pad::of_window(id.unwrap_or_default(), &taken),
        };
        let done = made.and_then(|pad| {
            match pads::owner(&self.shelf.configured, &pad.name, &pad.app_id) {
                Some(owner) => Err(pads::taken_by(owner).into()),
                None => save_pads(&pad.changes()).map(|()| pad.name),
            }
        });
        match done {
            Ok(name) => {
                if let Some((id, _)) = window {
                    self.control
                        .action(json!({"cmd":"give-scratchpad","name":name,"id":id}));
                }
                self.shelf_mode(Mode::Pads);
                self.shelf_saved(Ok(()), &format!("\"{name}\" is a scratchpad now. Give it a key to slide it in from anywhere."));
                self.shelf.fresh = Some(name);
            }
            Err(error) => self.shelf_saved(Err(error), ""),
        }
    }

    fn shelf_keyed(&mut self, name: &str, chord: String) {
        self.shelf.recording = None;
        let done = crate::config::shortcuts::Editor::open()
            .and_then(|mut e| e.toggle_scratchpad(name, &[chord]));
        self.shelf_saved(done, "");
    }

    /// After a change to the configuration, which the compositor reads by itself.
    fn shelf_saved(&mut self, done: Result<()>, news: &str) {
        self.shelf.note = match done {
            Err(error) => Some((false, error.to_string())),
            Ok(()) => (!news.is_empty()).then(|| (true, news.into())),
        };
        self.shelf.read();
        self.shelf.update(&self.snapshot, &self.apps);
        if let Some(w) = &mut self.preferences {
            w.changed("config-reload");
        }
        self.shelf_dirty();
    }
}

pub fn save_pads(changes: &[pads::Change]) -> Result<()> {
    crate::config::editor::Editor::open()?.change(changes)
}

/// Takes a scratchpad out of the configuration, its keys first: a key for one that is not there is an error.
fn remove_pad(name: &str) -> Result<()> {
    crate::config::shortcuts::Editor::open()?.toggle_scratchpad(name, &[])?;
    save_pads(&[(vec!["scratchpads".into(), name.into()], None)])
}
