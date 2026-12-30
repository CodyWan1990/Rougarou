//! The parts of the settings that belong to the computer rather than the desktop: its clock, printers, users and
//! updates. The system's own services and tools do the work, and polkit asks for a password where they need one.
use super::{
    Shell,
    feed::{args, exec},
    preferences::{Act, Ask, Form, Item},
};
use std::{
    path::PathBuf,
    process::{Command, Stdio},
    rc::Rc,
    time::{Duration, Instant},
};

/// Long enough to find a password for it.
const PATIENT: u64 = 600;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Machine {
    pub timezone: String,
    pub automatic: bool,
    pub synced: bool,
    /// Whether there is a print service to ask.
    pub prints: bool,
    pub printers: Vec<String>,
    pub printer: String,
    /// Documents waiting to be printed: their id, and who sent them when.
    pub jobs: Vec<(String, String)>,
    pub login: String,
    pub name: String,
    /// The other people with an account.
    pub others: Vec<String>,
    /// Packages and Flatpaks that can be updated, if that is known.
    pub updates: [Option<Vec<String>>; 2],
    /// The last word of an update that is running.
    pub progress: Option<String>,
}

/// The tools a distribution updates itself with.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Family {
    Image,
    Fedora,
    Arch,
    Debian,
    Suse,
    Tumbleweed,
    Other,
}

impl Family {
    /// From `/etc/os-release`.
    fn parse(release: &str, image: bool) -> Self {
        let field = |name: &str| {
            release
                .lines()
                .find_map(|l| l.strip_prefix(name)?.strip_prefix('='))
                .map(|v| v.trim_matches(['"', '\'']).to_lowercase())
                .unwrap_or_default()
        };
        let (id, like) = (field("ID"), field("ID_LIKE"));
        let is = |names: &[&str]| {
            std::iter::once(id.as_str())
                .chain(like.split_whitespace())
                .any(|word| names.contains(&word))
        };
        match () {
            _ if image => Self::Image,
            _ if is(&["fedora", "rhel", "centos"]) => Self::Fedora,
            _ if is(&["arch"]) => Self::Arch,
            _ if is(&["debian", "ubuntu"]) => Self::Debian,
            _ if id == "opensuse-tumbleweed" => Self::Tumbleweed,
            _ if is(&["suse", "opensuse"]) => Self::Suse,
            _ => Self::Other,
        }
    }

    fn here() -> Self {
        Self::parse(
            &std::fs::read_to_string("/etc/os-release").unwrap_or_default(),
            std::path::Path::new("/run/ostree-booted").exists(),
        )
    }

    /// Prints a line for each package with an update.
    fn list(self) -> &'static str {
        match self {
            Self::Fedora => "dnf -q check-upgrade | awk 'NF == 3'",
            Self::Arch => {
                "if command -v checkupdates >/dev/null; then checkupdates; else pacman -Qu; fi"
            }
            Self::Debian => "apt list --upgradable | grep /",
            Self::Suse | Self::Tumbleweed => "zypper -q list-updates | grep '^v '",
            Self::Image | Self::Other => "",
        }
    }

    /// Works out everything an update would change, and changes nothing. Empty where no tool tells that to a user.
    fn preview(self) -> &'static str {
        match self {
            Self::Fedora => "dnf upgrade --assumeno",
            Self::Debian => "apt-get -s --with-new-pkgs upgrade",
            _ => "",
        }
    }

    /// What `preview` said, with what is removed first. `None` if it did not get that far.
    fn plan(self, text: &str) -> Option<Vec<Step>> {
        let mut steps = vec![];
        let mut done = false;
        let mut part = String::new();
        for line in text.lines() {
            let words: Vec<_> = line.split_whitespace().collect();
            if self == Self::Debian {
                done |= line.contains(" newly installed");
                match words[..] {
                    ["Remv", name, ..] => steps.push(Step::new(name, Kind::Removed, "")),
                    ["Inst", name, old, new, ..] if old.starts_with('[') => {
                        steps.push(Step::new(name, Kind::Updated, new))
                    }
                    ["Inst", name, new, ..] => steps.push(Step::new(name, Kind::Added, new)),
                    _ => (),
                }
                continue;
            }
            done |= line == "Transaction Summary:" || line == "Nothing to do.";
            if !line.starts_with(' ') {
                part = line.to_lowercase();
                continue;
            }
            // The table ends where the summary starts.
            if done {
                continue;
            }
            match words[..] {
                // The old version of the line above, or another package that it takes the place of.
                ["replacing", name, ..] => {
                    if steps.last().is_some_and(|s: &Step| s.name != name) {
                        steps.push(Step::new(name, Kind::Removed, ""));
                    }
                }
                [name, _, version, ..] => {
                    let kind = match part.as_str() {
                        p if p.starts_with("removing") => Kind::Removed,
                        p if p.starts_with("installing") => Kind::Added,
                        p if p.starts_with("downgrading") => Kind::Older,
                        p if p.starts_with("upgrading") => Kind::Updated,
                        _ => continue,
                    };
                    steps.push(Step::new(name, kind, version));
                }
                _ => (),
            }
        }
        steps.sort_by_key(|s| s.kind);
        done.then_some(steps)
    }

    /// Installs them all without asking again.
    fn update(self) -> &'static str {
        match self {
            Self::Image => "rpm-ostree upgrade",
            // One yes, to the packages. The key of a package source gets none, so a new one stops it.
            Self::Fedora => "echo y | pkexec dnf upgrade --refresh",
            Self::Arch => "pkexec pacman -Syu --noconfirm",
            // Changed configuration files stay as they are.
            Self::Debian => {
                "pkexec sh -c 'export DEBIAN_FRONTEND=noninteractive; apt-get update && apt-get -y -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold --with-new-pkgs upgrade'"
            }
            Self::Suse => "pkexec zypper --non-interactive update",
            Self::Tumbleweed => "pkexec zypper --non-interactive dist-upgrade",
            Self::Other => "true",
        }
    }
}

/// What happens to a package, in the order it is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Removed,
    Older,
    Added,
    Updated,
}

#[derive(Debug, PartialEq)]
struct Step {
    name: String,
    kind: Kind,
    version: String,
}

