//! Runs the program against a real rclone mount of a local folder, on a message bus of its own with
//! a stand-in desktop. Nothing goes to the internet or appears on the real desktop.
//! Needs rclone, FUSE and dbus-daemon: `cargo test -p skdrive-background --test desktop -- --ignored`
//!
//! The temporary folder needs over 20 GB free, or no copy is kept. It must also be in a folder that belongs to root, such as
//! /tmp or /dev/shm (`TMPDIR=/dev/shm`). In a folder of your own, the tests share one kept folder there and leave it behind.
use skdrive_engine::{
    ask::{self, Answer, Question},
    buffer::State,
    here::Here,
    keep::Doing,
    link::{follow, socket_in, Lost, Message},
    policy::Policy,
    progress::Progress,
};
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader},
    os::unix::{fs::PermissionsExt, net::UnixStream},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread::{self, sleep},
    time::{Duration, Instant},
};
use zbus::{
    blocking::{connection, Connection},
    interface,
    zvariant::OwnedValue,
};

#[derive(Debug, Clone, PartialEq)]
enum Call {
    Notify { id: u32, replaces: u32, title: String, body: String, urgency: u8, actions: Vec<String> },
    Close(u32),
}

#[derive(Default)]
struct Seen {
    calls: Vec<Call>,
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
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        _timeout: i32,
    ) -> u32 {
        if replaces == 0 {
            self.1 += 1;
        }
        let id = if replaces == 0 { self.1 } else { replaces };
        let urgency = u8::try_from(&hints["urgency"]).unwrap();
        self.0.lock().unwrap().calls.push(Call::Notify { id, replaces, title, body, urgency, actions });
        id
    }
    fn close_notification(&self, id: u32) {
        self.0.lock().unwrap().calls.push(Call::Close(id));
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
        Self::with(write_back, &[])
    }
    fn with(write_back: &str, more: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        for d in ["remote", "mnt", "cache", ".config/systemd/user"] {
            fs::create_dir_all(p.join(d)).unwrap();
        }
        fs::write(p.join("conf"), "[t]\ntype = local\n").unwrap();
        let at = p.display();
        let unit = format!("[Service]\nExecStart=/usr/bin/rclone mount t:{at}/remote {at}/mnt --cache-dir {at}/cache --vfs-cache-mode full --config {at}/conf\n");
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
            .name("org.freedesktop.Notifications")
            .unwrap()
            .build()
            .unwrap();
        let rclone = Command::new("rclone")
            .arg("--config").arg(p.join("conf"))
            .arg("mount").arg(format!("t:{at}/remote")).arg(p.join("mnt"))
            .arg("--cache-dir").arg(p.join("cache"))
            .args(["--vfs-cache-mode", "full", "--vfs-write-back", write_back])
            // Google's changes reach a real mount within a minute. A local folder's would take five.
            .args(["--dir-cache-time", "1s", "--attr-timeout", "100ms"])
            .args(more)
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
            // Never the real one: the program replaces the socket it finds there.
            .env("XDG_RUNTIME_DIR", self.dir.path().join("run"))
            .env("DBUS_SESSION_BUS_ADDRESS", &self.address)
            // Keeps the test's icon out of this desktop's top bar.
            .env_remove("DISPLAY");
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
    /// Whether the program has noticed this file, and written that down.
    fn noticed(&self, name: &str) -> bool {
        fs::read_to_string(self.dir.path().join("state/skdrive/batch.json")).is_ok_and(|s| s.contains(name))
    }
}

const PROGRESS: &str = "Uploading to Google Drive";
const DONE: &str = "Uploaded to Google Drive";

