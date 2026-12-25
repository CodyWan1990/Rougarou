use std::{
    io::Write,
    os::unix::net::UnixStream,
    process::{Command, Stdio},
    thread::{self, JoinHandle},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Radio {
    Wifi,
    Bluetooth,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    Status,
    Toggle,
    Set(bool),
}

pub fn parse(command: &str) -> Option<(Radio, Request)> {
    let (prefix, suffix) = command.trim().split_once('-')?;
    let radio = match prefix {
        "wifi" => Radio::Wifi,
        "bluetooth" => Radio::Bluetooth,
        _ => return None,
    };
    let request = match suffix {
        "status" => Request::Status,
        "toggle" => Request::Toggle,
        "enable" => Request::Set(true),
        "disable" => Request::Set(false),
        _ => return None,
    };
    Some((radio, request))
}

impl Radio {
    pub const ALL: [Self; 2] = [Self::Wifi, Self::Bluetooth];

    pub fn name(self) -> &'static str {
        match self {
            Self::Wifi => "Wi-Fi",
            Self::Bluetooth => "Bluetooth",
        }
    }

    fn command(self, set: Option<bool>) -> Command {
        let power = if set == Some(true) { "on" } else { "off" };
        let mut command = match self {
            Self::Wifi => {
                let mut cmd = Command::new("nmcli");
                cmd.args(["-w", "2", "-t", "radio", "wifi"]);
                if set.is_some() {
                    cmd.arg(power);
                }
                cmd
            }
            Self::Bluetooth => {
                let mut cmd = Command::new("bluetoothctl");
                cmd.args(["--timeout", "2"]);
                if set.is_some() {
                    cmd.args(["power", power]);
                } else {
                    cmd.arg("show");
                }
                cmd
            }
        };
        command
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    fn powered(self, text: &str) -> Option<bool> {
        match self {
            Self::Wifi => match text.trim() {
                "enabled" => Some(true),
                "disabled" => Some(false),
                _ => None,
            },
            Self::Bluetooth => text.lines().find_map(|line| match line.trim() {
                "Powered: yes" => Some(true),
                "Powered: no" => Some(false),
                _ => None,
            }),
        }
    }

    fn run(self, request: Request) -> Result<bool, &'static str> {
        self.apply(request, |set| {
            let output = self
                .command(set)
                .output()
                .map_err(|_| "utility unavailable")?;
            if !output.status.success() {
                return Err("service unavailable or access denied");
            }
            if let Some(value) = set {
                return Ok(value);
            }
            self.powered(&String::from_utf8_lossy(&output.stdout))
                .ok_or("adapter unavailable")
        })
    }

    fn apply(
        self,
        request: Request,
        mut call: impl FnMut(Option<bool>) -> Result<bool, &'static str>,
    ) -> Result<bool, &'static str> {
        let target = match request {
            Request::Status => return call(None),
            Request::Toggle => !call(None)?,
            Request::Set(value) => value,
        };
        call(Some(target))?;
        let current = call(None)?;
        if current != target {
            return Err("power state did not change");
        }
        Ok(current)
    }
}

pub struct Job {
    pub radio: Radio,
    pub request: Request,
    worker: JoinHandle<Result<bool, &'static str>>,
    client: Option<UnixStream>,
}

impl Job {
    pub fn start(radio: Radio, request: Request, mut client: Option<UnixStream>) -> Option<Self> {
        match thread::Builder::new().spawn(move || radio.run(request)) {
            Ok(worker) => Some(Self {
                radio,
                request,
                worker,
                client,
            }),
            Err(error) => {
                if let Some(stream) = &mut client {
                    let _ = writeln!(stream, "error: {error}");
                }
                tracing::warn!(%error, "could not start radio operation");
                None
            }
        }
    }

    pub fn ready(&self) -> bool {
        self.worker.is_finished()
    }

    pub fn finish(self) -> Result<bool, &'static str> {
        let result = self.worker.join().unwrap_or(Err("radio check failed"));
        if let Some(mut stream) = self.client {
            let reply = match result {
                Ok(true) => "on".to_owned(),
                Ok(false) => "off".to_owned(),
                Err(message) => format!("error: {} {message}", self.radio.name()),
            };
            let _ = stream.write_all(reply.as_bytes());
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_reads_only_the_radio_power_field() {
        for radio in Radio::ALL {
            assert_eq!(
                radio.apply(Request::Status, |set| {
                    assert!(set.is_none());
                    Ok(false)
                }),
                Ok(false)
            );
        }
        assert_eq!(Radio::Wifi.powered("enabled\n"), Some(true));
        assert_eq!(Radio::Wifi.powered("disabled\n"), Some(false));
        assert_eq!(
            Radio::Bluetooth.powered("Discoverable: yes\n\tPowered: no\n"),
            Some(false)
        );
        assert_eq!(
            Radio::Bluetooth.powered("No default controller available"),
            None
        );
        assert_eq!(
            parse("bluetooth-enable"),
            Some((Radio::Bluetooth, Request::Set(true)))
        );
        assert!(parse("wifi-toggle --extra").is_none());
        assert!(parse("network-toggle").is_none());
    }

    #[test]
    fn toggle_checks_state_before_and_after_without_touching_devices() {
        let mut calls = Vec::new();
        let mut on = false;
        let result = Radio::Wifi.apply(Request::Toggle, |set| {
            calls.push(set);
            if let Some(value) = set {
                on = value;
            }
            Ok(on)
        });
        assert_eq!(result, Ok(true));
        assert_eq!(calls, [None, Some(true), None]);
        assert!(
            Radio::Bluetooth
                .apply(Request::Set(true), |_| Ok(false))
                .is_err()
        );
        assert!(
            Radio::Wifi
                .apply(Request::Toggle, |set| {
                    assert!(set.is_none());
                    Err("unavailable")
                })
                .is_err()
        );
    }
}
