//! Colours: contrast, and palettes made from a picture.
use super::wallpaper::{self, Image};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
    time::SystemTime,
};

/// The ways to turn a picture into colours, with how strong they come out.
pub const STYLES: [(&str, &str, f64); 3] = [
    ("balanced", "Balanced", 0.115),
    ("vivid", "Vivid", 0.18),
    ("muted", "Muted", 0.055),
];

/// The style a setting or an older saved look names.
pub fn style(name: &str) -> &'static str {
    match name {
        "vivid" | "vibrant" | "m3-rainbow" | "m3-fruit-salad" | "faithful" => "vivid",
        "muted" | "soft" | "m3-monochrome" => "muted",
        _ => "balanced",
    }
}

fn linear(color: u32) -> [f64; 3] {
    [16, 8, 0]
        .map(|s| f64::from(color >> s & 255) / 255.)
        .map(|n| {
            if n <= 0.04045 {
                n / 12.92
            } else {
                ((n + 0.055) / 1.055).powf(2.4)
            }
        })
}

fn luminance(color: u32) -> f64 {
    let [r, g, b] = linear(color);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// How well one colour reads on another, from 1 to 21. Text needs 4.5.
pub fn contrast(a: u32, b: u32) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Lightness, chroma and hue in turns, as the eye sees them (OKLCH).
fn lch(color: u32) -> [f64; 3] {
    let [r, g, b] = linear(color);
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    let (x, y) = (
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    );
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        x.hypot(y),
        (y.atan2(x) / std::f64::consts::TAU).rem_euclid(1.),
    ]
}

/// The nearest colour a screen can show: too strong ones lose chroma, not lightness.
fn rgb([light, mut chroma, hue]: [f64; 3]) -> u32 {
    loop {
        let (sin, cos) = (hue * std::f64::consts::TAU).sin_cos();
        let (x, y) = (chroma * cos, chroma * sin);
        let l = (light + 0.3963377774 * x + 0.2158037573 * y).powi(3);
        let m = (light - 0.1055613458 * x - 0.0638541728 * y).powi(3);
        let s = (light - 0.0894841775 * x - 1.2914855480 * y).powi(3);
        let all = [
            4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
            -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
            -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
        ];
        if chroma <= 0.002 || all.iter().all(|n| (-0.001..=1.001).contains(n)) {
            return all.into_iter().fold(0xff, |sum, n| {
                let n = n.clamp(0., 1.);
                let n = if n <= 0.0031308 {
                    n * 12.92
                } else {
                    1.055 * n.powf(1. / 2.4) - 0.055
                };
                sum << 8 | (n * 255.).round() as u32
            });
        }
        chroma *= 0.94;
    }
}

/// The colour made lighter or darker until it reads on `back`.
pub fn readable(color: u32, back: u32, wanted: f64) -> u32 {
    if contrast(color, back) >= wanted {
        return color;
    }
    let [light, chroma, hue] = lch(color);
    // The nearest lightness that will do. Black or white always reaches 4.5.
    (1..=100)
        .flat_map(|i| [light + f64::from(i) / 100., light - f64::from(i) / 100.])
        .filter(|l| (0. ..=1.).contains(l))
        .map(|l| rgb([l, chroma, hue]))
        .find(|c| contrast(*c, back) >= wanted)
        .unwrap_or(
            if contrast(0xffff_ffff, back) > contrast(0xff00_0000, back) {
                0xffff_ffff
            } else {
                0xff00_0000
            },
        )
}

pub fn hex(color: u32) -> String {
    super::style::hex(color)
}

/// Each colour that is written on another one: the text, and what it is on.
pub const PAIRS: [(&str, &str); 7] = [
    ("mOnSurface", "mSurface"),
    ("mOnSurfaceVariant", "mSurfaceVariant"),
    ("mOnPrimary", "mPrimary"),
    ("mOnSecondary", "mSecondary"),
    ("mOnTertiary", "mTertiary"),
    ("mOnError", "mError"),
    ("mOnHover", "mHover"),
];

