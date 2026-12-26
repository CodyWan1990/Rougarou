//! Records a monitor, or a part of one, to a video. A thread with a connection of its own takes the pictures, so that
//! neither the bar nor the panels wait for them, and ffmpeg turns them into a file.
// shortcut: pictures go through shared memory, fine for 1440p at 30; hand ffmpeg dmabufs when 4K at 60 is wanted
use super::{shot::Area, *};
use std::io::Read;
use smithay_client_toolkit::reexports::protocols::ext::{
    image_capture_source::v1::client::{
        ext_image_capture_source_v1::ExtImageCaptureSourceV1 as Source,
        ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1 as Sources,
    },
    image_copy_capture::v1::client::{
        ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1 as Frame},
        ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1 as Manager, Options},
        ext_image_copy_capture_session_v1::{self as session, ExtImageCopyCaptureSessionV1 as Session},
    },
};
use std::{
    fs::File,
    os::{
        fd::{AsFd, FromRawFd},
        unix::fs::FileExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};
use wayland_client::{
    Dispatch, EventQueue,
    globals::GlobalListContents,
    protocol::{
        wl_buffer::WlBuffer,
        wl_output::{self},
        wl_registry::WlRegistry,
        wl_shm::WlShm,
        wl_shm_pool::WlShmPool,
    },
};

/// `[shell.recording]`
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Config {
    pub directory: String,
    pub frames_per_second: i64,
    /// `none`, `system` for what the speakers play, or `microphone`.
    pub audio: String,
    pub show_cursor: bool,
}

impl Config {
    fn folder(&self) -> Option<PathBuf> {
        if self.directory.is_empty() {
            std::env::home_dir().map(|home| home.join("Videos/Recordings"))
        } else {
            Some(settings::expand(&self.directory))
        }
    }
}

pub struct Recording {
    stop: Arc<AtomicBool>,
    pub since: Instant,
}

/// What the compositor said about the capture so far.
#[derive(Default)]
struct Tape {
    names: Vec<(WlOutput, String)>,
    size: (u32, u32),
    told: bool,
    ready: bool,
    ended: Option<&'static str>,
}

type Fail = Box<dyn std::error::Error>;

/// The encoder to use: the best one this ffmpeg was built with.
fn encoder(list: &str) -> Option<&'static [&'static str]> {
    [
        &["libx264", "-preset", "veryfast", "-crf", "22"][..],
        &["libopenh264", "-b:v", "12M"],
        &["libsvtav1", "-preset", "10", "-crf", "32"],
        &["libvpx-vp9", "-deadline", "realtime", "-cpu-used", "8", "-crf", "30", "-b:v", "0"],
    ]
    .into_iter()
    .find(|e| list.lines().any(|l| l.split_whitespace().nth(1) == Some(e[0])))
}

/// The words after `ffmpeg` that turn raw pictures on its input into `file`.
fn words(size: (u32, u32), area: Option<Area>, cfg: &Config, encoder: &[&str], file: &Path) -> Vec<String> {
    let fps = cfg.frames_per_second.clamp(5, 120).to_string();
    let mut out = feed::args(&["-hide_banner", "-loglevel", "error", "-y", "-thread_queue_size", "64"]);
    let raw = format!("{}x{}", size.0, size.1);
    out.extend(feed::args(&[
        "-use_wallclock_as_timestamps", "1", "-f", "rawvideo", "-pix_fmt", "bgr0", "-s", &raw, "-r", &fps, "-i", "pipe:0",
    ]));
    let source = match cfg.audio.as_str() {
        "system" => Some("@DEFAULT_MONITOR@"),
        "microphone" => Some("default"),
        _ => None,
    };
    if let Some(source) = source {
        out.extend(feed::args(&["-thread_queue_size", "1024", "-f", "pulse", "-i", source, "-c:a", "aac", "-b:a", "160k"]));
    }
    // The encoders want even sides.
    let [l, t, r, b] = area.unwrap_or([0, 0, size.0 as i32, size.1 as i32]);
    let crop = format!("crop={}:{}:{l}:{t}", (r - l) / 2 * 2, (b - t) / 2 * 2);
    out.extend(feed::args(&["-vf", &crop, "-r", &fps, "-c:v"]));
    out.extend(feed::args(encoder));
    // Written in pieces that stand alone, so a crash loses seconds rather than everything.
    out.extend(feed::args(&["-pix_fmt", "yuv420p", "-movflags", "+frag_keyframe+empty_moov+default_base_moof", "-f", "mp4"]));
    out.push(file.to_string_lossy().into_owned());
    out
}

fn memory(bytes: u64) -> std::io::Result<File> {
    // SAFETY: a new descriptor that nothing else owns.
    let file = unsafe {
        match libc::memfd_create(c"rougarou-recording".as_ptr(), libc::MFD_CLOEXEC) {
            -1 => return Err(std::io::Error::last_os_error()),
            fd => File::from_raw_fd(fd),
        }
    };
    file.set_len(bytes)?;
    Ok(file)
}

