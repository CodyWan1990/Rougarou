//! Per-surface animation values, keyed by what they animate.
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

struct Track {
    from: f64,
    to: f64,
    value: f64,
    start: Instant,
}

#[derive(Default)]
pub struct Motion {
    tracks: HashMap<String, Track>,
    last: Option<Instant>,
    /// Another frame is needed.
    pub moving: bool,
    /// Duration multiplier; 0 turns animations off.
    pub pace: f64,
}

impl Motion {
    pub fn begin(&mut self, pace: f64) {
        self.moving = false;
        self.pace = pace;
    }
    pub fn end(&mut self) {
        self.last = self.moving.then(Instant::now);
    }

    /// Where a value is now.
    pub fn at(&self, key: &str) -> Option<f64> {
        self.tracks.get(key).map(|t| t.value)
    }

    /// Eases towards `to` over `ms`. The first call for a key starts at the target.
    pub fn ease(&mut self, key: &str, to: f64, ms: u64) -> f64 {
        let now = Instant::now();
        let Some(track) = self.tracks.get_mut(key) else {
            self.tracks.insert(
                key.into(),
                Track {
                    from: to,
                    to,
                    value: to,
                    start: now,
                },
            );
            return to;
        };
        if track.to != to {
            *track = Track {
                from: track.value,
                to,
                value: track.value,
                start: now,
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
        let track = self.tracks.entry(key.into()).or_insert(Track {
            from: to,
            to,
            value: to,
            start: now,
        });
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
}
