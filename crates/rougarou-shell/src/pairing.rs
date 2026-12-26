//! Answers what Bluetooth devices ask while they pair: codes to compare, type or allow.
use super::{
    bus::{self, *},
    *,
};
use std::{
    ffi::{CStr, CString},
    ptr,
    sync::mpsc,
};

const AGENT: &CStr = c"org.bluez.Agent1";
const PATH: &CStr = c"/org/rougarou/pairing";
/// Marks the notification that asks.
pub const TAG: &str = "pairing";

/// What the service waits for: the answer's type, or nothing but a yes.
#[derive(Clone, Copy, PartialEq)]
enum Wants {
    Pin,
    Passkey,
    Yes,
}

/// What to show for a call, and what it wants back. Without a second part it wants nothing.
fn question(member: &str, name: &str, code: &str) -> Option<(String, Option<Wants>)> {
    Some(match member {
        "RequestConfirmation" => (
            format!("Does {name} show the code {code}?"),
            Some(Wants::Yes),
        ),
        "RequestAuthorization" => (format!("Let {name} pair with this computer?"), Some(Wants::Yes)),
        "AuthorizeService" => (format!("Let {name} connect?"), Some(Wants::Yes)),
        "RequestPinCode" => (format!("Type the PIN of {name}."), Some(Wants::Pin)),
        "RequestPasskey" => (format!("Type the code {name} shows."), Some(Wants::Passkey)),
        "DisplayPinCode" | "DisplayPasskey" => (
            format!("Type {code} on {name}, then press Enter there."),
            None,
        ),
        _ => return None,
    })
}

fn device_name(path: &str) -> String {
    let words = [
        "call",
        "org.bluez",
        path,
        "org.freedesktop.DBus.Properties",
        "Get",
        "ss",
        "org.bluez.Device1",
        "Alias",
    ];
    bus::busctl(&words, 3)
        .ok()
        .and_then(|v| v["data"][0]["data"].as_str().map(Into::into))
        .unwrap_or_else(|| "the device".into())
}

fn register(bus: &Bus) -> bool {
    // SAFETY: every argument matches its type code and outlives the call.
    unsafe {
        let call = |member: &CStr, types: &CStr, kind: Str| {
            sd_bus_call_method(
                bus.0,
                c"org.bluez".as_ptr(),
                c"/org/bluez".as_ptr(),
                c"org.bluez.AgentManager1".as_ptr(),
                member.as_ptr(),
                ptr::null_mut(),
                ptr::null_mut(),
                types.as_ptr(),
                PATH.as_ptr(),
                kind,
            )
        };
        call(c"RegisterAgent", c"os", c"KeyboardDisplay".as_ptr()) >= 0
            && call(c"RequestDefaultAgent", c"o", ptr::null()) >= 0
    }
}

fn refuse(msg: &Message) {
    // SAFETY: the message is a call that has not been answered yet.
    unsafe {
        sd_bus_reply_method_errorf(
            msg.0,
            c"org.bluez.Error.Rejected".as_ptr(),
            c"Rejected".as_ptr(),
        );
    }
}

#[allow(clippy::needless_return)] // Without it the arms have different types.
fn answer(msg: &Message, wants: Wants, text: Option<String>) {
    let Some(text) = text else { return refuse(msg) };
    // SAFETY: each branch passes the type its code names.
    unsafe {
        match wants {
            Wants::Yes => sd_bus_reply_method_return(msg.0, c"".as_ptr()),
            Wants::Pin => match CString::new(text) {
                Ok(pin) if (1..=16).contains(&pin.as_bytes().len()) => {
                    sd_bus_reply_method_return(msg.0, c"s".as_ptr(), pin.as_ptr())
                }
                _ => return refuse(msg),
            },
            Wants::Passkey => match text.trim().parse::<u32>() {
                Ok(n) if n <= 999_999 => sd_bus_reply_method_return(msg.0, c"u".as_ptr(), n),
                _ => return refuse(msg),
            },
        };
    }
}