fn wait(queue: &mut EventQueue<Tape>, tape: &mut Tape, done: impl Fn(&Tape) -> bool) -> std::result::Result<(), Fail> {
    while !done(tape) {
        if let Some(why) = tape.ended {
            return Err(why.into());
        }
        queue.blocking_dispatch(tape)?;
    }
    Ok(())
}

/// Ends ffmpeg the way it finishes its file, and by force if it does not.
fn finish(mut child: Child) -> std::result::Result<(), Fail> {
    drop(child.stdin.take());
    // SAFETY: the child was not waited for, so the number is still its own.
    unsafe { libc::kill(child.id() as i32, libc::SIGINT) };
    let started = Instant::now();
    while child.try_wait()?.is_none() {
        if started.elapsed() > Duration::from_secs(20) {
            child.kill()?;
            child.wait()?;
            return Err("ffmpeg did not finish".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

fn record(output: &str, area: Option<Area>, cfg: &Config, file: &Path, stop: &AtomicBool) -> std::result::Result<(), Fail> {
    let list = Command::new("ffmpeg")
        .args(["-hide_banner", "-encoders"])
        .output()
        .map_err(|_| "Install ffmpeg to record the screen.")?;
    let encoder = encoder(&String::from_utf8_lossy(&list.stdout)).ok_or("ffmpeg has no encoder for H.264, AV1 or VP9.")?;

    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Tape>(&conn)?;
    let qh = queue.handle();
    let (sources, manager, shm): (Sources, Manager, WlShm) = (
        globals.bind(&qh, 1..=1, ())?,
        globals.bind(&qh, 1..=1, ())?,
        globals.bind(&qh, 1..=1, ())?,
    );
    for g in globals.contents().clone_list() {
        if g.interface == "wl_output" && g.version >= 4 {
            let _: WlOutput = globals.registry().bind(g.name, 4, &qh, ());
        }
    }
    let mut tape = Tape::default();
    queue.roundtrip(&mut tape)?;
    let monitor = tape.names.iter().find(|n| n.1 == output).ok_or("That monitor is gone.")?;
    let source = sources.create_source(&monitor.0, &qh, ());
    let options = if cfg.show_cursor { Options::PaintCursors } else { Options::empty() };
    let session = manager.create_session(&source, options, &qh, ());
    wait(&mut queue, &mut tape, |t| t.told)?;

    let size = tape.size;
    let (w, h) = (size.0 as i32, size.1 as i32);
    if w <= 0 || h <= 0 || u64::from(size.0) * u64::from(size.1) > 40_000_000 {
        return Err("The monitor has no usable size.".into());
    }
    if area.is_some_and(|[l, t, r, b]| l < 0 || t < 0 || r > w || b > h || r - l < 16 || b - t < 16) {
        return Err("The area is too small.".into());
    }
    let bytes = w as usize * h as usize * 4;
    let memory = memory(bytes as u64)?;
    let pool = shm.create_pool(memory.as_fd(), bytes as i32, &qh, ());
    let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Xrgb8888, &qh, ());

    let mut child = Command::new("ffmpeg")
        .args(words(size, area, cfg, encoder, file))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().ok_or("no pipe to ffmpeg")?;
    // It only prints errors, which are few.
    let mut errors = child.stderr.take().ok_or("no pipe from ffmpeg")?;
    let mut picture = vec![0; bytes];
    let step = Duration::from_secs_f64(1. / cfg.frames_per_second.clamp(5, 120) as f64);
    let mut next = Instant::now();
    let mut piped = Ok(());
    while !stop.load(Relaxed) {
        tape.ready = false;
        let frame = session.create_frame(&qh, ());
        frame.attach_buffer(&buffer);
        frame.damage_buffer(0, 0, w, h);
        frame.capture();
        let taken = wait(&mut queue, &mut tape, |t| t.ready);
        frame.destroy();
        // A monitor that was unplugged or changed its mode ends the recording, and what there is stays.
        if taken.is_err() || tape.size != size {
            break;
        }
        memory.read_exact_at(&mut picture, 0)?;
        piped = input.write_all(&picture);
        if piped.is_err() {
            break;
        }
        // Behind by more than a picture: carry on from here instead of catching up.
        next = (next + step).max(Instant::now() - step);
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    drop(input);
    let done = finish(child);
    if piped.is_err() {
        let mut text = String::new();
        let _ = errors.read_to_string(&mut text);
        return Err(text.lines().last().unwrap_or("ffmpeg stopped early").to_owned().into());
    }
    done?;
    Ok(())
}

impl Dispatch<WlRegistry, GlobalListContents> for Tape {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as wayland_client::Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<WlOutput, ()> for Tape {
    fn event(tape: &mut Self, output: &WlOutput, event: wl_output::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_output::Event::Name { name } = event {
            tape.names.push((output.clone(), name));
        }
    }
}
impl Dispatch<Session, ()> for Tape {
    fn event(tape: &mut Self, _: &Session, event: session::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            session::Event::BufferSize { width, height } => tape.size = (width, height),
            session::Event::Done => tape.told = true,
            session::Event::Stopped => tape.ended = Some("The monitor cannot be captured any more."),
            _ => (),
        }
    }
}
impl Dispatch<Frame, ()> for Tape {
    fn event(tape: &mut Self, _: &Frame, event: frame::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            frame::Event::Ready => tape.ready = true,
            frame::Event::Failed { .. } => tape.ended = Some("The monitor could not be captured."),
            _ => (),
        }
    }
}
wayland_client::delegate_noop!(Tape: ignore Sources);
wayland_client::delegate_noop!(Tape: ignore Source);
wayland_client::delegate_noop!(Tape: ignore Manager);
wayland_client::delegate_noop!(Tape: ignore WlShm);
wayland_client::delegate_noop!(Tape: ignore WlShmPool);
wayland_client::delegate_noop!(Tape: ignore WlBuffer);

impl Shell {
    /// Starts recording `output`, or the part of it that `area` says in pixels.
    pub fn start_recording(&mut self, output: Option<String>, area: Option<Area>) {
        if self.status.recording.is_some() {
            return;
        }
        let Some(output) = output.or_else(|| {
            let output = self.focused().or_else(|| self.outputs.outputs().next())?;
            Some(output_name(&self.outputs, &output))
        }) else {
            return self.notify("Recording".into(), "No display".into());
        };
        let cfg = self.settings.shell.recording.clone();
        let name = self.settings.shell.screenshot.name(style::now(), "");
        let stop = Arc::new(AtomicBool::new(false));
        self.status.recording = Some(Recording {
            stop: stop.clone(),
            since: Instant::now(),
        });
        self.refresh_status();
        self.work(
            move || -> std::result::Result<PathBuf, String> {
                let folder = cfg.folder().ok_or("No home directory")?;
                std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
                // ffmpeg overwrites what is there, so the name has to be free.
                let file = (1..)
                    .map(|n| folder.join(if n == 1 { format!("{name}.mp4") } else { format!("{name}-{n}.mp4") }))
                    .find(|p| !p.exists())
                    .ok_or("No free file name")?;
                record(&output, area, &cfg, &file, &stop).map(|()| file).map_err(|e| e.to_string())
            },
            |shell, result| {
                shell.status.recording = None;
                shell.refresh_status();
                match result {
                    Ok(path) => {
                        let show = path.parent().unwrap_or(&path).to_string_lossy().into_owned();
                        shell.ask(popups::Toast {
                            tag: "recording".into(),
                            icon: "video-x-generic".into(),
                            title: "Recording saved".into(),
                            body: path.display().to_string(),
                            buttons: popups::choices(&[
                                (&format!("open-file {}", path.display()), "Play"),
                                (&format!("open-file {show}"), "Show in folder"),
                            ]),
                            timeout: Some(Duration::from_secs(10)),
                            ..Default::default()
                        })
                    }
                    Err(error) => shell.notify("Recording failed".into(), error),
                }
            },
        );
    }

    pub fn stop_recording(&mut self) {
        if let Some(r) = &self.status.recording {
            r.stop.store(true, Relaxed);
        }
    }

    /// `record-start [OUTPUT]`, `record-stop`, `record-toggle` and `record-status`.
    pub fn record_command(&mut self, words: &[&str]) -> Option<String> {
        let on = self.status.recording.is_some();
        match words {
            ["record-status"] => return Some(if on { "on" } else { "off" }.into()),
            ["record-stop"] | ["record-toggle"] if on => self.stop_recording(),
            ["record-stop"] => return Some("error: nothing is being recorded".into()),
            ["record-start", ..] if on => return Some("error: already recording".into()),
            ["record-start"] | ["record-toggle"] => self.start_recording(None, None),
            ["record-start", output] => self.start_recording(Some((*output).into()), None),
            _ => return None,
        }
        Some("ok\n".into())
    }
}

#[test]
fn ffmpeg_gets_an_even_area_and_an_encoder_it_has() {
    let list = " V....D libaom-av1  AV1\n V....D libopenh264  OpenH264\n V..... libsvtav1  SVT";
    let found = encoder(list).unwrap();
    assert_eq!(found[0], "libopenh264");
    assert!(encoder("").is_none());
    let cfg = Config { frames_per_second: 30, audio: "system".into(), ..Default::default() };
    let line = words((1920, 1080), Some([10, 20, 111, 221]), &cfg, found, Path::new("/tmp/a b.mp4")).join("|");
    assert!(line.contains("-s|1920x1080|") && line.contains("crop=100:200:10:20") && line.contains("|@DEFAULT_MONITOR@|"));
    assert!(line.ends_with("|/tmp/a b.mp4"));
}
