//! The window that asks for a password when a program wants to do something for the whole computer. polkit decides what
//! needs it and checks the password itself, through its own helper: the shell only passes on what was typed.
use super::{
    bus::{self, *},
    draw::Rect,
    lock::Secret,
    preferences::catalog::tr,
    style::{FONT_BODY, FONT_CAPTION, FONT_TITLE, SPACE_MD, SPACE_SM},
    ui::Action,
    view::{Variant, View},
    *,
};
use std::{
    collections::VecDeque,
    ffi::{CStr, CString},
    io::{BufRead, BufReader},
    net::Shutdown,
    os::unix::net::UnixStream,
    process::{Command, Stdio},
    ptr,
    sync::mpsc,
};

pub const PANEL: &str = "polkit";
pub const SIZE: (f64, f64) = (440., 268.);
const NAME: &CStr = c"org.freedesktop.PolicyKit1";
const PATH: &CStr = c"/org/rougarou/polkit";
const AGENT: &CStr = c"org.freedesktop.PolicyKit1.AuthenticationAgent";
/// Where polkit listens for an agent, and else the helper to start.
const SOCKET: &str = "/run/polkit/agent-helper.socket";
const HELPERS: [&str; 3] = [
    "/usr/lib/polkit-1/polkit-agent-helper-1",
    "/usr/libexec/polkit-agent-helper-1",
    "/usr/lib/policykit-1/polkit-agent-helper-1",
];

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    Submit,
    Cancel,
    Reveal,
    /// Somebody else who may allow it.
    Other,
}

/// What a program wants, and the people whose password would do.
#[derive(Debug, Clone, PartialEq)]
struct Request {
    message: String,
    /// The program that would run, if polkit says so.
    command: String,
    cookie: String,
    users: Vec<u32>,
}

impl Request {
    /// From the arguments of `BeginAuthentication`.
    fn read(args: &[bus::Value], own: u32) -> Option<Self> {
        let [_, message, _, details, cookie, who, ..] = args else {
            return None;
        };
        let mut users: Vec<u32> = who
            .list()
            .iter()
            .filter_map(|one| match one.list() {
                [kind, about] if kind.text() == "unix-user" => {
                    u32::try_from(about.get("uid")?.number()?).ok()
                }
                _ => None,
            })
            .collect();
        users.sort_by_key(|uid| *uid != own);
        users.dedup();
        let cookie = cookie.text().to_owned();
        // A line break would end what the helper reads too early.
        (!users.is_empty() && !cookie.is_empty() && !cookie.contains('\n')).then(|| Self {
            message: message.text().into(),
            command: details
                .get("command_line")
                .map(|v| v.text().into())
                .unwrap_or_default(),
            cookie,
            users,
        })
    }
}

/// What the helper says.
#[derive(Debug, PartialEq)]
enum Said {
    Ask(String, bool),
    Tell(String),
    Done(bool),
}

impl Said {
    fn read(line: &str) -> Option<Self> {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        let rest = rest.trim().to_owned();
        Some(match word {
            "PAM_PROMPT_ECHO_OFF" => Self::Ask(rest, true),
            "PAM_PROMPT_ECHO_ON" => Self::Ask(rest, false),
            "PAM_ERROR_MSG" | "PAM_TEXT_INFO" => Self::Tell(rest),
            "SUCCESS" => Self::Done(true),
            "FAILURE" => Self::Done(false),
            _ => return None,
        })
    }
}

/// A conversation with polkit's helper about one user.
fn helper(user: &str, cookie: &str) -> std::io::Result<UnixStream> {
    if let Ok(mut stream) = UnixStream::connect(SOCKET) {
        stream.write_all(format!("{user}\n{cookie}\n").as_bytes())?;
        return Ok(stream);
    }
    let path = HELPERS
        .iter()
        .find(|p| std::path::Path::new(p).is_file())
        .ok_or_else(|| std::io::Error::other("polkit's helper is not installed"))?;
    let (mut ours, theirs) = UnixStream::pair()?;
    let child = Command::new(path)
        .arg(user)
        .stdin(Stdio::from(std::os::fd::OwnedFd::from(theirs.try_clone()?)))
        .stdout(Stdio::from(std::os::fd::OwnedFd::from(theirs)))
        .stderr(Stdio::null())
        .spawn()?;
    crate::push_child(child);
    ours.write_all(format!("{cookie}\n").as_bytes())?;
    Ok(ours)
}

