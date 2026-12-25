use super::*;
use smithay_client_toolkit::reexports::{
    protocols::wp::idle_inhibit::zv1::client::{
        zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1 as Idle,
        zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1 as Hold,
    },
    protocols_wlr::gamma_control::v1::client::{
        zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1 as Gamma,
        zwlr_gamma_control_v1::{Event, ZwlrGammaControlV1 as Control},
    },
};
use std::os::fd::{AsFd, FromRawFd};
use wayland_client::{Dispatch, globals::GlobalList, protocol::wl_surface::WlSurface};

wayland_client::delegate_noop!(Shell: ignore Idle);
wayland_client::delegate_noop!(Shell: ignore Hold);
wayland_client::delegate_noop!(Shell: ignore Gamma);

pub struct Light {
    idle: Option<Idle>,
    hold: Option<(WlSurface, Hold)>,
    gamma: Option<Gamma>,
    outputs: Vec<(WlOutput, Control, u32)>,
    temperature: Option<u16>,
}

impl Light {
    pub fn new(globals: &GlobalList, qh: &QueueHandle<Shell>) -> Self {
        Self {
            idle: globals.bind(qh, 1..=1, ()).ok(),
            hold: None,
            gamma: globals.bind(qh, 1..=1, ()).ok(),
            outputs: vec![],
            temperature: None,
        }
    }
}

