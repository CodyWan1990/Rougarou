use super::*;

#[test]
fn disks_keep_the_shortest_mount_and_times_read_naturally() {
    let mounts = "/dev/nvme0n1p3 /home btrfs rw\n/dev/nvme0n1p3 / btrfs rw\n/dev/nvme0n1p2 /boot ext4 rw\n/dev/loop1 /snap squashfs ro\ntmpfs /tmp tmpfs rw\n/dev/sdb1 /mnt/My\\040Disk ext4 rw";
    assert_eq!(mount_points(mounts), ["/", "/mnt/My Disk"]);
    assert_eq!(
        (brief(20), brief(3600), brief(4000)),
        ("<1m".into(), "1h".into(), "1h 6m".into())
    );
    assert_eq!(duration(2077), "1 day 10 hours 37 minutes");
    assert_eq!(
        (center::stamp(75.4), center::stamp(3700.)),
        ("1:15".into(), "1:01:40".into())
    );
    assert_eq!(kind("audio-headset", "WH-1000"), "bluetooth-device-headset");
}

#[test]
fn full_tabs_keep_every_control_inside_the_panel_and_apart() {
    use feed::{Ap, Audio, Bluetooth, Device, Network, Node, Power};
    let name = |s: &str| s.to_owned();
    let mut state = center::Center::default();
    let node = |id: u64| Node {
        id,
        name: format!("n{id}"),
        label: name("A rather long device or application name"),
        detail: name("What it is playing right now"),
        percent: 60.,
        ..Node::default()
    };
    state.feed.audio = Some(Audio {
        ok: true,
        outputs: vec![node(1)],
        inputs: vec![node(2)],
        streams: (3..12).map(node).collect(),
        chosen: [name("n1"), name("n2")],
    });
    state.feed.network = Some(Network {
        trouble: None,
        ok: true,
        wifi: true,
        title: name("Home"),
        detail: name("10.0.0.2"),
        active: Some(name("a")),
        idle: None,
        modem: Some(feed::Modem {
            device: name("cdc-wdm0"),
            ..Default::default()
        }),
        vpns: vec![
            (name("Work"), name("v"), true),
            (name("Lab"), name("w"), false),
        ],
        aps: (0..9)
            .map(|i| Ap {
                ssid: format!("Network {i}"),
                signal: 90 - 10 * i,
                secure: i % 2 == 0,
                enterprise: false,
                active: i == 0,
                saved: (i < 3).then(|| format!("s{i}")),
                mhz: 5200,
            })
            .collect(),
    });
    state.feed.bluetooth = Some(Bluetooth {
        trouble: None,
        ok: true,
        adapter: name("/org/bluez/hci0"),
        powered: true,
        visible: false,
        scanning: true,
        devices: (0..6)
            .map(|i| Device {
                path: format!("/org/bluez/hci0/d{i}"),
                name: format!("Headphones {i}"),
                address: name("00:11:22:33:44:55"),
                icon: name("audio-headset"),
                paired: i < 4,
                connected: i < 2,
                trusted: true,
                battery: (i == 0).then_some(80),
                signal: Some(60),
            })
            .collect(),
    });
    let battery = Battery {
        path: name("/b"),
        name: name("Mouse"),
        kind: 5,
        percent: 64.,
        state: 2,
        left: 7300,
        watts: 8.4,
        health: 91.,
        limit: Some(true),
        ends: [75, 80],
    };
    state.feed.power = Some(Power {
        batteries: vec![battery.clone()],
        devices: vec![battery; 2],
        profiles: ["power-saver", "balanced", "performance"]
            .map(name)
            .to_vec(),
        profile: name("balanced"),
        degraded: name("lap"),
    });
    state.feed.weather = Some(Weather {
        place: name("Somewhere"),
        doc: serde_json::json!({
            "current": {"temperature_2m": 18.2, "apparent_temperature": 17., "weather_code": 2, "is_day": 1,
                "wind_speed_10m": 12., "wind_direction_10m": 200., "uv_index": 3.},
            "daily": {"time": ["2026-01-01", "2026-01-02", "2026-01-03"], "weather_code": [2, 61, 71],
                "temperature_2m_max": [20., 14., 3.], "temperature_2m_min": [9., 6., -4.],
                "sunrise": ["2026-01-01T07:10"], "sunset": ["2026-01-01T17:40"]},
            "timezone": "Europe/Oslo", "elevation": 40.}),
    });
    state.expanded.insert(name("/org/bluez/hci0/d0"));
    let today = crate::calendar::written(style::now());
    state.calendar.events = Some(
        (0..14)
            .map(|i| {
                let title = format!("Meeting number {i} with everyone");
                let time = if i == 0 { String::new() } else { format!("{i}:00-{i}:30") };
                crate::calendar::Event::new([&title, &today, &time, "Every week"]).unwrap()
            })
            .collect(),
    );
    state.screen.sample();
    let mut status = Status::default();
    for i in 0..5 {
        status.remember(
            &format!("Notification {i}"),
            &"many words in a long body ".repeat(12),
        );
    }
    status.history[2].at -= 86400;
    status.history[1].id = Some(7);
    status.history[1].buttons = vec![name("Open"), name("Snooze")];
    status.sample(true, &Default::default());
    status.media = Some(status::Track {
        title: name("Song"),
        artist: name("Band"),
        album: name("Album"),
        length: 200.,
        position: 40.,
        can_seek: true,
        can_next: true,
        player: name("p"),
        players: vec![name("p")],
        art: Some(settings::asset("rougarou-default-bg.png")),
        ..Default::default()
    });
    let displays = [
        (name("Laptop - eDP-1"), name("1920x1200 @ 125%")),
        (name("Screen - DP-1"), name("2560x1440 @ 100%")),
    ];
    status.levels = [Some(Level {
        percent: 40,
        muted: false,
    }); 3];
    for (toml, light) in [
        ("shell.screen_time_enabled=true\n[location]\nauto_locate=true", false),
        (
            "control_center={sidebar='full',width=600,calendar={show_week_numbers=true}}\nbar.default.position='left'\nshell.corner_radius_scale=1.0",
            true,
        ),
    ] {
        let mut settings = Settings::read(toml);
        settings.light = light;
        for tab in [
            "control-center",
            "sound",
            "network",
            "bluetooth",
            "monitor",
            "media",
            "notifications",
            "calendar",
            "weather",
            "system",
            "power",
            "screen-time",
        ] {
            let ask = match tab {
                "network" => Some(center::Ask::Company(name("Network 4"))),
                "calendar" => Some(center::Ask::Event(Some(0))),
                _ => None,
            };
            for ask in [None, ask] {
                state.prompt = ask.map(center::Prompt::new);
                let place = frame::place(
                    &settings,
                    "DP-1",
                    tab,
                    (1280, 800),
                    state.size(&settings),
                    None,
                );
                let edge = frame::edge(&settings, "DP-1", tab);
                let (w, h) = (place.size.0 as i32, place.size.1 as i32);
                let (mut hits, mut data) = (vec![], vec![0; (w * h * 4) as usize]);
                Canvas::paint(&mut data, w, h, 1, |c| {
                    Page {
                        settings: &settings,
                        status: &status,
                        state: &state,
                        apps: &[],
                        background: &Default::default(),
                        displays: &displays,
                        edge,
                    }
                    .draw(c, tab, place.body, None, &mut hits, 1., 1.)
                });
                assert!(hits.len() > 8, "{tab}");
                let [x, y, bw, bh] = place.body.map(|n| n as i32);
                for (i, a) in hits.iter().enumerate() {
                    assert!(
                        a.x >= x && a.y >= y && a.x + a.w <= x + bw && a.y + a.h <= y + bh,
                        "{tab}: {:?}",
                        a.rect()
                    );
                    for b in &hits[..i] {
                        assert!(
                            a.x + a.w <= b.x
                                || b.x + b.w <= a.x
                                || a.y + a.h <= b.y
                                || b.y + b.h <= a.y,
                            "{tab}: {:?} over {:?}",
                            a.rect(),
                            b.rect()
                        );
                    }
                }
                if let Some(dir) = std::env::var_os("DUMP") {
                    let rgb: Vec<u8> = data
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .flat_map(|p| [p[2], p[1], p[0]])
                        .collect();
                    std::fs::write(
                        std::path::Path::new(&dir).join(format!("{tab}-{light}-{}.ppm", state.prompt.is_some())),
                        [format!("P6 {w} {h} 255\n").into_bytes(), rgb].concat(),
                    )
                    .unwrap();
                }
            }
        }
    }
}
