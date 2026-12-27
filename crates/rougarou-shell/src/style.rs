//! Sizes, colour roles and glyph names shared by every surface, as the original's `style.h`,
//! `palette.h` and `glyph_registry.cpp` define them.
use super::settings::{Settings, asset};
use std::{collections::HashMap, sync::OnceLock};

pub const SPACE_XS: f64 = 4.;
pub const SPACE_SM: f64 = 8.;
pub const SPACE_MD: f64 = 12.;
pub const SPACE_LG: f64 = 16.;
pub const FONT_MINI: f64 = 11.;
pub const FONT_CAPTION: f64 = 13.;
pub const FONT_BODY: f64 = 14.;
pub const FONT_TITLE: f64 = 16.;
pub const FONT_HEADER: f64 = 20.;
pub const GLYPH: f64 = 16.;
pub const ANIM_FAST: u64 = 100;
pub const ANIM_NORMAL: u64 = 200;

const MISSING: char = '\u{f292}';

const ALIASES: &[(&str, &str)] = &[
    ("close", "x"),
    ("add", "plus"),
    ("more-vertical", "dots-vertical"),
    ("person", "user"),
    ("info", "file-description"),
    ("unpin", "pinned-off"),
    ("image", "photo"),
    ("capslock", "keyboard"),
    ("numlock", "keyboard"),
    ("scrolllock", "keyboard"),
    ("package", "box"),
    ("toast-notice", "circle-check"),
    ("toast-warning", "alert-circle"),
    ("toast-error", "circle-x"),
    ("warning", "exclamation-circle"),
    ("media-pause", "player-pause-filled"),
    ("media-play", "player-play-filled"),
    ("media-prev", "player-skip-back-filled"),
    ("media-next", "player-skip-forward-filled"),
    ("shuffle", "arrows-shuffle"),
    ("stop", "player-stop-filled"),
    ("microphone-mute", "microphone-off"),
    ("volume-high", "volume"),
    ("volume-low", "volume-2"),
    ("volume-mute", "volume-off"),
    ("volume-x", "volume-3"),
    ("volume-zero", "volume-3"),
    ("download-speed", "download"),
    ("upload-speed", "upload"),
    ("cpu-intensive", "alert-octagon"),
    ("cpu-usage", "brand-speedtest"),
    ("cpu-temperature", "flame"),
    ("gpu-usage", "device-desktop"),
    ("memory", "cpu"),
    ("storage", "database"),
    ("busy", "hourglass-empty"),
    ("performance", "gauge"),
    ("balanced", "scale"),
    ("powersaver", "leaf"),
    ("shutdown", "power"),
    ("reboot", "refresh"),
    ("suspend", "player-pause"),
    ("hibernate", "zzz"),
    ("nightlight-on", "moon"),
    ("nightlight-off", "moon-off"),
    ("nightlight-forced", "moon-stars"),
    ("theme-mode", "contrast-filled"),
    ("caffeine-on", "mug-filled"),
    ("caffeine-off", "mug"),
    ("brightness-low", "brightness-down-filled"),
    ("brightness-high", "brightness-up-filled"),
    ("wallpaper-selector", "library-photo"),
    ("battery-0", "battery"),
    ("battery-plugged", "battery-charging-2"),
    ("bluetooth-device-generic", "bluetooth"),
    ("bluetooth-device-gamepad", "device-gamepad-2"),
    ("bluetooth-device-microphone", "microphone"),
    ("bluetooth-device-headset", "headset"),
    ("bluetooth-device-earbuds", "device-airpods"),
    ("bluetooth-device-headphones", "headphones"),
    ("bluetooth-device-mouse", "mouse-2"),
    ("bluetooth-device-keyboard", "bluetooth"),
    ("bluetooth-device-phone", "device-mobile"),
    ("bluetooth-device-watch", "device-watch"),
    ("bluetooth-device-speaker", "device-speaker"),
    ("bluetooth-device-tv", "device-tv"),
    ("weather-sun", "sun"),
    ("weather-moon", "moon"),
    ("weather-moon-stars", "moon-stars"),
    ("weather-cloud", "cloud"),
    ("weather-cloud-off", "cloud-off"),
    ("weather-cloud-haze", "cloud-fog"),
    ("weather-cloud-lightning", "cloud-bolt"),
    ("weather-cloud-rain", "cloud-rain"),
    ("weather-cloud-snow", "cloud-snow"),
    ("weather-cloud-sun", "cloud-sun"),
    ("weather-sunrise", "sunrise"),
    ("weather-sunset", "sunset"),
];

