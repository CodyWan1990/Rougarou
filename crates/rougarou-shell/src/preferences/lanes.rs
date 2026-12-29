//! The bar's widgets: three lanes of cards that can be moved, grouped, hidden and set up.
use super::super::{
    bar,
    draw::Rect,
    style::{self, *},
    view::{Variant, View},
};
use super::{
    Act, Change, Drag, Grab, Page,
    catalog::{self, tr},
    controls::{SMALL, act},
    popups::{self, Ask, Item, Sheet},
    store::Path,
};
use std::rc::Rc;
use toml::{Table, Value};

pub const LANES: [&str; 3] = ["start", "center", "end"];
const TOOL: f64 = SMALL * 0.84;
const CARD: f64 = TOOL + 6.;

/// A widget's place: its lane, where it is in it, and where in the group there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub lane: usize,
    pub index: usize,
    pub member: Option<usize>,
}

/// Where a dragged card would land: in front of a place, or in one group with what is there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drop {
    Before(Spot),
    With(Spot),
}

/// The lanes and capsule groups of a bar while they are being rearranged.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub lanes: [Vec<String>; 3],
    pub groups: Vec<Table>,
}

/// What the pickers say about a widget that shows nothing yet.
fn unfinished(kind: &str) -> String {
    if catalog::widget_idle(kind, "") {
        super::cards::IDLE.into()
    } else {
        String::new()
    }
}

fn members(group: &Table) -> Vec<String> {
    group
        .get("members")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(String::from)
        .collect()
}

impl Layout {
    fn group(&self, spot: Spot) -> Option<usize> {
        let id = self.lanes[spot.lane]
            .get(spot.index)?
            .strip_prefix("group:")?;
        self.groups
            .iter()
            .position(|g| g.get("id").and_then(Value::as_str) == Some(id))
    }

    fn put(&mut self, group: usize, list: Vec<String>) {
        self.groups[group].insert("members".into(), list.into());
    }

    fn fresh(&self) -> String {
        (1..)
            .map(|n| format!("group_{n}"))
            .find(|id| {
                self.groups
                    .iter()
                    .all(|g| g.get("id").and_then(Value::as_str) != Some(id))
            })
            .unwrap_or_default()
    }

    /// Takes a widget or a whole group out of the bar.
    pub fn take(&mut self, spot: Spot) -> Option<String> {
        let group = self.group(spot);
        if let (Some(member), Some(g)) = (spot.member, group) {
            let mut list = members(&self.groups[g]);
            if member >= list.len() {
                return None;
            }
            let id = list.remove(member);
            if list.is_empty() {
                self.groups.remove(g);
                self.lanes[spot.lane].remove(spot.index);
            } else {
                self.put(g, list);
            }
            return Some(id);
        }
        if spot.index >= self.lanes[spot.lane].len() {
            return None;
        }
        Some(self.lanes[spot.lane].remove(spot.index))
    }

    pub fn shift(&mut self, from: Spot, to: Drop) {
        let before = self.clone();
        let Some(id) = self.take(from) else { return };
        let (Drop::Before(mut spot) | Drop::With(mut spot)) = to;
        let gone = self.lanes[from.lane].len() < before.lanes[from.lane].len();
        if gone && spot.lane == from.lane && spot.index > from.index {
            spot.index -= 1;
        } else if !gone
            && (spot.lane, spot.index) == (from.lane, from.index)
            && let (Some(a), Some(b)) = (from.member, &mut spot.member)
            && *b > a
        {
            *b -= 1;
        }
        let grouped = id.starts_with("group:");
        match to {
            Drop::Before(_) if spot.member.is_none() => {
                let lane = &mut self.lanes[spot.lane];
                let at = spot.index.min(lane.len());
                lane.insert(at, id);
            }
            // A group cannot hold another.
            _ if grouped => *self = before,
            _ => match self.group(spot) {
                Some(group) => {
                    let mut list = members(&self.groups[group]);
                    let at = spot.member.unwrap_or(list.len()).min(list.len());
                    list.insert(at, id);
                    self.put(group, list);
                }
                None if spot.index < self.lanes[spot.lane].len() && matches!(to, Drop::With(_)) => {
                    let name = self.fresh();
                    let other = std::mem::replace(
                        &mut self.lanes[spot.lane][spot.index],
                        format!("group:{name}"),
                    );
                    self.groups.push(popups::capsule(&name, &[other, id]));
                }
                None => *self = before,
            },
        }
    }