#[test]
#[ignore = "needs rclone, FUSE and dbus-daemon"]
fn progress_then_uploaded() {
    let mut w = World::new("14s");
    w.start();
    until("the lock", 5, || w.dir.path().join("state/skdrive/lock").exists().then_some(()));
    sleep(Duration::from_secs(1));

    // Only one copy may run.
    let second = w.command().output().unwrap();
    assert!(!second.status.success());
    assert!(String::from_utf8_lossy(&second.stderr).contains("already running"));

    fs::write(w.file("first_one.bin"), vec![1; 300_000]).unwrap();
    sleep(Duration::from_secs(9));
    fs::write(w.file("second.bin"), vec![2; 700_000]).unwrap();

    w.wait_for(DONE, 40);
    // Done really means done.
    assert_eq!(fs::read(w.dir.path().join("remote/second.bin")).unwrap(), vec![2; 700_000]);
    sleep(Duration::from_secs(4));
    let calls = w.calls();
    let Call::Notify { id: first, replaces: 0, body, urgency: 0, .. } = &calls[0] else { panic!("{calls:?}") };
    assert_eq!(body, "2 files, 1 MB");
    let update = "▓▓▓▓▓░░░░░ 1/2 files | 300 KB/1 MB";
    assert!(
        calls[1..].iter().any(|c| matches!(c, Call::Notify { replaces, body, urgency: 0, .. } if replaces == first && body == update)),
        "{calls:?}"
    );
    let end = &calls[calls.len() - 2..];
    let Call::Notify { replaces: 0, body, urgency: 1, .. } = &end[0] else { panic!("{calls:?}") };
    assert_eq!(body, "2 files are on Google. The originals are safe to delete.");
    assert_eq!(end[1], Call::Close(*first));
    assert_eq!(w.count(DONE), 1);
}