fn code(text: &str) -> Option<char> {
    char::from_u32(u32::from_str_radix(text, 16).ok()?).filter(|c| *c != '\0')
}

fn names() -> &'static HashMap<String, (char, String)> {
    static NAMES: OnceLock<HashMap<String, (char, String)>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let doc: serde_json::Value = std::fs::read(asset("fonts/tabler.json"))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        doc.as_object()
            .into_iter()
            .flatten()
            .filter_map(|(name, entry)| {
                Some((
                    name.clone(),
                    (
                        code(entry["codepoint"].as_str()?.strip_prefix("U+")?)?,
                        entry["category"].as_str().unwrap_or_default().into(),
                    ),
                ))
            })
            .collect()
    })
}

/// The name and category of every glyph, aliases included, by name.
pub fn glyphs() -> &'static [(&'static str, &'static str)] {
    static ALL: OnceLock<Vec<(&str, &str)>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all: std::collections::BTreeMap<&str, &str> = names()
            .iter()
            .map(|(name, (_, kind))| (name.as_str(), kind.as_str()))
            .collect();
        all.extend(
            ALIASES
                .iter()
                .filter_map(|(name, to)| Some((*name, names().get(*to)?.1.as_str()))),
        );
        all.into_iter().collect()
    })
}

/// A Tabler glyph by name, alias, or `U+XXXX` / `0xXXXX` literal.
pub fn glyph(name: &str) -> char {
    if let Some(hex) = ["U+", "u+", "0x", "0X"]
        .iter()
        .find_map(|p| name.strip_prefix(p))
        && let Some(c) = code(hex)
    {
        return c;
    }
    let name = ALIASES
        .iter()
        .find(|(alias, _)| *alias == name)
        .map_or(name, |(_, target)| target);
    names().get(name).map_or(MISSING, |(glyph, _)| *glyph)
}

/// Multiplies a colour's own alpha.
pub fn alpha(color: u32, factor: f64) -> u32 {
    let a = f64::from(color >> 24) * factor.clamp(0., 1.);
    (a.round() as u32) << 24 | color & 0xff_ffff
}

/// One color on its way to another, from 0 to 1. Keeps the first one's alpha.
pub fn mix(from: u32, to: u32, part: f64) -> u32 {
    let part = part.clamp(0., 1.);
    [0, 8, 16].into_iter().fold(from & 0xff00_0000, |all, at| {
        let (a, b) = (f64::from(from >> at & 255), f64::from(to >> at & 255));
        all | ((a + (b - a) * part).round() as u32) << at
    })
}

/// What a color looks like once it is on another one.
pub fn over(top: u32, back: u32) -> u32 {
    let (a, b) = (f64::from(top >> 24) / 255., f64::from(back >> 24) / 255.);
    let all = a + b * (1. - a);
    let part = if all > 0. { a / all } else { 0. };
    ((all * 255.).round() as u32) << 24 | mix(back, top, part) & 0xff_ffff
}

impl Settings {
    /// A palette role by its config token, e.g. `on_surface_variant`.
    pub fn role(&self, token: &str) -> u32 {
        const ACCENT: u32 = 0xff99d9d4;
        const ON_ACCENT: u32 = 0xff14243a;
        let (key, fallback) = match token {
            "primary" => ("mPrimary", ACCENT),
            "on_primary" => ("mOnPrimary", ON_ACCENT),
            "secondary" => ("mSecondary", ACCENT),
            "on_secondary" => ("mOnSecondary", ON_ACCENT),
            "tertiary" => ("mTertiary", ACCENT),
            "on_tertiary" => ("mOnTertiary", ON_ACCENT),
            "error" => ("mError", 0xffff788f),
            "on_error" => ("mOnError", ON_ACCENT),
            "surface" => ("mSurface", 0xff191c2b),
            "on_surface" => ("mOnSurface", 0xfff2f5ff),
            "surface_variant" => ("mSurfaceVariant", 0xff30354b),
            "on_surface_variant" => ("mOnSurfaceVariant", 0xffaab3ce),
            "outline" => ("mOutline", 0xff5a5e77),
            "shadow" => ("mShadow", 0xff000000),
            "hover" => ("mHover", ACCENT),
            "on_hover" => ("mOnHover", ON_ACCENT),
            _ => {
                return if token.starts_with("on_") {
                    ON_ACCENT
                } else {
                    ACCENT
                };
            }
        };
        self.color(key, fallback)
    }

