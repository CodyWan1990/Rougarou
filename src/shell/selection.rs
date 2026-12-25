use super::*;
use std::sync::Arc;

use wayland_client::{
    Dispatch,
    protocol::{
        wl_data_device::{self, WlDataDevice},
        wl_data_device_manager::WlDataDeviceManager,
        wl_data_offer::WlDataOffer,
        wl_data_source::{self, WlDataSource},
    },
};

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
        Self {
            manager: globals.bind(qh, 1..=3, ()).ok(),
            ..Self::default()
        }
    }
}

impl Shell {
    pub fn copy_selection(&mut self, text: String) -> Result<()> {
        let manager = self
            .clipboard
            .manager
            .as_ref()
            .ok_or("No clipboard manager")?;
        let seat = self.seats.seats().next().ok_or("No input seat")?;
        let serial = self
            .clipboard
            .serial
            .take()
            .ok_or("Select a result with the keyboard or mouse")?;
        let device = self
            .clipboard
            .device
            .get_or_insert_with(|| manager.get_data_device(&seat, &self.qh, ()));
        let source = manager.create_data_source(&self.qh, Arc::new(text));
        for mime in ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"] {
            source.offer(mime.into());
        }
        device.set_selection(Some(&source), serial);
        Ok(())
    }
}

impl Dispatch<WlDataDevice, ()> for Shell {
    wayland_client::event_created_child!(Shell, WlDataDevice, [0 => (WlDataOffer, ())]);
    fn event(
        _: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::Selection { id: Some(offer) }
            | wl_data_device::Event::Enter {
                id: Some(offer), ..
            } => offer.destroy(),
            _ => {}
        }
    }
}

impl Dispatch<WlDataSource, Arc<String>> for Shell {
    fn event(
        _: &mut Self,
        source: &WlDataSource,
        event: wl_data_source::Event,
        text: &Arc<String>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { fd, .. } => {
                if Arc::strong_count(text) > 4 {
                    return;
                }
                let text = text.clone();
                std::thread::spawn(move || {
                    let _ = std::fs::File::from(fd).write_all(text.as_bytes());
                });
            }
            wl_data_source::Event::Cancelled => source.destroy(),
            _ => {}
        }
    }
}
