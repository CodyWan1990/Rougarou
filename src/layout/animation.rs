use super::*;

/// A window gliding to a new position, and fading in if it was just mapped.
/// Progress is derived from absolute elapsed time rather than accumulated
/// deltas, so advancing it more than once in a frame is harmless.
pub(super) struct WindowAnimation {
    pub(super) start: Duration,
    pub(super) duration: Duration,
    pub(super) from: Point<i32, Logical>,
    pub(super) to: Point<i32, Logical>,
    pub(super) fade_in: bool,
}

fn elapsed_progress(start: Duration, duration: Duration, now: Duration) -> f64 {
    if duration.is_zero() {
        return 1.0;
    }
    (now.saturating_sub(start).as_secs_f64() / duration.as_secs_f64()).clamp(0.0, 1.0)
}

impl WindowAnimation {
    pub(super) fn progress(&self, now: Duration) -> f64 {
        elapsed_progress(self.start, self.duration, now)
    }

    pub(super) fn finished(&self, now: Duration) -> bool {
        self.progress(now) >= 1.0
    }

    pub(super) fn position(&self, now: Duration) -> Point<i32, Logical> {
        let eased = ease_out_cubic(self.progress(now));
        let axis = |from: i32, to: i32| (from as f64 + (to - from) as f64 * eased).round() as i32;
        (axis(self.from.x, self.to.x), axis(self.from.y, self.to.y)).into()
    }

    pub(super) fn opacity(&self, now: Duration) -> f32 {
        if self.fade_in {
            ease_out_cubic(self.progress(now)) as f32
        } else {
            1.0
        }
    }
}

/// One number easing toward another. Like `WindowAnimation`, progress comes
/// from absolute elapsed time, so reading it more than once in a frame is free.
#[derive(Default)]
pub(super) struct Tween {
    pub(super) start: Duration,
    pub(super) duration: Duration,
    pub(super) from: f64,
    pub(super) to: f64,
}

impl Tween {
    pub(super) fn value(&self, now: Duration) -> f64 {
        if self.duration.is_zero() {
            return self.to;
        }
        self.from
            + (self.to - self.from)
                * ease_out_cubic(elapsed_progress(self.start, self.duration, now))
    }

    pub(super) fn finished(&self, now: Duration) -> bool {
        self.duration.is_zero() || now.saturating_sub(self.start) >= self.duration
    }

    /// Re-aims at `to` from wherever the value stands right now, so closing the
    /// overview mid-open resumes from what is on screen instead of snapping to
    /// the far end and easing back.
    pub(super) fn retarget(&mut self, to: f64, now: Duration, duration: Option<Duration>) {
        let current = self.value(now);
        if self.to == to && (!self.finished(now) || (current - to).abs() < 1e-6) {
            return;
        }
        *self = Self {
            from: current,
            to,
            start: now,
            duration: duration.unwrap_or_default(),
        };
    }
}

pub(super) fn ease_out_cubic(t: f64) -> f64 {
    let inverse = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inverse * inverse * inverse
}

/// Records a glide toward `target` and reports where the window belongs right
/// now. A window with no current position has just been mapped, so it fades in
/// instead of sliding from nowhere. Re-running the layout while a glide is in
/// flight must not restart it, so an animation already aimed at `target` is
/// left alone.
pub(super) fn start_motion(
    animations: &mut HashMap<usize, WindowAnimation>,
    id: usize,
    current: Option<Point<i32, Logical>>,
    target: Point<i32, Logical>,
    now: Duration,
    duration: Option<Duration>,
) -> Point<i32, Logical> {
    let Some(duration) = duration else {
        animations.remove(&id);
        return target;
    };
    if let Some(existing) = animations.get(&id)
        && existing.to == target
        && !existing.finished(now)
    {
        return existing.position(now);
    }
    let Some(current) = current else {
        animations.insert(
            id,
            WindowAnimation {
                start: now,
                duration,
                from: target,
                to: target,
                fade_in: true,
            },
        );
        return target;
    };
    if current == target {
        animations.remove(&id);
        return target;
    }
    animations.insert(
        id,
        WindowAnimation {
            start: now,
            duration,
            from: current,
            to: target,
            fade_in: false,
        },
    );
    current
}