    /// A configured scale of zero keeps the shell square.
    pub fn radius(&self, base: f64) -> f64 {
        base * self.shell.corner_radius_scale.clamp(0., 2.)
    }

    /// A configured colour: a role token, `#RRGGBB` or `#RRGGBBAA`. Empty or unknown means unset.
    pub fn spec(&self, text: &str) -> Option<u32> {
        if let Some(color) = parse_hex(text) {
            return Some(color);
        }
        let token = text.trim().replace('-', "_").to_ascii_lowercase();
        ROLES.contains(&token.as_str()).then(|| self.role(&token))
    }
}

/// The 16 semantic color roles used across palettes, templates, and Settings.
pub const ROLES: [&str; 16] = [
    "primary",
    "on_primary",
    "secondary",
    "on_secondary",
    "tertiary",
    "on_tertiary",
    "error",
    "on_error",
    "surface",
    "on_surface",
    "surface_variant",
    "on_surface_variant",
    "outline",
    "shadow",
    "hover",
    "on_hover",
];

/// Formats an ARGB/RGB color as `#rrggbb`.
pub fn hex(color: u32) -> String {
    format!("#{:06x}", color & 0xff_ffff)
}

/// Parses `#RRGGBB` or `#RRGGBBAA` (with optional surrounding whitespace) into `0xAARRGGBB`.
pub fn parse_hex(text: &str) -> Option<u32> {
    let hex = text.trim().strip_prefix('#')?;
    // A number may have a sign, a colour may not.
    if hex.starts_with(['+', '-']) {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        6 => Some(0xff00_0000 | value),
        8 => Some(value.rotate_right(8)),
        _ => None,
    }
}

/// `std::format` chrono patterns from the original's config, e.g. `{:%H:%M}`; one without braces is for `strftime`.
pub fn time(pattern: &str) -> String {
    time_at(pattern, now())
}

#[link(name = "glib-2.0")]
unsafe extern "C" {
    fn g_time_zone_new_identifier(name: *const libc::c_char) -> *mut libc::c_void;
    fn g_time_zone_find_interval(zone: *mut libc::c_void, kind: i32, at: i64) -> i32;
    fn g_time_zone_get_offset(zone: *mut libc::c_void, interval: i32) -> i32;
    fn g_time_zone_is_dst(zone: *mut libc::c_void, interval: i32) -> i32;
    fn g_time_zone_get_abbreviation(zone: *mut libc::c_void, interval: i32) -> *const libc::c_char;
    fn g_time_zone_unref(zone: *mut libc::c_void);
}

/// The time somewhere else, such as `Europe/Berlin`. Local time for an empty or unknown name.
pub fn time_in(pattern: &str, zone: &str) -> String {
    zoned(pattern, zone, now())
}

fn zoned(pattern: &str, zone: &str, at: i64) -> String {
    const UNIVERSAL: i32 = 2;
    let Some(name) = std::ffi::CString::new(zone.trim())
        .ok()
        .filter(|n| !n.is_empty())
    else {
        return time_at(pattern, at);
    };
    // SAFETY: the zone is checked for null and given back once `tm`, which points to its name, was used.
    unsafe {
        let zone = g_time_zone_new_identifier(name.as_ptr());
        if zone.is_null() {
            return time_at(pattern, at);
        }
        let interval = g_time_zone_find_interval(zone, UNIVERSAL, at);
        let offset = i64::from(g_time_zone_get_offset(zone, interval));
        let mut tm: libc::tm = std::mem::zeroed();
        libc::gmtime_r(&(at + offset), &mut tm);
        tm.tm_gmtoff = offset;
        tm.tm_isdst = g_time_zone_is_dst(zone, interval);
        tm.tm_zone = g_time_zone_get_abbreviation(zone, interval);
        let out = fill(pattern, &tm);
        g_time_zone_unref(zone);
        out
    }
}

