//! Every Control Center tab but Home.
use super::{
    center::{Act, BUTTON, Key, Menu, Page, duration, run},
    draw::Rect,
    feed::{Battery, Kind as Source, Weather},
    *,
};
use std::sync::OnceLock;
use style::{
    FONT_BODY, FONT_CAPTION, FONT_HEADER, FONT_MINI, FONT_TITLE, SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XS,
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


mod audio;
mod calendar;
mod connectivity;
mod media;
mod power;
mod system;
mod weather;
#[cfg(test)]
use system::mount_points;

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
        v.tile(rect, 6., self.role("primary"), false, v.over(rect));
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
pub(super) fn kind(icon: &str, name: &str) -> &'static str {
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


#[cfg(test)]
mod tests;
