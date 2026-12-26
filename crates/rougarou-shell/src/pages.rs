//! Every Control Center tab but Home.
use super::{
    center::{Act, BUTTON, Key, Menu, Page, duration, run},
    draw::Rect,
    feed::{Battery, Kind as Source, Weather},
    *,
};
use std::sync::OnceLock;
use style::{
    FONT_BODY, FONT_CAPTION, FONT_HEADER, FONT_MINI, FONT_TITLE, SPACE_MD, SPACE_SM, SPACE_XS,
};
use ui::Action;
use view::{Variant, View};

const ROW: f64 = 38.;
/// The gap around a glyph in the small buttons rows end with.
const TOOL: f64 = 24.;

fn act(act: Act) -> Action {
    Action::Center(act)
}
fn height(v: &View, size: f64) -> f64 {
    v.height(size)
}

/// `less than 1 day`, `16 days`, `1 year 2 months`.
fn age() -> String {
    static CACHED: std::sync::Mutex<Option<(std::time::Instant, String)>> =
        std::sync::Mutex::new(None);
    let mut guard = CACHED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, value)) = guard.as_ref()
        && at.elapsed() < std::time::Duration::from_secs(3600)
    {
        return value.clone();
    }
    let born = ["/", "/etc", "/var", "/home"]
        .iter()
        .filter_map(|p| std::fs::symlink_metadata(p).ok()?.created().ok())
        .min();
    let value = match born
        .and_then(|t| t.elapsed().ok())
        .map(|d| d.as_secs() / 86400)
    {
        None => "unknown".into(),
        Some(days) => {
            let count = |n: u64, name: &str| format!("{n} {name}{}", if n == 1 { "" } else { "s" });
            match (days / 365, days % 365 / 30) {
                (0, _) if days == 0 => "less than 1 day".into(),
                (0, _) => count(days, "day"),
                (years, 0) => count(years, "year"),
                (years, months) => format!("{} {}", count(years, "year"), count(months, "month")),
            }
        }
    };
    *guard = Some((std::time::Instant::now(), value.clone()));
    value
}

/// Processor, graphics, system and kernel names, which do not change while running.
fn machine() -> &'static [String; 4] {
    static MACHINE: OnceLock<[String; 4]> = OnceLock::new();
    MACHINE.get_or_init(|| {
        let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
        let after = |text: &str, key: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(key))
                .map(|s| s.trim_matches([' ', '\t', ':', '=', '"']).to_owned())
        };
        let (amd, pci) = (
            read("/usr/share/libdrm/amdgpu.ids"),
            String::from_utf8_lossy(
                &std::fs::read("/usr/share/hwdata/pci.ids")
                    .or_else(|_| std::fs::read("/usr/share/misc/pci.ids"))
                    .unwrap_or_default(),
            )
            .into_owned(),
        );
        let mut cards: Vec<_> = std::fs::read_dir("/sys/class/drm")
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                let n = e.file_name();
                let n = n.to_string_lossy();
                n.starts_with("card") && !n.contains('-')
            })
            .map(|e| e.path().join("device"))
            .collect();
        cards.sort();
        let mut names: Vec<String> = vec![];
        for card in cards {
            let id = |name: &str| {
                std::fs::read_to_string(card.join(name))
                    .unwrap_or_default()
                    .trim()
                    .trim_start_matches("0x")
                    .to_lowercase()
            };
            let (vendor, device, revision) = (id("vendor"), id("device"), id("revision"));
            if device.is_empty() {
                continue;
            }
            let known = || {
                amd.lines().find_map(|l| {
                    let mut f = l.split(',').map(str::trim);
                    (f.next()?.eq_ignore_ascii_case(&device)
                        && f.next()?.eq_ignore_ascii_case(&revision))
                    .then(|| f.next().unwrap_or_default().to_owned())
                })
            };
            let listed = || {
                pci.lines()
                    .skip_while(|l| !l.starts_with(&vendor))
                    .skip(1)
                    .take_while(|l| l.starts_with('\t') || l.starts_with('#'))
                    .find_map(|l| l.strip_prefix('\t')?.strip_prefix(&device))
                    .map(|s| s.trim().to_owned())
            };
            let brand = match vendor.as_str() {
                "1002" => "AMD",
                "10de" => "NVIDIA",
                "8086" => "Intel",
                _ => "",
            };
            // "Navi 32 [Radeon RX 7800 XT]": the marketing name is in the brackets.
            let listed = || {
                listed().map(|n| {
                    n.split_once('[')
                        .and_then(|(_, n)| n.split_once(']'))
                        .map_or(n.clone(), |(n, _)| n.to_owned())
                })
            };
            let name = if vendor == "1002" {
                known().or_else(listed)
            } else {
                listed()
            };
            let name = name.map_or_else(
                || format!("GPU {vendor}:{device}"),
                |n| {
                    if n.contains(brand) {
                        n
                    } else {
                        format!("{brand} {n}")
                    }
                },
            );
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let or = |s: Option<String>| {
            s.filter(|s| !s.is_empty())
                .unwrap_or_else(|| "unknown".into())
        };
        [
            or(after(&read("/proc/cpuinfo"), "model name")),
            or(Some(names.join(" · "))),
            launcher::distro().into(),
            format!("Linux {}", read("/proc/sys/kernel/osrelease").trim()),
        ]
    })
}