    /// Puts loose widgets into one group, where the first of them is.
    pub fn join(&mut self, mut spots: Vec<Spot>) {
        spots.sort_by_key(|s| (s.lane, s.index));
        spots.retain(|s| {
            s.member.is_none()
                && self.lanes[s.lane]
                    .get(s.index)
                    .is_some_and(|id| !id.starts_with("group:"))
        });
        let Some(first) = spots.first().copied() else {
            return;
        };
        let ids: Vec<_> = spots
            .iter()
            .map(|s| self.lanes[s.lane][s.index].clone())
            .collect();
        for spot in spots.iter().skip(1).rev() {
            self.lanes[spot.lane].remove(spot.index);
        }
        let name = self.fresh();
        self.lanes[first.lane][first.index] = format!("group:{name}");
        self.groups.push(popups::capsule(&name, &ids));
    }

    pub fn split(&mut self, spot: Spot) {
        let Some(group) = self.group(spot) else {
            return;
        };
        let list = members(&self.groups.remove(group));
        self.lanes[spot.lane].splice(spot.index..=spot.index, list);
    }
}

impl Page {
    /// The root of the bar whose lanes are shown.
    fn bar(&self) -> Path {
        catalog::root(&self.page)
    }

    pub fn layout(&self) -> Layout {
        let at = |key: &str| {
            self.bar()
                .into_iter()
                .chain([key.to_string()])
                .collect::<Path>()
        };
        let mut layout = Layout {
            lanes: LANES.map(|lane| self.store.strings(&at(lane))),
            groups: self
                .store
                .entries(&at("capsule_group"))
                .into_iter()
                .map(|(_, table)| table)
                .collect(),
        };
        // A dock that moved to the bar by itself is where the bar draws it.
        if self.store.holds("~.enabled&~.in_bar", &self.dock()) && !self.has_dock(&layout) {
            let start = &mut layout.lanes[0];
            let title = |id: &String| self.store.kind(id) == "active_window";
            let at = start.iter().position(title).unwrap_or(start.len());
            start.insert(at, "dock".into());
        }
        layout
    }

    /// The root of the dock on the monitors of this bar.
    fn dock(&self) -> Path {
        let monitor = self.page.split_once('/').map(|(_, name)| name);
        catalog::root(&monitor.map_or("dock".into(), |name| format!("dock/{name}")))
    }

    fn has_dock(&self, layout: &Layout) -> bool {
        let grouped = layout.groups.iter().flat_map(members);
        let mut ids = layout.lanes.iter().flatten().cloned().chain(grouped);
        ids.any(|id| self.store.kind(&id) == "dock")
    }

    /// The changes that turn the bar into `next`.
    pub fn arrange(&self, next: &Layout) -> Vec<Change> {
        let now = self.layout();
        let at = |key: &str| {
            self.bar()
                .into_iter()
                .chain([key.to_string()])
                .collect::<Path>()
        };
        let mut out: Vec<Change> = (0..3)
            .filter(|i| now.lanes[*i] != next.lanes[*i])
            .map(|i| (at(LANES[i]), Some(next.lanes[i].clone().into())))
            .collect();
        if now.groups != next.groups {
            out.push((
                at("capsule_group"),
                Some(Value::Array(
                    next.groups.iter().cloned().map(Value::Table).collect(),
                )),
            ));
        }
        // Taken off the bar, it is a dock again.
        let docked = self.store.holds("~.enabled&~.in_bar", &self.dock());
        if docked && self.has_dock(&now) && !self.has_dock(next) {
            let path = self.dock().into_iter().chain(["in_bar".into()]).collect();
            out.push((path, Some(false.into())));
        }
        out
    }