fn serve(rx: Inbox<Option<String>>, tx: work::Sender) -> Option<()> {
    let bus = Bus::system()?;
    // SAFETY: as in `register`.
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
            c"type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='org.bluez'"
                .as_ptr(),
        );
    }
    register(&bus);
    let mut waiting: Option<(Message, Wants)> = None;
    loop {
        loop {
            match rx.try_recv() {
                Ok(text) => {
                    if let Some((msg, wants)) = waiting.take() {
                        answer(&msg, wants, text);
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
            return None;
        }
        if !raw.is_null() {
            let msg = Message(raw);
            let member = bus::text(unsafe { sd_bus_message_get_member(msg.0) });
            let ours = unsafe {
                sd_bus_message_is_method_call(msg.0, AGENT.as_ptr(), ptr::null()) > 0
            };
            if member == "NameOwnerChanged" {
                register(&bus);
            } else if ours && matches!(member.as_str(), "Release" | "Cancel") {
                waiting = None;
                unsafe { sd_bus_reply_method_return(msg.0, c"".as_ptr()) };
                tx.send(|shell| shell.unask(TAG));
            } else if ours {
                let device = bus::Value::read(&msg);
                let device = device.as_ref().map_or("", bus::Value::text);
                let code = match bus::Value::read(&msg) {
                    Some(bus::Value::Number(n)) => format!("{n:06}"),
                    Some(bus::Value::Text(s)) => s,
                    _ => String::new(),
                };
                match question(&member, &device_name(device), &code) {
                    Some((body, wants)) => {
                        match wants {
                            // One question at a time: BlueZ gives up on the old one itself.
                            Some(wants) => {
                                if let Some((old, _)) = waiting.replace((msg, wants)) {
                                    refuse(&old);
                                }
                            }
                            None => unsafe {
                                sd_bus_reply_method_return(msg.0, c"".as_ptr());
                            },
                        }
                        tx.send(move |shell| shell.ask_pairing(body, wants));
                    }
                    None => refuse(&msg),
                }
            }
        }
        if progress == 0 && !rx.wait(&bus) {
            return None;
        }
    }
}

pub struct Agent(Outbox<Option<String>>);

impl Agent {
    /// Only for the real session: there is one agent that answers for the whole computer.
    pub fn start(direct: bool, tx: work::Sender) -> Option<Self> {
        if !direct {
            return None;
        }
        let (out, rx) = channel().ok()?;
        std::thread::spawn(move || {
            serve(rx, tx);
            tracing::warn!("Bluetooth codes are not answered any more");
        });
        Some(Self(out))
    }
}

impl Shell {
    fn ask_pairing(&mut self, body: String, wants: Option<Wants>) {
        self.ask(popups::Toast {
            tag: TAG.into(),
            icon: "bluetooth".into(),
            title: "Bluetooth pairing".into(),
            body,
            buttons: match wants {
                Some(Wants::Yes) => {
                    popups::choices(&[("pairing-accept", "Yes"), ("pairing-reject", "No")])
                }
                _ => vec![],
            },
            reply: matches!(wants, Some(Wants::Pin | Wants::Passkey)).then(String::new),
            prompt: "Code".into(),
            timeout: Some(Duration::from_secs(60)),
            ..Default::default()
        });
    }

    /// Tells the device yes, no, or the code that was typed.
    pub fn pairing(&self, answer: Option<String>) {
        if let Some(agent) = &self.pairing {
            agent.0.send(answer);
        }
    }
}

#[test]
fn every_question_names_the_device_and_its_code() {
    let (text, wants) = question("RequestConfirmation", "Buds", "004211").unwrap();
    assert!(text.contains("Buds") && text.contains("004211") && wants == Some(Wants::Yes));
    assert!(question("DisplayPasskey", "Keys", "123456").unwrap().1.is_none());
    assert!(question("Else", "", "").is_none());
}