impl Step {
    fn new(name: &str, kind: Kind, version: &str) -> Self {
        Self {
            name: name.into(),
            kind,
            version: version.trim_matches(['(', ')', '[', ']']).trim_start_matches("0:").into(),
        }
    }

    fn item(&self) -> Item {
        let (glyph, what) = match self.kind {
            Kind::Removed => ("trash", "Is removed"),
            Kind::Older => ("package", "Goes back to"),
            Kind::Added => ("package", "New:"),
            Kind::Updated => ("package", "Updated to"),
        };
        item("", &self.name, glyph, &if self.kind == Kind::Removed { what.into() } else { format!("{what} {}", self.version) })
    }
}

/// The login, the full name and the others, from `/etc/passwd` lines.
fn people(passwd: &str, uid: u32) -> (String, String, Vec<String>) {
    let (mut login, mut name, mut others) = (String::new(), String::new(), vec![]);
    for line in passwd.lines() {
        let f: Vec<_> = line.split(':').collect();
        let (Some(id), 7..) = (f.get(2).and_then(|n| n.parse::<u32>().ok()), f.len()) else {
            continue;
        };
        if id == uid {
            login = f[0].into();
            name = f[4].split(',').next().unwrap_or_default().into();
        } else if (1000..60_000).contains(&id)
            && !f[6].ends_with("nologin")
            && !f[6].ends_with("/false")
        {
            others.push(f[0].into());
        }
    }
    (login, name, others)
}

fn lines(words: &[&str], seconds: u64) -> Vec<String> {
    exec(&args(words), None, seconds)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

impl Machine {
    /// Everything but the updates, which take longer.
    fn read(uid: u32) -> Self {
        let clock = lines(&["timedatectl", "show"], 5);
        let value = |key: &str| {
            clock
                .iter()
                .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
                .unwrap_or_default()
        };
        let chosen = exec(&args(&["lpstat", "-d"]), None, 5);
        let (login, name, others) = people(&lines(&["getent", "passwd"], 5).join("\n"), uid);
        Self {
            timezone: value("Timezone").into(),
            automatic: value("NTP") == "yes",
            synced: value("NTPSynchronized") == "yes",
            prints: chosen.is_ok(),
            printers: lines(&["lpstat", "-e"], 5),
            printer: chosen
                .ok()
                .and_then(|t| Some(t.split_once(": ")?.1.trim().to_owned()))
                .unwrap_or_default(),
            jobs: lines(&["lpstat", "-o"], 5)
                .iter()
                .filter_map(|l| {
                    let (id, rest) = l.split_once(' ')?;
                    Some((id.into(), rest.split_whitespace().collect::<Vec<_>>().join(" ")))
                })
                .collect(),
            login,
            name,
            others,
            updates: [None, None],
            progress: None,
        }
    }

    fn updates() -> [Option<Vec<String>>; 2] {
        // These end with something else than success when there are updates, or when there are none.
        let read = |script: &str| {
            Some(lines(&["sh", "-c", &format!("({script}) 2>/dev/null; true")], 90))
        };
        let list = Family::here().list();
        [
            (!list.is_empty()).then(|| read(list)).flatten(),
            on_path("flatpak")
                .then(|| read("flatpak remote-ls --updates --columns=application"))
                .flatten(),
        ]
    }

    /// What a row of the settings says about how things are.
    pub fn note(&self, act: &str) -> Option<String> {
        let count = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
        Some(match act {
            "timezone" if !self.timezone.is_empty() => self.timezone.replace('_', " "),
            "ntp" => match (self.automatic, self.synced) {
                (true, true) => "On, and the clock is right.",
                (true, false) => "On, but no time server has answered yet.",
                _ => "Off. The clock can be set by hand.",
            }
            .into(),
            "printer" if !self.prints => "Printing needs CUPS, which isn't running.".into(),
            "printer" if self.printers.is_empty() => "No printer is set up.".into(),
            "printer" if self.printer.is_empty() => {
                format!("None is the default. There are: {}.", self.printers.join(", "))
            }
            "printer" => self.printer.clone(),
            "queue" => match self.jobs.len() {
                0 => "Nothing is waiting.".into(),
                n => format!("{} waiting.", count(n, "document")),
            },
            "name" if self.name.is_empty() => format!("You log in as {}.", self.login),
            "name" => format!("{}. You log in as {}.", self.name, self.login),
            "remove-user" if self.others.is_empty() => "Nobody else has an account.".into(),
            "remove-user" => format!("{}.", self.others.join(", ")),
            "clock" if self.automatic => "Turns the time from the internet off.".into(),
            "clock" => "The date and the time.".into(),
            "update" if self.progress.is_some() => {
                format!("Installing… {}", self.progress.as_deref().unwrap_or_default())
            }
            "update" => {
                let version = concat!("This is Rougarou ", env!("CARGO_PKG_VERSION"), ".");
                match self.updates.each_ref().map(|u| u.as_ref().map(Vec::len)) {
                    [None, None] => version.into(),
                    [Some(0) | None, Some(0) | None] => {
                        format!("{version} Everything is up to date.")
                    }
                    [packages, apps] => {
                        let all: Vec<_> = [(packages, "package"), (apps, "Flatpak app")]
                            .into_iter()
                            .filter_map(|(n, one)| Some(count(n.filter(|n| *n > 0)?, one)))
                            .collect();
                        format!("{version} {} can be updated.", all.join(" and "))
                    }
                }
            }
            _ => return None,
        })
    }
}

fn on_path(name: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|all| std::env::split_paths(&all).any(|dir| dir.join(name).is_file()))
}

/// Runs one of the print tools. Many people may use them as they are; the others are asked for a password.
fn cups(words: &[&str], seconds: u64) -> Result<String, String> {
    // Away from any terminal, where they would ask instead of failing.
    let plain = exec(&args(&[&["setsid", "-w"], words].concat()), None, seconds);
    match plain {
        Err(error) if ["orbidden", "uthori", "assword"].iter().any(|w| error.contains(w)) => {
            exec(&args(&[&["pkexec"], words].concat()), None, PATIENT)
        }
        plain => plain,
    }
}

/// A printer that could be added.
#[derive(Debug, Clone, PartialEq)]
struct Found {
    uri: String,
    name: String,
    model: String,
}