/// Up to three hues that stand out in the picture, and whether it has any colour at all.
fn hues(pixels: &[u32]) -> ([f64; 3], bool) {
    const BINS: usize = 36;
    let mut bins = [0f64; BINS];
    let mut all = 0.;
    for pixel in pixels {
        let [light, chroma, hue] = lch(*pixel);
        all += 1.;
        // Nearly black, white or gray areas have a hue only by accident.
        if chroma > 0.025 && light > 0.12 && light < 0.97 {
            bins[(hue * BINS as f64) as usize % BINS] += chroma.min(0.2);
        }
    }
    let smooth: Vec<f64> = (0..BINS)
        .map(|i| bins[(i + BINS - 1) % BINS] * 0.5 + bins[i] + bins[(i + 1) % BINS] * 0.5)
        .collect();
    let mut found: Vec<usize> = vec![];
    let apart = |a: usize, b: usize| {
        let d = a.abs_diff(b);
        d.min(BINS - d)
    };
    while found.len() < 3 {
        let next = (0..BINS)
            .filter(|i| found.iter().all(|f| apart(*f, *i) >= 4))
            .max_by(|a, b| smooth[*a].total_cmp(&smooth[*b]));
        // A trace of another colour is not worth taking up.
        let Some(i) = next.filter(|i| {
            smooth[*i] > 0. && found.first().is_none_or(|f| smooth[*i] > smooth[*f] * 0.04)
        }) else {
            break;
        };
        found.push(i);
    }
    let coloured = smooth.iter().sum::<f64>() / 2. > all * 0.0015 && !found.is_empty();
    let hue = |i: usize| (i as f64 + 0.5) / BINS as f64;
    let first = found.first().map_or(0.7, |i| hue(*i));
    let second = found.get(1).map_or((first + 0.11).fract(), |i| hue(*i));
    let third = found.get(2).map_or((first + 0.89).fract(), |i| hue(*i));
    ([first, second, third], coloured)
}

/// A dark and a light palette from a picture's pixels, in the format of the bundled ones.
pub fn palette(pixels: &[u32], name: &str) -> Value {
    let ([first, second, third], coloured) = hues(pixels);
    let strong = STYLES
        .iter()
        .find(|s| s.0 == style(name))
        .map_or(0.115, |s| s.2)
        * if coloured { 1. } else { 0.06 };
    let tint = strong * 0.14;
    let mode = |dark: bool| {
        let surface = rgb([if dark { 0.19 } else { 0.975 }, tint.min(0.022), first]);
        let variant = rgb([if dark { 0.255 } else { 0.925 }, tint.min(0.028), first]);
        let ink = readable(
            rgb([if dark { 0.93 } else { 0.24 }, tint, first]),
            variant,
            7.,
        );
        let quiet = readable(
            rgb([if dark { 0.77 } else { 0.44 }, tint * 1.4, first]),
            variant,
            4.6,
        );
        let on = if dark {
            rgb([0.17, tint, first])
        } else {
            rgb([0.99, tint * 0.2, first])
        };
        // An accent has to show on the background and carry text of its own.
        let accent = |light: f64, chroma: f64, hue: f64| {
            readable(readable(rgb([light, chroma, hue]), surface, 4.6), on, 4.6)
        };
        let (level, shift) = if dark { (0.8, 0.04) } else { (0.5, -0.03) };
        let (a, b, c) = (
            accent(level, strong, first),
            accent(level + shift, strong * 0.85, second),
            accent(level - shift, strong * 0.9, third),
        );
        let error = accent(if dark { 0.72 } else { 0.52 }, 0.17, 0.07);
        let outline = readable(
            rgb([if dark { 0.46 } else { 0.7 }, tint * 1.5, first]),
            surface,
            1.8,
        );
        let all = [
            ("mPrimary", a),
            ("mOnPrimary", on),
            ("mSecondary", b),
            ("mOnSecondary", on),
            ("mTertiary", c),
            ("mOnTertiary", on),
            ("mError", error),
            ("mOnError", on),
            ("mSurface", surface),
            ("mOnSurface", ink),
            ("mSurfaceVariant", variant),
            ("mOnSurfaceVariant", quiet),
            ("mOutline", outline),
            ("mShadow", 0xff00_0000),
            ("mHover", c),
            ("mOnHover", on),
        ];
        Value::Object(
            all.into_iter()
                .map(|(key, color)| (key.to_owned(), hex(color).into()))
                .collect(),
        )
    };
    json!({"dark": mode(true), "light": mode(false)})
}

fn small(path: &Path) -> Option<Image> {
    let image = Image::load(path)?;
    wallpaper::shrink(&image, 96., 96.).or(Some(image))
}

type Key = (PathBuf, Option<SystemTime>);

/// The pixels of a picture, small, or nothing if it cannot be read. The outer `None` is one still being read.
type Pixels = Option<Option<Vec<u32>>>;
static SEEN: Mutex<Option<HashMap<Key, Pixels>>> = Mutex::new(None);
type PaletteKey = (Key, String);
static PALETTES: Mutex<Option<HashMap<PaletteKey, Option<Value>>>> = Mutex::new(None);

/// Whether a picture is being read.
pub fn busy() -> bool {
    SEEN.lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|all| all.values().any(Option::is_none))
}

fn key(path: &Path) -> Key {
    (path.into(), path.metadata().and_then(|m| m.modified()).ok())
}

