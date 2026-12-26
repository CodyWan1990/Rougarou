//! Loudness by frequency of what the speakers play, for the Media tab and the bar.
use std::{
    io::Read,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
};

pub const BANDS: usize = 32;
const RATE: f32 = 44100.;
const WINDOW: usize = 2048;

pub struct Spectrum {
    child: Child,
    heard: Arc<Mutex<[f64; BANDS]>>,
    pub levels: [f64; BANDS],
}

impl Drop for Spectrum {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// How loud each band of a window is, from 0 to 1.
fn analyse(samples: &[f32]) -> [f64; BANDS] {
    static TURNS: std::sync::OnceLock<[f32; BANDS]> = std::sync::OnceLock::new();
    static HANN: std::sync::OnceLock<[f32; WINDOW]> = std::sync::OnceLock::new();
    let turns = TURNS.get_or_init(|| {
        std::array::from_fn(|band| {
            // 50 Hz to 12 kHz in even steps to the ear.
            let hz = 50. * 240_f32.powf(band as f32 / (BANDS - 1) as f32);
            2. * (std::f32::consts::TAU * hz / RATE).cos()
        })
    });
    let n = samples.len() as f32;
    let mut windowed = [0.0f32; WINDOW];
    let slice: &[f32] = if samples.len() == WINDOW {
        let hann = HANN.get_or_init(|| {
            std::array::from_fn(|i| {
                0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WINDOW as f32).cos()
            })
        });
        for ((dst, &s), &w) in windowed.iter_mut().zip(samples).zip(hann) {
            *dst = s * w;
        }
        &windowed
    } else {
        samples
    };
    std::array::from_fn(|band| {
        let turn = turns[band];
        let (mut a, mut b) = (0_f32, 0_f32);
        if samples.len() == WINDOW {
            for &s in slice {
                (a, b) = (s + turn * a - b, a);
            }
        } else {
            for (i, &sample) in slice.iter().enumerate() {
                let window = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n).cos();
                (a, b) = (sample * window + turn * a - b, a);
            }
        }
        let power = (a * a + b * b - turn * a * b).max(0.).sqrt() * 4. / n;
        ((20. * f64::from(power.max(1e-6)).log10() + 60.) / 55.).clamp(0., 1.)
    })
}

impl Spectrum {
    pub fn start() -> Option<Self> {
        use std::os::unix::process::CommandExt;
        let mut cmd = Command::new("pw-record");
        cmd.args([
            "-P",
            "{ stream.capture.sink=true node.name=rougarou-spectrum }",
            "--raw",
            "--format",
            "f32",
            "--rate",
            "44100",
            "--channels",
            "1",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
        // SAFETY: `prctl(PR_SET_PDEATHSIG, SIGTERM)` is async-signal-safe and ensures
        // `pw-record` exits if the shell terminates unexpectedly.
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM, 0, 0, 0);
                Ok(())
            });
        }
        let mut child = cmd.spawn().ok()?;
        let mut pipe = child.stdout.take()?;
        let heard = Arc::new(Mutex::new([0.; BANDS]));
        let out = Arc::downgrade(&heard);
        std::thread::spawn(move || {
            let mut bytes = [0; WINDOW * 4];
            let mut samples = [0.0f32; WINDOW];
            while pipe.read_exact(&mut bytes).is_ok() {
                for (dst, chunk) in samples.iter_mut().zip(bytes.as_chunks::<4>().0) {
                    *dst = f32::from_le_bytes(*chunk);
                }
                let Some(out) = out.upgrade() else { return };
                if let Ok(mut out) = out.lock() {
                    *out = analyse(&samples);
                };
            }
        });
        Some(Self {
            child,
            heard,
            levels: [0.; BANDS],
        })
    }

    /// Moves the bars towards what is heard. Returns whether any moved.
    pub fn update(&mut self) -> bool {
        let heard = self.heard.lock().map(|h| *h).unwrap_or([0.; BANDS]);
        let mut moved = false;
        for (level, to) in self.levels.iter_mut().zip(heard) {
            let next = if to > *level {
                to
            } else {
                (*level - 0.08).max(to)
            };
            moved |= (next - *level).abs() > 0.002;
            *level = next;
        }
        moved
    }
}

#[test]
fn a_tone_lights_its_own_band() {
    let tone: Vec<f32> = (0..WINDOW)
        .map(|i| 0.5 * (std::f32::consts::TAU * 1000. * i as f32 / RATE).sin())
        .collect();
    let levels = analyse(&tone);
    let loudest = (0..BANDS)
        .max_by(|a, b| levels[*a].total_cmp(&levels[*b]))
        .unwrap();
    let hz = 50. * 240_f64.powf(loudest as f64 / (BANDS - 1) as f64);
    assert!((850. ..1200.).contains(&hz), "{hz}");
    assert!(levels[loudest] > 0.7 && levels[0] < 0.2);
    assert_eq!(analyse(&[0.; WINDOW]), [0.; BANDS]);
}