impl Found {
    /// From what `lpinfo -l -v` prints.
    fn list(text: &str) -> Vec<Self> {
        let mut all: Vec<Self> = text
            .split("Device: ")
            .filter_map(|part| {
                let field = |key: &str| {
                    part.lines()
                        .filter_map(|l| l.trim().split_once(" = "))
                        .find(|(k, _)| *k == key)
                        .map(|(_, v)| v.trim().to_owned())
                        .filter(|v| !v.is_empty() && v != "Unknown")
                        .unwrap_or_default()
                };
                let (uri, class) = (field("uri"), field("class"));
                // Kinds of connection are listed as well, without an address.
                let real = uri.contains(":/") && !matches!(class.as_str(), "serial" | "file");
                let model = field("make-and-model");
                real.then(|| Self {
                    name: Some(field("info")).filter(|n| !n.is_empty()).unwrap_or(model.clone()),
                    model,
                    uri,
                })
            })
            .collect();
        // One that describes itself needs no driver, so that way to reach it is the best.
        all.sort_by_key(|f| (!f.driverless(), f.name.to_lowercase()));
        all
    }

    /// From an address that was typed.
    fn typed(text: &str) -> Option<Self> {
        let text = text.trim();
        let fine = !text.is_empty()
            && !text.starts_with('-')
            && !text.chars().any(|c| c.is_whitespace() || c.is_control());
        let uri = if text.contains("://") {
            text.into()
        } else {
            format!("ipp://{text}/ipp/print")
        };
        fine.then(|| Self {
            name: text.split("://").last().unwrap_or(text).split('/').next().unwrap_or(text).into(),
            model: String::new(),
            uri,
        })
    }

    fn driverless(&self) -> bool {
        self.uri.starts_with("ipp:")
            || self.uri.starts_with("ipps:")
            || self.uri.contains("._ipp._tcp")
            || self.uri.contains("._ipps._tcp")
    }

    /// A name CUPS takes for its queue, unlike the ones there are.
    fn queue(&self, taken: &[String]) -> String {
        let plain: String = self
            .name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .take(60)
            .collect();
        let words: Vec<_> = plain.split('_').filter(|w| !w.is_empty()).collect();
        let base = if words.is_empty() { "Printer".into() } else { words.join("_") };
        std::iter::once(base.clone())
            .chain((2..).map(|n| format!("{base}_{n}")))
            .find(|name| !taken.iter().any(|t| t.eq_ignore_ascii_case(name)))
            .unwrap_or(base)
    }

    fn add(&self, driver: &str, taken: &[String]) -> Result<String, String> {
        let queue = self.queue(taken);
        cups(
            &["lpadmin", "-p", &queue, "-D", &self.name, "-E", "-v", &self.uri, "-m", driver],
            90,
        )?;
        if taken.is_empty() {
            exec(&args(&["lpoptions", "-d", &queue]), None, 10)?;
        }
        Ok(format!("{} is ready to print.", self.name))
    }
}

/// An option of a printer from a line of `lpoptions -l`: its key, what it is called, its values and the one in use.
fn option(line: &str) -> Option<(String, String, Vec<String>, String)> {
    let (head, values) = line.split_once(": ")?;
    let (key, name) = head.split_once('/')?;
    let now = values.split_whitespace().find_map(|v| v.strip_prefix('*'))?.to_owned();
    let values = values
        .split_whitespace()
        .map(|v| v.trim_start_matches('*').to_owned())
        .filter(|v| !v.starts_with("Custom."))
        .collect::<Vec<_>>();
    (values.len() > 1).then(|| (key.into(), name.into(), values, now))
}

/// The moment a date and a time stand for here, in seconds.
fn moment(date: &str, time: &str) -> Option<i64> {
    let numbers = |text: &str, mark| {
        text.trim().split(mark).map(|n| n.parse::<i32>().ok()).collect::<Option<Vec<_>>>()
    };
    // Seconds are only known without am and pm.
    let clock = super::calendar::read_clock(time).map(|(at, _)| format!("{}:{}", at / 60, at % 60));
    let time = clock.as_deref().unwrap_or(time);
    let ([year, month, day], [hour, minute, rest @ ..]) =
        (&numbers(date, '-')?[..], &numbers(time, ':')?[..])
    else {
        return None;
    };
    let second = match rest {
        [] => 0,
        [n] => *n,
        _ => return None,
    };
    if !(1970..=9999).contains(year)
        || !(0..24).contains(hour)
        || !(0..60).contains(minute)
        || !(0..60).contains(&second)
    {
        return None;
    }
    // SAFETY: a zeroed `tm` is valid, and only read after the fields were set.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        (tm.tm_year, tm.tm_mon, tm.tm_mday) = (year - 1900, month - 1, *day);
        (tm.tm_hour, tm.tm_min, tm.tm_sec, tm.tm_isdst) = (*hour, *minute, second, -1);
        let at = libc::mktime(&mut tm);
        // The 31st of February would become a day in March.
        ((tm.tm_mon, tm.tm_mday) == (month - 1, *day)).then_some(at)
    }
}

/// Asks the system's clock service for something.
fn clock(words: &[&str]) -> Result<String, String> {
    const NAME: &str = "org.freedesktop.timedate1";
    let call = ["busctl", "call", NAME, "/org/freedesktop/timedate1", NAME];
    exec(&args(&[&call, words].concat()), None, PATIENT).map(|_| String::new())
}

fn set_clock(at: i64, automatic: bool) -> Result<String, String> {
    if automatic {
        clock(&["SetNTP", "bb", "false", "true"])?;
    }
    let usec = at.saturating_mul(1_000_000).to_string();
    let mut tries = 0;
    loop {
        // The service refuses until the other one has really stopped.
        match clock(&["SetTime", "xbb", &usec, "false", "true"]) {
            Err(error)
                if tries < 6 && ["synchroniz", "not finished"].iter().any(|w| error.contains(w)) =>
            {
                tries += 1;
                std::thread::sleep(Duration::from_millis(500));
            }
            result => return result,
        }
    }
}

/// Whether every distribution takes this as the name to log in with.
fn login_ok(name: &str) -> bool {
    name.len() <= 31
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-".contains(c))
}

/// Changes one's own password the way `passwd` does, which also takes the keyring along. It reads what a terminal
/// would type from standard input.
const PASSWD: &str = r#"said=$(setsid -w passwd 2>&1) && exit
case $said in
*"BAD PASSWORD: "*) said=${said##*BAD PASSWORD: }; echo "${said%%
*}" >&2;;
*) echo "The password was not changed. Is the current one right?" >&2;;
esac
exit 1"#;