#[test]
#[ignore = "needs rclone, FUSE and dbus-daemon"]
fn killed_part_way_and_dismissed() {
    let mut w = World::new("25s");
    w.start();
    fs::write(w.file("a.bin"), vec![1; 1000]).unwrap();
    let Call::Notify { id, .. } = w.wait_for(PROGRESS, 25) else { unreachable!() };

    // Killed and started again: the same notification carries on.
    until("its number to be saved", 5, || w.noticed("\"service\"").then_some(()));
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
    until("both seen", 7, || (w.noticed("kept") && w.noticed("deleted")).then_some(()));
    w.app = None;
    fs::remove_file(w.file("deleted.bin")).unwrap();
    until("the upload", 20, || w.dir.path().join("remote/kept.bin").exists().then_some(()));
    assert_eq!(w.calls(), vec![]);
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
fn a_finished_file_is_listed_once_and_loses_its_tick_when_it_goes() {
    let mut w = World::new("4s");
    w.start();
    let told = window(&w);
    let listed = || {
        told.lock().unwrap().iter().rev().find_map(|(_, m)| match m {
            Ok(Message::Finished { files }) => Some(files.iter().map(|p| (p.file.path.clone(), p.file.size, p.here)).collect::<Vec<_>>()),
            _ => None,
        })
    };
    fs::create_dir(w.file("sub")).unwrap();
    for size in [1000, 2000] {
        fs::write(w.file("sub/a.bin"), vec![1; size]).unwrap();
        let one = vec![("sub/a.bin".to_string(), size as u64, Here::Yes)];
        until("it to be listed once", 25, || (listed()? == one).then_some(()));
    }
    // A new start looks straight away, instead of within a minute.
    w.app = None;
    fs::remove_dir_all(w.file("sub")).unwrap();
    w.start();
    until("its tick to go", 15, || (listed()? == [("sub/a.bin".to_string(), 2000, Here::Gone)]).then_some(()));

    // Without the mount, its empty folder isn't mistaken for a drive with nothing in it.
    w.rclone = None;
    let _ = Command::new("fusermount3").arg("-uzq").arg(w.dir.path().join("mnt")).status();
    until("nothing to be claimed", 15, || (listed()?[0].2 == Here::Unchecked).then_some(()));
}

#[test]
#[ignore = "needs rclone, FUSE and dbus-daemon"]
fn a_lost_drive_is_reported_once() {
    let mut w = World::new("60s");
    w.start();
    fs::write(w.file("a.bin"), vec![1; 1000]).unwrap();
    until("seen", 10, || w.noticed("a.bin").then_some(()));
    w.rclone = None;
    let _ = Command::new("fusermount3").arg("-uzq").arg(w.dir.path().join("mnt")).status();
    w.wait_for("Can't check uploads", 45);
    sleep(Duration::from_secs(7));
    assert_eq!((w.count("Can't check uploads"), w.count(DONE)), (1, 0));
}

#[test]
#[ignore = "needs rclone, FUSE and dbus-daemon"]
fn a_download_is_listed_and_the_list_can_be_cleared() {
    let socket = tempfile::tempdir().unwrap();
    let rc = format!("unix://{}/rclone.sock", socket.path().display());
    let mut w = World::with("1s", &["--bwlimit", "2M", "--rc", "--rc-no-auth", "--rc-addr", &rc]);
    let run = w.dir.path().join("run");
    fs::create_dir_all(run.join("gdrive-t")).unwrap();
    std::os::unix::fs::symlink(socket.path().join("rclone.sock"), run.join("gdrive-t/rclone.sock")).unwrap();
    fs::create_dir_all(w.dir.path().join("remote/Shared ü")).unwrap();
    let bytes: Vec<u8> = (0..24_000_000u32).map(|n| (n % 251) as u8).collect();
    fs::write(w.dir.path().join("remote/Shared ü/big one.zip"), &bytes).unwrap();
    w.start();
    let told = window(&w);
    let ended = || {
        let told = told.lock().unwrap();
        let of = |pick: fn(&Message) -> Option<Vec<String>>| told.iter().rev().find_map(|(_, m)| pick(m.as_ref().ok()?)).unwrap_or_default();
        let down = of(|m| if let Message::Downloaded { files } = m { Some(files.iter().map(|d| d.path.clone()).collect()) } else { None });
        let up = of(|m| if let Message::Finished { files } = m { Some(files.iter().map(|p| p.file.path.clone()).collect()) } else { None });
        (down, up)
    };
    let percents = || -> Vec<u8> {
        let told = told.lock().unwrap();
        let at = |m: &Message| match m {
            Message::Progress { files, .. } => match files.get("Shared ü/big one.zip") {
                Some(Progress::Downloading { percent, .. }) => *percent,
                _ => None,
            },
            _ => None,
        };
        told.iter().filter_map(|(_, m)| at(m.as_ref().ok()?)).collect()
    };
    fs::write(w.file("up.txt"), b"mine").unwrap();
    until("the upload to be listed", 20, || (ended().1 == ["up.txt"]).then_some(()));

    // Read by another app, not by SKDrive.
    let copy = w.dir.path().join("copy.zip");
    assert!(Command::new("cp").arg(w.file("Shared ü/big one.zip")).arg(&copy).status().unwrap().success());
    until("the download to be listed", 10, || (ended().0 == ["Shared ü/big one.zip"]).then_some(()));
    assert_eq!(fs::read(copy).unwrap(), bytes);
    let seen = percents();
    assert!(seen.len() >= 2 && seen.is_sorted() && seen[0] < 100, "{seen:?}");
    // It was never called an upload, and nobody was told that it uploaded.
    assert_eq!((ended().1, w.count(DONE)), (vec!["up.txt".to_string()], 1));

    let clear = |until| ask::ask(&ask::socket_in(&run), &Question::ClearEnded { until }).unwrap();
    clear(1);
    sleep(Duration::from_secs(4));
    assert_eq!((ended().0.len(), ended().1.len()), (1, 1));
    assert!(matches!(clear(u64::MAX), ask::Answer::Done { .. }));
    until("the empty list", 3, || (ended() == (vec![], vec![])).then_some(()));
    // Still empty after a restart, and the files are untouched.
    w.app = None;
    told.lock().unwrap().clear();
    w.start();
    until("the first check", 8, || told.lock().unwrap().iter().any(|(_, m)| matches!(m, Ok(Message::Checked { .. }))).then_some(()));
    assert_eq!(ended(), (vec![], vec![]));
    assert!(w.file("up.txt").exists() && w.file("Shared ü/big one.zip").exists());
}

/// Otherwise the window would say that nothing is waiting, while an upload to that drive runs.
#[test]
#[ignore = "needs rclone, FUSE and dbus-daemon"]
fn a_drive_that_cant_be_used_is_never_left_out() {
    let mut w = World::new("60s");
    let unit = w.dir.path().join(".config/systemd/user/gdrive-t.service");
    let bad = fs::read_to_string(&unit).unwrap().replace("--vfs-cache-mode full", "");
    fs::write(unit.with_file_name("gdrive-odd.service"), &bad).unwrap();
    let last = |told: &Told| {
        told.lock().unwrap().iter().rev().find_map(|(_, m)| match m {
            Ok(Message::Checked { read, unread }) => Some((read.join(","), unread.join(","))),
            _ => None,
        })
    };
    w.start();
    let told = window(&w);
    until("one good and one bad", 10, || (last(&told)? == ("t".into(), "odd".into())).then_some(()));
    w.app = None;
    fs::write(&unit, &bad).unwrap();
    w.start();
    until("only bad ones", 10, || (last(&told)? == (String::new(), "odd,t".into())).then_some(()));
}

type Told = Arc<Mutex<Vec<(Instant, Result<Message, Lost>)>>>;

/// A stand-in for SKDrive's window, which connects again whenever the link is lost.
fn window(w: &World) -> Told {
    let (at, told) = (socket_in(&w.dir.path().join("run")), Told::default());
    let to = told.clone();
    thread::spawn(move || loop {
        let lost = follow(&at, || true, |m| to.lock().unwrap().push((Instant::now(), Ok(m))));
        to.lock().unwrap().push((Instant::now(), Err(lost)));
        sleep(Duration::from_millis(200));
    });
    told
}

/// How many of the test's files the latest list from the drive has in this state.
fn in_state(told: &Told, state: State) -> usize {
    let told = told.lock().unwrap();
    let last = told.iter().rev().find_map(|(_, m)| match m {
        Ok(Message::Files { files, .. }) => Some(files.values().filter(|f| f.state == state).count()),
        _ => None,
    });
    last.unwrap_or(0)
}

#[test]
#[ignore = "needs rclone, FUSE and dbus-daemon"]
fn the_window_is_told_through_a_kill_and_beside_a_stuck_window() {
    const FILES: usize = 1200;
    let mut w = World::new("20s");
    w.start();
    let told = window(&w);
    // Long names, so that one list is more than a socket holds and a stuck window really blocks.
    for i in 0..FILES {
        fs::write(w.file(&format!("{i}-{}", "n".repeat(200))), b"x").unwrap();
    }
    until("every file waiting", 15, || (in_state(&told, State::Waiting) == FILES).then_some(()));
    let socket = socket_in(&w.dir.path().join("run"));
    let mode = |p: &std::path::Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(socket.parent().unwrap()), mode(&socket)), (0o700, 0o600));

    // Killed during the upload: the window knows, and the states come back by themselves.
    w.app = None;
    until("the window to notice", 2, || told.lock().unwrap().iter().any(|(_, m)| m == &Err(Lost::Silent)).then_some(()));
    told.lock().unwrap().clear();
    w.start();
    let _stuck = until("the link", 5, || UnixStream::connect(&socket).ok());
    let begun = Instant::now();
    until("the states again", 8, || ([State::Waiting, State::Finishing, State::OnGoogle].map(|s| in_state(&told, s)).iter().sum::<usize>() == FILES).then_some(()));

    w.wait_for(DONE, 60);
    until("the window to hear the end", 5, || (in_state(&told, State::OnGoogle) == FILES).then_some(()));
    until("long enough to be stuck", 20, || (begun.elapsed() > Duration::from_secs(15)).then_some(()));
    assert_eq!(w.count(DONE), 1);

    // The stuck window held nothing up.
    let told = told.lock().unwrap();
    let scans: Vec<_> = told.iter().filter(|(_, m)| matches!(m, Ok(Message::Checked { .. }))).map(|(t, _)| *t).collect();
    let slowest = scans.windows(2).map(|s| s[1] - s[0]).max().unwrap();
    assert!(scans.len() >= 4 && slowest < Duration::from_millis(4500), "{} scans, slowest {slowest:?}", scans.len());
    let up: Vec<_> = told.iter().skip_while(|(_, m)| m.is_err()).filter(|(_, m)| m.is_err()).collect();
    assert!(up.is_empty(), "{up:?}");
}

