use super::*;

impl Page<'_> {
    // ---- Network ----

    pub fn network(&self, v: &mut View, [x, mut y, w, _]: Rect) -> f64 {
        let Some(net) = &self.state.feed.network else {
            return y;
        };
        let (title, body) = (height(v, FONT_TITLE), height(v, FONT_BODY));
        let (left, right, inner) = (x + SPACE_MD, x + w - SPACE_MD, w - 2. * SPACE_MD);
        let (fg, soft) = (self.role("on_surface"), self.role("on_surface_variant"));

        const SIDE: f64 = 48.;
        let (card, small) = (SIDE + 2. * SPACE_MD, height(v, FONT_CAPTION));
        v.slab([x, y, w, card], net.active.is_some(), false);
        let middle = y + card / 2.;
        let (name, detail) = if net.ok {
            (net.title.as_str(), net.detail.as_str())
        } else {
            (
                "Network service unavailable",
                "Install and enable NetworkManager to manage networks from here.",
            )
        };
        let wifi = net.aps.iter().any(|a| a.active);
        let on = net.active.is_some();
        v.badge(
            [left, middle - SIDE / 2., SIDE],
            if wifi {
                "wifi"
            } else if on {
                "network"
            } else {
                "plug-off"
            },
            self.role(if on { "primary" } else { "on_surface_variant" }),
            on,
        );
        let (from, room) = (
            left + SIDE + SPACE_MD,
            inner - SIDE - BUTTON - 2. * SPACE_MD,
        );
        self.heading(v, name, from, middle - small / 2. - 1., room);
        v.text(
            &if on {
                format!("Connected · {detail}")
            } else {
                detail.into()
            },
            (FONT_CAPTION, 400),
            from,
            middle + title / 2. + 1.,
            room,
            soft,
        );
        let button = [right - BUTTON, middle - BUTTON / 2., BUTTON, BUTTON];
        if let Some(id) = &net.active {
            v.tool(
                button,
                "plug-off",
                FONT_TITLE,
                "",
                Variant::Destructive,
                Some(run(
                    &[&["nmcli", "connection", "down", "uuid", id]],
                    Source::Network,
                )),
            );
        } else if let Some(device) = &net.idle {
            v.tool(
                button,
                "plug",
                FONT_TITLE,
                "",
                Variant::Default,
                Some(run(
                    &[&["nmcli", "device", "connect", device]],
                    Source::Network,
                )),
            );
        }
        y += card + SPACE_MD;
        if !net.ok {
            return y - SPACE_MD;
        }

        if let Some(prompt) = &self.state.prompt {
            y += self.prompt(v, prompt, [x, y, w]) + SPACE_MD;
        }

        if let Some(modem) = &net.modem {
            const TALL: f64 = 44.;
            v.card([x, y, w, TALL + 2. * SPACE_MD], self.card());
            let middle = y + SPACE_MD + TALL / 2.;
            v.badge(
                [left, y + SPACE_MD, TALL],
                match modem.signal {
                    Some(1..=33) => "antenna-bars-2",
                    Some(34..=66) => "antenna-bars-4",
                    Some(67..) => "antenna-bars-5",
                    _ => "antenna-bars-off",
                },
                self.role(if modem.on { "primary" } else { "on_surface_variant" }),
                modem.on,
            );
            let from = left + TALL + SPACE_MD;
            let room = inner - TALL - BUTTON - 2. * SPACE_MD;
            self.heading(v, "Mobile data", from, middle - small / 2. - 1., room);
            v.text(&modem.detail(), (FONT_CAPTION, 400), from, middle + title / 2. + 1., room, soft);
            v.tool(
                [right - BUTTON, middle - BUTTON / 2., BUTTON, BUTTON],
                if modem.on { "plug-off" } else { "plug" },
                FONT_TITLE,
                "",
                if modem.on { Variant::Destructive } else { Variant::Default },
                Some(if modem.on {
                    run(&[&["nmcli", "device", "disconnect", &modem.device]], Source::Network)
                } else if modem.saved {
                    run(
                        &[
                            &["nmcli", "radio", "wwan", "on"],
                            &["nmcli", "--wait", "40", "device", "connect", &modem.device],
                        ],
                        Source::Network,
                    )
                } else {
                    act(Act::Ask(center::Ask::Mobile(modem.device.clone())))
                }),
            );
            y += TALL + 3. * SPACE_MD;
        }

        if !net.vpns.is_empty() {
            let card = BUTTON + net.vpns.len() as f64 * (44. + SPACE_SM) + 2. * SPACE_MD;
            v.card([x, y, w, card], self.card());
            let mut at = y + SPACE_MD;
            self.titled(v, "shield-check", "VPNs", left, at + BUTTON / 2., inner);
            at += BUTTON + SPACE_SM;
            for (name, id, on) in &net.vpns {
                let (rect, middle) = ([left, at, inner, 44.], at + 22.);
                self.row(v, rect);
                v.c.glyph(
                    style::glyph("shield-check"),
                    FONT_TITLE,
                    left + SPACE_MD + 8.,
                    middle,
                    fg,
                );
                v.text(
                    name,
                    (FONT_BODY, if *on { 700 } else { 400 }),
                    left + SPACE_MD + 16. + SPACE_SM,
                    middle,
                    inner - 90.,
                    fg,
                );
                if *on {
                    v.c.glyph(
                        style::glyph("check"),
                        FONT_TITLE,
                        right - SPACE_MD - TOOL - SPACE_SM - 8.,
                        middle,
                        self.role("primary"),
                    );
                }
                v.tool(
                    [right - SPACE_MD - TOOL, middle - TOOL / 2., TOOL, TOOL],
                    if *on { "plug-off" } else { "plug" },
                    FONT_TITLE,
                    "",
                    if *on {
                        Variant::Destructive
                    } else {
                        Variant::Ghost
                    },
                    Some(run(
                        &[&[
                            "nmcli",
                            "connection",
                            if *on { "down" } else { "up" },
                            "uuid",
                            id,
                        ]],
                        Source::Network,
                    )),
                );
                at += 44. + SPACE_SM;
            }
            y += card + SPACE_MD;
        }

        let saved: Vec<_> = net
            .aps
            .iter()
            .filter(|a| !a.active && a.saved.is_some())
            .collect();
        let others: Vec<_> = net
            .aps
            .iter()
            .filter(|a| !a.active && a.saved.is_none())
            .collect();
        let rows = |n: usize| n as f64 * (44. + SPACE_XS);
        let active: Vec<_> = net.aps.iter().filter(|a| a.active).collect();
        let mut card = BUTTON + 2. * SPACE_MD;
        let nothing = match net.trouble {
            Some((what, advice)) => format!("{what}\n{advice}"),
            None if net.wifi => "No networks in range".into(),
            None => "Wi-Fi is off".into(),
        };
        if net.aps.is_empty() {
            let block = v.c.block(v.font(FONT_BODY, 400), &nothing, inner, 4);
            card += SPACE_SM + block.h.max(body);
        }
        for (list, headed) in [(&active, false), (&saved, true), (&others, true)] {
            if !list.is_empty() {
                card += SPACE_SM + rows(list.len()) - SPACE_XS
                    + if headed { small + SPACE_XS } else { 0. };
            }
        }
        v.card([x, y, w, card], self.card());
        let mut at = y + SPACE_MD;
        let middle = at + BUTTON / 2.;
        self.titled(
            v,
            if net.wifi { "wifi" } else { "wifi-off" },
            "Wi-Fi",
            left,
            middle,
            inner,
        );
        let radio = self.status.switching[Radio::Wifi as usize];
        let mut end = right
            - v.toggle(
                right,
                middle,
                false,
                net.wifi,
                (!radio).then_some(Action::Toggle(Radio::Wifi)),
            )
            - SPACE_MD;
        v.tool(
            [end - TOOL, middle - TOOL / 2., TOOL, TOOL],
            "refresh",
            FONT_TITLE,
            "",
            Variant::Ghost,
            Some(act(Act::Rescan(Source::Network))),
        );
        end -= TOOL + SPACE_MD;
        if self.state.feed.busy > 0 {
            self.spinner(v, end - 8., middle);
        }
        at += BUTTON;
        if net.aps.is_empty() {
            self.note(v, &nothing, left, at + SPACE_SM, inner);
        }
        for (list, head) in [(&active, ""), (&saved, "Saved"), (&others, "Available")] {
            if list.is_empty() {
                continue;
            }
            at += SPACE_SM;
            if !head.is_empty() {
                v.text(
                    head,
                    (FONT_CAPTION, 700),
                    left,
                    at + small / 2.,
                    inner,
                    soft,
                );
                at += small + SPACE_XS;
            }
            for ap in list {
                let (rect, middle) = ([left, at, inner, 44.], at + 22.);
                self.row(v, rect);
                let bars = match ap.signal {
                    80.. => "wifi",
                    60.. => "wifi-3",
                    35.. => "wifi-2",
                    15.. => "wifi-1",
                    _ => "wifi-0",
                };
                v.c.glyph(
                    style::glyph(bars),
                    FONT_TITLE,
                    left + SPACE_MD + 8.,
                    middle,
                    if ap.active { self.role("primary") } else { fg },
                );
                let mut end = right - SPACE_MD;
                if let (Some(id), false) = (&ap.saved, ap.active) {
                    v.tool(
                        [end - TOOL, middle - TOOL / 2., TOOL, TOOL],
                        "trash",
                        FONT_TITLE,
                        "",
                        Variant::Ghost,
                        Some(run(
                            &[&["nmcli", "connection", "delete", "uuid", id]],
                            Source::Network,
                        )),
                    );
                    end -= TOOL;
                } else if ap.active {
                    v.c.glyph(
                        style::glyph("check"),
                        FONT_TITLE,
                        end - 8.,
                        middle,
                        self.role("primary"),
                    );
                    end -= 16.;
                }
                let edge = end;
                end -= SPACE_SM;
                end -= self.right(
                    v,
                    &format!("{}%", ap.signal),
                    (FONT_CAPTION, 400),
                    end,
                    middle,
                    60.,
                    soft,
                ) + SPACE_SM;
                if ap.secure {
                    v.c.glyph(style::glyph("lock"), FONT_TITLE, end - 8., middle, soft);
                    end -= 16. + SPACE_SM;
                }
                let start = left + SPACE_MD + 16. + SPACE_SM;
                v.text(
                    &ap.ssid,
                    (FONT_BODY, if ap.active { 700 } else { 400 }),
                    start,
                    middle,
                    end - start,
                    fg,
                );
                let action = match &ap.saved {
                    _ if ap.active => None,
                    Some(id) => Some(run(&[&["nmcli", "connection", "up", "uuid", id]], Source::Network)),
                    None if ap.enterprise => {
                        Some(act(Act::Ask(center::Ask::Company(ap.ssid.clone()))))
                    }
                    None if ap.secure => Some(act(Act::Ask(center::Ask::Wifi(ap.ssid.clone())))),
                    None => Some(run(&[&["nmcli", "device", "wifi", "connect", &ap.ssid]], Source::Network)),
                };
                if let Some(action) = action {
                    v.hits.push(bar::hit([left, at, edge - left, 44.], action));
                }
                at += 44. + SPACE_XS;
            }
            at -= SPACE_XS;
        }
        y + card
    }

    // ---- Bluetooth ----

    pub fn bluetooth(&self, v: &mut View, [x, mut y, w, h]: Rect) -> f64 {
        let end = y + h;
        let Some(b) = &self.state.feed.bluetooth else {
            return y;
        };
        let (left, right, inner) = (x + SPACE_MD, x + w - SPACE_MD, w - 2. * SPACE_MD);
        let (fg, soft) = (self.role("on_surface"), self.role("on_surface_variant"));
        let body = height(v, FONT_BODY);
        let card = 2. * BUTTON + SPACE_SM + 2. * SPACE_MD;
        v.card([x, y, w, card], self.card());
        let middle = y + SPACE_MD + BUTTON / 2.;
        self.titled(
            v,
            if b.powered {
                "bluetooth"
            } else {
                "bluetooth-off"
            },
            "Bluetooth",
            left,
            middle,
            inner,
        );
        let there = !b.adapter.is_empty();
        let ready = there && !self.status.switching[Radio::Bluetooth as usize];
        let edge = right
            - v.toggle(
                right,
                middle,
                false,
                b.powered,
                ready.then_some(Action::Toggle(Radio::Bluetooth)),
            )
            - SPACE_SM;
        v.tool(
            [edge - TOOL, middle - TOOL / 2., TOOL, TOOL],
            "refresh",
            FONT_TITLE,
            "",
            Variant::Ghost,
            (b.powered && !b.scanning).then(|| act(Act::Rescan(Source::Bluetooth))),
        );
        if b.scanning {
            self.spinner(v, edge - TOOL - SPACE_SM - 8., middle);
        }
        let middle = middle + BUTTON + SPACE_SM;
        v.text(
            "Visible to nearby devices",
            (FONT_CAPTION, 400),
            left + 18. + SPACE_SM,
            middle,
            inner,
            soft,
        );
        v.toggle(
            right,
            middle,
            false,
            b.visible,
            b.powered.then(|| {
                run(
                    &[&[
                        "busctl",
                        "set-property",
                        "org.bluez",
                        &b.adapter,
                        "org.bluez.Adapter1",
                        "Discoverable",
                        "b",
                        if b.visible { "false" } else { "true" },
                    ]],
                    Source::Bluetooth,
                )
            }),
        );
        y += card + SPACE_MD;
        let none = match () {
            _ if !b.ok => Some(("Bluetooth is unavailable", "Its service is not running.")),
            _ if b.trouble.is_some() => b.trouble,
            _ if !b.powered => Some(("Bluetooth is off", "Turn it on to see your devices.")),
            _ if b.devices.is_empty() => {
                Some(("No devices yet", "Scan to look for devices nearby."))
            }
            _ => None,
        };
        if let Some((title, text)) = none {
            v.card([x, y, w, end - y], self.card());
            v.blank([x, y, w, end - y], "bluetooth", title, text);
            return end;
        }

        for (head, test) in [
            ("Connected", (|d| d.connected) as fn(&feed::Device) -> bool),
            ("Paired", |d| d.paired && !d.connected),
            ("Available", |d| !d.paired && !d.connected),
        ] {
            let list: Vec<_> = b.devices.iter().filter(|d| test(d)).collect();
            if list.is_empty() {
                continue;
            }
            let open = |d: &feed::Device| self.state.expanded.contains(&d.path);
            let more = 2. * (SPACE_SM + TOOL);
            let tall = list
                .iter()
                .map(|d| 44. + SPACE_SM + if open(d) { more } else { 0. })
                .sum::<f64>();
            let card = body + tall + 2. * SPACE_MD;
            v.card([x, y, w, card], self.card());
            let mut at = y + SPACE_MD;
            v.text(head, (FONT_BODY, 700), left, at + body / 2., inner, fg);
            at += body + SPACE_SM;
            for d in list {
                let h = 44. + if open(d) { more } else { 0. };
                self.row(v, [left, at, inner, h]);
                let (middle, edge) = (at + 22., right - SPACE_MD);
                v.c.glyph(
                    style::glyph(kind(&d.icon, &d.name)),
                    FONT_BODY,
                    left + SPACE_MD + 7.,
                    middle,
                    if d.connected {
                        self.role("primary")
                    } else {
                        fg
                    },
                );
                let mut end = edge;
                if d.paired {
                    let adapter = d.path.rsplit_once('/').map_or("", |p| p.0);
                    v.tool(
                        [end - TOOL, middle - TOOL / 2., TOOL, TOOL],
                        "trash",
                        FONT_BODY,
                        "",
                        Variant::Ghost,
                        Some(run(
                            &[&[
                                "busctl",
                                "call",
                                "org.bluez",
                                adapter,
                                "org.bluez.Adapter1",
                                "RemoveDevice",
                                "o",
                                &d.path,
                            ]],
                            Source::Bluetooth,
                        )),
                    );
                    end -= TOOL + SPACE_SM;
                }
                let call = |name: &str| {
                    run(
                        &[&[
                            "busctl",
                            "--timeout=40",
                            "call",
                            "org.bluez",
                            &d.path,
                            "org.bluez.Device1",
                            name,
                        ]],
                        Source::Bluetooth,
                    )
                };
                let (glyph, variant, action) = match (d.connected, d.paired) {
                    (true, _) => ("plug-off", Variant::Destructive, call("Disconnect")),
                    (_, true) => ("plug", Variant::Default, call("Connect")),
                    _ => {
                        let device = |rest: &[&str]| {
                            feed::args(&[&["busctl", rest[0], "org.bluez", &d.path], &rest[1..]].concat())
                        };
                        let own = "org.bluez.Device1";
                        (
                            "bluetooth",
                            Variant::Default,
                            // Codes are asked for by `pairing`.
                            Action::Center(Act::Run(
                                vec![
                                    device(&["call", own, "Pair"]),
                                    device(&["set-property", own, "Trusted", "b", "true"]),
                                    device(&["call", own, "Connect"]),
                                ],
                                Source::Bluetooth,
                            )),
                        )
                    }
                };
                v.tool(
                    [end - TOOL, middle - TOOL / 2., TOOL, TOOL],
                    glyph,
                    FONT_BODY,
                    "",
                    variant,
                    (self.state.feed.busy == 0).then_some(action),
                );
                end -= TOOL + SPACE_SM;
                let pill = d.battery.map(|n| (battery_glyph(n as f64), n)).or_else(|| {
                    d.signal
                        .filter(|_| !d.connected)
                        .map(|n| ("antenna-bars-5", n))
                });
                if let Some((glyph, n)) = pill {
                    end -= self.right(
                        v,
                        &format!("{n}%"),
                        (FONT_CAPTION, 400),
                        end,
                        middle,
                        60.,
                        soft,
                    ) + SPACE_XS;
                    v.c.glyph(style::glyph(glyph), FONT_BODY, end - 7., middle, soft);
                    end -= 14. + SPACE_SM;
                }
                let start = left + SPACE_MD + 14. + SPACE_SM;
                v.text(
                    if d.name.is_empty() {
                        "Unknown device"
                    } else {
                        &d.name
                    },
                    (FONT_BODY, if d.connected { 700 } else { 400 }),
                    start,
                    middle,
                    end - start,
                    fg,
                );
                v.hits.push(bar::hit(
                    [left, at, end - left, 44.],
                    act(Act::Expand(d.path.clone())),
                ));
                if open(d) {
                    let middle = at + 44. + SPACE_XS + TOOL / 2.;
                    v.text(
                        "Auto-reconnect",
                        (FONT_CAPTION, 400),
                        start,
                        middle,
                        inner,
                        soft,
                    );
                    v.toggle(
                        edge,
                        middle,
                        true,
                        d.trusted,
                        d.paired.then(|| {
                            run(
                                &[&[
                                    "busctl",
                                    "set-property",
                                    "org.bluez",
                                    &d.path,
                                    "org.bluez.Device1",
                                    "Trusted",
                                    "b",
                                    if d.trusted { "false" } else { "true" },
                                ]],
                                Source::Bluetooth,
                            )
                        }),
                    );
                    let middle = middle + TOOL + SPACE_SM;
                    v.text("Address", (FONT_CAPTION, 400), start, middle, inner, soft);
                    self.right(
                        v,
                        &d.address,
                        (FONT_CAPTION, 400),
                        edge,
                        middle,
                        inner / 2.,
                        fg,
                    );
                }
                at += h + SPACE_SM;
            }
            y += card + SPACE_MD;
        }
        y - SPACE_MD
    }

}