/// Makes an account whole, or not at all. The password comes on standard input, where the process list does not show it.
const ADD_USER: &str = r#"useradd -m -s /bin/bash -c "$2" ${3:+-G "$3"} -- "$1" || exit
IFS= read -r word
printf '%s:%s\n' "$1" "$word" | chpasswd && exit
userdel -r -- "$1"
exit 1"#;

/// The group whose members may change the system.
fn admins() -> Option<&'static str> {
    let groups = std::fs::read_to_string("/etc/group").unwrap_or_default();
    ["wheel", "sudo"]
        .into_iter()
        .find(|name| groups.lines().any(|l| l.split(':').next() == Some(name)))
}

fn log_file() -> Option<PathBuf> {
    Some(super::settings::root("STATE", ".local/state").ok()?.join("update.log"))
}

/// The last lines an update wrote, the newest first.
fn log_tail() -> Vec<String> {
    use std::io::{Read, Seek, SeekFrom};
    const WINDOW: u64 = 64 << 10;
    let bytes = log_file()
        .and_then(|f| std::fs::File::open(f).ok())
        .and_then(|mut file| {
            let len = file.metadata().ok()?.len();
            let start = len.saturating_sub(WINDOW);
            file.seek(SeekFrom::Start(start)).ok()?;
            let mut buf = Vec::with_capacity((len - start) as usize);
            file.read_to_end(&mut buf).ok()?;
            Some(buf)
        })
        .unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes);
    text.lines()
        .rev()
        .map(|l| l.rsplit('\r').find(|part| !part.trim().is_empty()).unwrap_or_default().trim())
        .filter(|l| !l.is_empty())
        .take(200)
        .map(|l| l.chars().filter(|c| !c.is_control()).take(160).collect())
        .collect()
}

fn item(value: &str, label: &str, glyph: &str, note: &str) -> Item {
    Item {
        glyph: glyph.into(),
        note: note.into(),
        ..Item::new(value, label)
    }
}

/// When things were last read.
#[derive(Default)]
pub struct Reading {
    pub now: Machine,
    at: Option<Instant>,
    counted: Option<Instant>,
    /// Whether an update is running.
    pub updating: bool,
    /// Whether it was said that a newer Rougarou is installed.
    replaced: bool,
}

impl Shell {
    /// Keeps what the settings show about the computer fresh while they show it.
    pub fn poll_machine(&mut self) {
        if !self.machine_now.replaced
            && !self.machine_now.updating
            && std::fs::read_link("/proc/self/exe").is_ok_and(|link| {
                rougarou_config::process::installed(&link.to_string_lossy())
                    .is_some_and(|path| std::path::Path::new(path).exists())
            })
        {
            self.machine_now.replaced = true;
            self.push_toast(super::popups::Toast {
                app: "Rougarou".into(),
                title: "Rougarou was updated".into(),
                body: "Log out and back in to use the new version.".into(),
                urgency: 1,
                ..Default::default()
            });
        }
        let shown = self
            .preferences
            .as_ref()
            .is_some_and(|w| w.is_on("system"));
        if shown && self.machine_now.updating {
            let mut now = self.machine_now.now.clone();
            now.progress = Some(log_tail().into_iter().next().unwrap_or_default());
            self.machine_changed(now);
        }
        let due = |at: Option<Instant>, seconds| {
            at.is_none_or(|at| at.elapsed() >= Duration::from_secs(seconds))
        };
        if !shown || !due(self.machine_now.at, 4) {
            return;
        }
        self.machine_now.at = Some(Instant::now());
        let uid = unsafe { libc::getuid() };
        self.work(
            move || Machine::read(uid),
            |shell, mut now| {
                now.updates.clone_from(&shell.machine_now.now.updates);
                now.progress.clone_from(&shell.machine_now.now.progress);
                shell.machine_changed(now);
            },
        );
        if due(self.machine_now.counted, 1800) && !self.machine_now.updating {
            self.machine_now.counted = Some(Instant::now());
            self.work(Machine::updates, |shell, updates| {
                let mut now = shell.machine_now.now.clone();
                now.updates = updates;
                shell.machine_changed(now);
                shell.machine_say("");
            });
        }
    }

    fn machine_changed(&mut self, now: Machine) {
        if self.machine_now.now != now {
            if let Some(w) = &mut self.preferences {
                w.show_machine(&now);
            }
            self.machine_now.now = now;
        }
    }

    /// Does something that takes a while, and says how it went unless there is nothing to say.
    fn machine_work(
        &mut self,
        title: &'static str,
        job: impl FnOnce() -> Result<String, String> + Send + 'static,
    ) {
        self.work(job, move |shell, done| {
            // Looked at again soon, as things have changed.
            shell.machine_now.at = None;
            shell.machine_say("");
            match done {
                Ok(text) if text.is_empty() => (),
                Err(_) if shell.auth.refused() => (),
                Ok(text) | Err(text) => shell.notify(title.into(), text),
            }
        });
    }

    fn machine_ask(&mut self, ask: Ask) {
        if let Some(w) = &mut self.preferences {
            w.ask_machine(ask);
        }
    }

    /// Offers choices. What is chosen is done as `act` with it behind.
    fn machine_pick(&mut self, act: &'static str, title: &str, items: Vec<Item>, chosen: &str) {
        self.machine_ask(Ask::search(
            title,
            items,
            chosen,
            Rc::new(move |value| match (act, value) {
                (_, "") => Act::Nothing,
                ("", value) => Act::Machine(value.into()),
                (act, value) => Act::Machine(format!("{act} {value}")),
            }),
        ));
    }

    fn machine_say(&mut self, text: &str) {
        if let Some(w) = &mut self.preferences {
            w.say(text);
        }
    }

