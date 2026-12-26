//! ICC profiles of monitors, applied by the graphics card: its colour tables turn what programs draw as sRGB into
//! what this monitor needs to show the same colours.
//!
//! Profiles made of a matrix and curves correct everything. Those made of lookup tables, which profilers write for
//! printers and some monitors, only get their calibration curves loaded.

use std::path::Path;

use smithay::reexports::drm::control::{Device, crtc, property};

/// How strong a light is for each value sent to the monitor, both from 0 to 1.
#[derive(Clone, Debug, PartialEq)]
enum Curve {
    Table(Vec<f64>),
    /// `(ax + b)^g + e` above `d`, `cx + f` below it: g, a, b, c, d, e, f.
    Parts([f64; 7]),
}

fn sample(table: &[f64], x: f64) -> f64 {
    let at = x.clamp(0., 1.) * (table.len() - 1) as f64;
    let (low, part) = (at.floor() as usize, at.fract());
    let high = (low + 1).min(table.len() - 1);
    table[low] + (table[high] - table[low]) * part
}

impl Curve {
    fn eval(&self, x: f64) -> f64 {
        match self {
            Self::Table(table) => sample(table, x),
            Self::Parts([g, a, b, c, d, e, f]) => {
                if x >= *d {
                    (a * x + b).max(0.).powf(*g) + e
                } else {
                    c * x + f
                }
            }
        }
    }

    /// The value that makes a light this strong. Curves only ever rise.
    fn invert(&self, y: f64) -> f64 {
        let (mut low, mut high) = (0., 1.);
        for _ in 0..24 {
            let middle = (low + high) / 2.;
            if self.eval(middle) < y {
                low = middle;
            } else {
                high = middle;
            }
        }
        (low + high) / 2.
    }
}

type Matrix = [[f64; 3]; 3];

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    /// From sRGB light to this monitor's, and its response to each channel.
    shape: Option<(Matrix, [Curve; 3])>,
    /// Calibration curves, loaded after everything else.
    calibration: Option<[Curve; 3]>,
}

const SRGB: Curve = Curve::Parts([2.4, 1. / 1.055, 0.055 / 1.055, 1. / 12.92, 0.04045, 0., 0.]);
/// sRGB's primaries as ICC writes them, for its D50 white.
const SRGB_XYZ: Matrix = [
    [0.4360747, 0.3850649, 0.1430804],
    [0.2225045, 0.7168786, 0.0606169],
    [0.0139322, 0.0971045, 0.7141733],
];

fn inverse(m: &Matrix) -> Option<Matrix> {
    let minor = |r: usize, c: usize| {
        let (a, b) = ((r + 1) % 3, (r + 2) % 3);
        let (d, e) = ((c + 1) % 3, (c + 2) % 3);
        m[a][d] * m[b][e] - m[a][e] * m[b][d]
    };
    let det: f64 = (0..3).map(|c| m[0][c] * minor(0, c)).sum();
    (det.abs() > 1e-9).then(|| std::array::from_fn(|r| std::array::from_fn(|c| minor(c, r) / det)))
}

fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|i| a[r][i] * b[i][c]).sum()))
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        data.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}
fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        data.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}
/// `s15Fixed16Number`
fn fixed_at(data: &[u8], at: usize) -> Option<f64> {
    Some(f64::from(u32_at(data, at)? as i32) / 65536.)
}