/// The colours of a picture file. Without `wait` they may come later: ask again.
pub fn of(path: &Path, name: &str, wait: bool) -> Option<Value> {
    let key = key(path);
    let pkey = (key.clone(), style(name).to_owned());
    if let Some(cached) = PALETTES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|m| m.get(&pkey).cloned())
    {
        return cached;
    }
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let list = seen.get_or_insert_default();
    match list.get(&key) {
        Some(Some(pixels)) => {
            let result = pixels.as_ref().map(|pixels| palette(pixels, name));
            let mut pcache = PALETTES.lock().unwrap_or_else(|e| e.into_inner());
            let map = pcache.get_or_insert_default();
            if map.len() >= 64 {
                map.clear();
            }
            map.insert(pkey, result.clone());
            return result;
        }
        Some(None) if !wait => return None,
        _ => (),
    }
    if list.len() >= 32 {
        list.retain(|_, v| v.is_none());
    }
    list.insert(key.clone(), None);
    drop(seen);
    let read = move || {
        let pixels = small(&key.0).map(|i| i.pixels);
        if let Some(list) = SEEN.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            list.insert(key, Some(pixels.clone()));
        }
        super::listen::wake();
        pixels
    };
    if wait {
        let result = read().map(|pixels| palette(&pixels, name));
        let mut pcache = PALETTES.lock().unwrap_or_else(|e| e.into_inner());
        let map = pcache.get_or_insert_default();
        if map.len() >= 64 {
            map.clear();
        }
        map.insert(pkey, result.clone());
        return result;
    }
    std::thread::spawn(read);
    None
}

#[test]
fn colours_from_any_picture_can_be_read() {
    let noise = |hue: f64| {
        (0..900)
            .map(|i| {
                rgb([
                    0.1 + f64::from(i % 30) / 35.,
                    0.02 + f64::from(i % 7) / 40.,
                    (hue + f64::from(i % 11) / 60.).fract(),
                ])
            })
            .collect::<Vec<_>>()
    };
    let pictures = [
        vec![0xff000000; 50],
        vec![0xffffffff; 50],
        vec![0xff808080; 50],
        noise(0.05),
        noise(0.35),
        noise(0.7),
        vec![0xffff0000; 50],
        vec![0xffffff00; 50],
        vec![0xff0000ff; 50],
        std::iter::repeat_n(0xff102040, 800)
            .chain(std::iter::repeat_n(0xffff8800, 60))
            .collect(),
    ];
    for (i, picture) in pictures.iter().enumerate() {
        for (name, ..) in STYLES {
            let made = palette(picture, name);
            for light in [false, true] {
                let get = |key: &str| super::settings::color(&made, light, key, 0);
                for (ink, back) in PAIRS {
                    assert!(
                        contrast(get(ink), get(back)) >= 4.5,
                        "{i} {name} light:{light} {ink} on {back}: {:.2}",
                        contrast(get(ink), get(back))
                    );
                }
                for accent in ["mPrimary", "mSecondary", "mTertiary", "mError"] {
                    assert!(
                        contrast(get(accent), get("mSurface")) >= 4.5,
                        "{i} {name} light:{light} {accent}"
                    );
                }
                assert_eq!(luminance(get("mSurface")) > 0.5, light);
            }
        }
    }
    // A picture's own colour leads, also when it is small beside a dark background.
    let hue = |picture: &[u32]| {
        lch(super::settings::color(
            &palette(picture, "vivid"),
            false,
            "mPrimary",
            0,
        ))[2]
    };
    let (blue, red) = (lch(0xff0000ff)[2], lch(0xffff0000)[2]);
    assert!((hue(&pictures[8]) - blue).abs() < 0.04 && (hue(&pictures[6]) - red).abs() < 0.04);
    assert!(
        lch(super::settings::color(
            &palette(&pictures[2], "vivid"),
            false,
            "mPrimary",
            0
        ))[1]
            < 0.03,
        "gray stays gray"
    );
}

#[test]
fn colour_maths_agree() {
    assert!((contrast(0xff000000, 0xffffffff) - 21.).abs() < 0.01);
    for color in [0xff12ab34, 0xffff0000, 0xff808080, 0xff0b0e14] {
        let back = rgb(lch(color));
        assert!(
            [16, 8, 0]
                .iter()
                .all(|s| (back >> s & 255).abs_diff(color >> s & 255) <= 1),
            "{color:x} {back:x}"
        );
    }
    assert!(contrast(readable(0xff777777, 0xff808080, 4.5), 0xff808080) >= 4.5);
    assert_eq!(
        (style("m3-content"), style("vibrant"), style("soft")),
        ("balanced", "vivid", "muted")
    );
}
