use super::{
    shot::{Area, Screen, Shot},
    *,
};
use smithay_client_toolkit::{
    reexports::protocols::ext::{
        image_capture_source::v1::client::{
            ext_image_capture_source_v1::ExtImageCaptureSourceV1 as Source,
            ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1 as Sources,
        },
        image_copy_capture::v1::client::{
            ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1 as Frame},
            ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1 as Manager, Options},
            ext_image_copy_capture_session_v1::{
                self as session, ExtImageCopyCaptureSessionV1 as Session,
            },
        },
    },
    shm::slot::Buffer,
};
use std::path::{Path, PathBuf};
use wayland_client::{Dispatch, WEnum, globals::GlobalList};

wayland_client::delegate_noop!(Shell: ignore Sources);
wayland_client::delegate_noop!(Shell: ignore Manager);
wayland_client::delegate_noop!(Shell: ignore Source);

/// `[shell.screenshot]`
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Config {
    /// Asks for a file name before saving.
    pub ask_name: bool,
    pub directory: String,
    pub filename_pattern: String,
    pub remember_last_region: bool,
    pub show_cursor: bool,
    pub pipe_to_command: bool,
    pub pipe_command: String,
}

impl Config {
    fn pipe(&self) -> Option<String> {
        Some(self.pipe_command.trim())
            .filter(|c| self.pipe_to_command && !c.is_empty())
            .map(Into::into)
    }

    pub fn folder(&self) -> Option<PathBuf> {
        if self.directory.is_empty() {
            std::env::home_dir().map(|home| home.join("Pictures/Screenshots"))
        } else {
            Some(settings::expand(&self.directory))
        }
    }

    /// The name a capture made at `now` gets, without its extension.
    pub fn name(&self, now: i64, label: &str) -> String {
        let pattern = if self.filename_pattern.is_empty() {
            "%B-%d-%Y-%I-%M-%S-%p"
        } else {
            &self.filename_pattern
        };
        let stem = Some(file_name(&style::date(pattern, now)))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "screenshot".into());
        if label.is_empty() {
            stem
        } else {
            format!("{stem}-{label}")
        }
    }
}

/// What was typed as a file name: never a path, nor hidden.
pub fn file_name(typed: &str) -> String {
    let name = typed.trim().replace(['/', '\\', '\0'], "-");
    let name = name.trim_start_matches('.');
    name.strip_suffix(".png").unwrap_or(name).to_string()
}

/// Writes a new file into `dir`. A name that is taken gets a number.
fn store(dir: &Path, name: &str, png: &[u8]) -> std::io::Result<PathBuf> {
    use std::{fs::OpenOptions, os::unix::fs::OpenOptionsExt};
    std::fs::create_dir_all(dir)?;
    for n in 1.. {
        let path = dir.join(if n == 1 {
            format!("{name}.png")
        } else {
            format!("{name}-{n}.png")
        });
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(mut file) => return file.write_all(png).map(|()| path),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    }
    unreachable!()
}

/// Hands a picture to a command on its input and waits for it. Returns what went wrong.
fn pipe(command: &str, png: &[u8], saved: Option<&Path>) -> Option<String> {
    use std::process::{Command, Stdio};
    let mut run = Command::new("/bin/sh");
    run.args(["-lc", command])
        .stdin(Stdio::piped())
        .stdout(Stdio::null());
    if let Some(path) = saved {
        run.env("ROUGAROU_SCREENSHOT_PATH", path);
    }
    let mut child = match run.spawn() {
        Ok(child) => child,
        Err(e) => return Some(e.to_string()),
    };
    // A command may stop reading early, or not read at all.
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(png);
    }
    match child.wait() {
        Ok(status) if !status.success() => Some(format!("“{command}” ended with {status}")),
        Ok(_) => None,
        Err(e) => Some(e.to_string()),
    }
}

/// Where a region was last chosen on each monitor.
fn regions() -> std::io::Result<PathBuf> {
    Ok(settings::root("STATE", ".local/state")?.join("screenshot_regions.json"))
}

