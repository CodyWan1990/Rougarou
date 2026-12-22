use super::*;
use std::sync::Arc;

pub enum Offer {
    Text(String),
    Image(wallpaper::Image),
}

impl Offer {
    fn send(&self, file:&mut std::fs::File) -> std::io::Result<()> {
        match self {
            Self::Text(s) => file.write_all(s.as_bytes()),
            Self::Image(img) => {
                use std::os::fd::FromRawFd;
                let fd = unsafe { libc::memfd_create(c"paw-selection".as_ptr(),libc::MFD_CLOEXEC) };
                if fd < 0 { return Err(std::io::Error::last_os_error()); }
                let mut mem = unsafe { std::fs::File::from_raw_fd(fd) };
                draw::write_png(&mem,img.w,img.h,&mut img.pixels.clone())?;
                std::io::Seek::rewind(&mut mem)?;
                std::io::copy(&mut mem,file)?;
                Ok(())
            }
        }
    }
}
use wayland_client::{Dispatch, protocol::{
    wl_data_device::{self, WlDataDevice}, wl_data_device_manager::WlDataDeviceManager,
    wl_data_offer::WlDataOffer, wl_data_source::{self, WlDataSource},
}};

wayland_client::delegate_noop!(Shell: ignore WlDataDeviceManager);
wayland_client::delegate_noop!(Shell: ignore WlDataOffer);

#[derive(Default)]
pub struct Clipboard {
    pub manager: Option<WlDataDeviceManager>,
    pub serial: Option<u32>,
    device: Option<WlDataDevice>,
}

impl Clipboard {
    pub fn new(globals: &wayland_client::globals::GlobalList, qh: &QueueHandle<Shell>) -> Self {
        Self { manager: globals.bind(qh,1..=3,()).ok(), ..Self::default() }
    }
}

impl Shell {
    pub fn copy_selection(&mut self, offer: Arc<Offer>) -> Result<()> {
        let manager = self.clipboard.manager.as_ref().ok_or("No clipboard manager")?;
        let seat = self.seats.seats().next().ok_or("No input seat")?;
        let serial = self.clipboard.serial.take().ok_or("Select a result with the keyboard or mouse")?;
        let device = self.clipboard.device.get_or_insert_with(|| manager.get_data_device(&seat,&self.qh,()));
        let types: &[&str] = match offer.as_ref() {
            Offer::Text(_) => &["text/plain;charset=utf-8","text/plain","UTF8_STRING"],
            Offer::Image(_) => &["image/png"],
        };
        let source = manager.create_data_source(&self.qh,offer);
        for mime in types { source.offer((*mime).into()); }
        device.set_selection(Some(&source),serial);
        Ok(())
    }
}

impl Dispatch<WlDataDevice,()> for Shell {
    wayland_client::event_created_child!(Shell, WlDataDevice, [0 => (WlDataOffer, ())]);
    fn event(_: &mut Self, _: &WlDataDevice, event: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_device::Event::Selection { id: Some(offer) } |
            wl_data_device::Event::Enter { id: Some(offer), .. } => offer.destroy(),
            _ => {}
        }
    }
}

impl Dispatch<WlDataSource,Arc<Offer>> for Shell {
    fn event(_: &mut Self, source: &WlDataSource, event: wl_data_source::Event, offer: &Arc<Offer>, _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_source::Event::Send { fd,.. } => {
                if Arc::strong_count(offer) > 4 { return; }
                let payload = offer.clone();
                std::thread::spawn(move || { let _ = payload.send(&mut std::fs::File::from(fd)); });
            }
            wl_data_source::Event::Cancelled => source.destroy(),
            _ => {}
        }
    }
}

#[test]
fn selection_encodes_png_in_memory() {
    use std::{io::{Read,Seek},os::fd::FromRawFd};
    let fd = unsafe { libc::memfd_create(c"selection-test".as_ptr(),libc::MFD_CLOEXEC) };
    assert!(fd>=0);
    let mut file = unsafe {std::fs::File::from_raw_fd(fd)};
    let offer = Offer::Image(wallpaper::Image {pixels:vec![0xff112233;6],w:3,h:2});
    offer.send(&mut file).unwrap();
    file.rewind().unwrap();
    let mut data=[0;24];
    file.read_exact(&mut data).unwrap();
    assert_eq!(&data[..8],b"\x89PNG\r\n\x1a\n");
    assert_eq!(&data[16..],&[0,0,0,3,0,0,0,2]);
}
