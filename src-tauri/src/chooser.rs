//! Shows the system's own app and folder choosers, through the desktop portal. The desktop lists
//! the apps and starts the one picked, so SKDrive never has to know what is installed.
use crate::files::Trouble;
use rustix::fs::{access, open, Access, Mode, OFlags};
use std::{
    collections::HashMap,
    ffi::OsString,
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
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
    let options = HashMap::from([("ask", Value::from(true)), ("writable", Value::from(writable))]);
    let (code, _) = request("org.freedesktop.portal.OpenURI", options, |portal, options| portal.call("OpenFile", &("", Fd::from(file), options)))?;
    let _ = shown.send(code <= CLOSED);
    Ok(())
}

/// Lets the person pick a folder. `None` means they closed the list. Waits as long as they take.
pub fn pick_folder(title: &str) -> Result<Option<PathBuf>, Trouble> {
    let options = HashMap::from([("directory", Value::from(true))]);
    let (code, mut results) = request("org.freedesktop.portal.FileChooser", options, |portal, options| portal.call("OpenFile", &("", title, options)))
        .map_err(|_| Trouble::NoFolders)?;
    if code == CLOSED {
        return Ok(None);
    }
    let picked = results.remove("uris").and_then(|v| Vec::<String>::try_from(v).ok());
    picked.and_then(|uris| from_uri(uris.first()?)).map(Some).ok_or(Trouble::NoFolders)
}

fn from_uri(uri: &str) -> Option<PathBuf> {
    let (mut out, mut rest) = (vec![], uri.strip_prefix("file://")?.as_bytes());
    while let [first, more @ ..] = rest {
        rest = more;
        out.push(if *first == b'%' {
            let code = more.get(..2)?;
            rest = &more[2..];
            u8::from_str_radix(std::str::from_utf8(code).ok()?, 16).ok()?
        } else {
            *first
        });
    }
    let path = PathBuf::from(OsString::from_vec(out));
    path.is_absolute().then_some(path)
}

/// Asks the desktop portal for something and waits for the person's answer.
fn request(
    interface: &'static str,
    mut options: HashMap<&'static str, Value<'static>>,
    call: impl FnOnce(&Proxy, HashMap<&'static str, Value<'static>>) -> zbus::Result<OwnedObjectPath>,
) -> zbus::Result<(u32, HashMap<String, OwnedValue>)> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let bus = Connection::session()?;
    let token = format!("skdrive{}", COUNT.fetch_add(1, Ordering::Relaxed));
    let me = bus.unique_name().map_or_else(String::new, |n| n.trim_start_matches(':').replace('.', "_"));
    // Listening starts before asking, so a quick answer isn't missed.
    let request = Proxy::new(&bus, PORTAL, format!("/org/freedesktop/portal/desktop/request/{me}/{token}"), "org.freedesktop.portal.Request")?;
    let mut answers = request.receive_signal("Response")?;
    options.insert("handle_token", Value::from(token));
    call(&Proxy::new(&bus, PORTAL, "/org/freedesktop/portal/desktop", interface)?, options)?;
    let answer = answers.next().ok_or_else(|| zbus::Error::Failure("the desktop went away".into()))?;
    answer.body().deserialize()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_folder_addresses() {
        assert_eq!(from_uri("file:///home/a%20b/%C3%A9"), Some("/home/a b/é".into()));
        for bad in ["http://x/y", "file://", "file:///x%2", "file:///x%zz"] {
            assert_eq!(from_uri(bad), None, "{bad}");
        }
    }
}
