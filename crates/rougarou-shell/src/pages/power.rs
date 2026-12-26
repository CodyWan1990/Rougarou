use super::*;

impl Page<'_> {
    // ---- Power ----

    fn meter(&self, v: &View, [x, y, w]: [f64; 3], value: f64, color: u32) {
        v.c.fill([x, y, w, 8.], [4.; 4], self.role("surface"));
        v.c.fill([x, y, w * value.clamp(0., 1.), 8.], [4.; 4], color);
    }

    pub fn power(&self, v: &mut View, [x, mut y, w, h]: Rect) -> f64 {
        let Some(p) = &self.state.feed.power else {
            v.blank(
                [x, y, w, h],
                "battery-charging-2",
                "Checking power status…",
                "Looking for batteries and power profiles.",
            );
            return y + h;
        };
        let (left, right, inner) = (x + SPACE_MD, x + w - SPACE_MD, w - 2. * SPACE_MD);
        let (fg, soft) = (self.role("on_surface"), self.role("on_surface_variant"));
        let small = height(v, FONT_CAPTION);
        let top = y;
        // Opens a card with its heading and returns where its content starts.
        let card = |v: &View, y: f64, name: &str, content: f64| {
            v.card(
                [x, y, w, BUTTON + SPACE_SM + content + 2. * SPACE_MD],
                self.card(),
            );
            let glyph = match name {
                "Power Profile" => "gauge",
                "Battery Health" => "heart",
                "Connected Devices" => "bluetooth",
                _ => "battery-charging-2",
            };
            self.titled(v, glyph, name, left, y + SPACE_MD + BUTTON / 2., inner);
            y + SPACE_MD + BUTTON + SPACE_SM
        };
        for b in &p.batteries {
            let times = b.left > 0;
            let rows = usize::from(times) + usize::from(b.watts > 0.05);
            const TALL: f64 = 96.;
            let content = TALL;
            let mut at = card(v, y, "Battery", content);
            let plugged = matches!(b.state, 1 | 4 | 5);
            let color = self.role(match () {
                _ if b.percent <= 20. && b.state == 2 => "error",
                _ if plugged => "tertiary",
                _ => "primary",
            });
            let long = (inner * 0.42).min(210.);
            let picture = [left, at, long, TALL];
            let back = self.role("surface");
            art::battery(v.c, picture, b.percent / 100., color, fg, back);
            if plugged {
                let (cx, cy) = (left + long / 2. - 5., at + TALL / 2.);
                art::disc(v.c, cx, cy, 19., back);
                v.c.glyph(style::glyph("bolt"), 24., cx, cy, color);
            }
            // What is known about it stands beside it, in the middle.
            let big = height(v, FONT_TITLE * 1.6);
            let from = left + long + SPACE_LG;
            at += (TALL - big - small - rows as f64 * (SPACE_XS + small)) / 2.;
            v.text(
                &format!("{:.0}%", b.percent),
                (FONT_TITLE * 1.6, 700),
                from,
                at + big / 2.,
                right - from,
                fg,
            );
            let state = match b.state {
                1 => "Charging",
                2 => "Discharging",
                3 => "Empty",
                4 => "Fully charged",
                5 => "Pending charge",
                6 => "Pending discharge",
                _ => "Unknown",
            };
            v.text(
                state,
                (FONT_CAPTION, 700),
                from,
                at + big + small / 2.,
                right - from,
                color,
            );
            at += big + small;
            let time = duration(b.left as u64 / 60);
            for (glyph, text) in [
                (
                    "clock",
                    times.then(|| {
                        if b.state == 1 {
                            format!("{time} until full")
                        } else {
                            format!("{time} remaining")
                        }
                    }),
                ),
                (
                    "bolt",
                    (b.watts > 0.05).then(|| format!("{:.1} W", b.watts)),
                ),
            ] {
                let Some(text) = text else { continue };
                at += SPACE_XS;
                v.c.glyph(
                    style::glyph(glyph),
                    FONT_CAPTION,
                    from + 6.5,
                    at + small / 2.,
                    soft,
                );
                v.text(
                    &text,
                    (FONT_CAPTION, 400),
                    from + FONT_CAPTION + SPACE_XS,
                    at + small / 2.,
                    right - from - FONT_CAPTION - SPACE_XS,
                    soft,
                );
                at += small;
            }
            y += BUTTON + SPACE_SM + content + 2. * SPACE_MD + SPACE_MD;
        }
        let order: Vec<_> = [
            ("power-saver", "powersaver", "Power saver"),
            ("balanced", "balanced", "Balanced"),
            ("performance", "performance", "Performance"),
        ]
        .into_iter()
        .filter(|o| p.profiles.iter().any(|p| p == o.0))
        .collect();
        if !order.is_empty() {
            let degraded = !p.degraded.is_empty();
            const DIAL: f64 = 86.;
            let content = DIAL + ROW + if degraded { SPACE_SM + small } else { 0. };
            let at = card(v, y, "Power Profile", content);
            let now = order.iter().position(|o| o.0 == p.profile);
            let part = now.map_or(0., |i| (i as f64 + 0.5) / order.len() as f64);
            let zones: Vec<_> = order
                .iter()
                .enumerate()
                .map(|(i, o)| {
                    let color = self.role(match o.0 {
                        "performance" => "error",
                        "power-saver" => "tertiary",
                        _ => "primary",
                    });
                    style::alpha(color, if now == Some(i) { 1. } else { 0.3 })
                })
                .collect();
            art::dial(v.c, x + w / 2., at + DIAL - SPACE_MD, DIAL - SPACE_SM, part, &zones, fg);
            let at = at + DIAL;
            let items: Vec<_> = order
                .iter()
                .map(|o| {
                    (
                        o.1,
                        o.2,
                        run(
                            &[&[
                                "busctl",
                                "set-property",
                                feed::PROFILES.0,
                                feed::PROFILES.1,
                                feed::PROFILES.0,
                                "ActiveProfile",
                                "s",
                                o.0,
                            ]],
                            Source::Power,
                        ),
                    )
                })
                .collect();
            v.tabs(
                [left, at, inner, ROW],
                &items,
                order.iter().position(|o| o.0 == p.profile),
                true,
                false,
            );
            if degraded {
                let middle = at + ROW + SPACE_SM + small / 2.;
                v.c.glyph(
                    style::glyph("alert-triangle"),
                    FONT_CAPTION,
                    left + 6.5,
                    middle,
                    self.role("error"),
                );
                v.text(
                    "Performance unavailable",
                    (FONT_CAPTION, 400),
                    left + FONT_CAPTION + SPACE_XS,
                    middle,
                    inner,
                    soft,
                );
            }
            y += BUTTON + SPACE_SM + content + 2. * SPACE_MD + SPACE_MD;
        }
        for b in &p.batteries {
            if let Some(on) = b.limit {
                let at = card(v, y, "Battery charging", TOOL + SPACE_SM + small);
                v.text(
                    "Use charge thresholds",
                    (FONT_BODY, 400),
                    left,
                    at + TOOL / 2.,
                    inner,
                    fg,
                );
                v.toggle(
                    right,
                    at + TOOL / 2.,
                    false,
                    on,
                    Some(run(
                        &[&[
                            "busctl",
                            "call",
                            "org.freedesktop.UPower",
                            &b.path,
                            "org.freedesktop.UPower.Device",
                            "EnableChargeThreshold",
                            "b",
                            if on { "false" } else { "true" },
                        ]],
                        Source::Power,
                    )),
                );
                let text = match b.ends {
                    _ if !on => "Can charge to 100%".into(),
                    [0, end] => format!("Stops at {end}%"),
                    [start, end] => format!("Starts below {start}% · Stops at {end}%"),
                };
                v.text(
                    &text,
                    (FONT_CAPTION, 400),
                    left,
                    at + TOOL + SPACE_SM + small / 2.,
                    inner,
                    soft,
                );
                y += BUTTON + SPACE_SM + TOOL + SPACE_SM + small + 3. * SPACE_MD;
            }
            if b.health > 0. {
                let at = card(v, y, "Battery Health", small + SPACE_SM + 8.);
                v.text(
                    "Of design capacity",
                    (FONT_CAPTION, 400),
                    left,
                    at + small / 2.,
                    inner,
                    soft,
                );
                self.right(
                    v,
                    &format!("{:.0}%", b.health),
                    (FONT_CAPTION, 700),
                    right,
                    at + small / 2.,
                    80.,
                    fg,
                );
                self.meter(
                    v,
                    [left, at + small + SPACE_SM, inner],
                    b.health / 100.,
                    self.role("primary"),
                );
                y += BUTTON + SPACE_SM + small + SPACE_SM + 8. + 3. * SPACE_MD;
            }
        }
        if !p.devices.is_empty() {
            let content = p.devices.len() as f64 * (TOOL + SPACE_XS) - SPACE_XS;
            let mut at = card(v, y, "Connected Devices", content);
            for d in &p.devices {
                let middle = at + TOOL / 2.;
                v.c.glyph(
                    style::glyph(device_glyph(d)),
                    FONT_BODY,
                    left + 7.,
                    middle,
                    fg,
                );
                v.text(
                    if d.name.is_empty() {
                        "Unknown device"
                    } else {
                        &d.name
                    },
                    (FONT_CAPTION, 400),
                    left + 14. + SPACE_SM,
                    middle,
                    inner - 80.,
                    fg,
                );
                self.right(
                    v,
                    &format!("{:.0}%", d.percent),
                    (FONT_CAPTION, 400),
                    right,
                    middle,
                    60.,
                    soft,
                );
                at += TOOL + SPACE_XS;
            }
            y += BUTTON + SPACE_SM + content + 3. * SPACE_MD;
        }
        if y > top {
            return y - SPACE_MD;
        }
        v.blank(
            [x, y, w, h],
            "battery-charging-2",
            "No power information",
            "No batteries or power profiles were detected.",
        );
        y + h
    }

}
