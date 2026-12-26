use super::feed::{Bluetooth, Network};
use std::{
    io::Write,
    os::unix::net::UnixStream,
    thread::{self, JoinHandle},
    time::Duration,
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

    fn run(self, request: Request) -> Result<bool, String> {
        if request != Request::Status {
            let trouble = match self {
                Self::Wifi => Network::trouble(),
                Self::Bluetooth => Bluetooth::trouble(),
            };
            if let Some((what, advice)) = trouble {
                return Err(format!("{what}. {advice}"));
            }
        }
        self.apply(request, |set| {
            let read = |set| {
                match self {
                    Self::Wifi => Network::radio(set),
                    Self::Bluetooth => Bluetooth::radio(set),
                }
                .map_err(|error| {
                    // Having no such radio is normal; not being able to switch one is not.
                    if set.is_some() {
                        tracing::warn!(%error, radio = self.name(), "radio request failed");
                    }
                    "The service is unavailable or refused.".to_string()
                })
            };
            let mut now = read(set)?;
            // The services answer before the hardware has followed.
            for _ in 0..20 {
                if set.is_none_or(|set| set == now) {
                    break;
                }
                thread::sleep(Duration::from_millis(100));
                now = read(None)?;
            }
            Ok(now)
        })
    }

    fn apply(
        self,
        request: Request,
        mut call: impl FnMut(Option<bool>) -> Result<bool, String>,
    ) -> Result<bool, String> {
        let target = match request {
            Request::Status => return call(None),
            Request::Toggle => !call(None)?,
            Request::Set(value) => value,
        };
        call(Some(target))?;
        let current = call(None)?;
        if current != target {
            return Err("It did not switch.".into());
        }
        Ok(current)
    }
}

pub struct Job {
    pub radio: Radio,
    pub request: Request,
    worker: JoinHandle<Result<bool, String>>,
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

    pub fn finish(self) -> Result<bool, String> {
        let result = self
            .worker
            .join()
            .unwrap_or_else(|_| Err("The check failed.".into()));
        if let Some(mut stream) = self.client {
            let reply = match &result {
                Ok(true) => "on".to_owned(),
                Ok(false) => "off".to_owned(),
                Err(message) => format!("error: {}: {message}", self.radio.name()),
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
                    Err("unavailable".into())
                })
                .is_err()
        );
    }
}
