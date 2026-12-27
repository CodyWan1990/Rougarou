//! The user's own calendar: events kept in a file, and reminders of them.
// shortcut: this computer only, nothing is synced; bring in accounts (CalDAV and others) with the fuller calendar of the roadmap
use super::{Shell, popups, settings, style};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

type Result<T> = std::result::Result<T, String>;

// ---- Settings ----

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Config {
    pub enabled: bool,
    pub event_date_format: String,
    pub event_time_format: String,
    pub reminders: Reminders,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Reminders {
    pub enabled: bool,
    pub default_lead_minutes: i64,
    pub all_day_digest_time: String,
}

// ---- Days ----

/// Days since 1970 of a date in the Gregorian calendar.
fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let (era, month) = (year.div_euclid(400), (month + 9) % 12);
    let of_era = year.rem_euclid(400);
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + (153 * month + 2) / 5 + day
        - 1
        - 719_468
}

/// Year, month and day of a day since 1970.
fn civil(day: i64) -> (i64, i64, i64) {
    let day = day + 719_468;
    let (era, of_era) = (day.div_euclid(146_097), day.rem_euclid(146_097));
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let date = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (year + era * 400 + i64::from(month <= 2), month, date)
}

fn month_days(year: i64, month: i64) -> i64 {
    let (next, first) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    days(next, first, 1) - days(year, month, 1)
}

/// The local day of a moment, counted from 1970.
fn day(at: i64) -> i64 {
    let tm = style::local(at);
    days(
        i64::from(tm.tm_year) + 1900,
        i64::from(tm.tm_mon) + 1,
        tm.tm_mday.into(),
    )
}

/// The moment a local clock shows that many minutes past midnight of a day.
fn unix(day: i64, minute: i64) -> i64 {
    // SAFETY: a zeroed `tm` is valid, and mktime carries days and minutes outside their range.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        (tm.tm_year, tm.tm_mday, tm.tm_min, tm.tm_isdst) = (70, day as i32 + 1, minute as i32, -1);
        libc::mktime(&mut tm)
    }
}

/// From the first to the last moment of the local day that `at` is in.
pub fn day_of(at: i64) -> (i64, i64) {
    let day = day(at);
    (unix(day, 0), unix(day + 1, 0))
}

/// How a form writes the day of a moment.
pub fn written(at: i64) -> String {
    style::date("%Y-%m-%d", at)
}

fn read_day(text: &str) -> Option<i64> {
    let mut parts = text.trim().split('-').map(|n| n.parse::<i64>().ok());
    let date = (parts.next()??, parts.next()??, parts.next()??);
    if parts.next().is_some() || !(1970..=9999).contains(&date.0) || !(1..=12).contains(&date.1) {
        return None;
    }
    let day = days(date.0, date.1, date.2);
    // The 31st of February would become a day in March.
    (civil(day) == date).then_some(day)
}

/// Minutes past midnight of `14:30`, `9`, `2pm` or `2:30 pm`, and whether it said am or pm.
pub fn read_clock(text: &str) -> Option<(i64, bool)> {
    let text = text.trim().to_lowercase();
    let half = [("am", 0), ("pm", 12)]
        .into_iter()
        .find_map(|(end, add)| Some((text.strip_suffix(end)?.trim_end(), add)));
    let (clock, add) = half.unwrap_or((&text, 0));
    let (hour, minute) = clock.split_once(':').unwrap_or((clock, "0"));
    let (mut hour, minute) = (hour.parse::<i64>().ok()?, minute.parse::<i64>().ok()?);
    if half.is_some() {
        if !(1..=12).contains(&hour) {
            return None;
        }
        hour = hour % 12 + add;
    }
    ((0..24).contains(&hour) && (0..60).contains(&minute))
        .then_some((hour * 60 + minute, half.is_some()))
}

/// The start and the end of `14:00-15:30`; an end before the start is on the next day.
fn read_time(text: &str) -> Option<(i64, i64)> {
    let Some((from, to)) = text.split_once(['-', '–']) else {
        let (at, _) = read_clock(text)?;
        return Some((at, at));
    };
    let (from, to) = (read_clock(from)?, read_clock(to)?);
    // "2-3pm" could mean two in the night.
    (from.1 == to.1).then_some((from.0, to.0 + if to.0 < from.0 { 1440 } else { 0 }))
}

// ---- Events ----