    pub fn lanes(&self, v: &mut View, _: &Path, x: f64, y: f64, w: f64) -> f64 {
        let layout = self.layout();
        let settings = v.settings;
        let mut y = y;
        self.zones.borrow_mut().clear();
        if !self.picked.is_empty() {
            let label = catalog::fill(
                "settings.entities.widget.group.selected",
                "count",
                &self.picked.len().to_string(),
            );
            let used = v.text(
                &label,
                (FONT_CAPTION, 600),
                x,
                y + SMALL / 2.,
                w,
                settings.role("on_surface"),
            );
            let mut left = x + used + SPACE_MD;
            let mut next = layout.clone();
            next.join(self.picked.clone());
            for (glyph, key, run) in [
                ("stack-2", "action", Act::Arrange(next)),
                ("close", "clear", Act::PickWidgets(vec![])),
            ] {
                let label = tr(if key == "action" {
                    "settings.entities.widget.group.action"
                } else {
                    "settings.entities.widget.group.clear"
                });
                let wide = v.button_width(glyph, label);
                v.button(
                    [left, y, wide, SMALL],
                    glyph,
                    label,
                    Variant::Ghost,
                    act(run),
                );
                left += wide + SPACE_XS;
            }
            y += SMALL + SPACE_SM;
        }
        let stacked = w < 3. * 320. + 2. * SPACE_SM;
        let each = if stacked { w } else { (w - 2. * SPACE_SM) / 3. };
        let rows = |lane: usize| {
            layout.lanes[lane]
                .iter()
                .enumerate()
                .map(|(index, _)| {
                    SPACE_XS
                        + match layout.group(Spot {
                            lane,
                            index,
                            member: None,
                        }) {
                            Some(g) => {
                                CARD + members(&layout.groups[g]).len() as f64 * (CARD + 2.)
                                    + 2. * SPACE_XS
                            }
                            None => CARD,
                        }
                })
                .sum::<f64>()
        };
        let heights = [0, 1, 2]
            .map(|lane| rows(lane).max(CARD + SPACE_XS) + 2. * SPACE_SM + 2. * SMALL + SPACE_XS);
        let tallest = heights.into_iter().fold(0., f64::max);
        let mut bottom = y;
        for (lane, name) in LANES.iter().enumerate() {
            let (left, y, tall) = if stacked {
                (x, bottom, heights[lane])
            } else {
                (x + lane as f64 * (each + SPACE_SM), y, tallest)
            };
            bottom = y + tall + SPACE_SM;
            let round = [settings.radius(6.); 4];
            v.c.fill(
                [left, y, each, tall],
                round,
                style::alpha(settings.role("surface_variant"), 0.45),
            );
            v.c.border([left, y, each, tall], round, 1., settings.role("outline"));
            let (inner, room) = (left + SPACE_SM, each - 2. * SPACE_SM);
            let mut path = self.bar();
            path.push((*name).into());
            let own = self.store.own(&path).is_some();
            let mut right = inner + room;
            if self.store.overridden(&path) {
                let label = tr("settings.actions.reset");
                let wide = v.button_width("", label);
                right -= wide;
                self.sure(
                    v,
                    [right, y + SPACE_SM, wide, SMALL],
                    label,
                    &path,
                    Act::Set(vec![(path.clone(), None)]),
                );
            } else if !own {
                let label = tr("settings.entities.widget.lanes.customize");
                let wide = v.button_width("", label);
                right -= wide;
                v.button(
                    [right, y + SPACE_SM, wide, SMALL],
                    "",
                    label,
                    Variant::Ghost,
                    act(super::controls::set(&path, layout.lanes[lane].clone())),
                );
            }
            let middle = y + SPACE_SM + SMALL / 2.;
            let used = v.text(
                tr(&format!("settings.entities.widget.lanes.{name}")),
                (FONT_BODY, 700),
                inner,
                middle,
                right - inner,
                settings.role("on_surface"),
            );
            if self.store.overridden(&path) {
                self.badge(
                    v,
                    "settings.badges.override",
                    "primary",
                    0.15,
                    inner + used + SPACE_XS,
                    middle,
                );
            }
            let mut top = y + SPACE_SM + SMALL + SPACE_XS;
            if layout.lanes[lane].is_empty() {
                v.text(
                    tr("settings.entities.widget.lanes.empty"),
                    (FONT_CAPTION, 400),
                    inner,
                    top + CARD / 2.,
                    room,
                    settings.role("on_surface_variant"),
                );
            }
            for (index, id) in layout.lanes[lane].iter().enumerate() {
                let spot = Spot {
                    lane,
                    index,
                    member: None,
                };
                top = match layout.group(spot) {
                    Some(group) => self.capsule(v, &layout, group, spot, [inner, top, room]),
                    None => {
                        self.card(v, &layout, id, spot, [inner, top, room, CARD]);
                        top + CARD
                    }
                } + SPACE_XS;
            }
            let rest = [inner, top, room, y + tall - top];
            self.zones.borrow_mut().push((
                rest,
                Drop::Before(Spot {
                    lane,
                    index: layout.lanes[lane].len(),
                    member: None,
                }),
            ));
            let label = tr("settings.entities.widget.add");
            if layout.lanes[lane].is_empty() {
                top += CARD + SPACE_XS;
            }
            let wide = v.button_width("add", label).min(room);
            v.button(
                [inner + (room - wide) / 2., top, wide, SMALL],
                "add",
                label,
                Variant::Ghost,
                act(Act::AddWidget(lane)),
            );
        }
        if let Some(Drag {
            grab: Grab {
                spot: Some(from), ..
            },
            at,
            ..
        }) = &self.drag
            && let Some((rect, to)) = self.drop(*at)
        {
            let ink = settings.role("primary");
            match to {
                Drop::Before(_) => v.c.fill([rect[0], rect[1] - 3., rect[2], 2.], [1.; 4], ink),
                Drop::With(spot) if spot != *from => {
                    v.c.border(rect, [settings.radius(3.); 4], 2., ink)
                }
                _ => (),
            }
        }
        bottom - SPACE_SM
    }

