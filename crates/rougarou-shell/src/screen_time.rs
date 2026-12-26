//! Time spent in each application, in the original's `screen_time.json` format.
use super::{settings, style};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf, time::Instant};

const KEEP: i32 = 14;
type Hours = [i64; 24];

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Day {
    pub apps: BTreeMap<String, i64>,
    pub hourly: Hours,
    pub app_hourly: BTreeMap<String, Hours>,
}

#[derive(Default)]
pub struct ScreenTime {
    days: BTreeMap<String, Day>,
    loaded: bool,
    active: Option<(String, Instant)>,
    saved: Option<Instant>,
}

/// What the page shows: seconds per bar, and the applications by time.
#[derive(Debug, Default, PartialEq)]
pub struct Summary {
    pub total: i64,
    pub bars: Vec<i64>,
    pub days: Vec<String>,
    pub apps: Vec<(String, i64, Vec<i64>)>,
}

/// The local date `ago` days back.
pub fn key(ago: i32) -> String {
    let t = style::local(style::now());
    style::date(
        "%Y-%m-%d",
        style::noon(t.tm_year + 1900, t.tm_mon, t.tm_mday - ago),
    )
}

/// Noon on a stored date.
pub fn noon(key: &str) -> i64 {
    let n: Vec<i32> = key.split('-').filter_map(|s| s.parse().ok()).collect();
    let [y, m, d] = n[..] else { return 0 };
    style::noon(y, m - 1, d)
}

fn file() -> Option<PathBuf> {
    Some(
        settings::root("STATE", ".local/state")
            .ok()?
            .join("screen_time.json"),
    )
}

/// Portals and password prompts take focus briefly; the app behind them keeps its credit.
fn counted(app: &str) -> bool {
    let app = app.to_lowercase();
    !app.is_empty()
        && ![
            "portal",
            "polkit",
            "policykit",
            "gcr-prompter",
            "kwallet",
            "zenity",
            "dev.rougarou.shell",
            "rougarou",
        ]
        .iter()
        .any(|word| app.contains(word))
}

impl ScreenTime {
    fn load(&mut self) {
        if std::mem::replace(&mut self.loaded, true) {
            return;
        }
        self.days = file()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
    }

    /// Credits `seconds` ending at `end` to an app, split where the hour changes.
    fn credit(&mut self, app: &str, end: i64, seconds: i64) {
        let mut at = end - seconds;
        while at < end {
            let t = style::local(at);
            let part = i64::from(3600 - t.tm_min * 60 - t.tm_sec)
                .max(1)
                .min(end - at);
            let day = self.days.entry(style::date("%Y-%m-%d", at)).or_default();
            let hour = t.tm_hour as usize;
            *day.apps.entry(app.into()).or_default() += part;
            day.hourly[hour] += part;
            day.app_hourly.entry(app.into()).or_default()[hour] += part;
            at += part;
        }
    }