fn curve(tag: &[u8]) -> Option<Curve> {
    match tag.get(..4)? {
        b"curv" => Some(match u32_at(tag, 8)? {
            0 => Curve::Table(vec![0., 1.]),
            1 => Curve::Parts([f64::from(u16_at(tag, 12)?) / 256., 1., 0., 0., 0., 0., 0.]),
            n if n <= 65536 => Curve::Table(
                (0..n as usize)
                    .map(|i| Some(f64::from(u16_at(tag, 12 + 2 * i)?) / 65535.))
                    .collect::<Option<_>>()?,
            ),
            _ => return None,
        }),
        b"para" => {
            let p = |i: usize| fixed_at(tag, 12 + 4 * i);
            let g = p(0)?;
            Some(Curve::Parts(match u16_at(tag, 8)? {
                0 => [g, 1., 0., 0., 0., 0., 0.],
                1 => [g, p(1)?, p(2)?, 0., -p(2)? / p(1)?, 0., 0.],
                2 => [g, p(1)?, p(2)?, 0., -p(2)? / p(1)?, p(3)?, p(3)?],
                3 => [g, p(1)?, p(2)?, p(3)?, p(4)?, 0., 0.],
                4 => [g, p(1)?, p(2)?, p(3)?, p(4)?, p(5)?, p(6)?],
                _ => return None,
            }))
        }
        _ => None,
    }
}

fn calibration(tag: &[u8]) -> Option<[Curve; 3]> {
    let each = |f: &dyn Fn(usize) -> Option<Curve>| Some([f(0)?, f(1)?, f(2)?]);
    if u32_at(tag, 8)? == 1 {
        // Gamma, least and most for each channel.
        return each(&|c| {
            let p = |i: usize| fixed_at(tag, 12 + 4 * (3 * c + i));
            let (gamma, min, max) = (p(0)?, p(1)?, p(2)?);
            let step = |i: i32| min + (max - min) * (f64::from(i) / 255.).powf(gamma);
            Some(Curve::Table((0..256).map(step).collect()))
        });
    }
    let (channels, count, size) = (
        u16_at(tag, 12)?,
        u16_at(tag, 14)? as usize,
        u16_at(tag, 16)?,
    );
    if !matches!(channels, 1 | 3) || count < 2 || !matches!(size, 1 | 2) {
        return None;
    }
    each(&|c| {
        let start = 18
            + if channels == 3 {
                c * count * size as usize
            } else {
                0
            };
        let value = |i: usize| {
            Some(if size == 1 {
                f64::from(*tag.get(start + i)?) / 255.
            } else {
                f64::from(u16_at(tag, start + 2 * i)?) / 65535.
            })
        };
        Some(Curve::Table((0..count).map(value).collect::<Option<_>>()?))
    })
}

impl Profile {
    pub fn load(path: &Path) -> Result<Self, String> {
        let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
        if size > 16 << 20 {
            return Err("that is too large for a colour profile".into());
        }
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        Self::parse(&data).ok_or_else(|| "not a colour profile of a monitor".into())
    }

    fn parse(data: &[u8]) -> Option<Self> {
        if data.get(36..40)? != b"acsp" || data.get(16..20)? != b"RGB " {
            return None;
        }
        let count = u32_at(data, 128)?.min(256) as usize;
        let tag = |name: &[u8; 4]| {
            (0..count).map(|i| 132 + 12 * i).find_map(|at| {
                let (start, size) = (
                    u32_at(data, at + 4)? as usize,
                    u32_at(data, at + 8)? as usize,
                );
                (data.get(at..at + 4)? == name)
                    .then(|| data.get(start..start.checked_add(size)?))?
            })
        };
        let shape = || {
            let column = |name| {
                let t = tag(name)?;
                Some([fixed_at(t, 8)?, fixed_at(t, 12)?, fixed_at(t, 16)?])
            };
            let (r, g, b) = (column(b"rXYZ")?, column(b"gXYZ")?, column(b"bXYZ")?);
            let own: Matrix = std::array::from_fn(|i| [r[i], g[i], b[i]]);
            let curves = [
                curve(tag(b"rTRC")?)?,
                curve(tag(b"gTRC")?)?,
                curve(tag(b"bTRC")?)?,
            ];
            Some((multiply(&inverse(&own)?, &SRGB_XYZ), curves))
        };
        let found = Self {
            shape: shape(),
            calibration: tag(b"vcgt").and_then(calibration),
        };
        (found.shape.is_some() || found.calibration.is_some()).then_some(found)
    }