    /// Where a card let go of at this point would land.
    pub fn drop(&self, (x, y): (f64, f64)) -> Option<(Rect, Drop)> {
        let zones = self.zones.borrow();
        let (rect, to) = *zones
            .iter()
            .find(|(rect, _)| super::super::draw::inside(*rect, x, y))?;
        let part = (y - rect[1]) / rect[3];
        Some(match to {
            Drop::With(spot) if part < 1. / 3. => (rect, Drop::Before(spot)),
            Drop::With(spot) if part > 2. / 3. => {
                let next = Spot {
                    index: spot.index + usize::from(spot.member.is_none()),
                    member: spot.member.map(|m| m + 1),
                    ..spot
                };
                (
                    [rect[0], rect[1] + rect[3] + SPACE_XS, rect[2], rect[3]],
                    Drop::Before(next),
                )
            }
            // Inside a group there is nothing to group with.
            Drop::With(spot) if spot.member.is_some() => (rect, Drop::Before(spot)),
            to => (rect, to),
        })
    }

    fn card(&self, v: &mut View, layout: &Layout, id: &str, spot: Spot, rect @ [x, y, w, h]: Rect) {
        let settings = v.settings;
        let round = [settings.radius(3.); 4];
        let picked = self.picked.contains(&spot);
        v.c.fill(rect, round, style::alpha(settings.role("surface"), 0.72));
        let ink = v.tile(rect, 3., settings.role("primary"), picked, v.over(rect));
        let on = self
            .store
            .get(&["widget".into(), id.into(), "enabled".into()])
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let ink = style::alpha(ink, if on { 1. } else { 0.65 });
        let (name, _) = catalog::widget(&self.store, id);
        let mut left = x + SPACE_XS;
        let middle = y + h / 2.;
        let at = |left: f64| [left, middle - TOOL / 2., TOOL, TOOL];
        if spot.member.is_none() {
            let mut next = self.picked.clone();
            if picked {
                next.retain(|s| *s != spot);
            } else {
                next.push(spot);
            }
            self.icon(
                v,
                at(left),
                if picked { "checkbox" } else { "square" },
                Some(Act::PickWidgets(next)),
            );
            left += TOOL + 2.;
        }
        v.c.glyph(
            style::glyph("menu-2"),
            FONT_CAPTION,
            left + TOOL / 2.,
            middle,
            settings.role("on_surface"),
        );
        left += TOOL + 2.;
        // Built in, named here, or not known.
        let kind = self.store.kind(id);
        let (glyph, role) = if !catalog::widgets().iter().any(|w| w.0 == kind) {
            ("help-circle", "error")
        } else if kind == id {
            ("box", "primary")
        } else {
            ("tag", "secondary")
        };
        v.c.glyph(
            style::glyph(glyph),
            FONT_CAPTION,
            left + FONT_CAPTION / 2.,
            middle,
            settings.role(role),
        );
        left += FONT_CAPTION + 2.;
        let mut right = x + w - SPACE_XS;
        let mut next = layout.clone();
        let take = if spot.member.is_some() {
            // Out of the group, it stays on the bar beside it.
            next.shift(
                spot,
                Drop::Before(Spot {
                    index: spot.index + 1,
                    member: None,
                    ..spot
                }),
            );
            "stack-pop"
        } else {
            next.take(spot);
            "close"
        };
        let hide = super::controls::set(&["widget".into(), id.into(), "enabled".into()], !on);
        for (glyph, run) in [
            (take, Act::Arrange(next)),
            (if on { "eye" } else { "eye-off" }, hide),
            ("settings", Act::Ask(Ask::Sheet(Sheet::Widget(id.into())))),
        ] {
            right -= TOOL;
            self.icon(v, at(right), glyph, Some(run));
            right -= 2.;
        }
        v.text(
            &name,
            (FONT_CAPTION, 600),
            left,
            middle,
            right - left - 2.,
            ink,
        );
        self.zones.borrow_mut().push((rect, Drop::With(spot)));
        v.hits.push(bar::hit(
            rect,
            act(Act::Grab(Grab {
                spot: Some(spot),
                ..Grab::default()
            })),
        ));
    }