pub fn minute(text: &str) -> Option<i32> {
    let (hour, minute) = text.split_once(':')?;
    if hour.len() != 2
        || minute.len() != 2
        || !hour
            .bytes()
            .chain(minute.bytes())
            .all(|n| n.is_ascii_digit())
    {
        return None;
    }
    let (h, m) = (hour.parse::<i32>().ok()?, minute.parse::<i32>().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

fn scheduled(now: i32, rise: i32, set: i32, [day, night]: [u16; 2]) -> u16 {
    if set == 1440 {
        return day;
    }
    if rise == set {
        return night;
    }
    let distance = |boundary: i32| (now - boundary + 2160i32).rem_euclid(1440) - 720;
    let (r, s) = (distance(rise), distance(set));
    let amount = if r.abs() < 30 {
        (30 - r) as f64 / 60.
    } else if s.abs() < 30 {
        (30 + s) as f64 / 60.
    } else if (now - set).rem_euclid(1440) < (rise - set).rem_euclid(1440) {
        1.
    } else {
        0.
    };
    (day as f64 + amount * (night as f64 - day as f64)).round() as u16
}

fn solar(day: i32, offset: i32, lat: f64, lon: f64) -> (i32, i32) {
    let year = std::f64::consts::TAU * day as f64 / 365.;
    let (s, c) = year.sin_cos();
    let (s2, c2) = (year * 2.).sin_cos();
    let (s3, c3) = (year * 3.).sin_cos();
    let equation =
        229.18 * (0.000075 + 0.001868 * c - 0.032077 * s - 0.014615 * c2 - 0.040849 * s2);
    let declination = 0.006918 - 0.399912 * c + 0.070257 * s - 0.006758 * c2 + 0.000907 * s2
        - 0.002697 * c3
        + 0.00148 * s3;
    let latitude = lat.to_radians();
    let arg = 90.833_f64.to_radians().cos() / (latitude.cos() * declination.cos())
        - latitude.tan() * declination.tan();
    if arg > 1. {
        return (0, 0);
    }
    if arg < -1. {
        return (0, 1440);
    }
    let noon = 720. - 4. * lon - equation + offset as f64;
    let delta = arg.acos().to_degrees() * 4.;
    let normalize = |n: f64| (n.round() as i32).rem_euclid(1440);
    (normalize(noon - delta), normalize(noon + delta))
}

/// The minute of the day it is now, and those of sunrise and sunset, if they are known.
pub fn times(s: &Settings) -> Option<(i32, i32, i32)> {
    let local = style::local(style::now());
    let (rise, set) = if s.custom_schedule {
        (minute(&s.sun[0])?, minute(&s.sun[1])?)
    } else {
        let [lat, lon] = s.coordinates;
        solar(local.tm_yday, (local.tm_gmtoff / 60) as i32, lat?, lon?)
    };
    Some((local.tm_hour * 60 + local.tm_min, rise, set))
}

pub fn daylight(s: &Settings) -> bool {
    times(s).is_some_and(|(now, rise, set)| {
        set == 1440 || (now - rise).rem_euclid(1440) < (set - rise).rem_euclid(1440)
    })
}

fn temperature(s: &Settings) -> Option<u16> {
    if s.night[1] {
        return Some(s.kelvin[1]);
    }
    if !s.night[0] {
        return None;
    }
    let (now, rise, set) = times(s)?;
    Some(scheduled(now, rise, set, s.kelvin))
}

#[test]
fn solar_schedule_handles_polar_extremes_and_equinox() {
    assert_eq!(solar(172, 0, 85., 0.), (0, 1440));
    assert_eq!(solar(355, 0, 85., 0.), (0, 0));
    let (rise, set) = solar(80, 0, 0., 0.);
    assert!((350..380).contains(&rise) && (1070..1100).contains(&set));
}

/// Red, green and blue of white light this warm, 0 to 255.
fn channels(kelvin: u16) -> [f64; 3] {
    let t = kelvin as f64 / 100.;
    let rgb = if t <= 66. {
        [
            255.,
            99.4708025861 * t.ln() - 161.1195681661,
            if t <= 19. {
                0.
            } else {
                138.5177312231 * (t - 10.).ln() - 305.0447927307
            },
        ]
    } else {
        [
            329.698727446 * (t - 60.).powf(-0.1332047592),
            288.1221695283 * (t - 60.).powf(-0.0755148492),
            255.,
        ]
    };
    rgb.map(|c| c.clamp(0., 255.))
}

pub fn white(kelvin: u16) -> u32 {
    channels(kelvin)
        .iter()
        .fold(0xff, |all, c| all << 8 | c.round() as u32)
}

fn ramp(kelvin: u16, size: u32) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(size as usize * 6);
    for channel in channels(kelvin) {
        let scale = channel * 257. / (size - 1) as f64;
        for i in 0..size {
            bytes.extend_from_slice(&((i as f64 * scale).round() as u16).to_ne_bytes());
        }
    }
    bytes
}

fn upload(control: &Control, size: u32, kelvin: u16) -> std::io::Result<()> {
    if !(2..=1048576).contains(&size) {
        return Err(std::io::Error::other("Invalid gamma ramp size"));
    }
    let fd = unsafe { libc::memfd_create(c"rougarou-gamma".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
    file.write_all(&ramp(kelvin, size))?;
    std::io::Seek::rewind(&mut file)?;
    control.set_gamma(file.as_fd());
    Ok(())
}

impl Shell {
    pub fn update_light(&mut self) {
        if self.settings.auto_mode {
            let light = daylight(&self.settings);
            if light != self.settings.light {
                self.settings.light = light;
                self.redraw();
            }
        }
        let light = &mut self.light;
        let background = self
            .surfaces
            .iter()
            .find(|s| s.kind == Kind::Background)
            .map(|s| s.layer.wl_surface());
        if let Some((surface, _)) = &light.hold
            && (!self.status.caffeine || Some(surface) != background)
        {
            light.hold.take().unwrap().1.destroy();
        }
        if self.status.caffeine
            && light.hold.is_none()
            && let (Some(manager), Some(surface)) = (&light.idle, background)
        {
            light.hold = Some((
                surface.clone(),
                manager.create_inhibitor(surface, &self.qh, ()),
            ));
        }
        let next = temperature(&self.settings);
        light.outputs.retain(|(output, control, _)| {
            if next.is_some() && self.outputs.outputs().any(|o| o == *output) {
                return true;
            }
            control.destroy();
            false
        });
        if let (Some(manager), Some(k)) = (&light.gamma, next) {
            for output in self.outputs.outputs() {
                if !light.outputs.iter().any(|(o, _, _)| o == &output) {
                    let control = manager.get_gamma_control(&output, &self.qh, ());
                    light.outputs.push((output, control, 0));
                }
            }
            if next != light.temperature {
                for (_, control, size) in &light.outputs {
                    if *size != 0
                        && let Err(err) = upload(control, *size, k)
                    {
                        tracing::warn!(%err,"night light");
                    }
                }
            }
        }
        light.temperature = next;
    }

    pub fn caffeine(&mut self, cmd: &str) -> String {
        self.status.caffeine = match cmd {
            "caffeine-enable" => true,
            "caffeine-disable" => false,
            _ => !self.status.caffeine,
        };
        self.update_light();
        if self.status.caffeine && self.light.hold.is_none() {
            self.status.caffeine = false;
            return "error: idle inhibition unavailable".into();
        }
        self.redraw();
        "ok\n".into()
    }
}

impl Dispatch<Control, ()> for Shell {
    fn event(
        state: &mut Self,
        proxy: &Control,
        event: Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some((_, _, size)) = state.light.outputs.iter_mut().find(|(_, c, _)| c == proxy) else {
            return;
        };
        match event {
            Event::GammaSize { size: n } => {
                *size = n;
                if let Some(k) = state.light.temperature
                    && let Err(err) = upload(proxy, n, k)
                {
                    tracing::warn!(%err,"night light");
                }
            }
            Event::Failed => {
                *size = 0;
                state.notify(
                    "Night light".into(),
                    "Gamma control is unavailable on this output.".into(),
                );
            }
            _ => {}
        }
    }
}

#[test]
fn night_light_transitions_and_monotonic_channels() {
    assert_eq!(minute("23:59"), Some(1439));
    assert_eq!(minute("24:00"), None);
    assert_eq!(minute("10:60"), None);
    for (time, want) in [(0, 4000), (420, 5250), (650, 6500), (1220, 4000)] {
        assert_eq!(scheduled(time, 420, 1140, [6500, 4000]), want);
    }
    for k in [1000, 4000, 6500, 10000] {
        let bytes = ramp(k, 256);
        assert_eq!(bytes.len(), 1536);
        // The brightest red, green and blue: warm light has less blue, cold light less red.
        let top = |channel: usize| {
            u16::from_ne_bytes([bytes[channel * 512 + 510], bytes[channel * 512 + 511]])
        };
        assert!(
            if k <= 6500 {
                top(0) == 65535 && top(0) > top(1) && top(1) > top(2)
            } else {
                top(2) == 65535 && top(2) > top(1) && top(1) > top(0)
            },
            "{k}"
        );
        for channel in bytes.as_chunks::<512>().0 {
            assert!(
                channel
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|b| u16::from_ne_bytes(*b))
                    .is_sorted()
            );
        }
    }
}
