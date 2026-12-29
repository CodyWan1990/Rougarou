use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Read, Write},
    net::Shutdown,
    os::unix::{
        fs::{FileTypeExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    time::{Duration, Instant},
};

pub fn socket() -> io::Result<PathBuf> {
    let dir =
        env::var_os("XDG_RUNTIME_DIR").ok_or_else(|| io::Error::other("XDG_RUNTIME_DIR unset"))?;
    let display = env::var("WAYLAND_DISPLAY").map_err(io::Error::other)?;
    if display.contains('/') {
        return Err(io::Error::other("expected a Wayland display name"));
    }
    Ok(PathBuf::from(dir).join(format!("rougarou-shell-{display}.sock")))
}
pub fn send(args: &[String]) -> io::Result<()> {
    if args.is_empty() {
        return Err(io::Error::other("msg requires a command"));
    }
    let mut client = UnixStream::connect(socket()?)?;
    let timeout = if super::radio::parse(&args[0]).is_some()
        || super::devices::Panel::for_command(&args[0]).is_some()
    {
        8
    } else {
        2
    };
    client.set_read_timeout(Some(Duration::from_secs(timeout)))?;
    client.set_write_timeout(Some(Duration::from_secs(2)))?;
    let command = if args[0] == "notification-show" && args.len() >= 3 {
        format!(
            "notification-show {}",
            json!({"summary":args[1],"body":args[2..].join(" ")})
        )
    } else {
        args.join(" ")
    };
    write!(client, "{}\x1e{}", env::current_dir()?.display(), command)?;
    client.shutdown(Shutdown::Write)?;
    let mut response = String::new();
    client.take(1024 * 1024).read_to_string(&mut response)?;
    if response.is_empty() {
        return Err(io::Error::other("shell closed without a response"));
    }
    if response.starts_with("error:") {
        return Err(io::Error::other(response));
    }
    print!("{response}");
    Ok(())
}
pub struct Control {
    listener: UnixListener,
    path: PathBuf,
    clients: Vec<(UnixStream, Vec<u8>, Instant)>,
    stream: UnixStream,
    pending: Vec<u8>,
    /// The last answer about where the windows are.
    pub geometry: Option<Value>,
    /// The window whose menu was asked for, and where.
    pub window_menu: Option<Value>,
}
impl Drop for Control {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}
impl Control {
    pub fn new() -> io::Result<Self> {
        let stream = UnixStream::connect(
            env::var_os("ROUGAROU_SOCKET")
                .ok_or_else(|| io::Error::other("ROUGAROU_SOCKET unset"))?,
        )?;
        stream.set_nonblocking(true)?;
        let path = socket()?;
        if let Ok(meta) = fs::symlink_metadata(&path) {
            if !meta.file_type().is_socket()
                || !matches!(UnixStream::connect(&path),Err(e) if e.kind()==io::ErrorKind::ConnectionRefused)
            {
                return Err(io::Error::other("shell socket already in use"));
            }
            fs::remove_file(&path)?;
        }
        let listener = UnixListener::bind(&path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            stream,
            listener,
            path,
            clients: vec![],
            pending: vec![],
            geometry: None,
            window_menu: None,
        })
    }
    /// What to watch for snapshots and commands.
    pub fn sources(&self) -> io::Result<[std::os::fd::OwnedFd; 2]> {
        Ok([
            self.stream.try_clone()?.into(),
            self.listener.try_clone()?.into(),
        ])
    }
    /// Whether a command has not arrived completely.
    pub fn waiting(&self) -> bool {
        !self.clients.is_empty()
    }
    pub fn action(&mut self, value: Value) {
        if let Err(error) = writeln!(self.stream, "{value}") {
            tracing::warn!(%error,"compositor command failed")
        }
    }
    pub fn snapshot(&mut self) -> io::Result<Option<Value>> {
        let mut buf = [0; 16384];
        let mut latest = None;
        loop {
            match self.stream.read(&mut buf) {
                Ok(0) => return Err(io::Error::other("compositor disconnected")),
                Ok(n) => {
                    self.pending.extend_from_slice(&buf[..n]);
                    if self.pending.len() > 16 * 1024 * 1024 {
                        return Err(io::Error::other("oversize snapshot"));
                    }
                    while let Some(i) = self.pending.iter().position(|b| *b == b'\n') {
                        let v: Value = serde_json::from_slice(&self.pending[..i])?;
                        self.pending.drain(..=i);
                        if v["type"] == "snapshot" {
                            latest = Some(v)
                        } else if v["type"] == "geometry" {
                            self.geometry = Some(v)
                        } else if v["type"] == "window-menu" {
                            self.window_menu = Some(v)
                        }
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(latest),
                Err(e) => return Err(e),
            }
        }
    }
    pub fn requests(&mut self) -> Vec<(UnixStream, String)> {
        while self.clients.len() < 32 {
            let Ok((stream, _)) = self.listener.accept() else {
                break;
            };
            if stream.set_nonblocking(true).is_ok() {
                self.clients.push((stream, vec![], Instant::now()))
            }
        }
        let mut ready = vec![];
        let mut buf = [0; 4096];
        for i in (0..self.clients.len()).rev() {
            let (stream, data, start) = &mut self.clients[i];
            if start.elapsed() > Duration::from_secs(2) {
                self.clients.swap_remove(i);
                continue;
            }
            loop {
                match stream.read(&mut buf) {
                    Ok(0) => {
                        let (s, bytes, _) = self.clients.swap_remove(i);
                        if let Ok(line) = String::from_utf8(bytes) {
                            ready.push((
                                s,
                                line.split_once('\x1e')
                                    .map_or(line.as_str(), |(_, c)| c)
                                    .to_owned(),
                            ));
                        }
                        break;
                    }
                    Ok(n) if data.len() + n <= 65536 => data.extend_from_slice(&buf[..n]),
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    _ => {
                        self.clients.swap_remove(i);
                        break;
                    }
                }
            }
        }
        ready
    }
}