    fn capsule(
        &self,
        v: &mut View,
        layout: &Layout,
        group: usize,
        spot: Spot,
        [x, y, w]: [f64; 3],
    ) -> f64 {
        let table = &layout.groups[group];
        let list = members(table);
        let settings = v.settings;
        let tall = CARD + list.len() as f64 * (CARD + 2.) + 2. * SPACE_XS;
        let round = [settings.radius(3.); 4];
        let fill = table
            .get("fill")
            .and_then(Value::as_str)
            .and_then(|c| settings.spec(c));
        v.c.fill(
            [x, y, w, tall],
            round,
            fill.map_or(style::alpha(settings.role("on_surface"), 0.06), |c| {
                style::alpha(c, 0.15)
            }),
        );
        v.c.border([x, y, w, tall], round, 1., settings.role("outline"));
        let middle = y + CARD / 2.;
        let mut left = x + SPACE_XS;
        v.c.glyph(
            style::glyph("menu-2"),
            FONT_CAPTION,
            left + FONT_CAPTION / 2.,
            middle,
            settings.role("on_surface_variant"),
        );
        left += FONT_CAPTION + SPACE_XS;
        v.c.fill(
            [left, middle - 6.5, 13., 13.],
            [settings.radius(3.); 4],
            fill.unwrap_or(settings.role("surface_variant")),
        );
        v.c.border(
            [left, middle - 6.5, 13., 13.],
            [settings.radius(3.); 4],
            1.,
            settings.role("outline"),
        );
        left += 13. + SPACE_XS;
        let on = table
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let (mut apart, mut without) = (layout.clone(), layout.clone());
        apart.split(spot);
        without.take(spot);
        without.groups.remove(group);
        let mut path = self.bar();
        path.push("capsule_group".into());
        let mut right = x + w - SPACE_XS;
        for (glyph, run) in [
            ("close", Act::Arrange(without)),
            ("stack-pop", Act::Arrange(apart)),
            (
                if on { "eye" } else { "eye-off" },
                Act::Entry(path.clone(), group, "enabled".into(), (!on).into()),
            ),
            ("settings", Act::EditGroup(path, group)),
        ] {
            right -= TOOL;
            self.icon(v, [right, middle - TOOL / 2., TOOL, TOOL], glyph, Some(run));
        }
        let title = catalog::fill(
            "settings.entities.widget.group.members",
            "count",
            &list.len().to_string(),
        );
        v.text(
            &title,
            (FONT_CAPTION, 600),
            left,
            middle,
            right - left,
            settings.role("on_surface"),
        );
        let mut top = y + CARD + SPACE_XS;
        for (member, id) in list.iter().enumerate() {
            self.card(
                v,
                layout,
                id,
                Spot {
                    member: Some(member),
                    ..spot
                },
                [x + SPACE_XS, top, w - 2. * SPACE_XS, CARD],
            );
            top += CARD + 2.;
        }
        self.zones
            .borrow_mut()
            .push(([x, y, w, tall], Drop::With(spot)));
        v.hits.push(bar::hit(
            [x, y, w, CARD],
            act(Act::Grab(Grab {
                spot: Some(spot),
                ..Grab::default()
            })),
        ));
        y + tall
    }