    /// Notes the focused app. Called every couple of seconds.
    pub fn update(&mut self, enabled: bool, focused: &str) {
        if !enabled {
            if self.active.take().is_some() {
                self.flush();
            }
            return;
        }
        self.load();
        let keep = self
            .active
            .as_ref()
            .is_some_and(|(app, _)| app == focused || !focused.is_empty() && !counted(focused));
        if let Some((app, since)) = self.active.take() {
            let seconds = since.elapsed().as_secs() as i64;
            // A longer gap means the machine slept.
            if (1..60).contains(&seconds) {
                self.credit(&app, style::now(), seconds);
            }
            if keep {
                self.active = Some((app, if seconds > 0 { Instant::now() } else { since }));
            }
        }
        if !keep && counted(focused) {
            self.active = Some((focused.into(), Instant::now()));
        }
        if self.saved.is_none_or(|at| at.elapsed().as_secs() >= 60) {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if !self.loaded || self.days.is_empty() {
            return;
        }
        self.saved = Some(Instant::now());
        let oldest = key(KEEP - 1);
        self.days.retain(|day, _| *day >= oldest);
        let Some(path) = file() else { return };
        let result = serde_json::to_string(&self.days)
            .map_err(std::io::Error::other)
            .and_then(|text| {
                crate::config::editor::write(&path, &text)
                    .map_err(|e| std::io::Error::other(e.to_string()))
            });
        if let Err(error) = result {
            tracing::warn!(%error, "could not save screen time");
        }
    }

    /// One day by the hour, or the last `range` days.
    /// A day at work, for pictures of the page.
    #[cfg(test)]
    pub fn sample(&mut self) {
        let day = self.days.entry(key(0)).or_default();
        for (n, app) in ["firefox", "kitty", "code", "steam", "mpv", "gimp"].into_iter().enumerate() {
            let hours: Hours = std::array::from_fn(|h| {
                let on = (8 + n..20 - n).contains(&h) && (h + n) % 3 > 0;
                if on { 1500 - 240 * n as i64 } else { 0 }
            });
            day.apps.insert(app.into(), hours.iter().sum());
            for (sum, n) in day.hourly.iter_mut().zip(hours) {
                *sum += n;
            }
            day.app_hourly.insert(app.into(), hours);
        }
        self.loaded = true;
    }

    pub fn summary(&self, range: i32, day: Option<&str>) -> Summary {
        let mut out = Summary::default();
        let mut apps: BTreeMap<String, (i64, Vec<i64>)> = BTreeMap::new();
        // Older entries may carry a window title after the app id.
        let plain = |app: &str| app.split('\u{1f}').next().unwrap_or(app).to_owned();
        if range == 1 || day.is_some() {
            let day = self
                .days
                .get(day.unwrap_or(&key(0)))
                .cloned()
                .unwrap_or_default();
            out.bars = day.hourly.to_vec();
            out.total = day.hourly.iter().sum();
            for (app, seconds) in &day.apps {
                let entry = apps.entry(plain(app)).or_insert((0, vec![0; 24]));
                entry.0 += seconds;
                for (sum, n) in entry
                    .1
                    .iter_mut()
                    .zip(day.app_hourly.get(app).copied().unwrap_or_default())
                {
                    *sum += n;
                }
            }
        } else {
            out.days = (0..range).rev().map(key).collect();
            for (i, name) in out.days.iter().enumerate() {
                let day = self.days.get(name).cloned().unwrap_or_default();
                out.bars.push(day.apps.values().sum());
                for (app, seconds) in day.apps {
                    let entry = apps
                        .entry(plain(&app))
                        .or_insert((0, vec![0; range as usize]));
                    entry.0 += seconds;
                    entry.1[i] += seconds;
                }
            }
            out.total = out.bars.iter().sum();
        }
        out.apps = apps
            .into_iter()
            .filter(|(_, (n, _))| *n > 0)
            .map(|(app, (n, bars))| (app, n, bars))
            .collect();
        out.apps
            .sort_by_key(|(app, n, _)| (std::cmp::Reverse(*n), app.clone()));
        out.apps.truncate(12);
        out
    }
}

#[test]
fn time_is_split_by_hour_and_summed_by_app() {
    let mut s = ScreenTime {
        loaded: true,
        ..Default::default()
    };
    let today = key(0);
    // Noon: ten minutes ending five past, so half on each side.
    s.credit("kitty", noon(&today) + 300, 600);
    s.credit("kitty\u{1f}old title", noon(&today) + 900, 60);
    s.credit("firefox", noon(&key(2)), 120);
    let day = s.summary(1, None);
    assert_eq!((day.total, day.bars[11], day.bars[12]), (660, 300, 360));
    assert_eq!(day.apps, [("kitty".into(), 660, day.bars.clone())]);
    let week = s.summary(3, None);
    assert_eq!((week.bars, week.total), (vec![120, 0, 660], 780));
    assert_eq!(s.summary(3, Some(&key(2))).total, 120);
    assert!(
        counted("kitty") && !counted("org.freedesktop.impl.portal.desktop.gtk") && !counted("")
    );
    let text = serde_json::to_string(&s.days).unwrap();
    assert_eq!(
        serde_json::from_str::<BTreeMap<String, Day>>(&text).unwrap(),
        s.days
    );
}