pub fn time_at(pattern: &str, at: i64) -> String {
    fill(pattern, &local(at))
}

fn fill(pattern: &str, at: &libc::tm) -> String {
    if !pattern.contains("{:") {
        return written(pattern, at);
    }
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(start) = rest.find("{:") {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('}') else {
            break;
        };
        out.push_str(&written(&rest[start + 2..start + end], at));
        rest = &rest[start + end + 1..];
    }
    out + rest
}

/// A minute of the day as a clock with that pattern shows it.
pub fn of_day(pattern: &str, minute: i32) -> String {
    time_at(pattern, noon(2026, 8, 3) + i64::from(minute - 720) * 60)
}

/// Seconds since 1970.
pub fn now() -> i64 {
    unsafe { libc::time(std::ptr::null_mut()) }
}

/// A moment in local time.
pub fn local(at: i64) -> libc::tm {
    unsafe {
        let mut out = std::mem::zeroed();
        libc::localtime_r(&at, &mut out);
        out
    }
}

/// Noon on a local date; days and months outside their range carry over.
pub fn noon(year: i32, month: i32, day: i32) -> i64 {
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        (tm.tm_year, tm.tm_mon, tm.tm_mday, tm.tm_hour, tm.tm_isdst) =
            (year - 1900, month, day, 12, -1);
        libc::mktime(&mut tm)
    }
}

/// `strftime` for a moment in local time.
pub fn date(format: &str, at: i64) -> String {
    written(format, &local(at))
}

fn written(format: &str, at: &libc::tm) -> String {
    let Ok(format) = std::ffi::CString::new(format) else {
        return String::new();
    };
    let mut buf = [0 as libc::c_char; 256];
    unsafe {
        let len = libc::strftime(buf.as_mut_ptr(), buf.len(), format.as_ptr(), at);
        String::from_utf8_lossy(std::slice::from_raw_parts(buf.as_ptr().cast(), len)).into_owned()
    }
}

#[test]
fn names_colours_and_times_resolve_like_the_original() {
    assert_eq!(glyph("shutdown"), glyph("power"));
    assert_ne!(glyph("power"), MISSING);
    assert_eq!(glyph("U+EB0D"), glyph("power"));
    assert_eq!(glyph("no-such-glyph"), MISSING);
    assert!(ALIASES.iter().all(|(alias, _)| glyph(alias) != MISSING));
    let s = Settings::read("theme.builtin='Dracula'");
    assert_eq!(s.role("on_surface_variant"), 0xffd6d8e0);
    assert_eq!(s.spec("surface-variant"), Some(0xff44475a));
    assert_eq!(s.spec("#11223380"), Some(0x80112233));
    assert_eq!(s.spec(""), None);
    assert_eq!(alpha(0xff123456, 0.5), 0x80123456);
    assert_eq!(time("at {:%%} x"), "at % x");
    assert_eq!(time("{:%H:%M}").len(), 5);
    // Winter and summer in Berlin.
    let berlin = |at| zoned("{:%H:%M %Z}", "Europe/Berlin", at);
    assert_eq!(
        (berlin(1_767_268_800), berlin(1_782_907_200)),
        ("13:00 CET".into(), "14:00 CEST".into())
    );
    assert_eq!(zoned("{:%H}", "No/Where", 0), time_at("{:%H}", 0));
}

#[test]
fn parse_hex_enforces_exact_length_and_alpha() {
    assert_eq!(parse_hex("#112233"), Some(0xff112233));
    assert_eq!(parse_hex("#11223380"), Some(0x80112233));
    assert_eq!(parse_hex("#12"), None);
    assert_eq!(parse_hex("#+11223"), None);
    assert_eq!(parse_hex("112233"), None);
    assert_eq!(hex(0x80112233), "#112233");
}