    /// The last table, with `ramp`, the night light's or any other, worked in: `size` steps for each channel, one
    /// channel after another. Its input is light if the profile has a shape, and plain values if not.
    pub fn table(&self, ramp: Option<&[u16]>, size: usize) -> Vec<u16> {
        let ramp = ramp.filter(|r| r.len() >= 6 && r.len().is_multiple_of(3));
        let ramps: Option<[Vec<f64>; 3]> = ramp.map(|r| {
            let n = r.len() / 3;
            std::array::from_fn(|c| {
                r[c * n..(c + 1) * n]
                    .iter()
                    .map(|v| f64::from(*v) / 65535.)
                    .collect()
            })
        });
        let mut out = Vec::with_capacity(3 * size);
        for c in 0..3 {
            for i in 0..size {
                let mut v = i as f64 / (size - 1).max(1) as f64;
                if let Some((_, curves)) = &self.shape {
                    v = curves[c].invert(v);
                }
                if let Some(ramps) = &ramps {
                    v = sample(&ramps[c], v);
                }
                if let Some(curves) = &self.calibration {
                    v = curves[c].eval(v);
                }
                out.push((v.clamp(0., 1.) * 65535.).round() as u16);
            }
        }
        out
    }
}

/// Fixed point with 32 bits behind the point, and the sign as a bit of its own.
fn fixed(n: f64) -> u64 {
    let size = (n.abs() * 4_294_967_296.) as u64;
    if n < 0. { size | 1 << 63 } else { size }
}

/// A table as the kernel takes it, whose length is part of the type here.
fn table_blob(device: &impl Device, table: &[u16]) -> std::io::Result<u64> {
    fn send<const N: usize>(device: &impl Device, rows: &[[u16; 4]]) -> std::io::Result<u64> {
        let rows: &[[u16; 4]; N] = rows.try_into().map_err(std::io::Error::other)?;
        device.create_property_blob(rows).map(u64::from)
    }
    let n = table.len() / 3;
    let rows: Vec<[u16; 4]> = (0..n)
        .map(|i| [table[i], table[n + i], table[2 * n + i], 0])
        .collect();
    match n {
        256 => send::<256>(device, &rows),
        1024 => send::<1024>(device, &rows),
        4096 => send::<4096>(device, &rows),
        _ => Err(std::io::Error::other(format!(
            "colour tables of {n} steps are not supported"
        ))),
    }
}

/// Loads a profile with a shape into the card. The legacy gamma call undoes all of it.
pub fn apply(
    device: &impl Device,
    crtc: crtc::Handle,
    profile: &Profile,
    ramp: Option<&[u16]>,
) -> Result<(), String> {
    let Some((matrix, _)) = &profile.shape else {
        return Err("the profile has no matrix".into());
    };
    let properties = device.get_properties(crtc).map_err(|e| e.to_string())?;
    let find = |name: &str| -> Result<(property::Handle, u64), String> {
        properties
            .iter()
            .find(|(handle, _)| {
                device
                    .get_property(**handle)
                    .is_ok_and(|info| info.name().to_str() == Ok(name))
            })
            .map(|(handle, value)| (*handle, *value))
            .ok_or_else(|| format!("this graphics card has no {name}"))
    };
    let (degamma, ctm, gamma) = (find("DEGAMMA_LUT")?.0, find("CTM")?.0, find("GAMMA_LUT")?.0);
    let sizes = [
        find("DEGAMMA_LUT_SIZE")?.1 as usize,
        find("GAMMA_LUT_SIZE")?.1 as usize,
    ];
    if sizes.iter().any(|n| !(2..=65536).contains(n)) {
        return Err("this graphics card has no colour tables".into());
    }
    let light: Vec<u16> = (0..3 * sizes[0])
        .map(|i| (SRGB.eval((i % sizes[0]) as f64 / (sizes[0] - 1) as f64) * 65535.).round() as u16)
        .collect();
    let flat: [u64; 9] = std::array::from_fn(|i| fixed(matrix[i / 3][i % 3]));
    let set = |property, blob: std::io::Result<u64>| {
        let blob = blob.map_err(|e| e.to_string())?;
        let done = device.set_property(crtc, property, blob);
        // The kernel keeps what is in use.
        let _ = device.destroy_property_blob(blob);
        done.map_err(|e| e.to_string())
    };
    set(degamma, table_blob(device, &light))?;
    set(ctm, device.create_property_blob(&flat).map(u64::from))?;
    set(gamma, table_blob(device, &profile.table(ramp, sizes[1])))
}