/// Mount point and usage of up to four real disks (cached for 2 s so hover redraws skip `/proc/self/mounts` + `statvfs`).
fn disks() -> Vec<(String, String)> {
    static CACHED: std::sync::Mutex<Option<(std::time::Instant, Vec<(String, String)>)>> =
        std::sync::Mutex::new(None);
    let mut guard = CACHED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, value)) = guard.as_ref()
        && at.elapsed() < std::time::Duration::from_secs(2)
    {
        return value.clone();
    }
    let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let value: Vec<_> = mount_points(&mounts)
        .into_iter()
        .take(4)
        .filter_map(|path| {
            let (all, free) = status::space(&path)?;
            let (unit, by) = if all >= 1e12 {
                ("TB", 1e12)
            } else {
                ("GB", 1e9)
            };
            let used = (all - free).max(0.);
            Some((
                path,
                format!(
                    "{:.1} / {:.1} {unit} ({:.0}%)",
                    used / by,
                    all / by,
                    used * 100. / all
                ),
            ))
        })
        .collect();
    *guard = Some((std::time::Instant::now(), value.clone()));
    value
}

/// The shortest mount point of every disk.
fn mount_points(mounts: &str) -> Vec<String> {
    let mut found: Vec<(&str, String)> = vec![];
    for line in mounts.lines() {
        let mut words = line.split(' ');
        let (Some(source), Some(path), Some(kind)) = (words.next(), words.next(), words.next())
        else {
            continue;
        };
        let path = path.replace("\\040", " ");
        if !source.starts_with("/dev/")
            || source.starts_with("/dev/loop")
            || kind == "squashfs"
            || path == "/boot"
            || path.starts_with("/boot/")
        {
            continue;
        }
        match found.iter_mut().find(|(s, _)| *s == source) {
            Some((_, old)) => {
                if path.len() < old.len() {
                    *old = path;
                }
            }
            None => found.push((source, path)),
        }
    }
    let mut paths: Vec<_> = found.into_iter().map(|(_, path)| path).collect();
    paths.sort();
    paths
}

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
fn brief(seconds: i64) -> String {
    match (seconds / 3600, seconds / 60 % 60) {
        (0, 0) => "<1m".into(),
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

impl Page<'_> {
    fn role(&self, name: &str) -> u32 {
        self.settings.role(name)
    }
    fn heading(&self, v: &View, text: &str, x: f64, middle: f64, max: f64) {
        v.text(
            text,
            (FONT_TITLE, 700),
            x,
            middle,
            max,
            self.role("on_surface"),
        );
    }

    /// A muted sentence that may wrap. Returns its height.
    fn note(&self, v: &View, text: &str, x: f64, y: f64, w: f64) -> f64 {
        let block = v.c.block(v.font(FONT_BODY, 400), text, w, 4);
        v.c.write(&block, x, y, self.role("on_surface_variant"));
        block.h.max(height(v, FONT_BODY))
    }

    /// Text ending at `right`. Returns its width.
    #[allow(clippy::too_many_arguments)]
    fn right(
        &self,
        v: &View,
        text: &str,
        font: (f64, i32),
        right: f64,
        middle: f64,
        max: f64,
        color: u32,
    ) -> f64 {
        let w = v.c.line(v.font(font.0, font.1), text, Some(max)).w;
        v.text(text, font, right - w, middle, max, color)
    }

    fn spinner(&self, v: &View, x: f64, y: f64) {
        let turn = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() % 1000) as f64
            / 1000.;
        for i in 0..8 {
            let angle = (f64::from(i) / 8. + turn) * std::f64::consts::TAU;
            v.c.fill(
                [
                    x + 6. * angle.cos() - 1.25,
                    y + 6. * angle.sin() - 1.25,
                    2.5,
                    2.5,
                ],
                [1.25; 4],
                style::alpha(self.role("primary"), f64::from(i + 1) / 8.),
            );
        }
    }

    fn row(&self, v: &View, rect: Rect) {
        let round = [self.settings.radius(6.); 4];
        v.c.fill(rect, round, style::alpha(self.role("surface"), 0.8));
        v.pick(rect, false, v.over(rect));
    }

    /// The name of a card behind its glyph.
    fn titled(&self, v: &View, glyph: &str, text: &str, x: f64, middle: f64, max: f64) {
        v.c.glyph(
            style::glyph(glyph),
            18.,
            x + 9.,
            middle,
            self.role("primary"),
        );
        v.text(
            text,
            (FONT_BODY, 700),
            x + 18. + SPACE_SM,
            middle,
            max - 18. - SPACE_SM,
            self.role("on_surface"),
        );
    }

    // ---- Audio ----

    pub fn audio(&self, v: &mut View, [x, y, w, h]: Rect) {
        let Some(audio) = &self.state.feed.audio else {
            return;
        };
        let (title, small) = (height(v, FONT_TITLE), height(v, FONT_CAPTION));
        let top = if self.settings.overdrive { 150. } else { 100. };
        let each = (w - SPACE_MD) / 2.;
        const SIDE: f64 = 40.;
        let head = (title + small).max(SIDE);
        let card = head + SPACE_SM + 18. + 2. * SPACE_MD + SPACE_XS;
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
            let (at, middle) = (y + SPACE_MD, y + SPACE_MD + head / 2.);
            let key = if input { Key::Input } else { Key::Output };
            let value = node.map(|n| self.state.value(key, n.percent / top));
            let muted = node.is_some_and(|n| n.muted);
            let mute = if input {
                ["pactl", "set-source-mute", "@DEFAULT_SOURCE@", "toggle"]
            } else {
                ["pactl", "set-sink-mute", "@DEFAULT_SINK@", "toggle"]
            };
            let glyph = match (input, muted) {
                (true, true) => "microphone-mute",
                (true, _) => "microphone",
                (_, true) => "volume-mute",
                _ => "volume-high",
            };
            let color = self.role(if muted {
                "error"
            } else if node.is_some() {
                "primary"
            } else {
                "on_surface_variant"
            });
            let side = [left, middle - SIDE / 2., SIDE];
            if node.is_some() {
                v.press(side, glyph, color, false, run(&[&mute], Source::Audio));
            } else {
                v.badge(side, glyph, color, false);
            }
            v.tool(
                [right - 24., middle - BUTTON / 2., 24., BUTTON],
                "more-vertical",
                FONT_BODY,
                "",
                Variant::Ghost,
                (!list.is_empty())
                    .then(|| act(Act::Menu(if input { Menu::Input } else { Menu::Output }))),
            );
            let end = right - 24. - SPACE_XS;
            let used = self.right(
                v,
                &format!("{:.0}%", value.unwrap_or(0.) * top),
                (FONT_HEADER, 700),
                end,
                middle,
                each / 2.,
                self.role("on_surface"),
            );
            let (from, room) = (
                left + SIDE + SPACE_SM,
                end - used - SPACE_SM - left - SIDE - SPACE_SM,
            );
            self.heading(
                v,
                if input { "Input" } else { "Output" },
                from,
                at + (head - title - small) / 2. + title / 2.,
                room,
            );
            let line =
                v.c.line(v.font(FONT_CAPTION, 400), label, Some(room))
                    .middle();
            v.c.write(
                &line,
                from,
                at + (head + title - small) / 2. + (small - line.h) / 2.,
                self.role("on_surface_variant"),
            );
            v.slider(
                [left, y + card - SPACE_MD - 9., right - left],
                (8., 18.),
                value,
                act(Act::Slide(key)),
            );
        }

        let y = y + card + SPACE_MD;
        let h = h - card - SPACE_MD;
        v.card([x, y, w, h], self.card());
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
                    v.slider(
                        [left, y + SPACE_SM + body + 10., right - left],
                        (8., 18.),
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
    fn prompt(&self, v: &mut View, prompt: &center::Prompt, [x, y, w]: [f64; 3]) -> f64 {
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

    // ---- Display ----

    pub fn monitor(&self, v: &mut View, [x, mut y, w, _]: Rect) -> f64 {
        let (left, right, inner) = (x + SPACE_MD, x + w - SPACE_MD, w - 2. * SPACE_MD);
        let (fg, soft) = (self.role("on_surface"), self.role("on_surface_variant"));
        let (body, small) = (height(v, FONT_BODY), height(v, FONT_CAPTION));
        if self.displays.is_empty() {
            return y + self.note(v, "No monitors available", x, y, w);
        }
        for (name, detail) in self.displays {
            const SIDE: f64 = 40.;
            let card = SIDE + ROW + 3. * SPACE_MD;
            v.card([x, y, w, card], self.card());
            let (from, top) = (
                left + SIDE + SPACE_SM,
                y + SPACE_MD + (SIDE - body - small) / 2.,
            );
            v.badge(
                [left, y + SPACE_MD, SIDE],
                "device-desktop",
                self.role("primary"),
                false,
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
            let end = right - wide - SPACE_SM;
            v.c.glyph(
                style::glyph("brightness-low"),
                FONT_TITLE,
                left + 8.,
                middle,
                soft,
            );
            v.c.glyph(
                style::glyph("brightness-high"),
                FONT_TITLE,
                end - 8.,
                middle,
                soft,
            );
            v.slider(
                [
                    left + 16. + SPACE_SM,
                    middle,
                    end - 16. - SPACE_SM - left - 16. - SPACE_SM,
                ],
                (8., 18.),
                level,
                act(Act::Slide(key)),
            );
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
        let art = inner.min(at - SPACE_MD - top).max(0.).floor();
        if let Some(path) = track.and_then(|t| t.art.as_ref()) {
            self.cover(
                v.c,
                path,
                [
                    left + (inner - art) / 2.,
                    top + (at - SPACE_MD - top - art) / 2.,
                    art,
                    art,
                ],
                self.settings.radius(12.),
            );
        } else {
            let side = art.min(120.);
            v.badge(
                [
                    left + (inner - side) / 2.,
                    top + (at - SPACE_MD - top - side) / 2.,
                    side,
                ],
                "disc",
                self.role("primary"),
                false,
            );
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
        for n in shown {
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
            v.c.clip([x, y, w, h], [self.settings.radius(12.); 4], || {
                v.c.fill([x, y, 3., h], [0.; 4], self.role("primary"))
            });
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
        let area = [left, y + leaf, wide, h - leaf];
        let found = self.state.calendar.on(chosen);
        if found.is_empty() {
            return v.blank(area, "calendar-event", "No events", "Add one with the plus button above.");
        }
        self.events(v, area, &found, chosen);
    }

    /// A day's events, as many as fit; the line below them goes on to the next ones.
    fn events(&self, v: &mut View, [x, y, w, h]: Rect, list: &[super::calendar::Occurrence], day: i64) {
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
        let (from, to) = super::calendar::day_of(day);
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

    // ---- System ----

    fn graph(
        &self,
        v: &View,
        [x, y, w, h]: Rect,
        title: &str,
        lines: &[(&str, String, u32, Vec<f64>)],
    ) {
        v.card([x, y, w, h], self.card());
        let (tall, small) = (height(v, FONT_TITLE), height(v, FONT_CAPTION));
        let round = [self.settings.radius(12.); 4];
        const SIDE: f64 = 28.;
        let middle = y + SPACE_SM + SIDE / 2.;
        let head = SPACE_SM + SIDE.max(tall);
        // The first figure is the big one, the others stand below it.
        let Some((glyph, text, color, _)) = lines.first() else {
            return;
        };
        v.badge([x + SPACE_SM, y + SPACE_SM, SIDE], glyph, *color, false);
        let used = self.right(
            v,
            text,
            (FONT_TITLE, 700),
            x + w - SPACE_MD,
            middle,
            w * 0.6,
            *color,
        );
        let from = x + 2. * SPACE_SM + SIDE;
        self.heading(
            v,
            title,
            from,
            middle,
            x + w - SPACE_MD - used - SPACE_SM - from,
        );
        let more = if lines.len() > 1 { small } else { 0. };
        let mut at = x + w - SPACE_MD;
        for (glyph, text, color, _) in lines[1..].iter().rev() {
            at -= self.right(
                v,
                text,
                (FONT_CAPTION, 400),
                at,
                y + head + small / 2.,
                w / 2.,
                *color,
            ) + SPACE_XS;
            v.c.glyph(
                style::glyph(glyph),
                FONT_CAPTION,
                at - FONT_CAPTION / 2.,
                y + head + small / 2.,
                *color,
            );
            at -= FONT_CAPTION + SPACE_MD;
        }
        // The curves fill the rest of the card down to its edge.
        let area = [x, y + head + more + SPACE_XS, w, h - head - more - SPACE_XS];
        let base = y + h;
        v.c.clip([x, y, w, h], round, || {
            for (_, _, color, values) in lines.iter().rev() {
                let step = area[2] / (values.len().max(2) - 1) as f64;
                let points: Vec<_> = values
                    .iter()
                    .enumerate()
                    .map(|(i, n)| {
                        (
                            area[0] + step * i as f64,
                            base - 2. - (area[3] - 4.) * n.clamp(0., 1.),
                        )
                    })
                    .collect();
                v.c.plot(&points, base, 2., *color);
            }
        });
    }

    pub fn system(&self, v: &mut View, [x, y, w, h]: Rect) {
        let s = self.status;
        let (title, mini) = (height(v, FONT_TITLE), height(v, FONT_MINI));
        let pitch = mini + SPACE_XS;
        let info = 2. * SPACE_MD + title + 6. * pitch;
        let row = (h - info - 2. * SPACE_MD) / 2.;
        let each = (w - SPACE_MD) / 2.;
        let series =
            |f: &dyn Fn(&status::Sample) -> f64| s.samples.iter().map(f).collect::<Vec<_>>();
        // Temperatures fill the range they have been in, at least 30 to 80 degrees.
        let heat = |f: &dyn Fn(&status::Sample) -> Option<f64>| {
            let known: Vec<_> = s.samples.iter().filter_map(f).collect();
            let (low, high) = known
                .iter()
                .fold((30_f64, 80_f64), |(l, h), t| (l.min(*t), h.max(*t)));
            s.samples
                .iter()
                .map(|s| f(s).map_or(0., |t| (t - low) / (high - low)))
                .collect::<Vec<_>>()
        };
        let percent = |n: Option<f64>| n.map_or("--".into(), |n| format!("{n:.0}%"));
        let degrees = |n: Option<f64>| n.map_or("--".into(), |n| format!("{n:.0}°C"));
        let gib = |mib: u64| mib as f64 / 1024.;
        let (primary, secondary, tertiary, error) = (
            self.role("primary"),
            self.role("secondary"),
            self.role("tertiary"),
            self.role("error"),
        );
        self.graph(
            v,
            [x, y, each, row],
            "CPU",
            &[
                (
                    "cpu-usage",
                    percent(s.cpu.map(|n| n as f64)),
                    primary,
                    series(&|s| s.cpu / 100.),
                ),
                (
                    "cpu-temperature",
                    degrees(s.cpu_temp),
                    error,
                    heat(&|s| s.temp),
                ),
            ],
        );
        self.graph(
            v,
            [x + each + SPACE_MD, y, each, row],
            "Memory",
            &[(
                "memory",
                s.memory_used
                    .zip(s.memory)
                    .map_or("--".into(), |(used, n)| {
                        format!("{:.1} GiB · {n}%", gib(used))
                    }),
                secondary,
                series(&|s| s.memory / 100.),
            )],
        );
        let middle = y + row + SPACE_MD;
        let mut left = x;
        if s.gpu != status::Gpu::default() {
            let mut lines = vec![];
            if s.gpu.busy.is_some() {
                lines.push((
                    "gpu-usage",
                    percent(s.gpu.busy),
                    primary,
                    series(&|s| s.gpu.unwrap_or(0.) / 100.),
                ));
            }
            if let Some((used, _)) = s.gpu.vram {
                lines.push((
                    "memory",
                    format!("{:.1} GiB", used as f64 / 1024_f64.powi(3)),
                    secondary,
                    series(&|s| s.vram.unwrap_or(0.) / 100.),
                ));
            }
            if s.gpu.temp.is_some() {
                lines.push((
                    "cpu-temperature",
                    degrees(s.gpu.temp),
                    error,
                    heat(&|s| s.gpu_temp),
                ));
            }
            self.graph(v, [x, middle, each, row], "GPU", &lines);
            left += each + SPACE_MD;
        }
        let peak = s
            .samples
            .iter()
            .map(|s| s.down.max(s.up))
            .fold(10000., f64::max);
        let (down, up) = s.network.unwrap_or_default();
        self.graph(
            v,
            [left, middle, x + w - left, row],
            "Network",
            &[
                (
                    "download-speed",
                    bar::rate(down),
                    tertiary,
                    series(&|s| s.down / peak),
                ),
                (
                    "upload-speed",
                    bar::rate(up),
                    secondary,
                    series(&|s| s.up / peak),
                ),
            ],
        );

        let top = y + h - info;
        let [cpu, gpu, os, kernel] = machine();
        let up = format!(
            "Up {} · {}",
            s.uptime.map_or("unknown".into(), duration),
            age()
        );
        let left: Vec<_> = [
            ("cpu-usage", cpu.as_str()),
            ("video", gpu),
            ("device-desktop", os),
            ("layers-intersect", kernel),
            ("app-window", "Rougarou"),
            ("clock", &up),
        ]
        .map(|(g, t)| (g, t.to_owned(), String::new()))
        .to_vec();
        let mut right = vec![
            ("activity", "CPU Load".to_owned(), s.load.clone()),
            (
                "memory",
                "RAM".into(),
                format!(
                    "{:.1} / {:.1} GiB",
                    gib(s.memory_used.unwrap_or(0)),
                    gib(s.memory_total)
                ),
            ),
        ];
        if s.swap_used.1 > 0 {
            right.push((
                "arrows-exchange",
                "Swap".into(),
                format!("{:.1} / {:.1} GiB", gib(s.swap_used.0), gib(s.swap_used.1)),
            ));
        }
        right.extend(
            disks()
                .into_iter()
                .map(|(path, used)| ("storage", path, used)),
        );
        right.truncate(6);
        let ink = self.role("on_surface_variant");
        for (at, name, lines) in [
            (x, "System", left),
            (x + each + SPACE_MD, "Resources", right),
        ] {
            v.card([at, top, each, info], self.card());
            self.titled(
                v,
                if name == "System" {
                    "device-desktop"
                } else {
                    "gauge"
                },
                name,
                at + SPACE_MD,
                top + SPACE_MD + title / 2.,
                each - 2. * SPACE_MD,
            );
            for (i, (glyph, label, value)) in lines.iter().enumerate() {
                let middle = top + SPACE_MD + title + SPACE_XS + i as f64 * pitch + mini / 2.;
                v.c.glyph(
                    style::glyph(glyph),
                    FONT_MINI,
                    at + SPACE_MD + FONT_MINI / 2.,
                    middle,
                    self.role("primary"),
                );
                let used = if value.is_empty() {
                    0.
                } else {
                    self.right(
                        v,
                        value,
                        (FONT_MINI, 400),
                        at + each - SPACE_MD,
                        middle,
                        each * 0.7,
                        ink,
                    ) + SPACE_SM
                };
                v.text(
                    label,
                    (FONT_MINI, 400),
                    at + SPACE_MD + FONT_MINI + SPACE_XS,
                    middle,
                    each - 2. * SPACE_MD - FONT_MINI - SPACE_XS - used,
                    ink,
                );
            }
        }
    }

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
        let (title, small) = (height(v, FONT_TITLE), height(v, FONT_CAPTION));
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
            let content = title + SPACE_SM + 8. + rows as f64 * (SPACE_SM + small);
            let mut at = card(v, y, "Battery", content);
            v.c.glyph(
                style::glyph(if matches!(b.state, 1 | 4 | 5) {
                    "battery-plugged"
                } else {
                    battery_glyph(b.percent)
                }),
                FONT_TITLE,
                left + 8.,
                at + title / 2.,
                fg,
            );
            let used = v.text(
                &format!("{:.0}%", b.percent),
                (FONT_TITLE, 700),
                left + 16. + SPACE_SM,
                at + title / 2.,
                80.,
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
                (FONT_BODY, 400),
                left + 16. + 2. * SPACE_SM + used,
                at + title / 2.,
                inner / 2.,
                soft,
            );
            at += title + SPACE_SM;
            self.meter(
                v,
                [left, at, inner],
                b.percent / 100.,
                self.role(if b.percent <= 20. && b.state == 2 {
                    "error"
                } else {
                    "primary"
                }),
            );
            at += 8.;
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
                at += SPACE_SM;
                v.c.glyph(
                    style::glyph(glyph),
                    FONT_CAPTION,
                    left + 6.5,
                    at + small / 2.,
                    soft,
                );
                v.text(
                    &text,
                    (FONT_CAPTION, 400),
                    left + FONT_CAPTION + SPACE_XS,
                    at + small / 2.,
                    inner,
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
            let content = ROW + if degraded { SPACE_SM + small } else { 0. };
            let at = card(v, y, "Power Profile", content);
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
            let glyph = code.map_or("weather-cloud", |c| Weather::glyph(c, day));
            // The picture ends and the text starts at nine nineteenths.
            let from = x + 4. + (left - 16.) * 0.9 / 1.9;
            v.c.glyph(
                style::glyph(glyph),
                96.8,
                from - 48.4,
                y + 68.,
                if code.is_none() {
                    soft
                } else {
                    self.role(if day { "primary" } else { "secondary" })
                },
            );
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
                self.role("primary"),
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
        let (big, body, small) = (
            height(v, 32.),
            height(v, FONT_BODY),
            height(v, FONT_CAPTION),
        );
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

        let card = big + SPACE_MD + 132. + SPACE_XS + small + 2. * SPACE_MD;
        v.card([x, y, w, card], self.card());
        v.text(
            &brief(use_.total),
            (32., 700),
            left,
            y + SPACE_MD + big / 2.,
            inner,
            fg,
        );
        let (top, count) = (y + SPACE_MD + big + SPACE_MD, use_.bars.len());
        let wide = (inner - 2. * (count - 1) as f64) / count as f64;
        let peak = use_.bars.iter().copied().max().unwrap_or(1).max(1) as f64;
        for (i, total) in use_.bars.iter().enumerate() {
            let at = left + i as f64 * (wide + 2.);
            let mut bottom = top + 132.;
            let mut rest = *total;
            for (app, _, bars) in use_.apps.iter().take(5) {
                let h = bars[i] as f64 * 132. / peak;
                v.c.fill([at, bottom - h, wide, h], [0.; 4], self.series(app));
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

fn battery_glyph(percent: f64) -> &'static str {
    match percent {
        n if n >= 85. => "battery-4",
        n if n >= 60. => "battery-3",
        n if n >= 35. => "battery-2",
        n if n >= 10. => "battery-1",
        _ => "battery-0",
    }
}

/// A Bluetooth device's glyph from its icon name or its own name.
fn kind(icon: &str, name: &str) -> &'static str {
    let (icon, name) = (icon.to_lowercase(), name.to_lowercase());
    let has = |words: &[&str]| words.iter().any(|w| icon.contains(w) || name.contains(w));
    match () {
        _ if has(&["gaming", "gamepad", "controller"]) => "bluetooth-device-gamepad",
        _ if has(&["earbud", "buds", "airpods"]) => "bluetooth-device-earbuds",
        _ if has(&["headset"]) => "bluetooth-device-headset",
        _ if has(&["headphone"]) => "bluetooth-device-headphones",
        _ if has(&["mouse"]) => "bluetooth-device-mouse",
        _ if has(&["keyboard"]) => "bluetooth-device-keyboard",
        _ if has(&["watch"]) => "bluetooth-device-watch",
        _ if has(&["phone"]) => "bluetooth-device-phone",
        _ if has(&["speaker", "audio-card"]) => "bluetooth-device-speaker",
        _ if has(&["display", "tv"]) => "bluetooth-device-tv",
        _ if has(&["microphone"]) => "bluetooth-device-microphone",
        _ => "bluetooth-device-generic",
    }
}

fn device_glyph(d: &Battery) -> &'static str {
    // UPower's device kinds.
    match d.kind {
        5 => "mouse-2",
        6 => "keyboard",
        8 => "device-mobile",
        12 => "device-gamepad-2",
        17 => "headset",
        19 => "headphones",
        26 => "device-watch",
        _ => kind("", &d.name),
    }
}

#[test]
fn disks_keep_the_shortest_mount_and_times_read_naturally() {
    let mounts = "/dev/nvme0n1p3 /home btrfs rw\n/dev/nvme0n1p3 / btrfs rw\n/dev/nvme0n1p2 /boot ext4 rw\n/dev/loop1 /snap squashfs ro\ntmpfs /tmp tmpfs rw\n/dev/sdb1 /mnt/My\\040Disk ext4 rw";
    assert_eq!(mount_points(mounts), ["/", "/mnt/My Disk"]);
    assert_eq!(
        (brief(20), brief(3600), brief(4000)),
        ("<1m".into(), "1h".into(), "1h 6m".into())
    );
    assert_eq!(duration(2077), "1 day 10 hours 37 minutes");
    assert_eq!(
        (center::stamp(75.4), center::stamp(3700.)),
        ("1:15".into(), "1:01:40".into())
    );
    assert_eq!(kind("audio-headset", "WH-1000"), "bluetooth-device-headset");
}

#[test]
fn full_tabs_keep_every_control_inside_the_panel_and_apart() {
    use feed::{Ap, Audio, Bluetooth, Device, Network, Node, Power};
    let name = |s: &str| s.to_owned();
    let mut state = center::Center::default();
    let node = |id: u64| Node {
        id,
        name: format!("n{id}"),
        label: name("A rather long device or application name"),
        detail: name("What it is playing right now"),
        percent: 60.,
        ..Node::default()
    };
    state.feed.audio = Some(Audio {
        ok: true,
        outputs: vec![node(1)],
        inputs: vec![node(2)],
        streams: (3..12).map(node).collect(),
        chosen: [name("n1"), name("n2")],
    });
    state.feed.network = Some(Network {
        trouble: None,
        ok: true,
        wifi: true,
        title: name("Home"),
        detail: name("10.0.0.2"),
        active: Some(name("a")),
        idle: None,
        modem: Some(feed::Modem {
            device: name("cdc-wdm0"),
            ..Default::default()
        }),
        vpns: vec![
            (name("Work"), name("v"), true),
            (name("Lab"), name("w"), false),
        ],
        aps: (0..9)
            .map(|i| Ap {
                ssid: format!("Network {i}"),
                signal: 90 - 10 * i,
                secure: i % 2 == 0,
                enterprise: false,
                active: i == 0,
                saved: (i < 3).then(|| format!("s{i}")),
                mhz: 5200,
            })
            .collect(),
    });
    state.feed.bluetooth = Some(Bluetooth {
        trouble: None,
        ok: true,
        adapter: name("/org/bluez/hci0"),
        powered: true,
        visible: false,
        scanning: true,
        devices: (0..6)
            .map(|i| Device {
                path: format!("/org/bluez/hci0/d{i}"),
                name: format!("Headphones {i}"),
                address: name("00:11:22:33:44:55"),
                icon: name("audio-headset"),
                paired: i < 4,
                connected: i < 2,
                trusted: true,
                battery: (i == 0).then_some(80),
                signal: Some(60),
            })
            .collect(),
    });
    let battery = Battery {
        path: name("/b"),
        name: name("Mouse"),
        kind: 5,
        percent: 64.,
        state: 2,
        left: 7300,
        watts: 8.4,
        health: 91.,
        limit: Some(true),
        ends: [75, 80],
    };
    state.feed.power = Some(Power {
        batteries: vec![battery.clone()],
        devices: vec![battery; 2],
        profiles: ["power-saver", "balanced", "performance"]
            .map(name)
            .to_vec(),
        profile: name("balanced"),
        degraded: name("lap"),
    });
    state.expanded.insert(name("/org/bluez/hci0/d0"));
    let today = super::calendar::written(style::now());
    state.calendar.events = Some(
        (0..14)
            .map(|i| {
                let title = format!("Meeting number {i} with everyone");
                let time = if i == 0 { String::new() } else { format!("{i}:00-{i}:30") };
                super::calendar::Event::new([&title, &today, &time, "Every week"]).unwrap()
            })
            .collect(),
    );
    let mut status = Status::default();
    for i in 0..5 {
        status.remember(
            &format!("Notification {i}"),
            &"many words in a long body ".repeat(12),
        );
    }
    status.history[1].id = Some(7);
    status.history[1].buttons = vec![name("Open"), name("Snooze")];
    status.sample(true, &Default::default());
    status.media = Some(status::Track {
        title: name("Song"),
        artist: name("Band"),
        album: name("Album"),
        length: 200.,
        position: 40.,
        can_seek: true,
        can_next: true,
        player: name("p"),
        players: vec![name("p")],
        ..Default::default()
    });
    let displays = [
        (name("Laptop - eDP-1"), name("1920x1200 @ 125%")),
        (name("Screen - DP-1"), name("2560x1440 @ 100%")),
    ];
    status.levels = [Some(Level {
        percent: 40,
        muted: false,
    }); 3];
    for (toml, light) in [
        ("shell.screen_time_enabled=true", false),
        (
            "control_center={sidebar='full',width=600,calendar={show_week_numbers=true}}\nbar.default.position='left'\nshell.corner_radius_scale=1.0",
            true,
        ),
    ] {
        let mut settings = Settings::read(toml);
        settings.light = light;
        for tab in [
            "control-center",
            "sound",
            "network",
            "bluetooth",
            "monitor",
            "media",
            "notifications",
            "calendar",
            "weather",
            "system",
            "power",
            "screen-time",
        ] {
            let ask = match tab {
                "network" => Some(center::Ask::Company(name("Network 4"))),
                "calendar" => Some(center::Ask::Event(Some(0))),
                _ => None,
            };
            for ask in [None, ask] {
                state.prompt = ask.map(center::Prompt::new);
                let place = frame::place(
                    &settings,
                    "DP-1",
                    tab,
                    (1280, 800),
                    state.size(&settings),
                    None,
                );
                let edge = frame::edge(&settings, "DP-1", tab);
                let (w, h) = (place.size.0 as i32, place.size.1 as i32);
                let (mut hits, mut data) = (vec![], vec![0; (w * h * 4) as usize]);
                Canvas::paint(&mut data, w, h, 1, |c| {
                    Page {
                        settings: &settings,
                        status: &status,
                        state: &state,
                        apps: &[],
                        background: &Default::default(),
                        displays: &displays,
                        edge,
                    }
                    .draw(c, tab, place.body, None, &mut hits, 1., 1.)
                });
                assert!(hits.len() > 8, "{tab}");
                let [x, y, bw, bh] = place.body.map(|n| n as i32);
                for (i, a) in hits.iter().enumerate() {
                    assert!(
                        a.x >= x && a.y >= y && a.x + a.w <= x + bw && a.y + a.h <= y + bh,
                        "{tab}: {:?}",
                        a.rect()
                    );
                    for b in &hits[..i] {
                        assert!(
                            a.x + a.w <= b.x
                                || b.x + b.w <= a.x
                                || a.y + a.h <= b.y
                                || b.y + b.h <= a.y,
                            "{tab}: {:?} over {:?}",
                            a.rect(),
                            b.rect()
                        );
                    }
                }
                if let Some(dir) = std::env::var_os("DUMP") {
                    let rgb: Vec<u8> = data
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .flat_map(|p| [p[2], p[1], p[0]])
                        .collect();
                    std::fs::write(
                        std::path::Path::new(&dir).join(format!("{tab}-{light}-{}.ppm", state.prompt.is_some())),
                        [format!("P6 {w} {h} 255\n").into_bytes(), rgb].concat(),
                    )
                    .unwrap();
                }
            }
        }
    }
}