#[test]
#[ignore = "needs rclone, FUSE and dbus-daemon"]
fn turned_off_part_way_then_the_button_opens_the_window() {
    let mut w = World::new("20s");
    // A stand-in window beside a copy of the program, so no real one can open.
    let bin = w.dir.path().join("bin");
    let opened = w.dir.path().join("opened");
    fs::create_dir(&bin).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_skdrive-background"), bin.join("skdrive-background")).unwrap();
    fs::write(bin.join("skdrive"), format!("#!/bin/sh\necho x >> {}\n", opened.display())).unwrap();
    fs::set_permissions(bin.join("skdrive"), fs::Permissions::from_mode(0o755)).unwrap();
    let start = |w: &World| {
        let mut c = Command::new(bin.join("skdrive-background"));
        for (k, v) in w.command().get_envs() {
            match v {
                Some(v) => c.env(k, v),
                None => c.env_remove(k),
            };
        }
        Stop(c.spawn().unwrap())
    };

    w.app = Some(start(&w));
    fs::write(w.file("a.bin"), vec![1; 1000]).unwrap();
    let Call::Notify { id, actions, .. } = w.wait_for(PROGRESS, 25) else { unreachable!() };
    assert_eq!(actions, Vec::<String>::new());

    // Turned off: it leaves nothing behind, and ends well.
    let app = &mut w.app.as_mut().unwrap().0;
    assert!(Command::new("kill").arg(app.id().to_string()).status().unwrap().success());
    let ended = until("it to stop", 5, || app.try_wait().unwrap());
    assert!(ended.success(), "{ended}");
    assert_eq!(w.calls().last(), Some(&Call::Close(id)));

    // Turned on again: the end is still announced.
    w.app = Some(start(&w));
    let Call::Notify { id, actions, .. } = w.wait_for(DONE, 40) else { unreachable!() };
    assert_eq!(actions, ["skdrive-open", "Open SKDrive"]);
    let press = |name: &str| {
        let to = (id, name);
        w.desktop
            .emit_signal(None::<&str>, "/org/freedesktop/Notifications", "org.freedesktop.Notifications", "ActionInvoked", &to)
            .unwrap()
    };
    press("another-apps-button");
    press("skdrive-open");
    until("the window", 5, || opened.exists().then_some(()));
    sleep(Duration::from_secs(1));
    assert_eq!(fs::read_to_string(&opened).unwrap(), "x\n");
}

