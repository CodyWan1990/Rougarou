//! Exchange rates for the calculator: "20 usd to eur", from the daily list of the European Central Bank.
use super::{feed, launcher::calculate, settings};
use std::{
    collections::HashMap,
    sync::mpsc,
    time::{Duration, Instant, SystemTime},
};

const SOURCE: &str = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml";

/// What one euro is worth, and the day that was so.
#[derive(Default)]
pub struct Rates {
    per_euro: HashMap<String, f64>,
    day: String,
    age: Option<Duration>,
}

/// The amount and the two currencies of a conversion.
fn conversion(text: &str) -> Option<(f64, String, String)> {
    let code = |s: &str| {
        (s.len() == 3 && s.bytes().all(|b| b.is_ascii_alphabetic())).then(|| s.to_ascii_uppercase())
    };
    let text = text.trim().to_ascii_lowercase();
    let (left, to) = text
        .rsplit_once(" to ")
        .or_else(|| text.rsplit_once(" in "))?;
    let left = left.trim_end();
    let split = left
        .len()
        .checked_sub(3)
        .filter(|i| left.is_char_boundary(*i))?;
    let amount = left[..split].trim();
    Some((
        if amount.is_empty() {
            1.
        } else {
            calculate(amount)?.parse().ok()?
        },
        code(&left[split..])?,
        code(to.trim())?,
    ))
}

pub fn wanted(text: &str) -> bool {
    conversion(text).is_some()
}

fn file() -> std::io::Result<std::path::PathBuf> {
    Ok(settings::root("CACHE", ".cache")?.join("rates.xml"))
}

impl Rates {
    fn parse(text: &str) -> Self {
        let value = |s: &str, name: &str| {
            Some(
                s.split_once(name)?
                    .1
                    .trim_start_matches(['=', '\'', '"'])
                    .split(['\'', '"'])
                    .next()?
                    .to_owned(),
            )
        };
        let per_euro: HashMap<_, _> = text
            .split("currency")
            .skip(1)
            .filter_map(|part| {
                let rate = value(part, "rate")?
                    .parse::<f64>()
                    .ok()
                    .filter(|r| r.is_finite() && *r > 0.)?;
                Some((
                    part.trim_start_matches(['=', '\'', '"'])
                        .get(..3)?
                        .to_owned(),
                    rate,
                ))
            })
            .chain([("EUR".into(), 1.)])
            .collect();
        Self {
            per_euro,
            day: value(text, "time").unwrap_or_default(),
            age: None,
        }
    }

    pub fn load() -> Self {
        let read = || -> std::io::Result<Self> {
            let path = file()?;
            let age = SystemTime::now()
                .duration_since(std::fs::metadata(&path)?.modified()?)
                .unwrap_or_default();
            Ok(Self {
                age: Some(age),
                ..Self::parse(&std::fs::read_to_string(path)?)
            })
        };
        read().unwrap_or_default()
    }

    /// The answer as it is shown, and the number alone.
    pub fn convert(&self, text: &str) -> Option<(String, String)> {
        let (amount, from, to) = conversion(text)?;
        let value = amount / self.per_euro.get(&from)? * self.per_euro.get(&to)?;
        let number = if value != 0. && value.abs() < 1. {
            format!("{value:.4}")
        } else {
            format!("{value:.2}")
        };
        // There are no new ones at weekends and on holidays.
        let old = self
            .age
            .is_some_and(|age| age > Duration::from_hours(5 * 24));
        Some((
            format!(
                "= {number} {to}{}",
                if old {
                    format!(" (rate of {})", self.day)
                } else {
                    String::new()
                }
            ),
            number,
        ))
    }

    fn stale(&self) -> bool {
        self.age.is_none_or(|age| age > Duration::from_hours(12))
    }
}

/// A download that is under way, and when the last one began.
#[derive(Default)]
pub struct Fetch {
    job: Option<mpsc::Receiver<Result<(), String>>>,
    tried: Option<Instant>,
}

impl Fetch {
    /// Gets new rates once somebody asks for a conversion and the ones there are too old.
    pub fn start(&mut self, rates: &Rates) {
        if self.job.is_some()
            || !rates.stale()
            || self
                .tried
                .is_some_and(|t| t.elapsed() < Duration::from_secs(60))
        {
            return;
        }
        self.tried = Some(Instant::now());
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        std::thread::spawn(move || {
            let get = || {
                let text = feed::download(&["--max-filesize", "200000", "--", SOURCE], 15)?;
                if Rates::parse(&text).per_euro.len() < 10 {
                    return Err("the list of rates could not be read".into());
                }
                let path = file().map_err(|e| e.to_string())?;
                crate::config::editor::write(&path, &text).map_err(|e| e.to_string())
            };
            let _ = tx.send(get());
            super::listen::wake();
        });
    }

    /// Whether new rates have arrived.
    pub fn done(&mut self) -> bool {
        let Some(result) = self.job.as_ref().and_then(|rx| rx.try_recv().ok()) else {
            return false;
        };
        self.job = None;
        result
            .inspect_err(|error| tracing::warn!(%error, "could not fetch exchange rates"))
            .is_ok()
    }
}

#[test]
fn money_is_converted_through_the_euro() {
    let rates = Rates::parse(
        "<gesmes:name>x</gesmes:name><Cube time='2026-12-23'><Cube currency='USD' rate='1.25'/><Cube currency='JPY' rate='160.5'/><Cube currency='BAD' rate='x'/></Cube>",
    );
    assert_eq!(
        (rates.day.as_str(), rates.per_euro.len()),
        ("2026-12-23", 3)
    );
    let answer = |text: &str| rates.convert(text).map(|a| a.0);
    assert_eq!(answer("10 usd to eur"), Some("= 8.00 EUR".into()));
    assert_eq!(answer("(2+3)*2usd in jpy"), Some("= 1284.00 JPY".into()));
    assert_eq!(answer("jpy to usd"), Some("= 0.0078 USD".into()));
    for text in [
        "10 usd to bad",
        "10 cm to in",
        "five usd to eur",
        "1/0 usd to eur",
        "usd",
        "é to eur",
        " to eur",
    ] {
        assert_eq!(answer(text), None, "{text}");
    }
    let old = Rates {
        age: Some(Duration::from_hours(200)),
        ..rates
    };
    assert_eq!(
        old.convert("1 eur to eur").unwrap().0,
        "= 1.00 EUR (rate of 2026-12-23)"
    );
}