    /// Does what a button in the settings says, with what was chosen for it.
    pub fn machine_act(&mut self, act: &str) {
        let now = self.machine_now.now.clone();
        let (act, chosen) = act.split_once(' ').unwrap_or((act, ""));
        let value = chosen.to_owned();
        match (act, chosen) {
            ("timezone", "") => {
                let current = now.timezone.clone();
                self.machine_say("Loading time zones…");
                self.work(
                    || lines(&["timedatectl", "list-timezones"], 5),
                    move |shell, zones| {
                        shell.machine_say("");
                        let items = zones
                            .iter()
                            .map(|z| Item::new(z, &z.replace('_', " ")))
                            .collect();
                        shell.machine_pick("timezone", "Time zone", items, &current);
                    },
                );
            }
            ("timezone", _) => self.machine_work("Time zone", move || {
                clock(&["SetTimezone", "sb", &value, "true"])
            }),
            ("ntp", _) => {
                let on = if now.automatic { "false" } else { "true" };
                self.machine_work("Clock", move || clock(&["SetNTP", "bb", on, "true"]));
            }
            ("clock", _) => {
                let at = super::style::now();
                let form = Form::new(
                    "clock",
                    "Set the clock",
                    if now.automatic { "This turns the time from the internet off." } else { "" },
                    &[
                        ("Date, as year-month-day", &super::style::date("%Y-%m-%d", at), false),
                        ("Time, like 18:30 or 6:30pm", &super::style::date("%H:%M", at), false),
                    ],
                );
                self.machine_ask(Ask::Form(form));
            }
            ("printer" | "printers", _) if !now.prints => {
                if !on_path("lpstat") {
                    return self.machine_say("Printing needs CUPS. Install the package \"cups\" first.");
                }
                self.machine_pick(
                    "",
                    "The print service is not running",
                    vec![item("cups", "Start it, now and with the computer", "player-play", "")],
                    "",
                );
            }
            ("cups", _) => self.machine_work("Printers", || {
                exec(
                    &args(&["pkexec", "systemctl", "enable", "--now", "cups.service"]),
                    None,
                    PATIENT,
                )
                .map(|_| "The print service is running.".into())
            }),
            ("printer", "") => match &now.printers[..] {
                [] => self.machine_act("printers"),
                [one] => self.machine_act(&format!("printer {one}")),
                all => {
                    let items = all.iter().map(|p| item(p, &p.replace('_', " "), "printer", ""));
                    self.machine_pick("printer", "Your printers", items.collect(), &now.printer);
                }
            },
            ("printer", name) => {
                let mut items = vec![
                    item(&format!("printer-options {name}"), "Paper, color and quality", "adjustments", ""),
                    item(&format!("printer-test {name}"), "Print a test page", "file-text", ""),
                    item(&format!("printer-remove {name}"), "Remove this printer", "trash", ""),
                ];
                if now.printer != name {
                    items.insert(0, item(&format!("printer-default {name}"), "Print here by default", "check", ""));
                }
                self.machine_pick("", &name.replace('_', " "), items, "");
            }
            ("printer-default", _) => self.machine_work("Printers", move || {
                exec(&args(&["lpoptions", "-d", &value]), None, 10).map(|_| String::new())
            }),
            ("printer-test", _) => self.machine_work("Printers", move || {
                let page = ["/usr/share/cups/data/default-testpage.pdf", "/usr/share/cups/data/testprint"]
                    .into_iter()
                    .find(|f| std::path::Path::new(f).is_file())
                    .ok_or("CUPS came without a test page.")?;
                exec(&args(&["lp", "-d", &value, page]), None, 30)
                    .map(|_| "The test page is on its way.".into())
            }),
            ("printer-remove", name) => {
                let items = vec![
                    item(&format!("printer-forget {name}"), "Remove it", "trash", ""),
                    item("", "Keep it", "x", ""),
                ];
                self.machine_pick("", &format!("Remove {}?", name.replace('_', " ")), items, "");
            }
            ("printer-forget", _) => self.machine_work("Printers", move || {
                cups(&["lpadmin", "-x", &value], 30)
            }),
            ("printer-options", _) => {
                // The printer, and maybe an option of it, and maybe its new value.
                let mut words = chosen.splitn(3, ' ').map(str::to_owned);
                let name = words.next().unwrap_or_default();
                match (words.next(), words.next()) {
                    (Some(key), Some(to)) => {
                        let again = format!("printer-options {name}");
                        self.work(
                            move || {
                                exec(&args(&["lpoptions", "-p", &name, "-o", &format!("{key}={to}")]), None, 10)
                            },
                            move |shell, done| match done {
                                Ok(_) => shell.machine_act(&again),
                                Err(error) => shell.notify("Printers".into(), error),
                            },
                        );
                    }
                    (key, _) => {
                        let printer = name.clone();
                        self.work(
                            move || exec(&args(&["lpoptions", "-p", &printer, "-l"]), None, 30),
                            move |shell, done| {
                                let text = match done {
                                    Ok(text) => text,
                                    Err(error) => return shell.notify("Printers".into(), error),
                                };
                                let all: Vec<_> = text.lines().filter_map(option).collect();
                                if all.is_empty() {
                                    return shell.machine_say("This printer has nothing to choose.");
                                }
                                let act = "printer-options";
                                match all.iter().find(|o| Some(&o.0) == key.as_ref()) {
                                    Some((key, title, values, now)) => {
                                        let to = |v: &str| format!("{name} {key} {v}");
                                        let items = values.iter().map(|v| Item::new(&to(v), v)).collect();
                                        shell.machine_pick(act, title, items, &to(now));
                                    }
                                    None => {
                                        let items = all
                                            .iter()
                                            .map(|(key, title, _, now)| {
                                                item(&format!("{name} {key}"), title, "", now)
                                            })
                                            .collect();
                                        shell.machine_pick(act, &name.replace('_', " "), items, "");
                                    }
                                }
                            },
                        );
                    }
                }
            }
            ("queue", "") => {
                if now.jobs.is_empty() {
                    return self.machine_say("Nothing is waiting to be printed.");
                }
                let mut items = vec![item("-a", "Cancel all of them", "trash", "")];
                items.extend(now.jobs.iter().map(|(id, about)| {
                    item(id, &format!("Cancel {}", id.replace('_', " ")), "file-text", about)
                }));
                self.machine_pick("queue", "Waiting documents", items, "");
            }
            ("queue", _) => self.machine_work("Printers", move || cups(&["cancel", &value], 20)),
            ("printers", _) => {
                self.machine_say("Looking for printers…");
                self.work(
                    || cups(&["lpinfo", "-l", "-v"], 40),
                    |shell, done| match done {
                        Ok(text) => shell.offer_printers(Found::list(&text)),
                        Err(error) => shell.notify("Printers".into(), error),
                    },
                );
            }
            ("name", _) => {
                let blanks = [("Full name", now.name.as_str(), false)];
                self.machine_ask(Ask::Form(Form::new("name", "Your name", "", &blanks)));
            }
            ("password", _) => {
                let blanks = [
                    ("Current password", "", true),
                    ("New password", "", true),
                    ("New password again", "", true),
                ];
                self.machine_ask(Ask::Form(Form::new("password", "Your password", "", &blanks)));
            }
            ("add-user", "") => {
                let items = vec![
                    item("standard", "Standard", "user", "Uses the computer and changes their own things"),
                    item("admin", "Administrator", "shield", "Can also install programs and change the system"),
                ];
                self.machine_pick("add-user", "What kind of account?", items, "standard");
            }
            ("add-user", kind) => {
                let form = Form::new(
                    &format!("add-user {kind}"),
                    if kind == "admin" { "New administrator" } else { "New account" },
                    "",
                    &[
                        ("Full name", "", false),
                        ("Name to log in with, in small letters", "", false),
                        ("Password", "", true),
                        ("Password again", "", true),
                    ],
                );
                self.machine_ask(Ask::Form(form));
            }
            ("remove-user", "") => {
                if now.others.is_empty() {
                    return self.machine_say("Nobody else has an account.");
                }
                let items = now.others.iter().map(|o| item(o, o, "user", "")).collect();
                self.machine_pick("remove-user", "Whose account?", items, "");
            }
            ("remove-user", login) => {
                let items = vec![
                    item(&format!("user-keep {login}"), "Remove it, keep the files", "user-minus", "The home folder stays where it is"),
                    item(&format!("user-delete {login}"), "Remove it with all files", "trash", "The home folder and mail are deleted for good"),
                    item("", "Cancel", "x", ""),
                ];
                self.machine_pick("", &format!("Remove the account {login}?"), items, "");
            }
            ("user-keep" | "user-delete", login) if now.others.iter().any(|o| o == login) => {
                let delete = act == "user-delete";
                self.machine_work("Accounts", move || {
                    let mut words = vec!["pkexec", "userdel"];
                    words.extend(delete.then_some("-r"));
                    words.extend(["--", &value]);
                    exec(&args(&words), None, PATIENT)
                        .map(|_| format!("The account {value} is gone."))
                });
            }
            ("update", "") if self.machine_now.updating => {
                let items = log_tail().iter().map(|l| Item::new("", l)).collect();
                self.machine_pick("", "Installing updates, newest line first", items, "-");
            }
            ("update", "") => {
                let mut items = vec![];
                let listed: Vec<_> = now.updates.iter().flatten().flatten().collect();
                let unknown = now.updates[0].is_none();
                if !listed.is_empty() || unknown {
                    if Family::here().preview().is_empty() || now.updates[0].as_ref().is_some_and(Vec::is_empty) {
                        let label = if unknown { "Find and install all updates" } else { "Install all of them" };
                        items.push(item("install", label, "download", "This can take a while. You can keep working."));
                    } else {
                        items.push(item("preview", "See what changes, then install", "download", "Nothing is installed yet."));
                    }
                }
                items.push(item("check", "Look again", "refresh", ""));
                items.extend(listed.iter().map(|line| {
                    let (name, more) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
                    item("", name, "package", more.trim())
                }));
                let title = if items.len() == 1 { "Everything is up to date" } else { "Software updates" };
                self.machine_pick("update", title, items, "install");
            }
            ("update", "check") => {
                (self.machine_now.counted, self.machine_now.at) = (None, None);
                self.machine_say("Looking for updates…");
            }
            ("update", "preview") => {
                self.machine_say("Working out what changes…");
                self.work(
                    || {
                        let family = Family::here();
                        // It ends as if it failed, as nobody said yes.
                        let script = format!("{} 2>/dev/null; true", family.preview());
                        family.plan(&exec(&args(&["sh", "-c", &script]), None, 90).unwrap_or_default())
                    },
                    Self::offer_updates,
                );
            }
            ("update", "install") => self.install_updates(),
            _ => (),
        }
    }