/// The choices of the form, in the order of `Repeat`.
pub const REPEATS: [&str; 5] = [
    "Does not repeat",
    "Every day",
    "Every week",
    "Every month",
    "Every year",
];

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Repeat {
    Never,
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub title: String,
    /// The first day, counted from 1970.
    day: i64,
    /// Start and end in minutes past midnight, unless it takes the whole day.
    time: Option<(i64, i64)>,
    repeat: Repeat,
}

impl Event {
    /// What the form says: a title, a day, a time and one of `REPEATS`.
    pub fn new([title, date, time, repeat]: [&str; 4]) -> Result<Self> {
        let time = match time.trim() {
            "" => None,
            time => Some(read_time(time).ok_or(
                "Write the time like 14:00, 14:00-15:30 or 2pm-3pm, or leave it empty for the whole day.",
            )?),
        };
        Ok(Self {
            title: title.trim().into(),
            day: read_day(date).ok_or("Write the date like 2026-12-31.")?,
            time,
            repeat: match REPEATS.iter().position(|r| *r == repeat) {
                Some(1) => Repeat::Daily,
                Some(2) => Repeat::Weekly,
                Some(3) => Repeat::Monthly,
                Some(4) => Repeat::Yearly,
                _ => Repeat::Never,
            },
        })
    }

    /// What `new` reads.
    pub fn fields(&self) -> [String; 4] {
        let clock = |at: i64| format!("{:02}:{:02}", at / 60 % 24, at % 60);
        let (year, month, date) = civil(self.day);
        [
            self.title.clone(),
            format!("{year}-{month:02}-{date:02}"),
            match self.time {
                None => String::new(),
                Some((from, to)) if from == to => clock(from),
                Some((from, to)) => format!("{}-{}", clock(from), clock(to)),
            },
            REPEATS[self.repeat as usize].into(),
        ]
    }

    fn starts_on(&self, day: i64) -> bool {
        if day <= self.day || self.repeat == Repeat::Never {
            return day == self.day;
        }
        let ((year, month, date), (_, of, on)) = (civil(day), civil(self.day));
        // What is on the 31st comes on the last day of a shorter month.
        let same = date == on.min(month_days(year, month));
        match self.repeat {
            Repeat::Never => false,
            Repeat::Daily => true,
            Repeat::Weekly => (day - self.day) % 7 == 0,
            Repeat::Monthly => same,
            Repeat::Yearly => same && month == of,
        }
    }
}

/// One time that an event takes place.
#[derive(Debug, Clone, PartialEq)]
pub struct Occurrence<'a> {
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub title: &'a str,
    /// Its place in the list of events.
    pub event: usize,
}

#[derive(Default)]
pub struct Calendar {
    /// Read on first use.
    pub events: Option<Vec<Event>>,
    reminded: HashSet<(String, i64)>,
    /// The last day whose all-day events were told.
    told: i64,
}

fn file() -> std::io::Result<std::path::PathBuf> {
    Ok(settings::root("STATE", ".local/state")?.join("events.json"))
}

impl Calendar {
    /// What happens on the local day that `at` is in.
    pub fn on(&self, at: i64) -> Vec<Occurrence<'_>> {
        let (from, to) = day_of(at);
        self.between(from, to)
    }

    pub fn between(&self, from: i64, to: i64) -> Vec<Occurrence<'_>> {
        let mut found = vec![];
        for (i, event) in self.events.iter().flatten().enumerate() {
            // The one from the evening before may still go on.
            for day in (day(from) - 1..=day(to)).filter(|day| event.starts_on(*day)) {
                let (first, last) = event.time.unwrap_or((0, 1440));
                let (start, end) = (unix(day, first), unix(day, last));
                if start < to && end.max(start + 1) > from {
                    found.push(Occurrence {
                        start,
                        end,
                        all_day: event.time.is_none(),
                        title: &event.title,
                        event: i,
                    });
                }
            }
        }
        found.sort_by_key(|e| (!e.all_day, e.start));
        found
    }

    /// The reminders that became due since the last look: a title and a text each.
    fn due(&mut self, now: i64, config: &Config) -> Vec<(String, String)> {
        let reminders = &config.reminders;
        if !reminders.enabled {
            return vec![];
        }
        let lead = reminders.default_lead_minutes.clamp(0, 10_080) * 60;
        let mut out = vec![];
        let mut reminded = std::mem::take(&mut self.reminded);
        reminded.retain(|r| r.1 + 60 > now);
        for event in self.between(now - 60, now + lead + 1) {
            if event.all_day
                || event.start + 60 <= now
                || !reminded.insert((event.title.into(), event.start))
            {
                continue;
            }
            let time = style::time_at(&config.event_time_format, event.start);
            let text = match (event.start - now + 59) / 60 {
                ..=0 => format!("Starts now · {time}"),
                minutes @ 1..=90 => format!("Starts in {minutes} min · {time}"),
                _ => format!(
                    "Starts {}, {time}",
                    style::time_at(&config.event_date_format, event.start)
                ),
            };
            out.push((event.title.into(), text));
        }
        self.reminded = reminded;
        let (today, digest) = (day(now), read_clock(&reminders.all_day_digest_time));
        if self.told != today && digest.is_some_and(|(at, _)| unix(today, at) <= now) {
            self.told = today;
            let all: Vec<_> = self
                .on(now)
                .into_iter()
                .filter(|e| e.all_day)
                .map(|e| e.title)
                .collect();
            if !all.is_empty() {
                out.push(("All-day today".into(), all.join("\n")));
            }
        }
        out
    }
}