fn last_region(output: &str, (w, h): (i32, i32)) -> Option<Area> {
    let doc: Value = serde_json::from_slice(&std::fs::read(regions().ok()?).ok()?).ok()?;
    let [l, t, r, b]: [i32; 4] = serde_json::from_value(doc[output].clone()).ok()?;
    (l >= 0 && t >= 0 && r - l > 1 && b - t > 1 && r <= w && b <= h).then_some([l, t, r, b])
}

fn remember_region(output: &str, rect: Area) -> std::io::Result<()> {
    let path = regions()?;
    let mut doc: Value = std::fs::read(&path)
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    doc[output] = json!(rect);
    crate::config::editor::write(&path, &doc.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Deliver {
    Copy,
    Save,
    Both,
    Open,
}

/// What the tool opens with: nothing selected, the focused window, the monitor under the pointer, or that one and the pen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Region,
    Window,
    Screen,
    Annotate,
    /// Not the tool: the pictures go behind the lock screen.
    Lock,
}

/// One monitor being captured.
struct Grab {
    session: Session,
    output: WlOutput,
    size: (u32, u32),
    frame: Option<(Frame, Buffer)>,
    image: Option<wallpaper::Image>,
}

impl Drop for Grab {
    fn drop(&mut self) {
        if let Some((frame, _)) = self.frame.take() {
            frame.destroy();
        }
        self.session.destroy();
    }
}

struct Request {
    grabs: Vec<Grab>,
    mode: Mode,
    /// What was drawn on the live screen of a monitor.
    shapes: Option<(String, Vec<draw::Shape>)>,
    /// The compositor's answer about its windows.
    windows: Option<Value>,
    started: Instant,
}

pub struct Capture {
    managers: Option<(Sources, Manager)>,
    request: Option<Request>,
    pub shot: Option<Shot>,
    saving: Option<std::thread::JoinHandle<Delivery>>,
    /// Commands that were given a picture.
    pipes: Vec<std::thread::JoinHandle<Option<String>>>,
}

/// An encoded capture for the clipboard, and what became of its file.
struct Delivery {
    piped: Option<std::thread::JoinHandle<Option<String>>>,
    copy: Option<std::io::Result<Vec<u8>>>,
    saved: Option<std::io::Result<PathBuf>>,
    open: bool,
}

impl Capture {
    pub fn busy(&self) -> bool {
        self.request.is_some() || self.saving.is_some()
    }
    pub fn new(globals: &GlobalList, qh: &QueueHandle<Shell>) -> Self {
        Self {
            managers: globals
                .bind(qh, 1..=1, ())
                .ok()
                .zip(globals.bind(qh, 1..=1, ()).ok()),
            request: None,
            shot: None,
            saving: None,
            pipes: vec![],
        }
    }
    /// Forgets the pictures for the lock screen that are still to come.
    pub fn skip_lock(&mut self) {
        self.request.take_if(|r| r.mode == Mode::Lock);
    }
    /// Drops what the closed panel showed.
    pub fn clear(&mut self) {
        self.shot = None;
    }
}

/// The windows on one monitor from the compositor's answer, topmost first, and the focused one.
fn windows_on(answer: &Value, output: &str) -> (Vec<Area>, Option<Area>) {
    let area = |w: &Value| {
        let [x, y, w, h] =
            ["x", "y", "w", "h"].map(|key| w[key].as_i64().and_then(|n| i32::try_from(n).ok()));
        let (x, y) = (x?, y?);
        Some([x, y, x.checked_add(w?)?, y.checked_add(h?)?])
    };
    let mut focused = None;
    let all = answer["windows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|w| w["output"] == output)
        .filter_map(|w| {
            let a = area(w)?;
            if w["focused"] == true {
                focused = Some(a);
            }
            Some(a)
        })
        .collect();
    (all, focused)
}

impl Shell {
    /// Freezes every monitor and opens the tool on them.
    pub fn screenshot(
        &mut self,
        mode: Mode,
        shapes: Option<(String, Vec<draw::Shape>)>,
    ) -> Result<()> {
        let options = if self.settings.shell.screenshot.show_cursor {
            Options::PaintCursors
        } else {
            Options::empty()
        };
        let grabs = self.grabs(options)?;
        self.control.action(json!({"cmd":"window-geometry"}));
        self.close();
        self.capture.request = Some(Request {
            grabs,
            mode,
            shapes,
            windows: None,
            started: Instant::now(),
        });
        Ok(())
    }

    /// Takes a picture of every monitor for the lock screen, which `start_lock` gets.
    pub fn grab_for_lock(&mut self) -> Result<()> {
        self.capture.request = Some(Request {
            grabs: self.grabs(Options::empty())?,
            mode: Mode::Lock,
            shapes: None,
            windows: None,
            started: Instant::now(),
        });
        Ok(())
    }

    /// Starts capturing every monitor.
    fn grabs(&self, options: Options) -> Result<Vec<Grab>> {
        let Some((sources, manager)) = &self.capture.managers else {
            return Err("Screen capture unavailable".into());
        };
        if self.capture.busy() {
            return Err("Capture already in progress".into());
        }
        let grabs = self
            .outputs
            .outputs()
            .map(|output| {
                let source = sources.create_source(&output, &self.qh, ());
                let session = manager.create_session(&source, options, &self.qh, ());
                source.destroy();
                Grab {
                    session,
                    output,
                    size: (0, 0),
                    frame: None,
                    image: None,
                }
            })
            .collect::<Vec<_>>();
        if grabs.is_empty() {
            return Err("No display".into());
        }
        Ok(grabs)
    }

    /// Draws on the screen itself, on the focused monitor.
    pub fn annotate(&mut self) -> Result<()> {
        let output = self
            .focused()
            .or_else(|| self.outputs.outputs().next())
            .ok_or("No display")?;
        self.open("capture", "", Some(output.clone()));
        let size = self
            .outputs
            .info(&output)
            .and_then(|i| i.logical_size)
            .ok_or("No display")?;
        let screen = Screen {
            name: output_name(&self.outputs, &output),
            size,
            image: None,
            windows: vec![],
            shapes: vec![],
        };
        self.capture.shot = Some(Shot::new(vec![screen], 0).whole(draw::Tool::Pen));
        Ok(())
    }

    /// The compositor said where its windows are.
    pub fn capture_windows(&mut self, answer: Value) {
        if let Some(r) = &mut self.capture.request {
            r.windows = Some(answer);
        }
        self.capture_ready();
    }

    /// Opens the tool once every monitor is there. It does not wait long for the windows, which it can do without.
    fn capture_ready(&mut self) {
        const PATIENCE: Duration = Duration::from_millis(500);
        // Locking waits for its pictures, but not for long.
        const LOCK_PATIENCE: Duration = Duration::from_millis(300);
        if let Some(request) = self.capture.request.take_if(|r| {
            r.mode == Mode::Lock
                && (r.grabs.iter().all(|g| g.image.is_some())
                    || r.started.elapsed() > LOCK_PATIENCE)
        }) {
            let pictures = request
                .grabs
                .into_iter()
                .filter_map(|mut g| Some((g.output.clone(), g.image.take()?)))
                .collect();
            return self.start_lock(pictures);
        }
        if !self.capture.request.as_ref().is_some_and(|r| {
            r.mode != Mode::Lock
                && r.grabs.iter().all(|g| g.image.is_some())
                && (r.windows.is_some() || r.started.elapsed() > PATIENCE)
        }) {
            return;
        }
        let Some(mut request) = self.capture.request.take() else {
            return;
        };
        let answer = request.windows.take().unwrap_or_default();
        let (mut screens, mut outputs, mut focused) = (vec![], vec![], vec![]);
        for grab in &mut request.grabs {
            let name = output_name(&self.outputs, &grab.output);
            let Some(size) = self.outputs.info(&grab.output).and_then(|i| i.logical_size) else {
                continue;
            };
            let (windows, own) = windows_on(&answer, &name);
            let shapes = request
                .shapes
                .take_if(|s| s.0 == name)
                .map(|s| s.1)
                .unwrap_or_default();
            if !shapes.is_empty() {
                request.mode = Mode::Annotate;
            }
            focused.push((own, !shapes.is_empty()));
            screens.push(Screen {
                name,
                size,
                image: grab.image.take(),
                windows,
                shapes,
            });
            outputs.push(grab.output.clone());
        }
        if screens.is_empty() {
            return self.failed_capture();
        }
        let under = answer["output"]
            .as_str()
            .and_then(|name| screens.iter().position(|s| s.name == name))
            .or_else(|| {
                let focused = self.focused()?;
                outputs.iter().position(|o| *o == focused)
            })
            .unwrap_or(0);
        // What was drawn before freezing says which monitor is meant.
        let at = focused
            .iter()
            .position(|f| f.1)
            .or_else(|| {
                focused
                    .iter()
                    .position(|f| f.0.is_some())
                    .filter(|_| request.mode == Mode::Window)
            })
            .unwrap_or(under);
        let mut shot = Shot::new(screens, at);
        match request.mode {
            Mode::Region if self.settings.shell.screenshot.remember_last_region => {
                shot.selection = last_region(&shot.screens[at].name, shot.screens[at].size)
            }
            Mode::Region | Mode::Lock => {}
            Mode::Window => shot.selection = focused[at].0,
            Mode::Screen => shot = shot.whole(draw::Tool::Select),
            Mode::Annotate => shot = shot.whole(draw::Tool::Pen),
        }
        self.play("screen-capture");
        self.open("capture", "", Some(outputs.remove(at)));
        for output in outputs {
            self.add(output, Kind::Panel);
        }
        self.capture.shot = Some(shot);
        self.shot_dirty();
    }

    /// Keeps the region that is chosen now for the next time.
    pub fn keep_region(&self) {
        let Some(shot) = self
            .capture
            .shot
            .as_ref()
            .filter(|s| self.settings.shell.screenshot.remember_last_region && !s.live())
        else {
            return;
        };
        let Some(area) = shot.selection else { return };
        if let Err(error) = remember_region(&shot.screens[shot.at].name, area) {
            tracing::warn!(%error,"could not remember the region");
        }
    }

    /// Encodes a capture in the background; `poll_capture` finishes it. The command from the settings gets it as well.
    pub fn deliver(&mut self, mut image: wallpaper::Image, name: String, how: Deliver) {
        let cfg = &self.settings.shell.screenshot;
        let (dir, command) = (cfg.folder(), cfg.pipe());
        self.capture.saving = Some(std::thread::spawn(move || {
            let png = draw::png(image.w, image.h, &mut image.pixels);
            let saved = (how != Deliver::Copy).then(|| {
                let png = png
                    .as_ref()
                    .map_err(|e| std::io::Error::other(e.to_string()))?;
                store(
                    &dir.ok_or_else(|| std::io::Error::other("No home directory"))?,
                    &name,
                    png,
                )
            });
            let piped = command.and_then(|command| {
                let (png, path) = (
                    png.as_ref().ok()?.clone(),
                    saved.as_ref().and_then(|s| s.as_ref().ok().cloned()),
                );
                Some(std::thread::spawn(move || {
                    let failed = pipe(&command, &png, path.as_deref());
                    listen::wake();
                    failed
                }))
            });
            Delivery {
                piped,
                copy: matches!(how, Deliver::Copy | Deliver::Both).then_some(png),
                saved,
                open: how == Deliver::Open,
            }
        }));
    }

    fn failed_capture(&mut self) {
        if self
            .capture
            .request
            .take()
            .is_some_and(|r| r.mode == Mode::Lock)
        {
            return self.start_lock(vec![]);
        }
        self.notify("Screenshot".into(), "Could not capture the screen.".into());
    }

    /// Goes on without a monitor that cannot be captured, unless it was the last one.
    fn drop_grab(&mut self, lost: impl Fn(&Grab) -> bool) {
        let Some(r) = &mut self.capture.request else {
            return;
        };
        r.grabs.retain(|g| !lost(g));
        if r.grabs.is_empty() {
            self.failed_capture();
        } else {
            self.capture_ready();
        }
    }

    /// A monitor went away. The tool closes, as its other pictures may have moved.
    pub fn capture_unplugged(&mut self, output: &WlOutput) {
        if self.capture.shot.is_some() {
            self.close();
        }
        if self.capture.request.is_some() {
            self.drop_grab(|g| g.output == *output);
        }
    }

    pub fn poll_capture(&mut self) {
        if self
            .capture
            .request
            .as_ref()
            .is_some_and(|r| r.started.elapsed() > Duration::from_secs(8))
        {
            self.drop_grab(|g| g.image.is_none());
        }
        self.capture_ready();
        if self
            .capture
            .saving
            .as_ref()
            .is_some_and(|j| j.is_finished())
        {
            let Ok(Delivery {
                piped,
                copy,
                saved,
                open,
            }) = self.capture.saving.take().unwrap().join()
            else {
                return self.notify("Screenshot failed".into(), "Could not encode image".into());
            };
            self.capture.pipes.extend(piped);
            if open && let Some(Ok(path)) = &saved {
                let path = path.clone();
                self.capture.pipes.push(std::thread::spawn(move || {
                    let run = std::process::Command::new("xdg-open")
                        .arg(&path)
                        .stdin(std::process::Stdio::null())
                        .status();
                    listen::wake();
                    match run {
                        Ok(status) if status.success() => None,
                        Ok(status) => Some(format!("xdg-open ended with {status}")),
                        Err(e) => Some(format!("xdg-open: {e}")),
                    }
                }));
            }
            let copied = copy.map(|png| {
                png.map_err(|e| e.to_string()).and_then(|png| {
                    self.history
                        .copy("image/png", png.into(), &self.qh)
                        .then_some(())
                        .ok_or_else(|| "The clipboard is not available".into())
                })
            });
            match (saved, &copied) {
                (Some(Ok(path)), _) => {
                    self.notify("Screenshot saved".into(), path.display().to_string())
                }
                (Some(Err(e)), _) => self.notify("Screenshot failed".into(), e.to_string()),
                (None, Some(Ok(()))) => {
                    self.notify("Screenshot".into(), "Copied to clipboard".into())
                }
                _ => {}
            }
            if let Some(Err(e)) = copied {
                self.notify("Copy failed".into(), e);
            }
        }
        for job in self
            .capture
            .pipes
            .extract_if(.., |j| j.is_finished())
            .collect::<Vec<_>>()
        {
            if let Ok(Some(error)) = job.join() {
                self.notify("Screenshot command failed".into(), error);
            }
        }
    }
}

impl Dispatch<Session, ()> for Shell {
    fn event(
        state: &mut Self,
        session: &Session,
        event: session::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let Some(g) = state
            .capture
            .request
            .as_mut()
            .and_then(|r| r.grabs.iter_mut().find(|g| g.session == *session))
        else {
            return;
        };
        match event {
            session::Event::BufferSize { width, height } if g.frame.is_none() => {
                g.size = (width, height)
            }
            session::Event::Done if g.frame.is_none() && g.image.is_none() => {
                let (w, h) = g.size;
                let (wide, high) = (w as i32, h as i32);
                if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 40_000_000 {
                    return state.drop_grab(|g| g.session == *session);
                }
                let Ok((buffer, _)) =
                    state
                        .pool
                        .create_buffer(wide, high, wide * 4, wl_shm::Format::Xrgb8888)
                else {
                    return state.drop_grab(|g| g.session == *session);
                };
                let frame = session.create_frame(qh, ());
                frame.attach_buffer(buffer.wl_buffer());
                frame.damage_buffer(0, 0, wide, high);
                frame.capture();
                g.frame = Some((frame, buffer));
            }
            // A monitor whose picture is there already needs no session.
            session::Event::Stopped if g.image.is_none() => {
                state.drop_grab(|g| g.session == *session)
            }
            _ => {}
        }
    }
}

impl Dispatch<Frame, ()> for Shell {
    fn event(
        state: &mut Self,
        frame: &Frame,
        event: frame::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let ours = |g: &Grab| g.frame.as_ref().is_some_and(|(f, _)| f == frame);
        let Some(g) = state
            .capture
            .request
            .as_mut()
            .and_then(|r| r.grabs.iter_mut().find(|g| ours(g)))
        else {
            return;
        };
        match event {
            frame::Event::Ready => {
                let (w, h) = (g.size.0 as i32, g.size.1 as i32);
                let pixels = g
                    .frame
                    .as_ref()
                    .and_then(|(_, buffer)| buffer.canvas(&mut state.pool))
                    .map(|bytes| {
                        bytes
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .take((w * h) as usize)
                            .map(|p| u32::from_ne_bytes(*p) | 0xff000000)
                            .collect()
                    });
                let Some(pixels) = pixels else {
                    return state.drop_grab(ours);
                };
                g.image = Some(wallpaper::Image { pixels, w, h });
                if let Some((frame, _)) = g.frame.take() {
                    frame.destroy();
                }
                state.capture_ready();
            }
            frame::Event::Transform {
                transform: WEnum::Value(wayland_client::protocol::wl_output::Transform::Normal),
            } => {}
            frame::Event::Transform { .. } | frame::Event::Failed { .. } => state.drop_grab(ours),
            _ => {}
        }
    }
}

#[test]
fn windows_are_told_apart_by_monitor() {
    let answer = json!({"type":"geometry","output":"A","windows":[
        {"id":1,"output":"A","focused":false,"x":5,"y":6,"w":10,"h":20},{"id":2,"output":"B","focused":true,"x":0,"y":0,"w":7,"h":8},{"id":3,"output":"A","x":"?"}]});
    assert_eq!(windows_on(&answer, "A"), (vec![[5, 6, 15, 26]], None));
    assert_eq!(
        windows_on(&answer, "B"),
        (vec![[0, 0, 7, 8]], Some([0, 0, 7, 8]))
    );
    assert_eq!(windows_on(&Value::Null, "A"), (vec![], None));
}

#[test]
fn settings_of_the_old_tool_are_ignored() {
    let cfg:Config=toml::from_str("ask_action=true\nconfirm_region=true\ncopy_to_clipboard=true\nsave_to_file=false\nregion_modifier='super'\nask_name=true").unwrap();
    assert_eq!(
        cfg,
        Config {
            ask_name: true,
            ..Default::default()
        }
    );
}

#[test]
fn a_command_gets_the_picture_and_its_failure_is_told() {
    let dir = crate::dirs::Tree::new("pipe");
    let out = dir.join("out");
    std::fs::create_dir_all(&*dir).unwrap();
    assert_eq!(
        pipe(
            &format!(
                "{{ cat; echo \"$ROUGAROU_SCREENSHOT_PATH\"; }} > '{}'",
                out.display()
            ),
            b"png ",
            Some(Path::new("/a b.png"))
        ),
        None
    );
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "png /a b.png\n");
    // Larger than what a pipe holds, to one that does not read.
    assert!(
        pipe("exit 3", &vec![0; 1 << 20], None)
            .unwrap()
            .contains('3')
    );
}

#[test]
fn typed_names_stay_in_the_folder_and_never_replace_a_file() {
    assert_eq!(
        ["../../etc/x", " my shot.png ", ".hidden", "a/b", "..", ""].map(file_name),
        ["-..-etc-x", "my shot", "hidden", "a-b", "", ""]
    );
    let cfg = Config {
        filename_pattern: "%Y/shot".into(),
        ..Default::default()
    };
    assert!(cfg.name(0, "region").ends_with("-shot-region") && !cfg.name(0, "").contains('/'));
    let dir = crate::dirs::Tree::new("shots");
    for (name, data) in [("a.png", b"one"), ("a-2.png", b"two")] {
        assert_eq!(store(&dir, "a", data).unwrap(), dir.join(name));
    }
    assert_eq!(std::fs::read(dir.join("a.png")).unwrap(), b"one");
}