    fn offer_printers(&mut self, found: Vec<Found>) {
        let title = if found.is_empty() {
            "None found. Type its address"
        } else {
            "Add a printer, or type its address"
        };
        let items = found
            .iter()
            .map(|f| item(&f.uri, &f.name, "printer", &f.uri))
            .collect();
        self.machine_ask(Ask::Search {
            title: title.into(),
            items,
            chosen: String::new(),
            free: true,
            pick: Rc::new(move |uri| {
                match found.iter().find(|f| f.uri == uri).cloned().or_else(|| Found::typed(uri)) {
                    Some(printer) => Act::Printer(printer.uri, printer.name, printer.model),
                    None => Act::Fail("This is not an address of a printer.".into()),
                }
            }),
        });
    }

    /// Adds a printer: by itself where it can say what it is, or else with a driver to choose.
    pub fn add_printer(&mut self, uri: String, name: String, model: String, driver: &str) {
        let found = Found { uri, name, model };
        let taken = self.machine_now.now.printers.clone();
        let driver = if found.driverless() { "everywhere" } else { driver };
        if !driver.is_empty() {
            self.machine_say("Setting up the printer…");
            let driver = driver.to_owned();
            return self.machine_work("Printers", move || found.add(&driver, &taken));
        }
        self.machine_say("Looking for drivers…");
        self.work(
            || cups(&["lpinfo", "-m"], 60),
            move |shell, done| {
                let text = match done {
                    Ok(text) => text,
                    Err(error) => return shell.notify("Printers".into(), error),
                };
                let words: Vec<_> = found.model.to_lowercase().split_whitespace().map(str::to_owned).collect();
                let mut items: Vec<_> = text
                    .lines()
                    .filter_map(|l| l.split_once(' '))
                    .map(|(id, name)| Item::new(id, name))
                    .collect();
                // The likeliest first.
                items.sort_by_cached_key(|i| {
                    let label = i.label.to_lowercase();
                    std::cmp::Reverse(words.iter().filter(|w| label.contains(w.as_str())).count())
                });
                shell.machine_ask(Ask::search(
                    &format!("Driver for {}", found.name),
                    items,
                    "",
                    Rc::new(move |driver| {
                        Act::Driver(found.uri.clone(), found.name.clone(), driver.into())
                    }),
                ));
            },
        );
    }

