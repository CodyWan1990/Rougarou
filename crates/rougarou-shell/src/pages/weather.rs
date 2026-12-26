use super::*;

impl Page<'_> {
    // ---- Weather ----

    pub fn weather(&self, v: &mut View, [x, y, w, h]: Rect) {
        let (settings, feed) = (self.settings, &self.state.feed);
        let (fg, soft) = (self.role("on_surface"), self.role("on_surface_variant"));
        let left = ((w - SPACE_MD) * 0.6).round();
        let details = h - 135. - SPACE_MD;
        v.card([x, y, left, 136.], self.card());
        v.c.gradient(
            [x, y, left, 136.],
            [self.settings.radius(12.); 4],
            false,
            &[
                (0., style::alpha(self.role("primary"), 0.22)),
                (1., style::alpha(self.role("primary"), 0.)),
            ],
        );
        v.card(
            [x + left + SPACE_MD, y, w - left - SPACE_MD, h],
            self.card(),
        );
        let located = feed::located(settings);
        let none = Value::Null;
        let doc = feed.weather.as_ref().map_or(&none, |w| &w.doc);
        let (now, daily, unit) = (&doc["current"], &doc["daily"], feed::unit(settings));
        let degrees =
            |v: &Value| Weather::degrees(v, settings).map_or("--".into(), |n| format!("{n}{unit}"));
        let body = height(v, FONT_BODY);
        if !located {
            let title = height(v, FONT_TITLE * 0.96);
            let text = v.c.block(
                v.font(FONT_BODY, 400),
                "Add your address or enable auto-locate in Location settings.",
                left - 64.,
                2,
            );
            let from = x + (left - 56. - text.w) / 2.;
            let top = y + (136. - title - SPACE_XS - text.h) / 2.;
            v.c.glyph(style::glyph("map-pin-off"), 44., from + 22., y + 68., soft);
            v.text(
                "No location set",
                (FONT_TITLE * 0.96, 700),
                from + 56.,
                top + title / 2.,
                text.w,
                fg,
            );
            v.c.write(&text, from + 56., top + title + SPACE_XS, soft);
        } else {
            let (code, day) = (now["weather_code"].as_i64(), now["is_day"] != 0);
            let known = code.is_some();
            // The text is on the sky.
            let (fg, soft) = if known { (0xffff_ffff, 0xffdc_e6f2) } else { (fg, soft) };
            // The picture ends and the text starts at nine nineteenths.
            let from = x + 4. + (left - 16.) * 0.9 / 1.9;
            if let Some(code) = code {
                let rect = [x, y, left, 136.];
                art::sky(v.c, rect, self.settings.radius(12.), code, day);
            } else {
                v.c.glyph(style::glyph("weather-cloud"), 96.8, from - 48.4, y + 68., soft);
            }
            let (from, room) = (from + SPACE_SM, x + left - 4. - from - SPACE_SM);
            let big = FONT_TITLE * 2.35;
            let (tall, small) = (height(v, big), height(v, FONT_CAPTION));
            let words = match code {
                Some(c) => Weather::describe(c, false).to_owned(),
                None if feed.loading(Source::Weather) => "Fetching forecast…".into(),
                None if !feed.weather_error.is_empty() => feed.weather_error.clone(),
                None => "Weather data unavailable".into(),
            };
            let place = feed
                .weather
                .as_ref()
                .filter(|_| settings.shell.show_location)
                .map(|w| &w.place);
            let mut at = y
                + (136.
                    - tall
                    - 2. * body
                    - 2. * SPACE_XS
                    - if place.is_some() { 2. + small } else { 0. })
                    / 2.;
            v.text(
                &if now["temperature_2m"].is_null() {
                    format!("--{unit}")
                } else {
                    degrees(&now["temperature_2m"])
                },
                (big, 700),
                from,
                at + tall / 2.,
                room,
                fg,
            );
            at += tall + SPACE_XS;
            let range = Weather::degrees(&daily["temperature_2m_min"][0], settings)
                .map_or("-- / --".into(), |low| {
                    format!("{low} / {}", degrees(&daily["temperature_2m_max"][0]))
                });
            v.text(
                &range,
                (FONT_BODY, 400),
                from,
                at + body / 2.,
                room,
                if known { soft } else { self.role("primary") },
            );
            at += body + SPACE_XS;
            v.text(&words, (FONT_BODY, 400), from, at + body / 2., room, fg);
            if let Some(place) = place {
                v.text(
                    place,
                    (FONT_CAPTION, 400),
                    from,
                    at + body + 2. + small / 2.,
                    room,
                    soft,
                );
            }
        }

        let format = &settings.shell.time_format;
        let time = |v: &Value| {
            v.as_str()
                .map_or("--".into(), |iso| feed::clock(iso, format))
        };
        let miles = feed::imperial(settings);
        let wind = now["wind_speed_10m"].as_f64().map_or("--".into(), |n| {
            let from = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"][((now["wind_direction_10m"]
                .as_f64()
                .unwrap_or(0.)
                + 22.5)
                / 45.)
                .rem_euclid(8.)
                as usize
                % 8];
            format!(
                "{:.0} {} {from}",
                if miles { n * 0.621371 } else { n },
                if miles { "mph" } else { "km/h" }
            )
        });
        let zone =
            doc["timezone"]
                .as_str()
                .map_or("--".into(), |name| {
                    match doc["timezone_abbreviation"].as_str() {
                        Some(short) if !short.is_empty() => format!(
                            "{short} ({})",
                            name.rsplit('/').next().unwrap_or(name).replace('_', " ")
                        ),
                        _ => name.to_owned(),
                    }
                });
        let mut rows = vec![
            (
                "temperature",
                "Feels Like",
                degrees(&now["apparent_temperature"]),
            ),
            (
                "temperature",
                "Low",
                degrees(&daily["temperature_2m_min"][0]),
            ),
            (
                "temperature-sun",
                "High",
                degrees(&daily["temperature_2m_max"][0]),
            ),
            ("wind", "Wind", wind),
            ("weather-sunrise", "Sunrise", time(&daily["sunrise"][0])),
            ("weather-sunset", "Sunset", time(&daily["sunset"][0])),
            (
                "mountain",
                "Elevation",
                doc["elevation"].as_f64().map_or("--".into(), |m| {
                    if miles {
                        format!("{}ft", (m * 3.28084) as i64)
                    } else {
                        format!("{}m", m as i64)
                    }
                }),
            ),
            (
                "sun",
                "UV Index",
                now["uv_index"]
                    .as_f64()
                    .map_or("--".into(), |n| format!("{n:.1}")),
            ),
            ("clock", "Timezone", zone),
        ];
        rows[0].0 = "thermometer";
        if !settings.shell.show_location {
            rows.pop();
        }
        // Small cards, three on a line.
        let (each, lines) = ((left - 2. * SPACE_SM) / 3., rows.len().div_ceil(3) as f64);
        let tall = (details - (lines - 1.) * SPACE_SM) / lines;
        for (i, (glyph, label, value)) in rows.iter().enumerate() {
            let (at, top) = (
                x + (i % 3) as f64 * (each + SPACE_SM),
                y + 136. + SPACE_MD + (i / 3) as f64 * (tall + SPACE_SM),
            );
            v.card([at, top, each, tall], self.card());
            let (mini, big) = (
                height(v, FONT_MINI),
                v.c.block(v.font(FONT_CAPTION, 700), value, each - 2. * SPACE_SM, 2),
            );
            let from = top + (tall - 20. - SPACE_XS - big.h) / 2.;
            v.c.glyph(
                style::glyph(glyph),
                16.,
                at + SPACE_SM + 8.,
                from + 10.,
                self.role("primary"),
            );
            v.text(
                label,
                (FONT_MINI, 400),
                at + SPACE_SM + 16. + SPACE_XS,
                from + 10.,
                each - 2. * SPACE_SM - 16. - SPACE_XS,
                soft,
            );
            v.c.write(&big, at + SPACE_SM, from + 20_f64.max(mini) + SPACE_XS, fg);
        }

        let (at, wide) = (x + left + 2. * SPACE_MD, w - left - 3. * SPACE_MD);
        let hourly = self.state.hourly;
        v.tabs(
            [at, y + SPACE_MD, wide, BUTTON],
            &[
                ("", "Daily", act(Act::Hourly(false))),
                ("", "Hourly", act(Act::Hourly(true))),
            ],
            Some(usize::from(hourly)),
            true,
            false,
        );
        let top = y + SPACE_MD + BUTTON + SPACE_XS;
        let hours = &doc["hourly"];
        // Tomorrow comes first; today is on the left.
        let skip = usize::from(daily["time"][0].as_str() == Some(&screen_time::key(0)));
        let count = if hourly {
            hours["time"].as_array()
        } else {
            daily["time"].as_array()
        }
        .map_or(0, |t| t.len().saturating_sub(if hourly { 0 } else { skip }))
        .min(7);
        // Rows share the height with the lines between them.
        let tall = ((h
            - 2. * SPACE_MD
            - BUTTON
            - (count.max(1) - 1) as f64
            - SPACE_XS * (2 * count.max(1) - 1) as f64)
            / count.max(1) as f64)
            .max(44.);
        if count == 0 {
            v.blank(
                [at, top, wide, y + h - SPACE_MD - top],
                "weather-cloud-off",
                "No forecast",
                "It shows here once a location is set.",
            );
        }
        for i in 0..count {
            let (code, day, name, value, text) = if hourly {
                let Some(code) = hours["weather_code"][i].as_i64() else {
                    break;
                };
                let rain = hours["precipitation_probability"][i].as_i64().unwrap_or(0);
                (
                    code,
                    hours["is_day"][i] != 0,
                    time(&hours["time"][i]),
                    degrees(&hours["temperature_2m"][i]),
                    format!("{} / Rain {rain}%", Weather::describe(code, true)),
                )
            } else {
                let n = i + skip;
                let Some(code) = daily["weather_code"][n].as_i64() else {
                    break;
                };
                (
                    code,
                    true,
                    style::date(
                        "%A",
                        screen_time::noon(daily["time"][n].as_str().unwrap_or_default()),
                    ),
                    format!(
                        "{} / {}",
                        degrees(&daily["temperature_2m_min"][n]),
                        degrees(&daily["temperature_2m_max"][n])
                    ),
                    Weather::describe(code, true).to_owned(),
                )
            };
            let small = height(v, FONT_CAPTION);
            let from = top + i as f64 * (tall + 2. * SPACE_XS + 1.);
            let first = from + (tall - body - 2. - small) / 2. + body / 2.;
            v.c.glyph(
                style::glyph(Weather::glyph(code, day)),
                16.8,
                at + 8.4,
                first,
                self.role(if day { "primary" } else { "secondary" }),
            );
            let used = self.right(
                v,
                &value,
                (FONT_BODY, 400),
                at + wide,
                first,
                wide * 0.7,
                fg,
            );
            v.text(
                &name,
                (FONT_BODY, 700),
                at + 16.8 + SPACE_XS,
                first,
                wide - 16.8 - SPACE_XS - SPACE_SM - used,
                fg,
            );
            v.text(
                &text,
                (FONT_CAPTION, 400),
                at,
                first + body / 2. + 2. + small / 2.,
                wide,
                soft,
            );
            if i > 0 {
                v.rule([at, from - SPACE_XS - 1., wide, 1.]);
            }
        }
    }

    // ---- Screen time ----

    pub fn ranges(&self, v: &mut View, [x, y, w, _]: Rect) -> f64 {
        let days = [1, 3, 14];
        let items: Vec<_> = ["Today", "3 days", "14 days"]
            .iter()
            .zip(days)
            .map(|(name, n)| ("", *name, act(Act::Range(n))))
            .collect();
        v.tabs(
            [x, y, w, BUTTON],
            &items,
            days.iter().position(|n| *n == self.state.range),
            true,
            false,
        );
        BUTTON + SPACE_SM
    }

    pub fn screen_time(&self, v: &mut View, [x, mut y, w, h]: Rect) -> f64 {
        let day = self.state.day.as_deref();
        let use_ = self.state.screen.summary(self.state.range, day);
        let (left, inner) = (x + SPACE_MD, w - 2. * SPACE_MD);
        let (fg, soft) = (self.role("on_surface"), self.role("on_surface_variant"));
        let (body, small) = (height(v, FONT_BODY), height(v, FONT_CAPTION));
        if let Some(day) = day {
            v.button(
                [x, y, v.button_width("chevron-left", "Back"), BUTTON],
                "chevron-left",
                "Back",
                Variant::Default,
                act(Act::Day(String::new())),
            );
            v.text(
                &style::date("%a · %b %d", screen_time::noon(day)),
                (FONT_BODY, 700),
                x + v.button_width("chevron-left", "Back") + SPACE_MD,
                y + BUTTON / 2.,
                w / 2.,
                fg,
            );
            y += BUTTON + SPACE_SM;
        }
        if use_.apps.is_empty() {
            v.card([x, y, w, h], self.card());
            v.blank(
                [x, y, w, h],
                "hourglass",
                "Nothing recorded yet",
                "Use an app for a while and it shows up here.",
            );
            return y + h;
        }

        // Who had how much of it as a ring, and when it was beside that.
        let card = 132. + SPACE_XS + small + 2. * SPACE_MD;
        v.card([x, y, w, card], self.card());
        let r = ((card - 2. * SPACE_MD) / 2.).min(inner * 0.18);
        let (cx, cy, thick) = (left + r, y + card / 2., r * 0.24);
        let ring = |part: f64, color: u32| v.c.ring(cx, cy, r, thick, part.min(1.), color);
        ring(1., self.role("outline"));
        let mut part: f64 = use_.apps.iter().take(5).map(|a| a.1 as f64).sum();
        for (app, seconds, _) in use_.apps.iter().take(5).rev() {
            // The later ones lie below the ones before them.
            ring(part / use_.total.max(1) as f64, self.series(app));
            part -= *seconds as f64;
        }
        let total = brief(use_.total);
        let hole = 2. * (r - thick) - SPACE_LG;
        let wide = v.c.line(v.font(32., 700), &total, None).w;
        let line = v.c.line(v.font(32. * (hole / wide).min(1.), 700), &total, None);
        v.c.write(&line, cx - line.w / 2., cy - line.h / 2., fg);
        let (left, inner) = (left + 2. * r + SPACE_LG, inner - 2. * r - SPACE_LG);
        let (top, count) = (y + SPACE_MD, use_.bars.len());
        let wide = (inner - 2. * (count - 1) as f64) / count as f64;
        let peak = use_.bars.iter().copied().max().unwrap_or(1).max(1) as f64;
        for (i, total) in use_.bars.iter().enumerate() {
            let at = left + i as f64 * (wide + 2.);
            let mut bottom = top + 132.;
            let mut rest = *total;
            for (app, _, bars) in use_.apps.iter().take(5) {
                let h = bars[i] as f64 * 132. / peak;
                v.c.fill([at, bottom - h, wide, h], [1.5; 4], self.series(app));
                bottom -= h;
                rest -= bars[i];
            }
            let h = rest.max(0) as f64 * 132. / peak;
            v.c.fill([at, bottom - h, wide, h], [0.; 4], self.role("outline"));
            let label = match use_.days.get(i) {
                Some(day) => style::date("%a", screen_time::noon(day)),
                None => match i {
                    0 => "12 AM",
                    6 => "6 AM",
                    12 => "12 PM",
                    18 => "6 PM",
                    _ => "",
                }
                .into(),
            };
            v.text(
                &label,
                (FONT_MINI, 400),
                at,
                top + 132. + SPACE_XS + small / 2.,
                60.,
                soft,
            );
            if let Some(day) = use_.days.get(i) {
                let rect = [at, top, wide, 132. + SPACE_XS + small];
                if v.over(rect) {
                    v.c.border(rect, [0.; 4], 1., self.role("hover"));
                }
                v.hits.push(bar::hit(rect, act(Act::Day(day.clone()))));
            }
        }
        y += card + 16.;
        v.text("MOST USED", (FONT_CAPTION, 700), x, y + small / 2., w, soft);
        y += small + SPACE_SM;
        let each = (w - SPACE_SM) / 2.;
        let most = use_.apps[0].1.max(1) as f64;
        for (i, (app, seconds, _)) in use_.apps.iter().enumerate() {
            let (at, top) = (
                x + (i % 2) as f64 * (each + SPACE_SM),
                y + (i / 2) as f64 * (52. + SPACE_SM),
            );
            v.card([at, top, each, 52.], self.card());
            v.c.fill(
                [at + SPACE_SM, top + 23., 6., 6.],
                [3.; 4],
                self.series(app),
            );
            let known = App::find(self.apps, app).map(|i| &self.apps[i]);
            if let Some(icon) = known.and_then(App::icon) {
                v.c.picture(icon, at + 22., top + 12., 28., 1.);
            }
            let (from, end) = (at + 58., at + each - SPACE_SM);
            let used = self.right(
                v,
                &brief(*seconds),
                (FONT_MINI * 0.85, 400),
                end,
                top + SPACE_SM + body / 2.,
                80.,
                soft,
            );
            v.text(
                known.map_or(app.as_str(), |a| &a.name),
                (FONT_BODY, 400),
                from,
                top + SPACE_SM + body / 2.,
                end - from - used - SPACE_SM,
                fg,
            );
            v.c.fill(
                [from, top + 38., end - from, 4.],
                [2.; 4],
                self.role("outline"),
            );
            v.c.fill(
                [from, top + 38., (end - from) * *seconds as f64 / most, 4.],
                [2.; 4],
                self.series(app),
            );
        }
        y + use_.apps.len().div_ceil(2) as f64 * (52. + SPACE_SM) - SPACE_SM
    }

    /// An app's own colour, spread around the primary one.
    fn series(&self, app: &str) -> u32 {
        let hash = app.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        });
        let t = (hash % 1000) as f64 / 1000.;
        let [_, r, g, b] = self
            .role("primary")
            .to_be_bytes()
            .map(|n| f64::from(n) / 255.);
        let (high, low) = (r.max(g).max(b), r.min(g).min(b));
        let d = high - low;
        let hue = if d == 0. {
            0.
        } else if high == r {
            ((g - b) / d).rem_euclid(6.)
        } else if high == g {
            (b - r) / d + 2.
        } else {
            (r - g) / d + 4.
        } / 6.;
        let sat = if high == 0. { 0. } else { d / high };
        let (hue, sat, val) = (
            (hue + t * 0.72).fract() * 6.,
            (sat * (0.82 + t * 0.22)).clamp(0.38, 0.82),
            (high * (0.86 + (1. - t) * 0.14)).clamp(0.52, 0.9),
        );
        let at = |n: f64| {
            let k = (n + hue).rem_euclid(6.);
            ((val - val * sat * k.min(4. - k).clamp(0., 1.)) * 255.).round() as u8
        };
        u32::from_be_bytes([255, at(5.), at(3.), at(1.)])
    }
}
