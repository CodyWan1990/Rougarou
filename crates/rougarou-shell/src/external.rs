//! The brightness of monitors with a cable, which `ddcutil` sets over DDC/CI.
use super::{
    feed::{args, exec},
    *,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Monitor {
    pub bus: u8,
    /// `DP-1`
    pub output: String,
    /// Maker, model and product, as `brightness.ignore_mmids` lists them.
    mmid: String,
    pub percent: i32,
    max: u32,
}

/// Reads `ddcutil detect`: a paragraph for each display it can talk to.
fn detected(text: &str) -> Vec<Monitor> {
    text.split("\n\n")
        .filter(|p| p.trim_start().starts_with("Display "))
        .filter_map(|p| {
            let field = |name: &str| {
                p.lines()
                    .find_map(|l| l.trim().strip_prefix(name)?.strip_prefix(':'))
                    .map(str::trim)
            };
            Some(Monitor {
                bus: field("I2C bus")?.rsplit_once('-')?.1.parse().ok()?,
                // `card1-DP-1`
                output: field("DRM connector")
                    .or_else(|| field("DRM_connector"))
                    .and_then(|c| c.split_once('-'))
                    .map(|c| c.1.to_owned())?,
                mmid: field("Monitor").unwrap_or_default().to_owned(),
                ..Default::default()
            })
        })
        .collect()
}

/// `VCP 10 C 50 100`: the level and the most it can be.
fn reading(text: &str) -> Option<(u32, u32)> {
    let mut words = text.split_whitespace().skip_while(|w| *w != "C").skip(1);
    let (now, max) = (words.next()?.parse().ok()?, words.next()?.parse().ok()?);
    (max > 0).then_some((now, max))
}

fn read(ignore: &[String]) -> std::result::Result<Vec<Monitor>, String> {
    let mut list = detected(&exec(&args(&["ddcutil", "detect", "--terse"]), None, 30)?);
    list.retain(|m| !ignore.iter().any(|i| !i.is_empty() && m.mmid.contains(i.as_str())));
    // One after another: some graphics drivers mix up answers that arrive together.
    list.retain_mut(|m| {
        let words = args(&["ddcutil", "--bus", &m.bus.to_string(), "getvcp", "10", "--terse"]);
        let Some((now, max)) = exec(&words, None, 10).ok().and_then(|t| reading(&t)) else {
            return false;
        };
        (m.percent, m.max) = ((now * 100 / max) as i32, max);
        true
    });
    Ok(list)
}

impl Shell {
    /// Looks for them once, and again when a monitor came or went.
    pub fn poll_external(&mut self) {
        if !self.settings.ddcutil {
            self.status.external.clear();
            self.external_for.clear();
            return;
        }
        let mut now: Vec<String> = self
            .outputs
            .outputs()
            .map(|o| output_name(&self.outputs, &o))
            .collect();
        now.sort();
        if now != self.external_for {
            self.external_for = now;
            let ignore = self.settings.ignore_mmids.clone();
            self.work(
                move || read(&ignore),
                |shell, found| {
                    match found {
                        Ok(list) => shell.status.external = list,
                        Err(error) => shell.notify("Monitor brightness".into(), error),
                    }
                    shell.refresh_status();
                },
            );
        }
    }

    /// Sets one of them, or the one that shows it already if it is still busy with the last value.
    pub fn set_external(&mut self, bus: u8, percent: i32) {
        let least = (self.settings.minimum_brightness * 100.).round() as i32;
        let percent = percent.clamp(least.min(100), 100);
        let Some(m) = self.status.external.iter_mut().find(|m| m.bus == bus) else {
            return;
        };
        m.percent = percent;
        let raw = (percent as u32 * m.max / 100).to_string();
        if self.external_busy.insert(bus) {
            self.work(
                move || {
                    let words = args(&["ddcutil", "--bus", &bus.to_string(), "--noverify", "setvcp", "10", &raw]);
                    exec(&words, None, 10)
                },
                move |shell, result| {
                    shell.external_busy.remove(&bus);
                    match result {
                        // It moved on while the monitor was busy.
                        Ok(_) => {
                            let now = shell.status.external.iter().find(|m| m.bus == bus);
                            if let Some(now) = now.map(|m| m.percent).filter(|n| *n != percent) {
                                shell.set_external(bus, now);
                            }
                        }
                        Err(error) => shell.notify("Monitor brightness".into(), error),
                    }
                },
            );
        }
        self.refresh_status();
    }

    /// Takes `brightness-up`, `-down` and `-set` for these monitors: the focused one, or all if they go together.
    /// Returns whether that was all there was to do.
    pub fn external_command(&mut self, name: &str, percent: i32) -> bool {
        let own = services::backlight().is_some();
        let all = self.settings.sync_monitors;
        let focused = self.focused().map(|o| output_name(&self.outputs, &o));
        let on_own = focused.as_deref().is_some_and(is_panel);
        if self.status.external.is_empty() || own && on_own && !all {
            return false;
        }
        let picked: Vec<_> = self
            .status
            .external
            .iter()
            .filter(|m| all || focused.as_deref().is_none_or(|f| f == m.output))
            .map(|m| (m.bus, m.percent))
            .collect();
        let mut shown = None;
        for (bus, now) in &picked {
            let to = match name {
                "brightness-up" => now + percent,
                "brightness-down" => now - percent,
                _ => percent,
            }
            .clamp(0, 100);
            self.set_external(*bus, to);
            shown = Some(to);
        }
        if let Some(percent) = shown.filter(|_| !(own && all)) {
            self.show_osd(Shown::Level(Device::Brightness, Level { percent, muted: false }));
        }
        shown.is_some() && !(own && all)
    }
}

/// Whether a connector is a laptop's own panel.
pub fn is_panel(name: &str) -> bool {
    ["eDP", "LVDS", "DSI"].iter().any(|kind| name.contains(kind))
}

#[test]
fn ddcutil_answers_become_monitors() {
    let text = "Display 1\n   I2C bus:          /dev/i2c-7\n   DRM connector:    card1-DP-1\n   Monitor:          DEL:DELL U2720Q:ABC\n\nInvalid display\n   I2C bus:          /dev/i2c-5\n   DRM connector:    card1-eDP-1\n   Monitor:          LGD::\n";
    let list = detected(text);
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].bus, list[0].output.as_str()), (7, "DP-1"));
    assert_eq!(reading("VCP 10 C 45 90"), Some((45, 90)));
    assert_eq!(reading("VCP 10 ERR"), None);
}
