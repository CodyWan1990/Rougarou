use super::*;
use bus::*;
use std::{ffi::{CStr, CString, c_char}, ptr, sync::mpsc};

const NAME: &CStr = c"org.freedesktop.Notifications";
const PATH: &CStr = c"/org/freedesktop/Notifications";

struct Notice {
    id: u32,
    app: String,
    icon: String,
    title: String,
    body: String,
    action: Option<CString>,
    buttons: Vec<(CString,String)>,
    timeout: Option<Duration>,
}

enum Incoming { Show(Notice), Close(u32) }
enum Reply { Closed(u32,u32), Invoke(u32,CString) }

fn timeout(ms: i32) -> Option<Duration> {
    match ms {
        0 => None,
        n if n < 0 => Some(Duration::from_secs(5)),
        n => Some(Duration::from_millis(n as u64)),
    }
}

fn read_notice(msg: Ptr, next: &mut u32) -> Option<Notice> {
    let (mut app,mut icon,mut title,mut body): (Str,Str,Str,Str) = (ptr::null(),ptr::null(),ptr::null(),ptr::null());
    let mut id = 0u32;
    let mut ms = 0i32;
    let mut action = None;
    let mut buttons = vec![];
    unsafe {
        if sd_bus_message_read(msg,c"susss".as_ptr(),&mut app,&mut id,&mut icon,&mut title,&mut body) <= 0 ||
            sd_bus_message_enter_container(msg,b'a' as c_char,c"s".as_ptr()) <= 0 { return None; }
        loop {
            let (mut key,mut label): (Str,Str) = (ptr::null(),ptr::null());
            match sd_bus_message_read(msg,c"ss".as_ptr(),&mut key,&mut label) {
                0 => break,
                n if n < 0 => return None,
                _ => {
                    let key = CStr::from_ptr(key);
                    if key.to_bytes().len() > 1024 { continue; }
                    if key == c"default" { action = Some(key.to_owned()); }
                    else if buttons.len()<3 {
                        buttons.push((key.to_owned(),CStr::from_ptr(label).to_string_lossy().chars().take(60).collect()));
                    }
                }
            }
        }
        if sd_bus_message_exit_container(msg) < 0 || sd_bus_message_skip(msg,c"a{sv}".as_ptr()) <= 0 ||
            sd_bus_message_read(msg,c"i".as_ptr(),&mut ms) <= 0 { return None; }
        if id == 0 { *next = next.wrapping_add(1).max(1); id = *next; }
        let short = |s: Str| CStr::from_ptr(s).to_string_lossy().chars().take(1024).collect::<String>();
        let (name, icon) = (short(app), short(icon));
        let title = CStr::from_ptr(title);
        let title = if title.is_empty() { CStr::from_ptr(app) } else { title };
        Some(Notice { id, app: name, icon, title: title.to_string_lossy().chars().take(256).collect(),
            body: CStr::from_ptr(body).to_string_lossy().chars().take(2048).collect(), action, buttons, timeout:timeout(ms) })
    }
}

fn receive(msg: Ptr, next: &mut u32, tx: &mpsc::SyncSender<Incoming>) {
    unsafe {
        let path = sd_bus_message_get_path(msg);
        if path.is_null() || CStr::from_ptr(path) != PATH { return; }
        let called = |member: &CStr| sd_bus_message_is_method_call(msg,NAME.as_ptr(),member.as_ptr()) > 0;
        if sd_bus_message_is_method_call(msg,c"org.freedesktop.DBus.Introspectable".as_ptr(),c"Introspect".as_ptr())>0 {
            let xml = c"<node><interface name='org.freedesktop.Notifications'>
<method name='GetCapabilities'><arg type='as' direction='out'/></method>
<method name='GetServerInformation'><arg type='s' direction='out'/><arg type='s' direction='out'/><arg type='s' direction='out'/><arg type='s' direction='out'/></method>
<method name='Notify'><arg type='s'/><arg type='u'/><arg type='s'/><arg type='s'/><arg type='s'/><arg type='as'/><arg type='a{sv}'/><arg type='i'/><arg type='u' direction='out'/></method>
<method name='CloseNotification'><arg type='u'/></method>
<signal name='NotificationClosed'><arg type='u'/><arg type='u'/></signal>
<signal name='ActionInvoked'><arg type='u'/><arg type='s'/></signal>
</interface></node>";
            sd_bus_reply_method_return(msg,c"s".as_ptr(),xml.as_ptr());
        } else if called(c"GetCapabilities") {
            sd_bus_reply_method_return(msg,c"as".as_ptr(),2i32,c"body".as_ptr(),c"actions".as_ptr());
        } else if called(c"GetServerInformation") {
            sd_bus_reply_method_return(msg,c"ssss".as_ptr(),c"paw-MAX".as_ptr(),c"Paw".as_ptr(),c"1.1.0".as_ptr(),c"1.2".as_ptr());
        } else if called(c"Notify") {
            if let Some(notice) = read_notice(msg,next) {
                let id = notice.id;
                if tx.try_send(Incoming::Show(notice)).is_ok() {
                    sd_bus_reply_method_return(msg,c"u".as_ptr(),id);
                    return;
                }
            }
            sd_bus_reply_method_errorf(msg,c"org.freedesktop.DBus.Error.Failed".as_ptr(),c"Notification unavailable".as_ptr());
        } else if called(c"CloseNotification") {
            let mut id = 0u32;
            if sd_bus_message_read(msg,c"u".as_ptr(),&mut id) > 0 {
                let _ = tx.try_send(Incoming::Close(id));
                sd_bus_reply_method_return(msg,c"".as_ptr());
            } else {
                sd_bus_reply_method_errorf(msg,c"org.freedesktop.DBus.Error.InvalidArgs".as_ptr(),c"Expected notification id".as_ptr());
            }
        }
    }
}