    /// The kinds of widget and the named ones, to put at the end of a lane.
    pub fn widget_picker(&self, lane: usize) -> Ask {
        let mut items: Vec<Item> = catalog::widgets()
            .iter()
            .map(|(id, label, glyph)| Item {
                glyph: (*glyph).into(),
                note: unfinished(id),
                ..Item::new(id, label)
            })
            .collect();
        for id in self.store.table("widget").keys() {
            let kind = self.store.kind(id);
            if kind == *id || items.iter().any(|i| i.value == *id) {
                continue;
            }
            let (label, glyph) = catalog::widget(&self.store, id);
            let kind = items
                .iter()
                .find(|i| i.value == kind)
                .map_or(kind, |i| i.label.clone());
            items.push(Item {
                glyph,
                note: catalog::fill(
                    "settings.entities.widget.picker.instance-description",
                    "type",
                    &kind,
                ),
                ..Item::new(id, &label)
            });
        }
        items.sort_by_key(|i| i.label.to_lowercase());
        items.insert(
            0,
            Item {
                glyph: "add".into(),
                ..Item::new("+", tr("settings.entities.widget.picker.instance-toggle"))
            },
        );
        let title = tr("settings.entities.widget.inspector.add-title").replace(
            "{lane}",
            tr(&format!("settings.entities.widget.lanes.{}", LANES[lane])),
        );
        Ask::search(
            &title,
            items,
            "",
            Rc::new(move |id| {
                if id == "+" {
                    Act::NameWidget(lane, None)
                } else {
                    Act::PutWidget(lane, id.into(), None)
                }
            }),
        )
    }

    /// Asks for the kind of a named widget, and then for its name.
    pub fn widget_namer(&self, lane: usize, kind: Option<String>) -> Ask {
        let Some(kind) = kind else {
            let items = catalog::widgets()
                .iter()
                .map(|(id, label, glyph)| Item {
                    glyph: (*glyph).into(),
                    note: unfinished(id),
                    ..Item::new(id, label)
                })
                .collect();
            return Ask::search(
                tr("settings.entities.widget.picker.instance-toggle"),
                items,
                "",
                Rc::new(move |id| Act::NameWidget(lane, Some(id.into()))),
            );
        };
        let taken = self.store.table("widget");
        let name = (2..)
            .map(|n| format!("{kind}_{n}"))
            .find(|n| !taken.contains_key(n))
            .unwrap_or_default();
        Ask::Search {
            title: tr("settings.entities.widget.instance.id-description").into(),
            items: vec![Item::new(&name, &name)],
            chosen: String::new(),
            free: true,
            pick: Rc::new(move |name| {
                let fits = !name.is_empty()
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
                    && !taken.contains_key(name)
                    && !catalog::widgets().iter().any(|w| w.0 == name);
                if fits {
                    Act::PutWidget(lane, name.into(), Some(kind.clone()))
                } else {
                    Act::Fail(tr("settings.entities.widget.instance.id-description").into())
                }
            }),
        }
    }

    /// What can be done with a widget as a whole, above its settings.
    pub fn widget_tools(&self, v: &mut View, id: &str, x: f64, y: f64, w: f64) -> f64 {
        let layout = self.layout();
        let mut buttons: Vec<(String, Act)> = vec![];
        if let Some((lane, index)) = layout
            .lanes
            .iter()
            .enumerate()
            .find_map(|(i, l)| Some((i, l.iter().position(|e| e == id)?)))
        {
            for (to, name) in LANES.iter().enumerate().filter(|(to, _)| *to != lane) {
                let mut next = layout.clone();
                next.shift(
                    Spot {
                        lane,
                        index,
                        member: None,
                    },
                    Drop::Before(Spot {
                        lane: to,
                        index: layout.lanes[to].len(),
                        member: None,
                    }),
                );
                buttons.push((
                    catalog::fill(
                        "settings.entities.widget.inspector.move-to-lane",
                        "lane",
                        tr(&format!("settings.entities.widget.lanes.{name}")),
                    ),
                    Act::Arrange(next),
                ));
            }
        }
        if buttons.is_empty() {
            return y;
        }
        let mut left = x + w
            - buttons
                .iter()
                .map(|(label, _)| v.button_width("", label) + SPACE_XS)
                .sum::<f64>()
            + SPACE_XS;
        for (label, run) in buttons {
            let wide = v.button_width("", &label);
            v.button([left, y, wide, SMALL], "", &label, Variant::Ghost, act(run));
            left += wide + SPACE_XS;
        }
        y + SMALL + SPACE_MD
    }

