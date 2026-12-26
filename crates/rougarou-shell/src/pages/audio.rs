use super::*;

impl Page<'_> {
    // ---- Audio ----

    pub fn audio(&self, v: &mut View, [x, y, w, h]: Rect) {
        let Some(audio) = &self.state.feed.audio else {
            return;
        };
        let (title, small) = (height(v, FONT_TITLE), height(v, FONT_CAPTION));
        let top = if self.settings.overdrive { 150. } else { 100. };
        let each = (w - SPACE_MD) / 2.;
        // A narrow card shrinks the picture, never the words.
        let scale = ((each - 90.) / 150.).clamp(0.55, 1.);
        let side_w = 78. * scale;
        let card = 112. + 2. * SPACE_SM;
        for input in [false, true] {
            let left = x + if input { each + SPACE_MD } else { 0. };
            v.card([left, y, each, card], self.card());
            let (left, right) = (left + SPACE_MD, left + each - SPACE_MD);
            let (node, list) = (
                audio.current(input),
                if input { &audio.inputs } else { &audio.outputs },
            );
            let label = match node {
                Some(n) => &n.label,
                None if !audio.ok => "Audio unavailable",
                None => {
                    if input {
                        "No input device selected"
                    } else {
                        "No output device selected"
                    }
                }
            };
            let at = y + SPACE_MD;
            let key = if input { Key::Input } else { Key::Output };
            let value = node.map(|n| self.state.value(key, n.percent / top));
            let muted = node.is_some_and(|n| n.muted);
            let mute = if input {
                ["pactl", "set-source-mute", "@DEFAULT_SOURCE@", "toggle"]
            } else {
                ["pactl", "set-sink-mute", "@DEFAULT_SINK@", "toggle"]
            };
            let color = self.role(if muted {
                "error"
            } else if node.is_some() {
                "primary"
            } else {
                "on_surface_variant"
            });
            // What makes the sound or hears it; pressing that silences it.
            let side = [left - SPACE_XS, y + SPACE_SM, side_w, card - 2. * SPACE_SM];
            let (cx, cy) = (side[0] + (side_w / 2. - 6. * scale), y + card / 2.);
            let level = value.filter(|_| !muted).map_or(0., |n| (n * top / 100.).min(1.));
            let (case, edge) = (self.role("surface"), self.role("outline"));
            if input {
                let ink = self.role("on_surface_variant");
                art::microphone(v.c, cx + 4. * scale, cy, 0.76 * scale, level, [case, edge, ink, color]);
            } else {
                let cone = self.role("surface_variant");
                art::speaker(v.c, cx - 4. * scale, cy, 0.68 * scale, level, [case, edge, cone, color]);
            }
            if muted {
                v.badge([side[0] + side_w - 26., side[1] + side[3] - 26., 26.], "volume-mute", color, true);
            }
            if node.is_some() {
                if v.over(side) {
                    v.c.border(side, [self.settings.radius(10.); 4], 1., color);
                }
                v.hits.push(bar::hit(side, run(&[&mute], Source::Audio)));
            }
            v.tool(
                [right - 24., at + title / 2. - BUTTON / 2., 24., BUTTON],
                "more-vertical",
                FONT_BODY,
                "",
                Variant::Ghost,
                (!list.is_empty())
                    .then(|| act(Act::Menu(if input { Menu::Input } else { Menu::Output }))),
            );
            let from = left + side_w + SPACE_SM;
            let name = if input { "Input" } else { "Output" };
            self.heading(v, name, from, at + title / 2., right - 24. - from);
            let line =
                v.c.line(v.font(FONT_CAPTION, 400), label, Some(right - from))
                    .middle();
            v.c.write(
                &line,
                from,
                at + title + (small - line.h) / 2.,
                self.role("on_surface_variant"),
            );
            let meter = y + card - SPACE_MD - 14.;
            v.text(
                &format!("{:.0}%", value.unwrap_or(0.) * top),
                (FONT_HEADER, 700),
                from,
                (at + title + small + meter) / 2.,
                right - from,
                self.role("on_surface"),
            );
            v.meter(
                [from, meter, right - from],
                16.,
                top / 100.,
                value,
                act(Act::Slide(key)),
            );
        }

        let y = y + card + SPACE_MD;
        let h = h - card - SPACE_MD;
        v.card([x, y, w, h], self.card());
        let figure =
            v.c.line(
                v.font(FONT_BODY, 700),
                if self.settings.overdrive {
                    "150%"
                } else {
                    "100%"
                },
                None,
            )
            .w
            .ceil();
        let (left, inner) = (x + SPACE_MD, w - 2. * SPACE_MD);
        self.titled(v, "apps", "Apps", left, y + SPACE_MD + title / 2., inner);
        let at = y + SPACE_MD + title + SPACE_SM;
        if !audio.ok || audio.streams.is_empty() {
            let (title, text) = if audio.ok {
                (
                    "Nothing is playing",
                    "Apps that play sound show up here with their own volume.",
                )
            } else {
                ("Audio unavailable", "PipeWire is not active.")
            };
            v.blank(
                [left, at, inner, y + h - SPACE_MD - at],
                "volume-high",
                title,
                text,
            );
            return;
        }
        self.list(
            v,
            [left, at, inner, y + h - SPACE_MD - at],
            |v, x, mut y, w| {
                for n in &audio.streams {
                    let (body, middle) = (height(v, FONT_BODY), y + 28.);
                    self.row(v, [x, y, w, 56.]);
                    let app = [&n.icon, &n.label]
                        .into_iter()
                        .find_map(|id| App::find(self.apps, id))
                        .and_then(|i| self.apps.get(i));
                    let mut left = x + SPACE_MD;
                    if let Some(icon) = app.and_then(App::icon) {
                        v.c.picture(icon, left, middle - 14., 28., 1.);
                        left += 28. + SPACE_SM;
                    }
                    let mut right = x + w - SPACE_MD - BUTTON;
                    let id = n.id.to_string();
                    v.tool(
                        [right, middle - 16., BUTTON, BUTTON],
                        if n.muted {
                            "volume-mute"
                        } else {
                            "volume-high"
                        },
                        FONT_BODY,
                        "",
                        if n.muted {
                            Variant::Destructive
                        } else {
                            Variant::Default
                        },
                        Some(run(
                            &[&["pactl", "set-sink-input-mute", &id, "toggle"]],
                            Source::Audio,
                        )),
                    );
                    right -= SPACE_XS + BUTTON;
                    v.tool(
                        [right, middle - 16., BUTTON, BUTTON],
                        "headphones",
                        FONT_BODY,
                        "",
                        Variant::Ghost,
                        Some(act(Act::Menu(Menu::Stream(n.id)))),
                    );
                    right -= SPACE_MD;
                    let value = self.state.value(Key::Stream(n.id), n.percent / top);
                    let line = y + SPACE_SM + body / 2.;
                    self.right(
                        v,
                        &format!("{:.0}%", value * top),
                        (FONT_BODY, 700),
                        right,
                        line,
                        figure,
                        self.role("on_surface"),
                    );
                    let room = right - figure - SPACE_SM - left;
                    let used = v.text(
                        app.map_or(&n.label, |a| &a.name),
                        (FONT_BODY, 700),
                        left,
                        line,
                        room,
                        self.role("on_surface"),
                    );
                    if n.detail != n.label {
                        v.text(
                            &n.detail,
                            (FONT_CAPTION, 400),
                            left + used + SPACE_XS,
                            line,
                            room - used - SPACE_XS,
                            self.role("on_surface_variant"),
                        );
                    }
                    v.meter(
                        [left, y + SPACE_SM + body + 11., right - left],
                        9.,
                        top / 100.,
                        Some(value),
                        act(Act::Slide(Key::Stream(n.id))),
                    );
                    y += 56. + SPACE_SM;
                }
                y - SPACE_SM
            },
        );
    }

    /// A form in a card. Returns its height.
    pub(super) fn prompt(&self, v: &mut View, prompt: &center::Prompt, [x, y, w]: [f64; 3]) -> f64 {
        let title = height(v, FONT_TITLE);
        let (left, right, inner) = (x + SPACE_MD, x + w - SPACE_MD, w - 2. * SPACE_MD);
        let note = prompt.note();
        let block = v.c.block(v.font(FONT_CAPTION, 400), note, inner, 6);
        let said = if note.is_empty() { 0. } else { block.h + SPACE_SM };
        let fields = prompt.blanks.len() as f64 * (ROW + SPACE_SM);
        let card = title + SPACE_SM + said + fields + BUTTON + 2. * SPACE_MD;
        v.card([x, y, w, card], self.card());
        let mut at = y + SPACE_MD;
        self.heading(v, &prompt.title(), left, at + title / 2., inner - BUTTON);
        at += title + SPACE_SM;
        if !note.is_empty() {
            v.c.write(&block, left, at, self.role("on_surface_variant"));
            at += said;
        }
        v.c.private.set(prompt.reveal);
        for (i, blank) in prompt.blanks.iter().enumerate() {
            let text = if blank.secret && !prompt.reveal {
                "•".repeat(blank.value.chars().count())
            } else {
                blank.value.clone()
            };
            let eye = if blank.secret { ROW + SPACE_SM } else { 0. };
            let rect = [left, at, inner - eye, ROW];
            if !blank.choices.is_empty() {
                self.row(v, rect);
                if i == prompt.at {
                    v.c.border(rect, [self.settings.radius(6.); 4], 1.5, self.role("primary"));
                }
                let middle = at + ROW / 2.;
                v.text(&text, (FONT_BODY, 400), left + SPACE_MD + 3., middle, rect[2] - 2. * SPACE_MD - 24., self.role("on_surface"));
                v.c.glyph(style::glyph("selector"), FONT_BODY, right - SPACE_MD - 8., middle, self.role("on_surface_variant"));
                v.hits.push(bar::hit(rect, act(Act::Blank(i))));
            } else if i == prompt.at {
                v.field(rect, &text, blank.label, 1., self.state.cursor);
            } else {
                self.row(v, rect);
                let (text, role) = if text.is_empty() {
                    (blank.label, "on_surface_variant")
                } else {
                    (text.as_str(), "on_surface")
                };
                v.text(
                    text,
                    (FONT_BODY, 400),
                    left + SPACE_MD + 3.,
                    at + ROW / 2.,
                    rect[2] - 2. * SPACE_MD - 3.,
                    self.role(role),
                );
                v.hits.push(bar::hit(rect, act(Act::Blank(i))));
            }
            if blank.secret {
                v.tool(
                    [right - ROW, at, ROW, ROW],
                    if prompt.reveal { "eye-off" } else { "eye" },
                    FONT_TITLE,
                    "",
                    Variant::Ghost,
                    Some(act(Act::Reveal)),
                );
            }
            at += ROW + SPACE_SM;
        }
        let label = match prompt.ask {
            center::Ask::Event(None) => "Add",
            center::Ask::Event(_) => "Save",
            _ => "Connect",
        };
        let join = v.button_width("", label);
        v.tool(
            [left, at, join, BUTTON],
            "",
            FONT_BODY,
            label,
            Variant::Primary,
            prompt.ready().then(|| act(Act::Submit)),
        );
        v.button(
            [
                left + join + SPACE_SM,
                at,
                v.button_width("", "Cancel"),
                BUTTON,
            ],
            "",
            "Cancel",
            Variant::Ghost,
            act(Act::Cancel),
        );
        if let center::Ask::Event(Some(i)) = prompt.ask {
            v.tool(
                [right - BUTTON, y + SPACE_MD + (title - BUTTON) / 2., BUTTON, BUTTON],
                "trash",
                FONT_TITLE,
                "",
                Variant::Destructive,
                Some(act(Act::Drop(i))),
            );
        }
        card
    }

}