#[test]
#[ignore = "needs rclone, FUSE, dbus-daemon and 21 GB free where temporary files go"]
fn a_choice_is_kept_through_a_kill_and_a_clash_is_announced() {
    let mut w = World::new("1s");
    let root = w.dir.path().to_path_buf();
    let at = |p: &str| root.join(p);
    let (google, kept) = (at("remote/f.txt"), at("SKDrive Kept/mnt/f.txt"));
    fs::write(&google, "first").unwrap();
    // The policy for new files must not get in the way here.
    let sock = ask::socket_in(&at("run"));
    w.start();
    let told = window(&w);
    until("the program", 10, || ask::ask(&sock, &Question::ForNewFiles { policy: Policy::Auto }).ok());
    let choose = |policy| {
        let q = Question::Choose { drive: "t".into(), items: vec![("f.txt".into(), policy)] };
        ask::ask(&sock, &q).unwrap()
    };
    assert_eq!(choose(Some(Policy::Keep)), Answer::Done { before: vec![("f.txt".into(), None)] });
    let is = |doing: Option<Doing>| {
        let told = told.lock().unwrap();
        let last = told.iter().rev().find_map(|(_, m)| match m {
            Ok(Message::Kept { kept, .. }) => Some(kept.files.get("f.txt").cloned()),
            _ => None,
        });
        (last == Some(doing)).then_some(())
    };
    until("the window to hear it is kept", 15, || is(Some(Doing::Kept)));
    assert_eq!(fs::read_to_string(&kept).unwrap(), "first");

    // Killed, then changed in both places before it is started again.
    w.app = None;
    fs::write(&kept, "here").unwrap();
    fs::write(&google, "there!").unwrap();
    w.start();
    let Call::Notify { body, .. } = w.wait_for("Changed in two places", 40) else { unreachable!() };
    assert!(body.contains("f.txt") && body.contains("from this PC"), "{body}");
    until("Google's version", 15, || (fs::read_to_string(&kept).ok()? == "there!").then_some(()));
    let mut both: Vec<_> = fs::read_dir(at("remote")).unwrap().map(|e| fs::read_to_string(e.unwrap().path()).unwrap()).collect();
    both.sort();
    assert_eq!(both, ["here", "there!"]);

    choose(None);
    until("the copy to be cleared", 15, || (!kept.exists()).then_some(()));
    assert!(google.exists());
}

/// Every file's contents under a folder, whatever it is called.
fn contents(folder: &std::path::Path) -> std::collections::HashSet<Vec<u8>> {
    let (mut all, mut todo) = (std::collections::HashSet::new(), vec![folder.to_path_buf()]);
    while let Some(dir) = todo.pop() {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.path().is_dir() { todo.push(e.path()) } else { all.extend(fs::read(e.path())) }
        }
    }
    all
}