    /// Takes what was filled in, or tells what is wrong with it.
    pub fn machine_form(&mut self, act: &str, values: &[String]) -> Result<(), String> {
        let (act, kind) = act.split_once(' ').unwrap_or((act, ""));
        let same = |a: &str, b: &str| {
            if a.is_empty() {
                Err("Type a password.".to_owned())
            } else if a != b {
                Err("The two new passwords are not the same.".to_owned())
            } else {
                Ok(())
            }
        };
        // These would end the field of the account list it is kept in.
        let named = |name: &str| {
            if name.contains([':', ',']) {
                Err("A name cannot have a colon or a comma.".to_owned())
            } else {
                Ok(())
            }
        };
        match (act, values) {
            ("clock", [date, time]) => {
                let at = moment(date, time).ok_or("Write them like 2026-12-31 and 18:30 or 6:30pm.")?;
                let automatic = self.machine_now.now.automatic;
                self.machine_work("Clock", move || set_clock(at, automatic));
            }
            ("name", [name]) => {
                let (name, login) = (name.trim().to_owned(), self.machine_now.now.login.clone());
                named(&name)?;
                self.machine_work("Accounts", move || {
                    exec(&args(&["pkexec", "usermod", "-c", &name, "--", &login]), None, PATIENT)
                        .map(|_| String::new())
                });
            }
            ("password", [old, new, again]) => {
                same(new, again)?;
                let input = format!("{old}\n{new}\n{new}\n");
                self.machine_work("Your password", move || {
                    exec(&args(&["sh", "-c", PASSWD]), Some(&input), 60)
                        .map(|_| "Your password was changed.".into())
                });
            }
            ("add-user", [name, login, new, again]) => {
                named(name)?;
                if !login_ok(login) {
                    return Err("The name to log in with needs small letters, digits, - and _ only, and starts with a letter.".into());
                }
                same(new, again)?;
                let group = if kind == "admin" {
                    admins().ok_or("This system has no group of administrators.")?
                } else {
                    ""
                };
                let words = args(&["pkexec", "sh", "-c", ADD_USER, "sh", login, name.trim(), group]);
                let (input, login) = (format!("{new}\n"), login.clone());
                self.machine_work("Accounts", move || {
                    exec(&words, Some(&input), PATIENT).map(|_| format!("{login} can log in now."))
                });
            }
            _ => return Err("Something is missing.".into()),
        }
        Ok(())
    }

    /// Installs every update beside the shell. It goes on when the shell ends, as nothing is worse than half of one.
    /// Shows everything that would change, with the button that does it.
    fn offer_updates(&mut self, plan: Option<Vec<Step>>) {
        self.machine_say("");
        let updates = &self.machine_now.now.updates;
        let gone = plan.iter().flatten().filter(|s| s.kind == Kind::Removed).count();
        let note = match (&plan, gone) {
            (None, _) => "What is removed could not be worked out, so this is only the list of updates.".into(),
            (_, 0) => "Nothing is removed. This can take a while, and you can keep working.".into(),
            (_, 1) => "1 package is removed. It is at the top of the list.".into(),
            (_, n) => format!("{n} packages are removed. They are at the top of the list."),
        };
        let mut items = vec![item("install", "Install all of this", "download", &note)];
        match &plan {
            Some(steps) => items.extend(steps.iter().map(Step::item)),
            None => items.extend(updates[0].iter().flatten().map(|l| item("", l, "package", ""))),
        }
        items.extend(updates[1].iter().flatten().map(|l| item("", l, "package", "Flatpak app")));
        self.machine_pick("update", "This will change", items, "install");
    }

