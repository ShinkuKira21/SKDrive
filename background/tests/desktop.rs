//! Runs the program against a real rclone mount of a local folder, on a message bus of its own with
//! a stand-in desktop. Nothing goes to the internet or appears on the real desktop.
//! Needs rclone, FUSE and dbus-daemon: `cargo test -p skdrive-background --test desktop -- --ignored`
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread::sleep,
    time::{Duration, Instant},
};
use zbus::{
    blocking::{connection, Connection},
    interface,
    zvariant::{OwnedValue, Value},
};

#[derive(Debug, Clone, PartialEq)]
enum Call {
    Notify { id: u32, replaces: u32, title: String, body: String, urgency: u8 },
    Close(u32),
}

#[derive(Default)]
struct Seen {
    calls: Vec<Call>,
    icons: Vec<String>,
}
type Shared = Arc<Mutex<Seen>>;

struct Notifications(Shared, u32);

#[interface(name = "org.freedesktop.Notifications")]
impl Notifications {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &mut self,
        _app: String,
        replaces: u32,
        _icon: String,
        title: String,
        body: String,
        _actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        _timeout: i32,
    ) -> u32 {
        if replaces == 0 {
            self.1 += 1;
        }
        let id = if replaces == 0 { self.1 } else { replaces };
        let urgency = u8::try_from(&hints["urgency"]).unwrap();
        self.0.lock().unwrap().calls.push(Call::Notify { id, replaces, title, body, urgency });
        id
    }
    fn close_notification(&self, id: u32) {
        self.0.lock().unwrap().calls.push(Call::Close(id));
    }
}

struct Watcher(Shared);

#[interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, service: String) {
        self.0.lock().unwrap().icons.push(service);
    }
    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }
}

struct Stop(Child);
impl Drop for Stop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct World {
    // Dropped in this order: the mount must be gone before its folder is.
    app: Option<Stop>,
    rclone: Option<Stop>,
    seen: Shared,
    desktop: Connection,
    _bus: Stop,
    address: String,
    dir: tempfile::TempDir,
}

impl Drop for World {
    fn drop(&mut self) {
        self.app = None;
        self.rclone = None;
        let _ = Command::new("fusermount3").arg("-uzq").arg(self.dir.path().join("mnt")).status();
    }
}

fn until<T>(what: &str, secs: u64, mut check: impl FnMut() -> Option<T>) -> T {
    let begun = Instant::now();
    loop {
        if let Some(t) = check() {
            return t;
        }
        assert!(begun.elapsed() < Duration::from_secs(secs), "timed out: {what}");
        sleep(Duration::from_millis(100));
    }
}

