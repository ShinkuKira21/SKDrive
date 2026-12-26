//! Shows the system's own app chooser for a file, through the desktop portal. The desktop lists
//! the apps and starts the one picked, so SKDrive never has to know what is installed.
use crate::files::Trouble;
use rustix::fs::{access, open, Access, Mode, OFlags};
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{channel, Sender},
    },
    thread,
    time::Duration,
};
use zbus::{
    blocking::{Connection, Proxy},
    zvariant::{Fd, OwnedObjectPath, OwnedValue, Value},
};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
/// How long to wait for the chooser to say it can't be shown. It then stays open by itself.
const REFUSED_BY: Duration = Duration::from_secs(1);
/// The portal's answers.
const CLOSED: u32 = 1;

pub fn show(file: &Path) -> Result<(), Trouble> {
    // The desktop refuses a request to write to a file that is read-only.
    let writable = access(file, Access::WRITE_OK).is_ok();
    // Only names the file. It isn't opened, so nothing is read or changed.
    let file = open(file, OFlags::PATH | OFlags::CLOEXEC, Mode::empty()).map_err(std::io::Error::from)?;
    let (to, answer) = channel();
    thread::spawn(move || {
        if ask(file, writable, &to).is_err() {
            let _ = to.send(false);
        }
    });
    if answer.recv_timeout(REFUSED_BY) == Ok(false) { Err(Trouble::NoChooser) } else { Ok(()) }
}

/// Returns once the chooser has been closed: the desktop takes it down if the connection ends.
fn ask(file: std::os::fd::OwnedFd, writable: bool, shown: &Sender<bool>) -> zbus::Result<()> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let bus = Connection::session()?;
    let token = format!("skdrive{}", COUNT.fetch_add(1, Ordering::Relaxed));
    let me = bus.unique_name().map_or_else(String::new, |n| n.trim_start_matches(':').replace('.', "_"));
    // Listening starts before asking, so a quick answer isn't missed.
    let request = Proxy::new(&bus, PORTAL, format!("/org/freedesktop/portal/desktop/request/{me}/{token}"), "org.freedesktop.portal.Request")?;
    let mut answers = request.receive_signal("Response")?;
    let options = HashMap::from([("ask", Value::from(true)), ("writable", Value::from(writable)), ("handle_token", Value::from(token))]);
    let _: OwnedObjectPath = Proxy::new(&bus, PORTAL, "/org/freedesktop/portal/desktop", "org.freedesktop.portal.OpenURI")?
        .call("OpenFile", &("", Fd::from(file), options))?;
    if let Some(answer) = answers.next() {
        let (code, _): (u32, HashMap<String, OwnedValue>) = answer.body().deserialize()?;
        let _ = shown.send(code <= CLOSED);
    }
    Ok(())
}