impl Profile {
    pub fn has_shape(&self) -> bool {
        self.shape.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A profile with the given primaries and one gamma for all channels.
    fn profile(xyz: Matrix, gamma: f64) -> Vec<u8> {
        let fix = |n: f64| ((n * 65536.).round() as i32).to_be_bytes();
        let mut tags: Vec<(&[u8; 4], Vec<u8>)> = vec![];
        for (c, (x, t)) in [(b"rXYZ", b"rTRC"), (b"gXYZ", b"gTRC"), (b"bXYZ", b"bTRC")]
            .into_iter()
            .enumerate()
        {
            let mut body = b"XYZ \0\0\0\0".to_vec();
            body.extend((0..3).flat_map(|i| fix(xyz[i][c])));
            tags.push((x, body));
            let mut body = b"curv\0\0\0\0\0\0\0\x01".to_vec();
            body.extend(((gamma * 256.) as u16).to_be_bytes());
            tags.push((t, body));
        }
        let mut out = vec![0; 128];
        out[16..20].copy_from_slice(b"RGB ");
        out[36..40].copy_from_slice(b"acsp");
        out.extend((tags.len() as u32).to_be_bytes());
        let mut at = 132 + 12 * tags.len();
        for (name, body) in &tags {
            out.extend(*name);
            out.extend((at as u32).to_be_bytes());
            out.extend((body.len() as u32).to_be_bytes());
            at += body.len();
        }
        out.extend(tags.into_iter().flat_map(|t| t.1));
        out
    }

    #[test]
    fn a_monitor_like_srgb_needs_no_other_colours() {
        let found = Profile::parse(&profile(SRGB_XYZ, 2.2)).unwrap();
        let (matrix, _) = found.shape.as_ref().unwrap();
        for (r, row) in matrix.iter().enumerate() {
            for (c, n) in row.iter().enumerate() {
                assert!((n - f64::from(u8::from(r == c))).abs() < 1e-3, "{matrix:?}");
            }
        }
        let table = found.table(None, 256);
        assert_eq!((table[0], table[255], table.len()), (0, 65535, 768));
        // Half the light of a gamma of 2.2.
        assert!((f64::from(table[128]) / 65535. - (128f64 / 255.).powf(1. / 2.2)).abs() < 1e-3);
    }

    #[test]
    fn a_wide_monitor_gets_less_of_its_own_red() {
        // Display P3.
        let wide = [
            [0.5151, 0.2920, 0.1571],
            [0.2412, 0.6922, 0.0666],
            [-0.0011, 0.0419, 0.7841],
        ];
        let found = Profile::parse(&profile(wide, 2.2)).unwrap();
        let matrix = found.shape.as_ref().unwrap().0;
        assert!((0.80..0.85).contains(&matrix[0][0]) && matrix[0].iter().sum::<f64>() < 1.01);
        // The night light still dims blue.
        let ramp: Vec<u16> = [65535u16, 65535, 30000]
            .iter()
            .flat_map(|top| [0, *top])
            .collect();
        assert_eq!(found.table(Some(&ramp), 256)[767], 30000);
    }

    #[test]
    fn broken_files_are_refused_and_signs_are_bits() {
        let whole = profile(SRGB_XYZ, 2.2);
        assert!(Profile::parse(b"nothing").is_none());
        for end in (0..whole.len()).step_by(7) {
            let _ = Profile::parse(&whole[..end]);
        }
        assert_eq!((fixed(1.), fixed(-0.5)), (1 << 32, 1 << 63 | 1 << 31));
    }
}