impl World {
    fn new(write_back: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        for d in ["remote", "mnt", "cache", ".config/systemd/user"] {
            fs::create_dir_all(p.join(d)).unwrap();
        }
        fs::write(p.join("conf"), "[t]\ntype = local\n").unwrap();
        let at = p.display();
        let unit = format!("[Service]\nExecStart=/usr/bin/rclone mount t:{at}/remote {at}/mnt --cache-dir {at}/cache\n");
        fs::write(p.join(".config/systemd/user/gdrive-t.service"), unit).unwrap();
        // No service folders, so nothing real can be started on this bus.
        let conf = format!(
            r#"<busconfig><type>session</type><listen>unix:path={at}/bus</listen><auth>EXTERNAL</auth>
            <policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>"#
        );
        fs::write(p.join("bus.conf"), conf).unwrap();
        let mut bus = Command::new("dbus-daemon")
            .arg(format!("--config-file={at}/bus.conf"))
            .args(["--nofork", "--print-address"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut address = String::new();
        BufReader::new(bus.stdout.take().unwrap()).read_line(&mut address).unwrap();
        let address = address.trim().to_string();

        let seen = Shared::default();
        let desktop = connection::Builder::address(address.as_str())
            .unwrap()
            .serve_at("/org/freedesktop/Notifications", Notifications(seen.clone(), 0))
            .unwrap()
            .serve_at("/StatusNotifierWatcher", Watcher(seen.clone()))
            .unwrap()
            .name("org.freedesktop.Notifications")
            .unwrap()
            .name("org.kde.StatusNotifierWatcher")
            .unwrap()
            .build()
            .unwrap();
        let rclone = Command::new("rclone")
            .arg("--config").arg(p.join("conf"))
            .arg("mount").arg(format!("t:{at}/remote")).arg(p.join("mnt"))
            .arg("--cache-dir").arg(p.join("cache"))
            .args(["--vfs-cache-mode", "full", "--vfs-write-back", write_back])
            .spawn()
            .unwrap();
        let world = Self { app: None, rclone: Some(Stop(rclone)), seen, desktop, _bus: Stop(bus), address, dir };
        let mnt = world.dir.path().join("mnt");
        until("the mount", 10, || skdrive_engine::mounts::is_connected(&mnt).then_some(()));
        world
    }
    fn command(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_skdrive-background"));
        c.env("HOME", self.dir.path())
            .env("XDG_STATE_HOME", self.dir.path().join("state"))
            .env("DBUS_SESSION_BUS_ADDRESS", &self.address);
        c
    }
    fn start(&mut self) {
        self.app = Some(Stop(self.command().spawn().unwrap()));
    }
    fn file(&self, name: &str) -> PathBuf {
        self.dir.path().join("mnt").join(name)
    }
    fn calls(&self) -> Vec<Call> {
        self.seen.lock().unwrap().calls.clone()
    }
    fn wait_for(&self, title: &str, secs: u64) -> Call {
        until(title, secs, || {
            self.calls().into_iter().find(|c| matches!(c, Call::Notify { title: t, .. } if t == title))
        })
    }
    fn count(&self, title: &str) -> usize {
        self.calls().iter().filter(|c| matches!(c, Call::Notify { title: t, .. } if t == title)).count()
    }
    /// Every label in the tray menu, with its number.
    fn menu(&self) -> Vec<(i32, String)> {
        type Layout = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);
        fn walk(v: &Value, out: &mut Vec<(i32, String)>) {
            let Value::Structure(s) = v else { return };
            let [Value::I32(id), Value::Dict(props), Value::Array(children)] = s.fields() else { return };
            if let Ok(Some(label)) = props.get::<_, String>(&"label") {
                out.push((*id, label));
            }
            for c in children.iter() {
                walk(if let Value::Value(v) = c { v } else { c }, out);
            }
        }
        // Empty until the icon has appeared.
        let Some(item) = self.seen.lock().unwrap().icons.first().cloned() else { return vec![] };
        let reply = self
            .desktop
            .call_method(Some(item.as_str()), "/MenuBar", Some("com.canonical.dbusmenu"), "GetLayout", &(0i32, -1i32, Vec::<String>::new()))
            .unwrap();
        let (_, root): (u32, Layout) = reply.body().deserialize().unwrap();
        let mut out = vec![];
        for c in &root.2 {
            walk(c, &mut out);
        }
        out
    }
    fn click(&self, label: &str) {
        let (id, _) = self.menu().into_iter().find(|(_, l)| l.starts_with(label)).unwrap();
        let item = self.seen.lock().unwrap().icons[0].clone();
        let args = (id, "clicked", Value::from(0i32), 0u32);
        self.desktop.call_method(Some(item.as_str()), "/MenuBar", Some("com.canonical.dbusmenu"), "Event", &args).unwrap();
    }
}

const PROGRESS: &str = "Uploading to Google Drive";
const DONE: &str = "Uploaded to Google Drive";

#[test]
#[ignore = "needs rclone, FUSE and dbus-daemon"]
fn progress_then_uploaded_with_a_tray_menu() {
    let mut w = World::new("14s");
    w.start();
    until("the icon", 10, || (!w.seen.lock().unwrap().icons.is_empty()).then_some(()));
    assert!(w.menu().iter().any(|(_, l)| l == "Nothing is uploading"), "{:?}", w.menu());

    // Only one copy may run.
    let second = w.command().output().unwrap();
    assert!(!second.status.success());
    assert!(String::from_utf8_lossy(&second.stderr).contains("already running"));

    fs::write(w.file("first_one.bin"), vec![1; 300_000]).unwrap();
    sleep(Duration::from_secs(9));
    fs::write(w.file("second.bin"), vec![2; 700_000]).unwrap();
    until("the menu lists it", 5, || w.menu().iter().any(|(_, l)| l == "first__one.bin (300 KB)").then_some(()));

    w.wait_for(DONE, 40);
    // Done really means done.
    assert_eq!(fs::read(w.dir.path().join("remote/second.bin")).unwrap(), vec![2; 700_000]);
    sleep(Duration::from_secs(4));
    let calls = w.calls();
    let Call::Notify { id: first, replaces: 0, body, urgency: 0, .. } = &calls[0] else { panic!("{calls:?}") };
    assert_eq!(body, "2 files, 1 MB");
    let update = "▓▓▓▓▓░░░░░ 1 of 2 files\n300 KB of 1 MB";
    assert!(
        calls[1..].iter().any(|c| matches!(c, Call::Notify { replaces, body, urgency: 0, .. } if replaces == first && body == update)),
        "{calls:?}"
    );
    let end = &calls[calls.len() - 2..];
    let Call::Notify { replaces: 0, body, urgency: 1, .. } = &end[0] else { panic!("{calls:?}") };
    assert_eq!(body, "2 files are on Google. The originals are safe to delete.");
    assert_eq!(end[1], Call::Close(*first));
    assert_eq!(w.count(DONE), 1);

    let menu: Vec<_> = w.menu().into_iter().map(|(_, l)| l).collect();
    assert!(menu.contains(&"second.bin: On Google".into()), "{menu:?}");
    println!("{calls:#?}\n{menu:#?}");

    w.click("Quit SKDrive");
    let app = &mut w.app.as_mut().unwrap().0;
    let status = until("quitting", 5, || app.try_wait().unwrap());
    assert!(status.success());
}

#[test]
#[ignore = "needs rclone, FUSE and dbus-daemon"]
fn killed_part_way_and_dismissed() {
    let mut w = World::new("25s");
    w.start();
    fs::write(w.file("a.bin"), vec![1; 1000]).unwrap();
    let Call::Notify { id, .. } = w.wait_for(PROGRESS, 25) else { unreachable!() };

    // Killed and started again: the same notification carries on.
    w.app = None;
    w.start();
    until("progress again", 10, || (w.count(PROGRESS) == 2).then_some(()));
    assert!(matches!(w.calls()[1], Call::Notify { replaces, .. } if replaces == id));

    // Dismissed: it stays away, but the end is still announced, once.
    let closed = (id, 2u32);
    w.desktop
        .emit_signal(None::<&str>, "/org/freedesktop/Notifications", "org.freedesktop.Notifications", "NotificationClosed", &closed)
        .unwrap();
    sleep(Duration::from_secs(1));
    fs::write(w.file("b.bin"), vec![1; 1000]).unwrap();
    w.wait_for(DONE, 50);
    assert_eq!(w.count(PROGRESS), 2);

    // Killed after the end: it is not announced again.
    w.app = None;
    w.start();
    sleep(Duration::from_secs(8));
    assert_eq!(w.count(DONE), 1);
}

#[test]
#[ignore = "needs rclone, FUSE and dbus-daemon"]
fn finished_while_closed_and_deleted_before_upload() {
    let mut w = World::new("8s");
    w.start();
    fs::write(w.file("kept.bin"), vec![1; 1000]).unwrap();
    fs::write(w.file("deleted.bin"), vec![1; 1000]).unwrap();
    // Until both have been seen waiting.
    until("both seen", 7, || {
        let menu = w.menu();
        ["kept", "deleted"].iter().all(|n| menu.iter().any(|(_, l)| l.starts_with(n))).then_some(())
    });
    w.app = None;
    fs::remove_file(w.file("deleted.bin")).unwrap();
    until("the upload", 20, || w.dir.path().join("remote/kept.bin").exists().then_some(()));
    assert_eq!(w.calls(), vec![]);
    w.seen.lock().unwrap().icons.clear();
    w.start();
    let Call::Notify { body, .. } = w.wait_for("Uploads finished, 1 not confirmed", 20) else { unreachable!() };
    assert_eq!(
        body,
        "1 file is on Google. 1 was renamed, deleted or can't be confirmed, so keep its original."
    );
    assert_eq!(w.count(DONE), 0);
}

#[test]
#[ignore = "needs rclone, FUSE and dbus-daemon"]
fn a_lost_drive_is_reported_once() {
    let mut w = World::new("60s");
    w.start();
    fs::write(w.file("a.bin"), vec![1; 1000]).unwrap();
    until("seen", 10, || {
        let icon = !w.seen.lock().unwrap().icons.is_empty();
        (icon && w.menu().iter().any(|(_, l)| l.starts_with("a.bin"))).then_some(())
    });
    w.rclone = None;
    let _ = Command::new("fusermount3").arg("-uzq").arg(w.dir.path().join("mnt")).status();
    w.wait_for("Can't check uploads", 45);
    assert!(w.menu().iter().any(|(_, l)| l.ends_with("is disconnected")));
    sleep(Duration::from_secs(7));
    assert_eq!((w.count("Can't check uploads"), w.count(DONE)), (1, 0));
}
