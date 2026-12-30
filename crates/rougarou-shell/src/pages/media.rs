use super::*;

impl Page<'_> {
    // ---- Display ----

    pub fn monitor(&self, v: &mut View, [x, mut y, w, _]: Rect) -> f64 {
        let (left, right, inner) = (x + SPACE_MD, x + w - SPACE_MD, w - 2. * SPACE_MD);
        let (fg, soft) = (self.role("on_surface"), self.role("on_surface_variant"));
        let (body, small) = (height(v, FONT_BODY), height(v, FONT_CAPTION));
        if self.displays.is_empty() {
            return y + self.note(v, "No monitors available", x, y, w);
        }
        for (name, detail) in self.displays {
            const SIDE: f64 = 118.;
            const TALL: f64 = 88.;
            let card = TALL + 2. * SPACE_MD;
            v.card([x, y, w, card], self.card());
            let (from, top) = (
                left + SIDE + SPACE_MD,
                y + SPACE_MD + SPACE_XS,
            );
            v.text(
                name,
                (FONT_BODY, 700),
                from,
                top + body / 2.,
                inner - SIDE - SPACE_SM,
                fg,
            );
            v.text(
                detail,
                (FONT_CAPTION, 400),
                from,
                top + body + small / 2.,
                inner - SIDE - SPACE_SM,
                soft,
            );
            let middle = y + card - SPACE_MD - ROW / 2.;
            // Without ddcutil only a laptop's own panel can be set.
            let own = external::is_panel(name);
            let connector = name.rsplit(' ').next().unwrap_or_default();
            let cable = self.status.external.iter().find(|m| m.output == connector);
            let key = cable.map_or(Key::Brightness, |m| Key::External(m.bus));
            let least = self.settings.minimum_brightness;
            let percent = cable
                .map(|m| m.percent)
                .or_else(|| self.status.levels[2].filter(|_| own).map(|l| l.percent));
            let level = percent.map(|percent| {
                self.state.value(
                    key,
                    (f64::from(percent) / 100. - least) / (1. - least).max(0.01),
                )
            });
            let text = level.map_or("Disabled".into(), |n| {
                format!("{:.0}%", (least + n * (1. - least)) * 100.)
            });
            let wide = self
                .right(v, &text, (FONT_BODY, 400), right, middle, 120., soft)
                .max(44.);
            let end = right - wide - SPACE_MD;
            let picture = [left, y + SPACE_MD, SIDE, TALL];
            art::screen(v.c, picture, level, self.role("surface"), self.role("outline"));
            // From dusk to daylight, with the sun to pull along.
            let track = [from + 2., middle - 6., end - from - 4., 12.];
            let shine = if level.is_some() { 1. } else { 0.3 };
            v.c.gradient(
                track,
                [6.; 4],
                false,
                &[(0., 0xff1b_2140), (0.5, 0xffa0_5a5a), (1., 0xffff_d58a)]
                    .map(|(at, color)| (at, style::alpha(color, shine))),
            );
            v.c.border(track, [6.; 4], 1., self.role("outline"));
            if let Some(level) = level.map(|n| n.clamp(0., 1.)) {
                let low = track[0] + 13.;
                let at = (track[0] + track[2] * level)
                    .clamp(low, (track[0] + track[2] - 13.).max(low));
                art::disc(v.c, at, middle, 15., self.role("surface"));
                art::sun(v.c, at, middle, 13., level, 0xffff_c24d);
                let hit = [track[0], middle - 16., track[2], 32.];
                v.hits.push(bar::hit(hit, act(Act::Slide(key))));
            }
            y += card + SPACE_MD;
        }
        y - SPACE_MD
    }

    // ---- Media ----

    pub fn media(&self, v: &mut View, [x, y, w, h]: Rect) {
        let track = self.status.media.as_ref();
        let card = ((w - SPACE_MD) * 2. / 3.).round();
        v.card([x, y, card, h], self.card());
        if let Some(path) = track.and_then(|t| t.art.as_ref()) {
            self.wash(v.c, path, [x, y, card, h]);
        }
        let (left, inner) = (x + SPACE_MD, card - 2. * SPACE_MD);
        let middle = y + SPACE_MD + BUTTON / 2.;
        self.titled(
            v,
            "disc",
            "Now Playing",
            left,
            middle,
            inner - BUTTON - SPACE_SM,
        );
        v.tool(
            [left + inner - BUTTON, middle - BUTTON / 2., BUTTON, BUTTON],
            "headphones",
            FONT_BODY,
            "",
            if track.is_some() {
                Variant::Ghost
            } else {
                Variant::Default
            },
            track.map(|_| act(Act::Menu(Menu::Player))),
        );

        let inner = inner.min(396.);
        // From the bottom up: buttons, position, text; the art gets the rest.
        let bottom = y + h - SPACE_MD;
        let controls = bottom - 22.;
        let bar = bottom - 44. - SPACE_MD - 21.;
        let mut at = bar - 21. - SPACE_MD;
        let (title, body, small) = (
            height(v, FONT_TITLE),
            height(v, FONT_BODY),
            height(v, FONT_CAPTION),
        );
        let soft = self.role("on_surface_variant");
        let text = |s: &str, other: &str| {
            if s.is_empty() {
                other.to_owned()
            } else {
                s.to_owned()
            }
        };
        if let Some(album) = track.map(|t| &t.album).filter(|a| !a.is_empty()) {
            at -= small;
            v.text(
                album,
                (FONT_CAPTION, 400),
                left,
                at + small / 2.,
                inner,
                self.role("secondary"),
            );
            at -= SPACE_SM;
        }
        at -= body;
        v.text(
            &track.map_or("Play music or a video".into(), |t| {
                text(&t.artist, &t.player)
            }),
            (FONT_BODY, 400),
            left,
            at + body / 2.,
            inner,
            soft,
        );
        at -= SPACE_SM + title;
        v.text(
            &track.map_or("Nothing Playing".into(), |t| {
                text(&t.title, "Unknown track")
            }),
            (FONT_TITLE, 700),
            left,
            at + title / 2.,
            inner,
            self.role("primary"),
        );
        let top = y + SPACE_MD + BUTTON + SPACE_MD;
        // The record comes out of its sleeve on the right.
        const OUT: f64 = 0.36;
        let art = (inner / (1. + OUT)).min(at - SPACE_MD - top).max(0.).floor();
        let sleeve = [
            left + (inner - art * (1. + OUT)) / 2.,
            top + (at - SPACE_MD - top - art) / 2.,
            art,
            art,
        ];
        let cover = track.and_then(|t| t.art.as_ref());
        let r = art * 0.47;
        let turn = track.filter(|_| self.settings.animations).map_or(0., |t| {
            // As often as an LP.
            (t.elapsed() / 1.8).fract() * std::f64::consts::TAU
        });
        let (rx, ry) = (sleeve[0] + art * (1. + OUT) - r, sleeve[1] + art / 2.);
        art::vinyl(v.c, rx, ry, r, r * 0.36, turn, |at| {
            v.c.fill(at, [0.; 4], self.role("primary"));
            if let Some(path) = cover {
                self.cover(v.c, path, at, 0.);
            }
        });
        art::disc(v.c, rx, ry, (r * 0.05).max(2.), self.role("surface"));
        let shade = [sleeve[0] + art, sleeve[1], 14., art];
        v.c.gradient(shade, [0.; 4], false, &[(0., 0x7000_0000), (1., 0)]);
        if let Some(path) = track.and_then(|t| t.art.as_ref()) {
            self.cover(
                v.c,
                path,
                sleeve,
                self.settings.radius(6.),
            );
        } else {
            let round = [self.settings.radius(6.); 4];
            let (from, to) = (self.role("primary"), self.role("tertiary"));
            let back = self.role("surface");
            let stops = [(0., style::mix(back, from, 0.55)), (1., style::mix(back, to, 0.3))];
            v.c.gradient(sleeve, round, true, &stops);
            let (cx, cy) = (sleeve[0] + art / 2., ry);
            v.c.glyph(style::glyph("music"), art * 0.36, cx, cy, self.role("on_surface"));
        }

        let value = track
            .filter(|t| t.can_seek && t.length > 0.)
            .map(|t| self.state.value(Key::Seek, t.elapsed() / t.length));
        v.slider(
            [left, bar, inner],
            (7., 16.),
            value,
            act(Act::Slide(Key::Seek)),
        );
        let middle = left + inner / 2.;
        let playing = track.is_some_and(|t| t.playing);
        let repeat = track.map_or("", |t| &t.repeat);
        let side = |on: bool| if on { Variant::Primary } else { Variant::Ghost };
        for (dx, size, glyph, big, variant, action) in [
            (
                -106.,
                40.,
                if repeat == "Track" {
                    "repeat-once"
                } else {
                    "repeat"
                },
                16.,
                side(matches!(repeat, "Track" | "Playlist")),
                Some("media repeat"),
            ),
            (
                -54.,
                40.,
                "media-prev",
                16.,
                Variant::Ghost,
                track.filter(|t| t.can_previous).map(|_| "media previous"),
            ),
            (
                0.,
                44.,
                if playing { "media-pause" } else { "media-play" },
                20.,
                Variant::Primary,
                Some("media toggle"),
            ),
            (
                54.,
                40.,
                "media-next",
                16.,
                Variant::Ghost,
                track.filter(|t| t.can_next).map(|_| "media next"),
            ),
            (
                106.,
                40.,
                "shuffle",
                16.,
                side(track.is_some_and(|t| t.shuffle)),
                Some("media shuffle"),
            ),
        ] {
            v.tool(
                [middle + dx - size / 2., controls - size / 2., size, size],
                glyph,
                big,
                "",
                variant,
                action.map(Action::Message),
            );
        }

        // Bars mirrored around the middle, growing sideways.
        let (left, wide) = (x + card + SPACE_MD, w - card - SPACE_MD);
        v.card([left, y, wide, h], self.card());
        let (inner, long) = (wide - 2. * SPACE_MD, h - 2. * SPACE_MD);
        let levels = self
            .state
            .spectrum
            .as_ref()
            .map_or([0.; spectrum::BANDS], |s| s.levels);
        let count = 2 * levels.len();
        let thick = (long / (count as f64 * 1.5 - 0.5)).floor().max(1.);
        let gap = (thick / 2.).floor().max(1.);
        let start =
            y + SPACE_MD + ((long - thick * count as f64 - gap * (count - 1) as f64) / 2.).floor();
        let (from, to) = (
            self.role("secondary").to_be_bytes(),
            self.role("tertiary").to_be_bytes(),
        );
        for i in 0..count {
            let level = levels[if i < count / 2 {
                count / 2 - 1 - i
            } else {
                i - count / 2
            }];
            let mut size = (level * inner).round().max(1.);
            if size > 1. {
                size = ((size / 2.).round() * 2.).max(2.);
            }
            let t = i as f64 / (count - 1) as f64;
            let color = std::array::from_fn(|n| {
                (f64::from(from[n]) + (f64::from(to[n]) - f64::from(from[n])) * t).round() as u8
            });
            v.c.fill(
                [
                    (left + SPACE_MD + (inner - size) / 2.).floor(),
                    start + i as f64 * (thick + gap),
                    size,
                    thick,
                ],
                [0.; 4],
                u32::from_be_bytes(color),
            );
        }
    }

    // ---- Notifications ----

    pub fn filters(&self, v: &mut View, [x, y, w, _]: Rect) -> f64 {
        let items: Vec<_> = ["All", "Today", "Yesterday", "Older"]
            .iter()
            .enumerate()
            .map(|(i, name)| ("", *name, act(Act::Filter(i))))
            .collect();
        v.tabs(
            [x, y, w, BUTTON],
            &items,
            Some(self.state.filter),
            true,
            false,
        );
        BUTTON + SPACE_MD
    }

    pub fn notifications(&self, v: &mut View, [x, mut y, w, h]: Rect) -> f64 {
        let day = |at: i64| {
            let t = style::local(at);
            (t.tm_year, t.tm_yday)
        };
        let now = style::now();
        let (today, yesterday) = (day(now), {
            let t = style::local(now);
            day(style::noon(t.tm_year + 1900, t.tm_mon, t.tm_mday - 1))
        });
        let shown: Vec<_> = self
            .status
            .history
            .iter()
            .filter(|n| match self.state.filter {
                0 => true,
                1 => day(n.at) == today,
                2 => day(n.at) == yesterday,
                _ => day(n.at) != today && day(n.at) != yesterday,
            })
            .collect();
        let (fg, soft) = (self.role("on_surface"), self.role("on_surface_variant"));
        if shown.is_empty() {
            let (title, text) = if self.status.history.is_empty() {
                ("All caught up", "New notifications wait here for you.")
            } else {
                ("Nothing here", "No notifications match this filter.")
            };
            v.card([x, y, w, h], self.card());
            v.blank([x, y, w, h], "bell", title, text);
            return y + h;
        }
        // They hang on a thread from the newest to the oldest, with the days written on it.
        const RAIL: f64 = 26.;
        let (whole, x, w) = (x, x + RAIL, w - RAIL);
        let thread = whole + 8.;
        let mut from = y + SPACE_SM;
        let mut last = None;
        for (i, n) in shown.into_iter().enumerate() {
            let line = |to: f64| {
                v.c.fill([thread - 1., from, 2., to - from], [1.; 4], self.role("outline"))
            };
            let when = day(n.at);
            if last.replace(when) != Some(when) {
                let name = match when {
                    _ if when == today => "Today".into(),
                    _ if when == yesterday => "Yesterday".into(),
                    _ => style::date("%A, %-d %B", n.at),
                };
                let tall = height(v, FONT_CAPTION);
                let middle = y + tall / 2.;
                if i > 0 {
                    line(middle);
                }
                art::disc(v.c, thread, middle, 4., self.role("outline"));
                v.text(&name, (FONT_CAPTION, 700), x, middle, w, soft);
                from = middle;
                y += tall + SPACE_SM;
            }
            let line = |to: f64| {
                v.c.fill([thread - 1., from, 2., to - from], [1.; 4], self.role("outline"))
            };
            let knot = y + SPACE_MD + 18.;
            line(knot);
            from = knot;
            // The newest one shines.
            let color = self.role("primary");
            if i == 0 {
                art::disc(v.c, thread, knot, 8., style::alpha(color, 0.3));
            }
            art::disc(v.c, thread, knot, 5., if i == 0 { color } else { self.role("outline") });
            v.c.fill([thread + 5., knot - 1., RAIL - 13., 2.], [0.; 4], self.role("outline"));
            let key = n.key.to_string();
            let open = self.state.expanded.contains(&key);
            let (left, room) = (x + SPACE_MD, w - 2. * SPACE_MD);
            let mini = height(v, FONT_MINI);
            // Beside the icon, short of the buttons.
            let beside = room - 36. - 2. * SPACE_SM - 2. * BUTTON - SPACE_XS;
            let title = v.c.block(
                v.font(FONT_BODY, 700),
                if n.title.is_empty() {
                    "Untitled notification"
                } else {
                    &n.title
                },
                beside,
                if open { 20 } else { 2 },
            );
            let text = (!n.body.is_empty()).then(|| {
                v.c.block(
                    v.font(FONT_CAPTION, 400),
                    &n.body,
                    room,
                    if open { 24 } else { 3 },
                )
            });
            // Taller when nothing is cut off means there is more to read.
            let full = v.c.block(v.font(FONT_CAPTION, 400), &n.body, room, 24).h
                + v.c.block(v.font(FONT_BODY, 700), &n.title, beside, 20).h;
            let more = open || full > title.h + text.as_ref().map_or(0., |t| t.h) + 1.;
            let buttons = n.id.is_some() && !n.buttons.is_empty();
            let head = (mini + 2. + title.h).max(36.);
            let mut h = 2. * SPACE_MD + head;
            if let Some(t) = &text {
                h += SPACE_SM + t.h;
            }
            if buttons {
                h += SPACE_SM + BUTTON;
            }
            v.card([x, y, w, h], self.card());
            let icon = [x + SPACE_MD, y + SPACE_MD, 36., 36.];
            let file = std::path::Path::new(n.icon.strip_prefix("file://").unwrap_or(&n.icon));
            let app = || {
                [&n.icon, &n.app]
                    .into_iter()
                    .find_map(|id| App::find(self.apps, id))
                    .and_then(|i| self.apps[i].icon())
            };
            if !(file.is_absolute() && self.cover(v.c, file, icon, self.settings.radius(6.))) {
                if let Some(found) = app() {
                    v.c.picture(found, icon[0], icon[1], 36., 1.);
                } else {
                    v.badge([icon[0], icon[1], 36.], "bell", self.role("primary"), false);
                }
            }
            let middle = y + SPACE_MD + 18.;
            let mut end = x + w - SPACE_MD;
            v.button(
                [end - BUTTON, middle - BUTTON / 2., BUTTON, BUTTON],
                "trash",
                "",
                Variant::Ghost,
                act(Act::Forget(n.key)),
            );
            end -= BUTTON + SPACE_XS;
            if more {
                v.button(
                    [end - BUTTON, middle - BUTTON / 2., BUTTON, BUTTON],
                    if open { "chevron-up" } else { "chevron-down" },
                    "",
                    Variant::Ghost,
                    act(Act::Expand(key)),
                );
                end -= BUTTON + SPACE_XS;
            }
            let ago = match (now - n.at).max(0) / 60 {
                0 => "just now".into(),
                m @ 1..60 => format!("{m} min ago"),
                m @ 60..1440 => format!("{} hr ago", m / 60),
                m if m < 2880 => "1 day ago".into(),
                m => format!("{} days ago", m / 1440),
            };
            let (from, top) = (
                left + 36. + SPACE_SM,
                y + SPACE_MD + (head - mini - 2. - title.h) / 2.,
            );
            v.text(
                &format!("{} · {ago}", n.app),
                (FONT_MINI, 400),
                from,
                top + mini / 2.,
                end - from,
                soft,
            );
            v.c.write(&title, from, top + mini + 2., fg);
            let mut at = y + SPACE_MD + head;
            if let Some(t) = &text {
                v.c.write(t, left, at + SPACE_SM, soft);
                at += SPACE_SM + t.h;
            }
            if buttons {
                let mut from = left;
                for (i, label) in n.buttons.iter().enumerate() {
                    let wide = v.button_width("", label).min(room);
                    if from + wide > x + w - SPACE_MD {
                        break;
                    }
                    v.button(
                        [from, at + SPACE_SM, wide, BUTTON],
                        "",
                        label,
                        Variant::Default,
                        Action::Invoke(n.key, Some(i)),
                    );
                    from += wide + SPACE_XS;
                }
            }
            y += h + SPACE_MD;
        }
        y - SPACE_MD
    }

}