fn serve(tx: mpsc::SyncSender<Incoming>, rx: mpsc::Receiver<Reply>) {
    let Some(bus) = Bus::user() else { return };
    if unsafe { sd_bus_request_name(bus.0,NAME.as_ptr(),0) } < 0 {
        tracing::warn!("Notification service already owned or unavailable");
        return;
    }
    let mut next = 0;
    loop {
        match rx.try_recv() {
            Ok(reply) => unsafe {
                match reply {
                    Reply::Closed(id,reason) => sd_bus_emit_signal(bus.0,PATH.as_ptr(),NAME.as_ptr(),c"NotificationClosed".as_ptr(),c"uu".as_ptr(),id,reason),
                    Reply::Invoke(id,key) => sd_bus_emit_signal(bus.0,PATH.as_ptr(),NAME.as_ptr(),c"ActionInvoked".as_ptr(),c"us".as_ptr(),id,key.as_ptr()),
                };
            }
            Err(mpsc::TryRecvError::Disconnected) => return,
            Err(_) => {}
        }
        let mut msg = ptr::null_mut();
        let progress = unsafe { sd_bus_process(bus.0,&mut msg) };
        if progress < 0 { return; }
        if !msg.is_null() {
            let msg = Message(msg);
            receive(msg.0,&mut next,&tx);
        }
        if progress == 0 && unsafe { sd_bus_wait(bus.0,50000) } < 0 { return; }
    }
}

pub struct Service {
    rx: mpsc::Receiver<Incoming>,
    tx: mpsc::Sender<Reply>,
    active: Option<Notice>,
}

impl Service {
    pub fn start(enabled: bool) -> Option<Self> {
        if !enabled || std::env::var_os("PAW_MAX_DIRECT").as_deref() != Some(std::ffi::OsStr::new("1")) { return None; }
        let (send,rx) = mpsc::sync_channel(64);
        let (tx,recv) = mpsc::channel();
        std::thread::spawn(move || serve(send,recv));
        Some(Self { rx,tx,active:None })
    }

    pub fn close(&mut self, reason:u32) {
        if let Some(n) = self.active.take() { let _ = self.tx.send(Reply::Closed(n.id,reason)); }
    }
}

impl Shell {
    pub fn invoke_notice(&mut self,index:Option<usize>) -> bool {
        let Some(service) = &self.notifications else { return false };
        let Some(n) = &service.active else { return false };
        let key = match index {
            None => n.action.as_ref(),
            Some(i) => n.buttons.get(i).map(|b|&b.0),
        };
        let Some(key) = key else {return false};
        let _ = service.tx.send(Reply::Invoke(n.id,key.clone()));
        self.dismiss();
        true
    }

    pub fn poll_notifications(&mut self) {
        for _ in 0..8 {
            let Some(service) = &mut self.notifications else { break };
            let Ok(event) = service.rx.try_recv() else { break };
            match event {
                Incoming::Close(id) => if service.active.as_ref().is_some_and(|n| n.id == id) {
                    service.close(3);
                    self.dismiss();
                },
                Incoming::Show(n) => {
                    if service.active.as_ref().is_some_and(|old| old.id == n.id) {
                        service.active = None;
                        self.status.history.retain(|h| h.id != Some(n.id));
                        self.status.unread = self.status.unread.saturating_sub(1);
                    }
                    self.notify(n.title.clone(),n.body.clone());
                    if let Some(note) = self.status.history.front_mut() {
                        if !n.app.is_empty() { note.app = n.app.clone(); }
                        note.icon = n.icon.clone();
                        note.id = self.toast.is_some().then_some(n.id);
                        note.buttons = n.buttons.iter().map(|b| b.1.clone()).collect();
                    }
                    if self.toast.is_some() && !n.buttons.is_empty() {
                        self.status.actions=n.buttons.iter().map(|(_,label)|label.clone()).collect();
                        if let Some(surface)=self.surfaces.iter().find(|s|s.kind==Kind::Toast) {
                            surface.layer.set_size(340,124);
                            surface.layer.commit();
                        }
                    }
                    if let Some(s) = &mut self.notifications {
                        s.active = Some(n);
                        if self.toast.is_none() { s.close(1); }
                    }
                }
            }
        }
        let timeout = self.notifications.as_ref().and_then(|s|s.active.as_ref())
            .map_or(Some(Duration::from_secs(5)), |n|n.timeout);
        if let (Some(delay),Some((_,_,start))) = (timeout,&self.toast) && start.elapsed() >= delay {
            if let Some(s) = &mut self.notifications { s.close(1); }
            self.dismiss();
        }
    }
}

#[test]
fn persistent_and_server_selected_timeouts() {
    assert_eq!(timeout(0),None);
    assert_eq!(timeout(-1),Some(Duration::from_secs(5)));
    assert_eq!(timeout(400),Some(Duration::from_millis(400)));
}