#[test]
#[ignore = "needs rclone, FUSE, dbus-daemon and 21 GB free where temporary files go"]
fn killed_at_any_moment_it_loses_no_version_and_catches_up() {
    const N: usize = 40;
    let mut w = World::new("1s");
    let root = w.dir.path().to_path_buf();
    let (google, kept, sock) = (root.join("remote/d"), root.join("SKDrive Kept/mnt/d"), ask::socket_in(&root.join("run")));
    let text = |who: &str, round: usize, n: usize| format!("{who} {round} {n} ").repeat(20_000).into_bytes();
    fs::create_dir(&google).unwrap();
    for n in 0..N {
        fs::write(google.join(format!("{n}.txt")), text("first", 0, n)).unwrap();
    }
    let choose = |policy| {
        let q = Question::Choose { drive: "t".into(), items: vec![("d".into(), Some(policy))] };
        until("the choice", 10, || ask::ask(&sock, &q).ok());
    };
    let mut edits: Vec<Vec<u8>> = vec![];
    // The moments are spread evenly over what one pass takes, so each step gets interrupted.
    for round in 0..14 {
        w.start();
        // Clearing is started in some rounds and taken back in the next.
        choose(if round % 5 == 3 { Policy::Cloud } else { Policy::Keep });
        sleep(Duration::from_millis(60 + round as u64 * 130));
        w.app = None;
        for n in (round..N).step_by(9) {
            let copy = kept.join(format!("{n}.txt"));
            // What a person writes over is theirs to lose. Every other edit has to survive.
            let mut write = |at: &std::path::Path, new: Vec<u8>| {
                let old = fs::read(at).unwrap_or_default();
                edits.retain(|e| *e != old);
                fs::write(at, &new).unwrap();
                edits.push(new);
            };
            if copy.exists() {
                write(&copy, text("here", round, n));
            }
            if n % 2 == 0 {
                write(&google.join(format!("{n}.txt")), text("there", round, n));
            }
        }
    }
    assert!(edits.len() > 10, "only {} edits were made", edits.len());
    w.start();
    choose(Policy::Keep);
    let mut told = Instant::now();
    until("everything to match", 60, || {
        let (there, here) = (contents(&google), contents(&kept));
        if told.elapsed() > Duration::from_secs(10) {
            told = Instant::now();
            choose(Policy::Keep); // Compares now, instead of in up to 15 minutes.
            eprintln!("{} on Google, {} kept, {} differ", there.len(), here.len(), there.symmetric_difference(&here).count());
        }
        (there == here && there.len() >= N).then_some(())
    });
    let there = contents(&google);
    let lost: Vec<_> = edits.iter().filter(|e| !there.contains(*e)).map(|e| String::from_utf8_lossy(&e[..12]).into_owned()).collect();
    assert!(lost.is_empty(), "{lost:?} of {}", edits.len());
    for n in 0..N {
        assert!(google.join(format!("{n}.txt")).exists());
    }
    choose(Policy::Cloud);
    until("every copy to be cleared", 30, || contents(&kept).is_empty().then_some(()));
    assert_eq!(contents(&google), there);
}

fn question(w: &World, q: Question) -> Answer {
    let at = ask::socket_in(&w.dir.path().join("run"));
    until("the program to answer", 10, || at.exists().then_some(()));
    ask::ask(&at, &q).unwrap()
}

#[test]
#[ignore = "needs rclone, FUSE and dbus-daemon"]
fn a_download_ends_when_its_program_is_stopped() {
    let mut w = World::with("4s", &["--bwlimit", "4M"]);
    fs::write(w.dir.path().join("remote/big"), vec![1; 90_000_000]).unwrap();
    fs::write(w.dir.path().join("remote/other"), vec![1; 90_000_000]).unwrap();
    w.start();
    let told = window(&w);
    until("the file", 10, || w.file("other").exists().then_some(()));
    let read = |name: &str| Stop(Command::new("cksum").arg(w.file(name)).stdout(Stdio::null()).spawn().unwrap());
    let (mut big, mut other) = (read("big"), read("other"));
    let files = vec![("t".to_string(), "big".to_string())];
    let programs = until("its reader", 10, || match question(&w, Question::Readers { files: files.clone() }) {
        Answer::Readers { programs } if !programs.is_empty() => Some(programs),
        _ => None,
    });
    assert_eq!(programs.iter().map(|p| (p.pid as u32, p.name.as_str(), p.own)).collect::<Vec<_>>(), [(big.0.id(), "cksum", false)]);

    // A window of SKDrive's is told instead of being stopped.
    let own = skdrive_engine::cancel::Program { own: true, ..programs[0].clone() };
    until("the window to connect", 10, || told.lock().unwrap().iter().any(|(_, m)| m.is_ok()).then_some(()));
    question(&w, Question::StopReading { files: files.clone(), programs: vec![skdrive_engine::cancel::Program { pid: 1, ..own }] });
    until("the window to be told", 5, || told.lock().unwrap().iter().any(|(_, m)| *m == Ok(Message::StopDownloads { files: files.clone() })).then_some(()));
    assert!(big.0.try_wait().unwrap().is_none());

    assert_eq!(question(&w, Question::StopReading { files, programs }), Answer::Readers { programs: vec![] });
    until("the program to end", 5, || big.0.try_wait().unwrap());
    assert!(other.0.try_wait().unwrap().is_none(), "another download was stopped too");
}