    fn install_updates(&mut self) {
        if self.machine_now.updating {
            return;
        }
        let script = format!(
            "{} && if command -v flatpak >/dev/null; then flatpak update -y --noninteractive; fi",
            Family::here().update()
        );
        let start = || -> super::Result<std::process::Child> {
            let path = log_file().ok_or("no folder for the log")?;
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder)?;
            }
            let log = std::fs::File::create(path)?;
            Ok(Command::new("setsid")
                .args([
                    "-w",
                    "systemd-inhibit",
                    "--what=shutdown:sleep",
                    "--who=Rougarou",
                    "--why=Updates are being installed",
                    "--mode=block",
                    "sh",
                    "-c",
                    &script,
                ])
                .env("LC_ALL", "C.UTF-8")
                .stdin(Stdio::null())
                .stdout(log.try_clone()?)
                .stderr(log)
                .spawn()?)
        };
        match start() {
            Ok(mut child) => {
                self.machine_now.updating = true;
                self.machine_say("The updates are being installed. You can keep working.");
                self.work(
                    move || child.wait().is_ok_and(|s| s.success()),
                    |shell, fine| shell.updates_done(fine),
                );
            }
            Err(error) => self.notify("Updates".into(), error.to_string()),
        }
    }

    fn updates_done(&mut self, fine: bool) {
        self.machine_now.updating = false;
        (self.machine_now.counted, self.machine_now.at) = (None, None);
        let mut now = self.machine_now.now.clone();
        now.progress = None;
        self.machine_changed(now);
        self.machine_say("");
        let last = log_tail();
        if fine {
            self.notify(
                "Everything is up to date".into(),
                "Restart the computer when it suits you, so that all of it is used.".into(),
            );
        } else if !self.auth.refused() {
            let file = log_file().unwrap_or_default();
            if last.iter().any(|l| l.contains("Importing OpenPGP key")) {
                return self.notify(
                    "The updates were not installed".into(),
                    "A package source has a new signing key. Run \"sudo dnf upgrade\" in a terminal to see it and decide whether to trust it.".into(),
                );
            }
            self.notify(
                "The updates were not installed".into(),
                format!("{} All of it is in {}.", last.first().map_or("", |l| l), file.display()),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_distribution_updates_with_its_own_tools() {
        for (release, family) in [
            ("ID=fedora", Family::Fedora),
            ("ID=nobara\nID_LIKE=\"rhel centos fedora\"", Family::Fedora),
            ("NAME=x\nID=cachyos\nID_LIKE=arch", Family::Arch),
            ("ID=linuxmint\nID_LIKE=\"ubuntu debian\"", Family::Debian),
            (
                "ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"",
                Family::Tumbleweed,
            ),
            (
                "ID=\"opensuse-leap\"\nID_LIKE=\"suse opensuse\"",
                Family::Suse,
            ),
            ("ID=nixos", Family::Other),
        ] {
            assert_eq!(Family::parse(release, false), family, "{release}");
        }
        assert_eq!(Family::parse("ID=fedora", true), Family::Image);
    }

    #[test]
    fn removals_come_first_in_what_an_update_changes() {
        let dnf = "Updating and loading repositories:\nRepositories loaded.\nPackage     Arch   Version         Repository      Size\nUpgrading:\n mesa       x86_64 0:26.1-1.fc45   updates       1.7 MiB\n   replacing mesa x86_64 0:26.0-1.fc45 updates 1.7 MiB\n   replacing mesa-old x86_64 0:25.0-1.fc45 updates 1.7 MiB\nRemoving unused dependencies:\n rocm-smi   x86_64 0:7.2.1-4.fc45  fedora       2.7 MiB\nInstalling dependencies:\n hwloc-libs x86_64 0:2.16.0-1.fc45 updates      2.9 MiB\n\nTransaction Summary:\n Installing:         2 packages\n";
        let told = |family: Family, text: &str| {
            family.plan(text).map(|steps| {
                steps.into_iter().map(|s| (s.kind, s.name, s.version)).collect::<Vec<_>>()
            })
        };
        let step = |kind, name: &str, version: &str| (kind, name.to_owned(), version.to_owned());
        assert_eq!(
            told(Family::Fedora, dnf).unwrap(),
            [
                step(Kind::Removed, "mesa-old", ""),
                step(Kind::Removed, "rocm-smi", "7.2.1-4.fc45"),
                step(Kind::Added, "hwloc-libs", "2.16.0-1.fc45"),
                step(Kind::Updated, "mesa", "26.1-1.fc45"),
            ]
        );
        let apt = "Remv old [1.0]\nInst vim [2:9.0] (2:9.1 Debian:12 [amd64])\nInst new (1.2 Debian:12 [amd64])\n1 upgraded, 1 newly installed, 1 to remove and 0 not upgraded.\n";
        assert_eq!(
            told(Family::Debian, apt).unwrap(),
            [
                step(Kind::Removed, "old", ""),
                step(Kind::Added, "new", "1.2"),
                step(Kind::Updated, "vim", "2:9.1"),
            ]
        );
        assert_eq!(told(Family::Fedora, "Nothing to do."), Some(vec![]));
        // A tool that failed is not one that changes nothing.
        assert_eq!(told(Family::Fedora, ""), None);
        assert_eq!(told(Family::Debian, ""), None);
    }

    #[test]
    fn people_and_updates_are_told_in_words() {
        let passwd = "root:x:0:0:Super User:/root:/bin/bash\nkim:x:1000:1000:Kim Doe,,,:/home/kim:/bin/bash\nsam:x:1001:1001::/home/sam:/bin/bash\nsvc:x:1002:1002::/:/usr/sbin/nologin\nbroken";
        assert_eq!(
            people(passwd, 1000),
            ("kim".into(), "Kim Doe".into(), vec!["sam".into()])
        );
        let note = |updates| {
            Machine {
                updates,
                ..Default::default()
            }
            .note("update")
        };
        let is = |note: Option<String>, end: &str| {
            assert!(note.is_some_and(|n| n.starts_with("This is Rougarou 0") && n.ends_with(end)), "{end}");
        };
        is(note([None, None]), ".");
        let some = |n: usize| Some(vec![String::new(); n]);
        is(note([some(0), None]), ". Everything is up to date.");
        is(note([some(1), some(2)]), ". 1 package and 2 Flatpak apps can be updated.");
    }

    #[test]
    fn printers_are_found_named_and_told_apart() {
        let found = Found::list(
            "Device: uri = ipp\n        class = network\nDevice: uri = usb://HP/Laser%201\n        class = direct\n        info = HP Laser 1\n        make-and-model = HP Laser\nDevice: uri = cups-brf:/\n        class = file\nDevice: uri = dnssd://Office._ipp._tcp.local/?uuid=1\n        class = network\n        info = Büro (2. Stock)\n        make-and-model = Unknown\n",
        );
        assert_eq!(
            found.iter().map(|f| (f.name.as_str(), f.driverless())).collect::<Vec<_>>(),
            [("Büro (2. Stock)", true), ("HP Laser 1", false)]
        );
        assert_eq!(found[0].queue(&[]), "B_ro_2_Stock");
        assert_eq!(found[1].queue(&["hp_laser_1".into()]), "HP_Laser_1_2");
        assert_eq!(Found::typed(" 10.0.0.7 ").unwrap().uri, "ipp://10.0.0.7/ipp/print");
        assert_eq!(Found::typed("socket://p.lan:9100").unwrap().name, "p.lan:9100");
        for bad in ["", "-x", "a b"] {
            assert!(Found::typed(bad).is_none(), "{bad}");
        }
        assert_eq!(
            option("PageSize/Media Size: Letter *A4 Custom.WIDTHxHEIGHT"),
            Some(("PageSize".into(), "Media Size".into(), vec!["Letter".into(), "A4".into()], "A4".into()))
        );
        assert_eq!(option("Only/One: *Way"), None);
    }

    #[test]
    fn wrong_dates_and_logins_are_refused() {
        let at = moment("2026-12-31", "18:30").unwrap();
        assert_eq!(crate::style::date("%F %R", at), "2026-12-31 18:30");
        assert_eq!(moment("2026-12-31", "6:30 pm"), Some(at));
        assert_eq!(moment("2026-12-31", "18:30:05"), Some(at + 5));
        for (date, time) in [
            ("2026-02-31", "10:00"),
            ("2026-13-01", "10:00"),
            ("31.12.2026", "10:00"),
            ("2026-12-31", "24:00"),
            ("2026-12-31", ""),
        ] {
            assert!(moment(date, time).is_none(), "{date} {time}");
        }
        assert!(login_ok("kim_2") && !login_ok("Kim") && !login_ok("") && !login_ok("-r") && !login_ok("a:b"));
    }
}