/// Hands everything the helper says to `tell`, until it has decided.
fn listen(stream: UnixStream, tell: impl Fn(Said)) {
    for line in BufReader::new(stream).lines().map_while(|line| line.ok()) {
        let Some(said) = Said::read(&line) else { continue };
        let done = matches!(said, Said::Done(_));
        tell(said);
        if done {
            return;
        }
    }
    tell(Said::Done(false));
}

/// Someone being asked.
struct Asking {
    request: Request,
    /// Which of the users.
    at: usize,
    talk: Option<UnixStream>,
    /// Counts conversations, so that a late word of an old one is not taken for the new one's.
    round: u64,
    typed: Secret,
    reveal: bool,
    /// What is asked for, and whether to hide it. Nothing while the helper is thinking.
    prompt: Option<(String, bool)>,
    /// The helper's last message, or that the password was wrong.
    note: String,
    wrong: bool,
    /// Whether this conversation got a password. One that ends without would only end the same way again.
    answered: bool,
    /// Whose password it is.
    name: String,
}

#[derive(Default)]
pub struct Auth {
    agent: Option<Outbox<(String, bool)>>,
    now: Option<Asking>,
    waiting: VecDeque<Request>,
    rounds: u64,
    /// When somebody last said no.
    refused: Option<Instant>,
}

/// Tells polkit who to ask: for the whole session, or in a nested one only for what the shell itself does.
fn register(bus: &Bus, direct: bool) -> Result<()> {
    let locale = std::env::var("LANG")
        .ok()
        .and_then(|l| CString::new(l).ok())
        .unwrap_or_else(|| c"C".into());
    let (authority, member) = (
        c"org.freedesktop.PolicyKit1.Authority",
        c"RegisterAuthenticationAgent",
    );
    let path = c"/org/freedesktop/PolicyKit1/Authority";
    // SAFETY: every argument matches its type code and outlives the call.
    let code = unsafe {
        if direct {
            let session = CString::new(std::env::var("XDG_SESSION_ID")?)?;
            sd_bus_call_method(
                bus.0,
                NAME.as_ptr(),
                path.as_ptr(),
                authority.as_ptr(),
                member.as_ptr(),
                ptr::null_mut(),
                ptr::null_mut(),
                c"(sa{sv})ss".as_ptr(),
                c"unix-session".as_ptr(),
                1,
                c"session-id".as_ptr(),
                c"s".as_ptr(),
                session.as_ptr(),
                locale.as_ptr(),
                PATH.as_ptr(),
            )
        } else {
            let stat = std::fs::read_to_string("/proc/self/stat")?;
            // The name in brackets can hold spaces.
            let start: u64 = stat
                .rsplit_once(')')
                .and_then(|(_, rest)| rest.split_whitespace().nth(19))
                .ok_or("no start time")?
                .parse()?;
            sd_bus_call_method(
                bus.0,
                NAME.as_ptr(),
                path.as_ptr(),
                authority.as_ptr(),
                member.as_ptr(),
                ptr::null_mut(),
                ptr::null_mut(),
                c"(sa{sv})ss".as_ptr(),
                c"unix-process".as_ptr(),
                2,
                c"pid".as_ptr(),
                c"u".as_ptr(),
                std::process::id(),
                c"start-time".as_ptr(),
                c"t".as_ptr(),
                start,
                locale.as_ptr(),
                PATH.as_ptr(),
            )
        }
    };
    if code < 0 {
        return Err(std::io::Error::from_raw_os_error(-code).into());
    }
    Ok(())
}

fn refuse(msg: &Message) {
    // SAFETY: the message is a call that has not been answered yet.
    unsafe {
        sd_bus_reply_method_errorf(
            msg.0,
            c"org.freedesktop.PolicyKit1.Error.Cancelled".as_ptr(),
            c"Cancelled".as_ptr(),
        );
    }
}