    /// Below a widget's settings: takes back every change to it, or the widget itself.
    pub fn widget_reset(&self, v: &mut View, id: &str, x: f64, y: f64, w: f64) -> f64 {
        let path = vec!["widget".to_string(), id.into()];
        if self.store.overridden(&path) {
            let named = self.store.made_here(&path) && self.store.kind(id) != id;
            let (label, run) = if named {
                (
                    tr("settings.entities.widget.instance.delete"),
                    Act::DropWidget(id.into()),
                )
            } else {
                (
                    tr("settings.entities.widget.inspector.reset-defaults"),
                    Act::Set(vec![(path.clone(), None)]),
                )
            };
            let wide = v.button_width("", label);
            self.sure(
                v,
                [x + w - wide, y + SPACE_MD, wide, SMALL],
                label,
                &path,
                run,
            );
            return y + SPACE_MD + SMALL;
        }
        y
    }

    /// The changes that take a named widget off every bar and forget it.
    pub fn drop_widget(&self, id: &str) -> Vec<Change> {
        let mut out = vec![(vec!["widget".to_string(), id.into()], None)];
        let bar: Path = catalog::root(&format!("bar:{}", catalog::bar(&self.store)));
        let mut roots = vec![bar.clone()];
        for name in catalog::monitors(&self.store, &format!("bar:{}", bar[1])) {
            roots.push(
                bar.iter()
                    .cloned()
                    .chain(["monitor".into(), name])
                    .collect(),
            );
        }
        for root in roots {
            for lane in LANES {
                let path: Path = root.iter().cloned().chain([lane.to_string()]).collect();
                if self.store.own(&path).is_none() {
                    continue;
                }
                let list = self.store.strings(&path);
                if list.iter().any(|e| e == id) {
                    out.push((
                        path,
                        Some(
                            list.into_iter()
                                .filter(|e| e != id)
                                .collect::<Vec<_>>()
                                .into(),
                        ),
                    ));
                }
            }
        }
        out
    }
}

#[test]
fn widgets_move_between_lanes_and_groups() {
    let spot = |lane, index, member| Spot {
        lane,
        index,
        member,
    };
    let names = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let start = Layout {
        lanes: [names(&["a", "b", "c"]), names(&["d"]), vec![]],
        groups: vec![],
    };
    let mut next = start.clone();
    next.shift(spot(0, 0, None), Drop::Before(spot(0, 2, None)));
    assert_eq!(next.lanes[0], ["b", "a", "c"]);
    next.shift(spot(0, 0, None), Drop::Before(spot(2, 0, None)));
    assert_eq!(
        (next.lanes[0].len(), next.lanes[2].as_slice()),
        (2, &["b".to_string()][..])
    );
    // Dropped onto another, they share a capsule.
    next = start.clone();
    next.shift(spot(0, 0, None), Drop::With(spot(0, 1, None)));
    assert_eq!(
        (next.lanes[0].as_slice(), members(&next.groups[0])),
        (&names(&["group:group_1", "c"])[..], names(&["b", "a"]))
    );
    next.shift(spot(0, 0, Some(0)), Drop::Before(spot(0, 0, Some(2))));
    assert_eq!(members(&next.groups[0]), ["a", "b"]);
    next.shift(spot(1, 0, None), Drop::Before(spot(0, 0, Some(1))));
    assert_eq!(
        (members(&next.groups[0]), next.lanes[1].len()),
        (names(&["a", "d", "b"]), 0)
    );
    let whole = next.clone();
    next.shift(spot(0, 0, None), Drop::Before(spot(0, 0, Some(1))));
    assert_eq!(next, whole);
    next.split(spot(0, 0, None));
    assert_eq!(
        (next.lanes[0].as_slice(), next.groups.len()),
        (&names(&["a", "d", "b", "c"])[..], 0)
    );
    next.join(vec![spot(0, 3, None), spot(0, 1, None)]);
    assert_eq!(
        (next.lanes[0].as_slice(), members(&next.groups[0])),
        (&names(&["a", "group:group_1", "b"])[..], names(&["d", "c"]))
    );
    for _ in 0..2 {
        next.take(spot(0, 1, Some(0)));
    }
    assert_eq!(
        (next.lanes[0].as_slice(), next.groups.len()),
        (&names(&["a", "b"])[..], 0)
    );
}