// ---- The shell's side ----

impl Shell {
    fn load_events(&mut self) {
        if self.center.calendar.events.is_some() {
            return;
        }
        let read = file().map_err(|e| e.to_string()).and_then(|path| {
            let events = match std::fs::read_to_string(&path) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
                text => text.and_then(|text| Ok(serde_json::from_str(&text)?)),
            };
            events.map_err(|error| {
                // Saving the next event must not take the old ones away.
                let kept = path.with_extension("json.damaged");
                match std::fs::rename(&path, &kept) {
                    Ok(()) => format!("{error}. The file was kept as {}.", kept.display()),
                    Err(_) => error.to_string(),
                }
            })
        });
        self.center.calendar.events = Some(read.unwrap_or_else(|error| {
            self.notify(
                "Calendar".into(),
                format!("Your events could not be read: {error}"),
            );
            vec![]
        }));
    }

    /// Puts an event in the place of another one or at the end, or takes one away.
    pub fn change_event(&mut self, at: Option<usize>, event: Option<Event>) -> Result<()> {
        self.load_events();
        let mut events = self.center.calendar.events.clone().unwrap_or_default();
        match (at.filter(|i| *i < events.len()), event) {
            (Some(i), Some(event)) => events[i] = event,
            (None, Some(event)) => events.push(event),
            (Some(i), None) => {
                events.remove(i);
            }
            (None, None) => return Ok(()),
        }
        if !self.settings.calendar.enabled {
            self.settings.calendar.enabled = true;
            settings::save(&[("calendar.enabled", true.into())]).map_err(|e| e.to_string())?;
        }
        file()
            .and_then(|path| {
                std::fs::create_dir_all(path.parent().unwrap_or(&path))?;
                crate::config::editor::write(&path, &serde_json::to_string_pretty(&events)?)
            })
            .map_err(|error| format!("Your events could not be saved: {error}"))?;
        self.center.calendar.events = Some(events);
        Ok(())
    }

    /// Reminds of what is about to start.
    pub fn poll_calendar(&mut self) {
        let config = self.settings.calendar.clone();
        if !config.enabled {
            self.center.calendar = Calendar::default();
            return;
        }
        self.load_events();
        for (title, body) in self.center.calendar.due(style::now(), &config) {
            // It stays until it is closed: whoever is away for a minute should still see it.
            self.push_toast(popups::Toast {
                app: "Calendar".into(),
                urgency: 1,
                icon: "x-office-calendar".into(),
                title,
                body,
                ..Default::default()
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(title: &str, date: &str, time: &str, repeat: usize) -> Event {
        Event::new([title, date, time, REPEATS[repeat]]).unwrap()
    }

    #[test]
    fn days_are_counted_both_ways() {
        assert_eq!(
            (days(1970, 1, 1), days(2000, 3, 1), days(1969, 12, 31)),
            (0, 11017, -1)
        );
        for day in (-800_000..800_000).step_by(37) {
            let (year, month, date) = civil(day);
            assert_eq!(days(year, month, date), day);
        }
        assert_eq!((month_days(2028, 2), month_days(2026, 12)), (29, 31));
        let now = style::now();
        let (from, to) = day_of(now);
        assert!(from <= now && now < to && day(from) == day(now) && day(to) == day(now) + 1);
    }

    #[test]
    fn forms_are_read_and_filled_in_again() {
        for (time, read) in [
            ("", Some(None)),
            ("9", Some(Some((540, 540)))),
            ("14:00-15:30", Some(Some((840, 930)))),
            ("2pm – 3:15 PM", Some(Some((840, 915)))),
            ("12am", Some(Some((0, 0)))),
            ("22:00-01:00", Some(Some((1320, 1500)))),
            ("2-3pm", None),
            ("25:00", None),
            ("13pm", None),
            ("-5", None),
            ("noon", None),
        ] {
            let event = Event::new(["a", "2026-12-31", time, ""]).ok();
            assert_eq!(event.as_ref().map(|e| e.time), read, "{time}");
            if let Some(event) = event {
                assert_eq!(
                    Event::new(event.fields().each_ref().map(|f| &**f)),
                    Ok(event)
                );
            }
        }
        for date in [
            "",
            "2026-02-29",
            "2026-13-01",
            "31.12.2026",
            "2026-1-1-1",
            "99999999999-1-1",
        ] {
            assert!(Event::new(["a", date, "", ""]).is_err(), "{date}");
        }
        for repeat in REPEATS {
            assert_eq!(
                Event::new(["a", "2026-1-5", "", repeat]).unwrap().fields()[3],
                repeat
            );
        }
    }

    #[test]
    fn events_repeat_and_go_past_midnight() {
        let on = |repeat: usize, first: &str, date: &str| {
            event("a", first, "", repeat).starts_on(read_day(date).unwrap())
        };
        assert!(on(0, "2026-01-31", "2026-01-31") && !on(0, "2026-01-31", "2026-02-01"));
        assert!(on(1, "2026-01-31", "2027-05-01") && !on(1, "2026-01-31", "2026-01-30"));
        assert!(on(2, "2026-12-25", "2027-01-01") && !on(2, "2026-12-25", "2027-01-02"));
        assert!(on(3, "2026-01-31", "2026-02-28") && !on(3, "2026-01-31", "2026-03-30"));
        assert!(on(4, "2024-02-29", "2027-02-28") && !on(4, "2024-02-29", "2028-02-28"));

        let c = Calendar {
            events: Some(vec![
                event("Party", "2026-12-31", "22:00-01:00", 0),
                event("Holiday", "2027-01-01", "", 4),
            ]),
            ..Default::default()
        };
        let noon = |date| unix(read_day(date).unwrap(), 720);
        let titles = |date| c.on(noon(date)).iter().map(|e| e.title).collect::<Vec<_>>();
        assert_eq!(titles("2026-12-31"), ["Party"]);
        assert_eq!(titles("2027-01-01"), ["Holiday", "Party"]);
        assert!(titles("2027-01-02").is_empty());
        assert_eq!(titles("2030-01-01"), ["Holiday"]);
    }

    #[test]
    fn times_follow_the_clock_unless_they_have_their_own_format() {
        let shown = |text: &str| {
            let format = settings::Settings::read(text).calendar.event_time_format;
            style::time_at(&format, unix(20_000, 14 * 60 + 5))
        };
        assert_eq!(shown("shell.time_format='{:%-I.%M}'"), "2.05");
        assert_eq!(shown("calendar.event_time_format='{:%H.%M}'"), "14.05");
        assert_eq!(shown("calendar.event_time_format='%-I:%M'"), "2:05");
    }

    #[test]
    fn reminders_come_once() {
        let config = settings::Settings::read("calendar.event_time_format='{:%H:%M}'").calendar;
        let today = read_day("2026-06-10").unwrap();
        let mut c = Calendar {
            events: Some(vec![
                event("Soon", "2026-06-01", "12:05", 1),
                event("Later", "2026-06-10", "13:00", 0),
                event("Day", "2026-06-10", "", 0),
            ]),
            ..Default::default()
        };
        let mut due = |minute| {
            c.due(unix(today, minute), &config)
                .into_iter()
                .map(|(title, text)| format!("{title}: {text}"))
                .collect::<Vec<_>>()
        };
        assert!(due(8 * 60).is_empty());
        assert_eq!(
            due(12 * 60),
            ["Soon: Starts in 5 min · 12:05", "All-day today: Day"]
        );
        assert!(due(12 * 60 + 1).is_empty());
        assert_eq!(due(13 * 60), ["Later: Starts now · 13:00"]);
        assert_eq!(due(36 * 60 + 5), ["Soon: Starts now · 12:05"]);
    }
}
