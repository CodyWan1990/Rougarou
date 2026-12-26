use super::*;

/// The first day of the week in this locale, 0 being Sunday.
fn first_day() -> i32 {
    static FIRST: OnceLock<i32> = OnceLock::new();
    *FIRST.get_or_init(|| {
        let out = std::process::Command::new("locale")
            .args(["first_weekday", "week-1stday"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let mut lines = out.lines().filter_map(|l| l.trim().parse::<i32>().ok());
        let (first, base) = (lines.next().unwrap_or(1), lines.next().unwrap_or(19971130));
        (first - 1 + i32::from(base == 19971201)).rem_euclid(7)
    })
}

/// Seconds as `1h 5m`.

impl Page<'_> {
    // ---- Calendar ----

    pub fn calendar(&self, v: &mut View, [x, y, w, h]: Rect) {
        const GAP: f64 = 8.;
        let events = self.settings.center.calendar.show_events_card;
        let card = if events {
            ((w - SPACE_MD) * 0.6).round()
        } else {
            w
        };
        v.card([x, y, card, h], self.card());
        let (left, inner) = (x + SPACE_MD, card - 2. * SPACE_MD);
        let mut at = y + SPACE_MD;
        let now = style::now();
        let today = style::local(now);
        // Noon on the first; the C library carries months past the end of a year.
        let first = style::noon(today.tm_year + 1900, today.tm_mon + self.state.month, 1);
        let month = style::local(first);
        let day = |n: i32| style::noon(month.tm_year + 1900, month.tm_mon, n);
        let days = style::local(style::noon(month.tm_year + 1900, month.tm_mon + 1, 0)).tm_mday;
        let middle = at + ROW / 2.;
        v.tool(
            [left + inner - 2. * ROW - SPACE_XS, at, ROW, ROW],
            "chevron-left",
            FONT_TITLE,
            "",
            Variant::Ghost,
            Some(act(Act::Date(-1, None))),
        );
        v.tool(
            [left + inner - ROW, at, ROW, ROW],
            "chevron-right",
            FONT_TITLE,
            "",
            Variant::Ghost,
            Some(act(Act::Date(1, None))),
        );
        let name = v.c.line(
            v.font(FONT_HEADER, 700),
            &style::date("%B", first),
            Some(inner - 2. * ROW - 2. * GAP),
        );
        v.c.write(&name, left, middle - name.h / 2., self.role("on_surface"));
        v.text(
            &style::date("%Y", first),
            (FONT_HEADER, 400),
            left + name.w + SPACE_SM,
            middle,
            inner - 2. * ROW - name.w - 2. * GAP,
            self.role("primary"),
        );
        // The month's name leads back to today.
        v.hits.push(bar::hit(
            [left, at, inner - 2. * ROW - 2. * GAP, ROW],
            act(Act::Date(0, None)),
        ));
        at += ROW + SPACE_MD;

        let weeks = self.settings.center.calendar.show_week_numbers;
        let lane = if weeks { 28. + 2. * GAP + 1. } else { 0. };
        let (grid, cell) = (left + lane, ((inner - lane - 6. * GAP) / 7.).floor());
        let start = first_day();
        for i in 0..7 {
            let weekday = (start + i) % 7;
            // 4 January 1970 was a Sunday.
            let line = v.c.line(
                v.font(FONT_CAPTION, 500),
                &style::date("%a", style::noon(1970, 0, 4 + weekday)),
                None,
            );
            let ink = if weekday == 0 || weekday == 6 {
                "secondary"
            } else {
                "on_surface_variant"
            };
            v.c.write(
                &line,
                grid + f64::from(i) * (cell + GAP) + (cell - line.w) / 2.,
                at + 9. - line.h / 2.,
                self.role(ink),
            );
        }
        if weeks {
            v.rule([left + 28. + GAP, at, 1., y + h - SPACE_MD - at]);
        }
        at += 17. + GAP;
        let offset = (month.tm_wday - start).rem_euclid(7);
        let rows = (offset + days + 6) / 7;
        // The original's height, made to fit when a month needs a sixth row, which it cuts off.
        let tall = ((h - 2. * SPACE_MD - ROW - 7. * GAP - 17.) / 6.)
            .clamp(36., 48.)
            .min((y + h - SPACE_MD - at - f64::from(rows - 1) * GAP) / f64::from(rows));
        let button = (tall - 7.).min(cell).min(44.).floor();
        let same = |a: i64, b: i64| {
            let (a, b) = (style::local(a), style::local(b));
            (a.tm_year, a.tm_yday) == (b.tm_year, b.tm_yday)
        };
        let chosen = self.state.date.unwrap_or(now);
        for i in 0..rows * 7 {
            let n = i - offset + 1;
            let noon = day(n);
            let (cx, cy) = (
                grid + f64::from(i % 7) * (cell + GAP) + cell / 2.,
                at + f64::from(i / 7) * (tall + GAP) + (tall - 7.) / 2.,
            );
            let rect = [
                (cx - button / 2.).round(),
                (cy - button / 2.).round(),
                button,
                button,
            ];
            let (outside, on, hot) = (
                n < 1 || n > days,
                same(noon, chosen) && (1..=days).contains(&n),
                v.over(rect),
            );
            let round = [self.settings.radius(6.); 4];
            if on {
                v.c.fill(rect, round, self.role("primary"));
            } else if hot {
                v.c.fill(rect, round, style::alpha(self.role("primary"), 0.2));
            }
            if same(noon, now) && !on {
                v.c.border(rect, round, 1.5, self.role("primary"));
            }
            // A dot for each event, up to three.
            let dots = self.state.calendar.on(noon).len().min(3);
            let from = cx - (dots as f64 * 6. - 2.) / 2.;
            for i in 0..dots {
                let ink = self.role(if on { "on_primary" } else { "primary" });
                v.c.fill(
                    [from + i as f64 * 6., rect[1] + button - 6., 4., 4.],
                    [2.; 4],
                    if outside { style::alpha(ink, 0.45) } else { ink },
                );
            }
            let ink = match () {
                _ if on => self.role("on_primary"),
                _ if outside => style::alpha(self.role("on_surface_variant"), 0.45),
                _ if same(noon, now) => self.role("primary"),
                _ if matches!((start + i % 7) % 7, 0 | 6) => self.role("secondary"),
                _ => self.role("on_surface"),
            };
            let line = v.c.line(
                v.font(FONT_BODY, if outside || on { 400 } else { 700 }),
                &style::local(noon).tm_mday.to_string(),
                None,
            );
            v.c.write(&line, cx - line.w / 2., cy - line.h / 2., ink);
            v.hits.push(bar::hit(
                rect,
                act(Act::Date(
                    if n < 1 { -1 } else { i32::from(n > days) },
                    Some(noon),
                )),
            ));
            if weeks && i % 7 == 0 {
                // A week belongs to the year of its Thursday.
                let line = v.c.line(
                    v.font(FONT_CAPTION, 400),
                    &style::date("%V", day(n + (4 - start).rem_euclid(7))),
                    None,
                );
                v.c.write(
                    &line,
                    left + (28. - line.w) / 2.,
                    cy - line.h / 2.,
                    style::alpha(self.role("on_surface_variant"), 0.7),
                );
            }
        }

        if !events {
            return;
        }
        let (left, wide) = (x + card + SPACE_MD, w - card - SPACE_MD);
        if let Some(prompt) = &self.state.prompt {
            self.prompt(v, prompt, [left, y, wide]);
            return;
        }
        v.card([left, y, wide, h], self.card());
        // The chosen day like the leaf of a wall calendar.
        let number =
            v.c.line(v.font(64., 700), &style::date("%-d", chosen), None);
        let words = [
            ("%A", FONT_TITLE, 700, "on_surface"),
            ("%B %Y", FONT_CAPTION, 400, "on_surface_variant"),
        ]
        .map(|(f, size, weight, role)| {
            (
                v.c.line(
                    v.font(size, weight),
                    &style::date(f, chosen),
                    Some(wide - 2. * SPACE_MD),
                ),
                role,
            )
        });
        let leaf = number.h + words[0].0.h + words[1].0.h + 2. * SPACE_MD;
        let round = self.settings.radius(12.);
        v.c.fill(
            [left, y, wide, leaf],
            [round, round, 0., 0.],
            style::alpha(self.role("primary"), 0.14),
        );
        v.c.fill(
            [left, y, wide, 4.],
            [round.min(4.), round.min(4.), 0., 0.],
            self.role("primary"),
        );
        let mut at = y + SPACE_MD;
        v.c.write(
            &number,
            left + (wide - number.w) / 2.,
            at,
            self.role("primary"),
        );
        at += number.h;
        for (line, role) in &words {
            v.c.write(line, left + (wide - line.w) / 2., at, self.role(role));
            at += line.h;
        }
        // Bound at the top, and torn off at the bottom.
        for part in [0.2, 0.8] {
            let at = left + wide * part;
            art::disc(v.c, at, y + 14., 5., self.role("surface"));
            v.c.fill([at - 2., y - 5., 4., 20.], [2.; 4], self.role("on_surface_variant"));
        }
        let mut at = left + 6.;
        while at < left + wide - 6. {
            art::disc(v.c, at, y + leaf, 2., self.role("surface"));
            at += 9.;
        }
        let area = [left, y + leaf, wide, h - leaf];
        let found = self.state.calendar.on(chosen);
        if found.is_empty() {
            return v.blank(area, "calendar-event", "No events", "Add one with the plus button above.");
        }
        self.events(v, area, &found, chosen);
    }

    /// A day's events, as many as fit; the line below them goes on to the next ones.
    fn events(&self, v: &mut View, [x, y, w, h]: Rect, list: &[crate::calendar::Occurrence], day: i64) {
        let (body, small) = (height(v, FONT_BODY), height(v, FONT_CAPTION));
        let tall = body + small + 2. * SPACE_SM;
        let room = h - 2. * SPACE_MD;
        let fits = ((room + SPACE_XS) / (tall + SPACE_XS)) as usize;
        let (first, shown) = if list.len() > fits {
            let shown = (((room - small) / (tall + SPACE_XS)) as usize).max(1);
            (self.state.filter / shown * shown % list.len(), shown)
        } else {
            (0, list.len())
        };
        let mut at = y + SPACE_MD;
        let (from, to) = crate::calendar::day_of(day);
        for e in list.iter().skip(first).take(shown) {
            let rect = [x + SPACE_MD, at, w - 2. * SPACE_MD, tall];
            self.row(v, rect);
            v.c.fill(
                [rect[0] + SPACE_SM, at + SPACE_SM, 3., tall - 2. * SPACE_SM],
                [1.5; 4],
                self.role("primary"),
            );
            v.hits.push(bar::hit(rect, act(Act::Ask(center::Ask::Event(Some(e.event))))));
            let (left, wide) = (rect[0] + 2. * SPACE_SM + 3., rect[2] - 3. * SPACE_SM - 3.);
            let past = e.end <= style::now();
            let ink = self.role(if past { "on_surface_variant" } else { "on_surface" });
            v.text(e.title, (FONT_BODY, 600), left, at + SPACE_SM + body / 2., wide, ink);
            let time = |at: i64| style::time_at(&self.settings.calendar.event_time_format, at);
            // Only the times of this day, for what goes on over several.
            let when = match (e.start >= from, e.end <= to) {
                _ if e.all_day => "All day".into(),
                (false, false) => "All day".into(),
                (true, true) if e.end > e.start => format!("{} – {}", time(e.start), time(e.end)),
                (true, true) => time(e.start),
                (true, _) => format!("From {}", time(e.start)),
                (false, true) => format!("Until {}", time(e.end)),
            };
            v.text(
                &when,
                (FONT_CAPTION, 400),
                left,
                at + tall - SPACE_SM - small / 2.,
                wide,
                self.role("on_surface_variant"),
            );
            at += tall + SPACE_XS;
        }
        if shown < list.len() {
            let next = if first + shown < list.len() { first + shown } else { 0 };
            let rect = [x + SPACE_MD, at, w - 2. * SPACE_MD, small];
            let ink = self.role(if v.over(rect) { "primary" } else { "on_surface_variant" });
            let text = match next {
                0 => "Back to the first".into(),
                next => format!("+{} more", list.len() - next),
            };
            v.text(&text, (FONT_CAPTION, 400), rect[0], at + small / 2., rect[2], ink);
            v.hits.push(bar::hit(rect, act(Act::Filter(next))));
        }
    }

}