#[test]
#[ignore = "needs rclone, FUSE and dbus-daemon"]
fn a_new_upload_is_taken_back_and_an_edit_never_is() {
    let mut w = World::new("60s");
    let remote = w.dir.path().join("remote");
    for f in ["edited", "replaced"] {
        fs::write(remote.join(f), "Google's").unwrap();
    }
    w.start();
    until("the files", 10, || w.file("replaced").exists().then_some(()));
    let new: Vec<u8> = (0..3_000_000u32).map(|n| (n % 251) as u8).collect();
    fs::create_dir(w.file("sub")).unwrap();
    fs::write(w.file("sub/new.bin"), &new).unwrap();
    fs::write(w.file("edited"), "mine").unwrap();
    // Many apps save like this. The record then looks like a new file's.
    fs::write(w.file("temp"), "mine").unwrap();
    fs::rename(w.file("temp"), w.file("replaced")).unwrap();
    fs::write(w.file("held"), "still open").unwrap();
    until("all to be noticed", 15, || ["sub/new.bin", "edited", "replaced", "held"].iter().all(|f| w.noticed(f)).then_some(()));
    let cancel = |path: &str| question(&w, Question::CancelUpload { drive: "t".into(), path: path.into() });
    let refused = |a: Answer, why: &str| assert!(matches!(&a, Answer::Failed { why: w } if w.contains(why)), "{a:?}");

    refused(cancel("edited"), "edit of a file already on Google");
    let held = Stop(Command::new("sleep").arg("60").stdin(fs::File::open(w.file("held")).unwrap()).spawn().unwrap());
    sleep(Duration::from_millis(200));
    refused(cancel("held"), "still has it open");
    drop(held);
    assert_eq!(cancel("replaced"), Answer::Done { before: vec![] });
    let Call::Notify { body, .. } = w.wait_for("Upload not cancelled", 20) else { unreachable!() };
    assert!(body.contains("Google already has a file with this name"), "{body}");
    for f in ["edited", "replaced"] {
        assert_eq!(fs::read(remote.join(f)).unwrap(), b"Google's");
        assert_eq!(fs::read(w.file(f)).unwrap(), b"mine");
    }

    let copies = w.dir.path().join("Downloads/Cancelled uploads");
    fs::write(copies.join("new.bin"), "an earlier one").unwrap_or_else(|_| {
        fs::create_dir_all(&copies).unwrap();
        fs::write(copies.join("new.bin"), "an earlier one").unwrap();
    });
    assert_eq!(cancel("sub/new.bin"), Answer::Done { before: vec![] });
    w.wait_for("Upload cancelled", 20);
    assert!(fs::read(copies.join("new (1).bin")).unwrap() == new);
    assert_eq!(fs::read(copies.join("new.bin")).unwrap(), b"an earlier one");
    assert_eq!(fs::read_dir(&copies).unwrap().count(), 2, "an unfinished copy was left behind");
    assert!(!w.file("sub/new.bin").exists() && !remote.join("sub/new.bin").exists());
    // It isn't reported as an upload that went missing.
    let told = window(&w);
    let listed = until("the list", 10, || told.lock().unwrap().iter().find_map(|(_, m)| match m {
        Ok(Message::Finished { files }) => Some(files.iter().map(|p| p.file.path.clone()).collect::<Vec<_>>()),
        _ => None,
    }));
    assert!(!listed.contains(&"sub/new.bin".to_string()), "{listed:?}");
    assert!(!w.noticed("sub/new.bin"));
}
