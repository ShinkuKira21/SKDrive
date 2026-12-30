//! Desktop notifications, sent straight to the desktop's notification service.
use crate::{batch::Text, window};
use skdrive_engine::keep::Note;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, sync::mpsc::Sender, thread};
use zbus::{
    blocking::{fdo::DBusProxy, Connection, MessageIterator},
    message::Type,
    zvariant::Value,
    MatchRule,
};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const LOW: u8 = 0;
const NORMAL: u8 = 1;
/// The notification service's reason for "the user dismissed it".
const DISMISSED: u32 = 2;
/// The button that opens the window. Every app sees every press, so the name must be SKDrive's own.
const OPEN: &str = "skdrive-open";

/// What can wake the main loop early.
pub enum Event {
    Dismissed(u32),
    /// The button on a notification was pressed.
    Open,
    /// The panel's Clear: empty the list of what ended up to this time.
    Clear(u64),
    /// The panel cancelled these downloads. Each is a drive and a path.
    StopDownloads(Vec<(String, String)>),
    /// A cancelled upload is over. Without an error, the file is off the drive and a copy is there.
    TakenBack { drive: String, path: String, saved: std::io::Result<std::path::PathBuf> },
    /// The service is being stopped.
    Stop,
    /// Something happened to a kept copy that a person should know.
    Kept(Note),
    /// Exit was chosen in the icon's menu.
    Exit,
    /// The desktop session's message bus has gone.
    Lost,
}

/// A notification that is showing. Its number means something only to the service that gave it, so
/// after a restart of the PC the same number could belong to another app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    id: u32,
    service: String,
}

impl Shown {
    pub fn is(&self, id: u32) -> bool {
        self.id == id
    }
}

pub struct Desktop {
    bus: Connection,
}

impl Desktop {
    pub fn connect(events: Sender<Event>) -> zbus::Result<Self> {
        let bus = Connection::session()?;
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .interface(SERVICE)?
            .path(PATH)?
            .build();
        let signals = MessageIterator::for_match_rule(rule, &bus, None)?;
        thread::spawn(move || {
            for message in signals.flatten() {
                let (header, body) = (message.header(), message.body());
                let event = match header.member().map(|m| m.as_str()) {
                    Some("NotificationClosed") => match body.deserialize::<(u32, u32)>() {
                        Ok((id, DISMISSED)) => Event::Dismissed(id),
                        _ => continue,
                    },
                    Some("ActionInvoked") => match body.deserialize::<(u32, &str)>() {
                        Ok((_, OPEN)) => Event::Open,
                        _ => continue,
                    },
                    _ => continue,
                };
                let _ = events.send(event);
            }
            let _ = events.send(Event::Lost);
        });
        Ok(Self { bus })
    }

    fn service(&self) -> zbus::Result<String> {
        let owner = DBusProxy::new(&self.bus)?.get_name_owner(SERVICE.try_into()?)?;
        let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default();
        Ok(format!("{} {owner}", boot.trim()))
    }

    fn send(&self, text: &Text, replaces: u32, icon: &str, urgency: u8, stays: bool, actions: &[&str]) -> zbus::Result<u32> {
        let hints = HashMap::from([
            ("urgency", Value::from(urgency)),
            ("resident", Value::from(stays)),
            ("desktop-entry", Value::from("skdrive")),
        ]);
        let args = ("SKDrive", replaces, icon, &text.title, &text.body, actions, hints, -1i32);
        self.bus.call_method(Some(SERVICE), PATH, Some(SERVICE), "Notify", &args)?.body().deserialize()
    }

    /// Shows progress, updating `old` in place. GNOME shows the banner again each time a
    /// notification changes, unless its urgency is low.
    pub fn progress(&self, text: &Text, old: Option<&Shown>) -> zbus::Result<Shown> {
        let service = self.service()?;
        let replaces = old.filter(|o| o.service == service).map_or(0, |o| o.id);
        let id = self.send(text, replaces, "send-to-symbolic", LOW, true, &[])?;
        Ok(Shown { id, service })
    }

    /// A new notification, with a banner, and a button if there is a window to open.
    pub fn announce(&self, text: &Text, icon: &str) -> zbus::Result<()> {
        let actions: &[&str] = if window::installed().is_some() { &[OPEN, "Open SKDrive"] } else { &[] };
        self.send(text, 0, icon, NORMAL, false, actions).map(drop)
    }

    /// Asks SKDrive's window to close. It isn't started if it is closed, and may refuse while it is busy.
    pub fn close_window(&self) {
        const NAME: &str = "io.github.shinkukira21.SKDrive";
        let bus = DBusProxy::new(&self.bus);
        let name = NAME.try_into().map_err(zbus::Error::from);
        if bus.and_then(|b| Ok(b.name_has_owner(name?)?)).unwrap_or(false) {
            if let Err(e) = self.bus.call_method(Some(NAME), "/io/github/shinkukira21/SKDrive", Some(NAME), "Quit", &()) {
                eprintln!("the window didn't close: {e}");
            }
        }
    }

    pub fn close(&self, shown: &Shown) -> zbus::Result<()> {
        if self.service()? == shown.service {
            self.bus.call_method(Some(SERVICE), PATH, Some(SERVICE), "CloseNotification", &shown.id)?;
        }
        Ok(())
    }
}
