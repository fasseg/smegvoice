//! A global event bus from background threads (PipeWire engine, remote control socket,
//! tray icon) into the iced application, exposed as an iced subscription.

use std::sync::{Mutex, OnceLock};

use iced::Subscription;
use iced::futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};

#[derive(Debug, Clone)]
pub enum TrayAction {
    ShowHide,
    Voice(String),
    Bypass(bool),
    Mute(bool),
    Quit,
}

#[derive(Debug, Clone)]
pub enum AppEvent {
    /// Engine state changed (devices, connection, errors).
    Engine,
    /// A remote-control command; send the reply line(s) back on the channel.
    Remote(String, std::sync::mpsc::Sender<String>),
    Tray(TrayAction),
}

type Bus = (UnboundedSender<AppEvent>, Mutex<Option<UnboundedReceiver<AppEvent>>>);

fn bus() -> &'static Bus {
    static BUS: OnceLock<Bus> = OnceLock::new();
    BUS.get_or_init(|| {
        let (tx, rx) = unbounded();
        (tx, Mutex::new(Some(rx)))
    })
}

pub fn send(ev: AppEvent) {
    let _ = bus().0.unbounded_send(ev);
}

/// Takes the receiving end directly (headless mode, no iced runtime).
pub fn take_receiver() -> Option<UnboundedReceiver<AppEvent>> {
    bus().1.lock().unwrap().take()
}

fn stream() -> UnboundedReceiver<AppEvent> {
    // The subscription is created once; if it is ever rebuilt, hand out an inert receiver.
    bus().1.lock().unwrap().take().unwrap_or_else(|| unbounded().1)
}

pub fn subscription() -> Subscription<AppEvent> {
    Subscription::run(stream)
}
