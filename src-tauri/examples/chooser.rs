//! Stands in for the desktop's app chooser in tests/ui/window.mjs. It writes down each file it is
//! asked about, then answers as if the person had closed the list.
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
    fn open_file(&self, _window: &str, fd: OwnedFd, options: HashMap<String, OwnedValue>, #[zbus(header)] from: Header<'_>) -> OwnedObjectPath {
        let file = std::fs::read_link(format!("/proc/self/fd/{}", fd.as_raw_fd())).unwrap();
        let ask = matches!(options.get("ask").map(|v| v.downcast_ref::<bool>()), Some(Ok(true)));
        let mut to = OpenOptions::new().create(true).append(true).open(&self.0).unwrap();
        writeln!(to, "{} ask={ask}", file.display()).unwrap();
        let caller = from.sender().unwrap().to_string();
        let token: String = options["handle_token"].downcast_ref::<&str>().unwrap().into();
        let at = format!("/org/freedesktop/portal/desktop/request/{}/{token}", caller.trim_start_matches(':').replace('.', "_"));
        let handle = OwnedObjectPath::try_from(at.clone()).unwrap();
        std::thread::spawn(move || {
            let answer = (1u32, HashMap::<&str, Value>::new());
            Connection::session().unwrap().emit_signal(Some(caller.as_str()), at.as_str(), "org.freedesktop.portal.Request", "Response", &answer).unwrap();
        });
        handle
    }
}

fn main() -> zbus::Result<()> {
    let _served = Builder::session()?
        .name("org.freedesktop.portal.Desktop")?
        .serve_at("/org/freedesktop/portal/desktop", Chooser(std::env::args().nth(1).expect("a file to write to")))?
        .build()?;
    loop {
        std::thread::park();
    }
}
