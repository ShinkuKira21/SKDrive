//! Stands in for the desktop's app and folder choosers in tests/ui/window.mjs. It writes down each
//! file it is asked about, then answers as if the person had closed the list of apps, or picked
//! the folder it was started with.
use std::{collections::HashMap, fs::OpenOptions, io::Write, os::fd::AsRawFd};
use zbus::{
    blocking::{connection::Builder, Connection},
    interface,
    message::Header,
    zvariant::{OwnedFd, OwnedObjectPath, OwnedValue, Value},
};

struct Chooser(String);

#[interface(name = "org.freedesktop.portal.OpenURI")]
impl Chooser {
    async fn open_file(&self, _window: &str, fd: OwnedFd, options: HashMap<String, OwnedValue>, #[zbus(header)] from: Header<'_>, #[zbus(connection)] bus: &zbus::Connection) -> OwnedObjectPath {
        let file = std::fs::read_link(format!("/proc/self/fd/{}", fd.as_raw_fd())).unwrap();
        let ask = matches!(options.get("ask").map(|v| v.downcast_ref::<bool>()), Some(Ok(true)));
        let mut to = OpenOptions::new().create(true).append(true).open(&self.0).unwrap();
        writeln!(to, "{} ask={ask}", file.display()).unwrap();
        answer(bus, &options, &from, 1, HashMap::new())
    }
}

struct Folders(String);

#[interface(name = "org.freedesktop.portal.FileChooser")]
impl Folders {
    async fn open_file(&self, _window: &str, _title: &str, options: HashMap<String, OwnedValue>, #[zbus(header)] from: Header<'_>, #[zbus(connection)] bus: &zbus::Connection) -> OwnedObjectPath {
        assert!(matches!(options.get("directory").map(|v| v.downcast_ref::<bool>()), Some(Ok(true))));
        let picked = Value::from(vec![format!("file://{}", self.0.replace(' ', "%20"))]);
        answer(bus, &options, &from, 0, HashMap::from([("uris", picked)]))
    }
}

fn answer(bus: &zbus::Connection, options: &HashMap<String, OwnedValue>, from: &Header<'_>, code: u32, results: HashMap<&'static str, Value<'static>>) -> OwnedObjectPath {
    let caller = from.sender().unwrap().to_string();
    let token: String = options["handle_token"].downcast_ref::<&str>().unwrap().into();
    let at = format!("/org/freedesktop/portal/desktop/request/{}/{token}", caller.trim_start_matches(':').replace('.', "_"));
    let bus = Connection::from(bus.clone());
    let handle = OwnedObjectPath::try_from(at.clone()).unwrap();
    std::thread::spawn(move || {
        bus.emit_signal(Some(caller.as_str()), at.as_str(), "org.freedesktop.portal.Request", "Response", &(code, results)).unwrap();
    });
    handle
}

fn main() -> zbus::Result<()> {
    let mut given = std::env::args().skip(1);
    let (asked, folder) = (given.next().expect("a file to write to"), given.next().expect("a folder to pick"));
    let _served = Builder::session()?
        .name("org.freedesktop.portal.Desktop")?
        .serve_at("/org/freedesktop/portal/desktop", Chooser(asked))?
        .serve_at("/org/freedesktop/portal/desktop", Folders(folder))?
        .build()?;
    loop {
        std::thread::park();
    }
}