/// Answers polkit until the shell no longer wants to, or the bus is gone.
fn serve(rx: &Inbox<(String, bool)>, tx: &work::Sender, direct: bool) -> Option<()> {
    let bus = Bus::system()?;
    // SAFETY: the argument matches its type code and outlives the call.
    unsafe {
        sd_bus_call_method(
            bus.0,
            c"org.freedesktop.DBus".as_ptr(),
            c"/org/freedesktop/DBus".as_ptr(),
            c"org.freedesktop.DBus".as_ptr(),
            c"AddMatch".as_ptr(),
            ptr::null_mut(),
            ptr::null_mut(),
            c"s".as_ptr(),
            c"type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='org.freedesktop.PolicyKit1'"
                .as_ptr(),
        );
    }
    let mut tried: Option<Instant> = None;
    let mut registered = false;
    let mut calls: Vec<(String, Message)> = vec![];
    loop {
        // Another agent may still have the session, and leave it later.
        if !registered && tried.is_none_or(|at| at.elapsed() > Duration::from_secs(30)) {
            match register(&bus, direct) {
                Ok(()) => registered = true,
                Err(error) if tried.is_none() => {
                    tracing::warn!(%error, "polkit does not take the password window")
                }
                Err(_) => (),
            }
            tried = Some(Instant::now());
        }
        loop {
            match rx.try_recv() {
                Ok((cookie, allowed)) => {
                    if let Some(i) = calls.iter().position(|c| c.0 == cookie) {
                        let (_, msg) = calls.remove(i);
                        if allowed {
                            // SAFETY: answered once, with nothing.
                            unsafe { sd_bus_reply_method_return(msg.0, c"".as_ptr()) };
                        } else {
                            refuse(&msg);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => return None,
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        let mut raw = ptr::null_mut();
        // SAFETY: a message that comes back is ours to release.
        let progress = unsafe { sd_bus_process(bus.0, &mut raw) };
        if progress < 0 {
            return Some(());
        }
        if !raw.is_null() {
            let msg = Message(raw);
            let member = bus::text(unsafe { sd_bus_message_get_member(msg.0) });
            let ours = unsafe {
                sd_bus_message_is_method_call(msg.0, AGENT.as_ptr(), ptr::null()) > 0
            };
            let args: Vec<_> = std::iter::from_fn(|| bus::Value::read(&msg)).collect();
            match (ours, member.as_str()) {
                // polkit restarted and knows nobody.
                (false, "NameOwnerChanged") if bus.sent_by(&msg, c"org.freedesktop.DBus") => {
                    registered = false;
                    tried = args.get(2).is_none_or(|n| n.text().is_empty()).then(Instant::now);
                }
                (true, "BeginAuthentication") => {
                    match Request::read(&args, unsafe { libc::getuid() }) {
                        Some(request) => {
                            calls.push((request.cookie.clone(), msg));
                            tx.send(move |shell| shell.auth_asked(request));
                        }
                        None => refuse(&msg),
                    }
                }
                (true, "CancelAuthentication") => {
                    let cookie = args.first().map(|v| v.text().to_owned()).unwrap_or_default();
                    // SAFETY: answered once, with nothing.
                    unsafe { sd_bus_reply_method_return(msg.0, c"".as_ptr()) };
                    calls.retain(|(c, msg)| {
                        if *c == cookie {
                            refuse(msg);
                        }
                        *c != cookie
                    });
                    tx.send(move |shell| shell.auth_dropped(&cookie));
                }
                _ => (),
            }
        }
        if progress == 0 && !rx.wait(&bus) {
            return Some(());
        }
    }
}

/// The login and full name of somebody, read directly from libc without spawning `getent`.
fn person(uid: u32) -> (String, String) {
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buf = vec![0u8; 1024];
    let mut result = ptr::null_mut();
    loop {
        // SAFETY: `buf` is valid for its length and `pwd`/`result` are valid stack pointers.
        let err = unsafe {
            libc::getpwuid_r(
                uid,
                &mut pwd,
                buf.as_mut_ptr().cast(),
                buf.len(),
                &mut result,
            )
        };
        if err == libc::ERANGE && buf.len() < 64 * 1024 {
            buf.resize(buf.len() * 2, 0);
            continue;
        }
        if err != 0 || result.is_null() {
            return (String::new(), String::new());
        }
        let read = |p: *const libc::c_char| {
            if p.is_null() {
                String::new()
            } else {
                unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
            }
        };
        let login = read(pwd.pw_name);
        let gecos = read(pwd.pw_gecos);
        let full = gecos.split(',').next().unwrap_or_default().trim();
        let shown = if full.is_empty() {
            login.clone()
        } else {
            full.to_owned()
        };
        return (login, shown);
    }
}

impl Shell {
    /// Starts or stops answering, as the settings say.
    pub fn poll_auth(&mut self) {
        if self.auth.agent.is_some() != self.settings.shell.polkit_agent {
            self.auth.agent = None;
            if self.settings.shell.polkit_agent
                && let Ok((out, rx)) = channel()
            {
                let (tx, direct) = (self.work.tx.clone(), self.status.direct);
                std::thread::spawn(move || {
                    while serve(&rx, &tx, direct).is_some() {
                        std::thread::sleep(Duration::from_secs(5));
                    }
                });
                self.auth.agent = Some(out);
            }
        }
        // Closed in one of the many ways a panel closes.
        if self.auth.now.is_some() && self.panel.as_deref() != Some(PANEL) {
            self.auth_answer(false);
        }
        if self.auth.now.is_none()
            && self.lock.is_none()
            && let Some(request) = self.auth.waiting.pop_front()
        {
            self.auth.now = Some(Asking {
                request,
                at: 0,
                talk: None,
                round: 0,
                typed: Secret::new(),
                reveal: false,
                prompt: None,
                note: String::new(),
                wrong: false,
                answered: false,
                name: String::new(),
            });
            self.open(PANEL, "", None);
            self.auth_talk();
        }
    }

    fn auth_asked(&mut self, request: Request) {
        self.auth.waiting.push_back(request);
    }

    /// The program no longer wants it.
    fn auth_dropped(&mut self, cookie: &str) {
        self.auth.waiting.retain(|r| r.cookie != cookie);
        if self.auth.now.as_ref().is_some_and(|a| a.request.cookie == cookie) {
            self.auth_answer(false);
        }
    }

    fn auth_answer(&mut self, allowed: bool) {
        let Some(asking) = self.auth.now.take() else {
            return;
        };
        if let Some(talk) = &asking.talk {
            let _ = talk.shutdown(Shutdown::Both);
        }
        if !allowed {
            self.auth.refused = Some(Instant::now());
        }
        if let Some(agent) = &self.auth.agent {
            agent.send((asking.request.cookie.clone(), allowed));
        }
        if self.panel.as_deref() == Some(PANEL) {
            self.close();
        }
    }

    /// Has the helper ask again, from the start.
    fn auth_talk(&mut self) {
        self.auth.rounds += 1;
        let round = self.auth.rounds;
        let Some(asking) = &mut self.auth.now else {
            return;
        };
        if let Some(old) = asking.talk.take() {
            let _ = old.shutdown(Shutdown::Both);
        }
        (asking.round, asking.prompt, asking.answered) = (round, None, false);
        let (user, name) = person(asking.request.users[asking.at]);
        asking.name = name;
        let started = helper(&user, &asking.request.cookie)
            .and_then(|stream| Ok((stream.try_clone()?, stream)));
        match started {
            Ok((ours, theirs)) => {
                asking.talk = Some(ours);
                let tx = self.work.tx.clone();
                std::thread::spawn(move || {
                    listen(theirs, |said| {
                        tx.send(move |shell| shell.auth_said(round, said));
                    })
                });
            }
            Err(error) => {
                self.notify(tr("auth.polkit.title").into(), error.to_string());
                self.auth_answer(false);
            }
        }
    }

    fn auth_said(&mut self, round: u64, said: Said) {
        let Some(asking) = self.auth.now.as_mut().filter(|a| a.round == round) else {
            return;
        };
        match said {
            Said::Ask(text, hidden) => asking.prompt = Some((text, hidden)),
            Said::Tell(text) => (asking.note, asking.wrong) = (text, false),
            Said::Done(true) => return self.auth_answer(true),
            Said::Done(false) => {
                if !asking.answered {
                    let mut note = std::mem::take(&mut asking.note);
                    if note.is_empty() {
                        note = tr("auth.pam.authentication-failed").into();
                    }
                    self.notify(tr("auth.polkit.title").into(), note);
                    return self.auth_answer(false);
                }
                (asking.note, asking.wrong) = (tr("auth.polkit.invalid-password").into(), true);
                self.auth_talk();
            }
        }
        self.panel_dirty();
    }

    pub fn auth_act(&mut self, act: Act) {
        let Some(asking) = &mut self.auth.now else {
            return;
        };
        match act {
            Act::Cancel => return self.auth_answer(false),
            Act::Reveal => asking.reveal = !asking.reveal,
            Act::Other => {
                asking.at = (asking.at + 1) % asking.request.users.len();
                asking.typed.cut(0);
                (asking.note, asking.wrong) = (String::new(), false);
                self.auth_talk();
            }
            Act::Submit => {
                if asking.prompt.take().is_some()
                    && let Some(talk) = &mut asking.talk
                {
                    // A helper that is gone says so itself.
                    let _ = talk.write_all(asking.typed.text().as_bytes());
                    let _ = talk.write_all(b"\n");
                    asking.typed.cut(0);
                    (asking.note, asking.wrong) = (String::new(), false);
                    (asking.reveal, asking.answered) = (false, true);
                }
            }
        }
        self.panel_dirty();
    }

    pub fn auth_key(&mut self, key: xkb::Keysym, text: &str) {
        use xkb::Keysym as K;
        let control = self
            .keys
            .as_ref()
            .is_some_and(|k| k.mod_name_is_active(xkb::MOD_NAME_CTRL, xkb::STATE_MODS_EFFECTIVE));
        let pasted = (control && matches!(key, K::v | K::V))
            .then(|| self.history.text())
            .flatten();
        let Some(asking) = &mut self.auth.now else {
            return;
        };
        match key {
            K::Escape => return self.auth_act(Act::Cancel),
            K::Return | K::KP_Enter => return self.auth_act(Act::Submit),
            K::BackSpace if control => asking.typed.cut(0),
            K::BackSpace => asking.typed.pop(),
            _ => match pasted {
                Some(text) => asking.typed.push(text.trim_matches(['\r', '\n'])),
                None if !control => asking.typed.push(text),
                None => (),
            },
        }
        self.panel_dirty();
    }
}

impl Auth {
    /// Whether something that failed just now did so because the window was closed, which needs no message.
    pub fn refused(&self) -> bool {
        self.refused.is_some_and(|at| at.elapsed() < Duration::from_secs(3))
    }

    pub fn draw(&self, v: &mut View, [x, y, w, h]: Rect) {
        let Some(asking) = &self.now else { return };
        let role = |name| v.settings.role(name);
        let (ink, soft) = (role("on_surface"), role("on_surface_variant"));
        const PAD: f64 = 20.;
        const SIDE: f64 = 44.;
        const ROW: f64 = 40.;
        let (left, right, room) = (x + PAD, x + w - PAD, w - 2. * PAD);
        v.badge([left, y + PAD, SIDE], "shield-lock", role("primary"), true);
        let (from, wide) = (left + SIDE + SPACE_MD, room - SIDE - SPACE_MD);
        v.text(
            tr("auth.polkit.title"),
            (FONT_TITLE, 700),
            from,
            y + PAD + v.height(FONT_TITLE) / 2.,
            wide,
            ink,
        );
        let message = match asking.request.message.as_str() {
            "" => tr("auth.polkit.default-message"),
            text => text,
        };
        let mut top = y + PAD + v.height(FONT_TITLE) + 2.;
        let block = v.c.block(v.font(FONT_BODY, 400), message, wide, 3);
        v.c.write(&block, from, top, soft);
        top += block.h + 4.;
        // What would really run counts for more than how it is described.
        if !asking.request.command.is_empty() {
            let line = v.c.block(v.font(FONT_CAPTION, 400), &asking.request.command, wide, 2);
            v.c.write(&line, from, top, ink);
        }
        let buttons = y + h - PAD - ROW;
        let field = buttons - SPACE_MD - ROW;
        let above = field - SPACE_SM - v.height(FONT_CAPTION) / 2.;
        let more = asking.request.users.len() > 1;
        let (said, color) = if asking.note.is_empty() {
            (format!("Password of {}", asking.name), soft)
        } else {
            (
                asking.note.clone(),
                if asking.wrong { role("error") } else { soft },
            )
        };
        let other = if more { v.button_width("", "Someone Else") } else { 0. };
        v.text(&said, (FONT_CAPTION, 400), left, above, room - other - SPACE_SM, color);
        let hidden = asking.prompt.as_ref().is_none_or(|p| p.1);
        let hint = match &asking.prompt {
            None => tr("auth.polkit.authenticating"),
            Some((text, _)) if text.trim_end_matches([':', ' ']) != "Password" => text,
            _ => tr("auth.polkit.password-placeholder"),
        };
        v.c.private.set(true);
        let text = if hidden && !asking.reveal {
            "•".repeat(asking.typed.text().chars().count())
        } else {
            asking.typed.text().to_owned()
        };
        v.field(
            [left, field, room - ROW - SPACE_SM, ROW],
            &text,
            hint,
            1.,
            asking.prompt.is_some(),
        );
        v.c.private.set(false);
        let act = Action::Auth;
        v.tool(
            [right - ROW, field, ROW, ROW],
            if asking.reveal { "eye-off" } else { "eye" },
            FONT_TITLE,
            "",
            Variant::Ghost,
            Some(act(Act::Reveal)),
        );
        let mut end = right;
        for (label, variant, run) in [
            (
                tr("auth.polkit.authenticate"),
                Variant::Primary,
                asking.prompt.is_some().then_some(Act::Submit),
            ),
            (tr("common.actions.cancel"), Variant::Secondary, Some(Act::Cancel)),
        ] {
            let wide = v.wide("", label).max(96.);
            v.wide_button([end - wide, buttons, wide, ROW], "", label, variant, run.map(act));
            end -= wide + SPACE_SM;
        }
        if more {
            v.button(
                [left, buttons, other, ROW],
                "",
                "Someone Else",
                Variant::Ghost,
                act(Act::Other),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bus::Value::{List, Number, Text};

    #[test]
    fn requests_name_who_may_allow_them_with_oneself_first() {
        let text = |s: &str| Text(s.into());
        let user = |uid| {
            List(vec![
                text("unix-user"),
                List(vec![List(vec![text("uid"), Number(uid)])]),
            ])
        };
        let args = |cookie: &str, who| {
            [
                text("org.x"),
                text("Do it?"),
                text(""),
                List(vec![List(vec![text("command_line"), text("/bin/true")])]),
                text(cookie),
                List(who),
            ]
        };
        let read = Request::read(&args("c", vec![user(0), user(1000)]), 1000).unwrap();
        assert_eq!((read.users, read.command.as_str()), (vec![1000, 0], "/bin/true"));
        for bad in [args("c", vec![]), args("", vec![user(0)]), args("a\nb", vec![user(0)])] {
            assert!(Request::read(&bad, 0).is_none());
        }
        assert!(Request::read(&args("c", vec![user(0)])[..4], 0).is_none());
    }

    #[test]
    fn the_helper_is_followed_until_it_decides() {
        let hear = |script: &[u8]| {
            let (mut helper, ours) = UnixStream::pair().unwrap();
            helper.write_all(script).unwrap();
            drop(helper);
            let heard = std::cell::RefCell::new(vec![]);
            listen(ours, |said| heard.borrow_mut().push(said));
            heard.into_inner()
        };
        assert_eq!(
            hear(b"PAM_PROMPT_ECHO_OFF Password: \nnoise\nPAM_TEXT_INFO Swipe it\nSUCCESS\nFAILURE\n"),
            [
                Said::Ask("Password:".into(), true),
                Said::Tell("Swipe it".into()),
                Said::Done(true)
            ]
        );
        // One that dies allowed nothing.
        assert_eq!(hear(b"PAM_PROMPT_ECHO_ON Code\n")[1], Said::Done(false));
        assert_eq!(hear(b""), [Said::Done(false)]);
    }
}
