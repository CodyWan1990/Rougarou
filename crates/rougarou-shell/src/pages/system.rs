use super::*;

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
pub(super) fn mount_points(mounts: &str) -> Vec<String> {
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


impl Page<'_> {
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
        // Around the glyph, how much of it is in use right now.
        let (cx, now) = (x + SPACE_SM + SIDE / 2., lines[0].3.last().copied().unwrap_or(0.));
        art::disc(v.c, cx, middle, SIDE / 2., self.role("surface"));
        v.c.ring(cx, middle, SIDE / 2., 3., 1., style::alpha(*color, 0.25));
        v.c.ring(cx, middle, SIDE / 2., 3., now, *color);
        v.c.glyph(style::glyph(glyph), 14., cx, middle, *color);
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
            let grid = style::alpha(self.role("outline"), 0.35);
            for i in 1..12 {
                let at = area[0] + area[2] * f64::from(i) / 12.;
                v.c.fill([at, area[1], 1., area[3]], [0.; 4], grid);
            }
            for i in 1..=3 {
                let at = base - area[3] * f64::from(i) / 4.;
                v.c.fill([area[0], at, area[2], 1.], [0.; 4], grid);
            }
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

}
