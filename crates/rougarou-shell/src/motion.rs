//! Per-surface animation values, keyed by what they animate.
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// Cubic ease-out progress in `0..=1` for an animation of `ms` milliseconds at `speed`.
pub fn ease_out(since: Instant, ms: f64, speed: f64, enabled: bool) -> f64 {
    if !enabled || ms <= 0. || speed <= 0. {
        return 1.;
    }
    1. - (1. - since.elapsed().as_secs_f64() * 1000. * speed / ms)
        .max(0.)
        .powi(3)
}

struct Track {
    from: f64,
    to: f64,
    value: f64,
    start: Instant,
    seen: u64,
}

#[derive(Default)]
pub struct Motion {
    tracks: HashMap<String, Track>,
    frame: u64,
    last: Option<Instant>,
    /// What runs on its own, what it is about and since when.
    runs: HashMap<String, (String, Instant)>,
    /// When to draw again, for what moves slowly.
    pub next: Option<Instant>,
    /// Another frame is needed.
    pub moving: bool,
    /// Duration multiplier; 0 turns animations off.
    pub pace: f64,
}

impl Motion {
    pub fn begin(&mut self, pace: f64) {
        self.frame = self.frame.wrapping_add(1);
        self.moving = false;
        self.next = None;
        self.pace = pace;
    }
    pub fn end(&mut self) {
        self.last = self.moving.then(Instant::now);
        // Keep transiently skipped tracks (e.g. a briefly collapsed group) for
        // a couple of frames, then drop stale keys so long sessions stay bounded.
        let frame = self.frame;
        self.tracks.retain(|_, t| frame.wrapping_sub(t.seen) <= 2);
    }

    /// Asks to be drawn again after `wait`.
    pub fn again(&mut self, wait: Duration) {
        let at = Instant::now() + wait;
        self.next = Some(self.next.map_or(at, |next| next.min(at)));
    }

    /// Seconds since `key` started to be about `what`, or `None` to have it start over next time.
    pub fn since(&mut self, key: &str, what: Option<&str>) -> f64 {
        let Some(what) = what else {
            self.runs.remove(key);
            return 0.;
        };
        match self.runs.get(key) {
            Some((old, start)) if old == what => start.elapsed().as_secs_f64(),
            _ => {
                self.runs.insert(key.into(), (what.into(), Instant::now()));
                0.
            }
        }
    }

    /// As if everything that runs had started earlier.
    #[cfg(test)]
    pub fn age(&mut self, seconds: u64) {
        for (_, start) in self.runs.values_mut() {
            *start -= Duration::from_secs(seconds);
        }
    }

    /// Where a value is now.
    pub fn at(&self, key: &str) -> Option<f64> {
        self.tracks.get(key).map(|t| t.value)
    }

    /// Eases towards `to` over `ms`. The first call for a key starts at the target.
    pub fn ease(&mut self, key: &str, to: f64, ms: u64) -> f64 {
        let now = Instant::now();
        let frame = self.frame;
        let Some(track) = self.tracks.get_mut(key) else {
            self.tracks.insert(
                key.into(),
                Track {
                    from: to,
                    to,
                    value: to,
                    start: now,
                    seen: frame,
                },
            );
            return to;
        };
        track.seen = frame;
        if track.to != to {
            *track = Track {
                from: track.value,
                to,
                value: track.value,
                start: now,
                seen: frame,
            };
        }
        let length = Duration::from_millis(ms).as_secs_f64() * self.pace;
        let t = if length > 0. {
            (now - track.start).as_secs_f64() / length
        } else {
            1.
        };
        if track.value == to || t >= 1. {
            track.value = to;
            return to;
        }
        track.value = track.from + (to - track.from) * (1. - (1. - t).powi(3));
        self.moving = true;
        track.value
    }

    /// Closes 28% of the gap each 60 Hz frame, for targets that move with the pointer.
    pub fn follow(&mut self, key: &str, to: f64) -> f64 {
        let ms = self
            .last
            .map_or(16.7, |t| t.elapsed().as_secs_f64() * 1000.)
            .clamp(1., 50.);
        let step = if self.pace > 0. {
            1. - 0.72f64.powf(ms / 16.7)
        } else {
            1.
        };
        let now = Instant::now();
        let frame = self.frame;
        let track = self.tracks.entry(key.into()).or_insert(Track {
            from: to,
            to,
            value: to,
            start: now,
            seen: frame,
        });
        track.seen = frame;
        track.value += (to - track.value) * step;
        if (track.value - to).abs() < 0.002 {
            track.value = to
        } else {
            self.moving = true
        }
        track.value
    }
}

#[test]
fn values_start_at_rest_and_settle_on_the_target() {
    let mut m = Motion::default();
    m.begin(1.);
    assert_eq!(m.ease("a", 1., 40), 1.);
    assert!(!m.moving);
    assert!(m.ease("a", 0., 40) > 0. && m.moving);
    std::thread::sleep(Duration::from_millis(45));
    m.begin(1.);
    assert_eq!(m.ease("a", 0., 40), 0.);
    assert!(!m.moving);
    assert_eq!(m.follow("z", 1.), 1.);
    assert!((1.0..2.0).contains(&m.follow("z", 2.)));
    m.begin(0.);
    assert_eq!((m.ease("a", 1., 40), m.follow("z", 3.)), (1., 3.));
    m.end();
    assert!(m.at("a").is_some() && m.at("z").is_some());
    // Stale keys survive brief skips (2 frames), then get pruned on the 3rd.
    for _ in 0..2 {
        m.begin(1.);
        m.ease("a", 1., 40);
        m.end();
        assert!(m.at("z").is_some());
    }
    m.begin(1.);
    m.ease("a", 1., 40);
    m.end();
    assert!(m.at("a").is_some() && m.at("z").is_none());
}
