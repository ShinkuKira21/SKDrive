//! Runs the engine against a real rclone mount of a local folder. Nothing goes to the internet.
//! Needs rclone and FUSE: `cargo test --test real_rclone -- --ignored`
use skdrive_engine::{
    buffer::{self, State},
    engine::Engine,
    mounts::{is_connected, parse_unit, Folders, Mount},
    progress::{self, Progress},
    tracker::Outcome,
};
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command},
    thread::sleep,
    time::{Duration, Instant},
};

struct Sandbox {
    // Dropped first: the mount must be gone before its folder is removed.
    rclone: Option<Rclone>,
    dir: tempfile::TempDir,
    mount: Mount,
    extra: Vec<&'static str>,
}

struct Rclone {
    child: Child,
    at: PathBuf,
}

impl Drop for Rclone {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = Command::new("fusermount3").arg("-uzq").arg(&self.at).status();
    }
}

fn start(dir: &Path, mount: &Mount, extra: &[&str]) -> Rclone {
    let remote = format!("t:{}", dir.join("remote").display());
    let mut command = Command::new("rclone");
    if let Some(socket) = &mount.socket {
        // systemd does this for the real mounts: a leftover socket would stop rclone starting.
        let _ = fs::remove_dir_all(socket.parent().unwrap());
        fs::create_dir(socket.parent().unwrap()).unwrap();
        command.env("RCLONE_RC", "true").env("RCLONE_RC_ADDR", format!("unix://{}", socket.display()));
    }
    let child = command
        .arg("--config").arg(dir.join("conf"))
        .args(["mount", &remote]).arg(&mount.path)
        .arg("--cache-dir").arg(dir.join("cache"))
        .args(["--vfs-cache-mode", "full", "--vfs-write-back", "1s", "--log-file"]).arg(dir.join("log"))
        .args(extra)
        .spawn()
        .expect("rclone is needed for this test");
    let rclone = Rclone { child, at: mount.path.clone() };
    let begun = Instant::now();
    while !is_connected(&mount.path) {
        assert!(begun.elapsed() < Duration::from_secs(10), "the mount didn't start");
        sleep(Duration::from_millis(50));
    }
    rclone
}

impl Sandbox {
    fn new(extra: &[&'static str]) -> Self {
        Self::build(extra, false)
    }
    fn with_progress(extra: &[&'static str]) -> Self {
        Self::build(extra, true)
    }
    fn build(extra: &[&'static str], progress: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for d in ["remote", "mnt", "cache"] {
            fs::create_dir(dir.path().join(d)).unwrap();
        }
        fs::write(dir.path().join("conf"), "[t]\ntype = local\n").unwrap();
        // Read the mount from a service, so where rclone really keeps its records is tested too.
        let p = dir.path().display();
        let unit = format!("[Service]\nExecStart=/usr/bin/rclone mount t:{p}/remote {p}/mnt --cache-dir {p}/cache --vfs-cache-mode full\n");
        let none = Folders { home: String::new(), runtime: String::new() };
        let mut mount = parse_unit("t", &unit, &none).unwrap();
        mount.socket = progress.then(|| dir.path().join("run/rclone.sock"));
        let rclone = start(dir.path(), &mount, extra);
        Self { rclone: Some(rclone), dir, mount, extra: extra.to_vec() }
    }
    fn engine(&self) -> Engine {
        Engine::open(self.dir.path().join("state.json")).unwrap().0
    }
    fn file(&self, name: &str) -> PathBuf {
        self.mount.path.join(name)
    }
    fn remote(&self, name: &str) -> PathBuf {
        self.dir.path().join("remote").join(name)
    }
    fn kill(&mut self) {
        self.rclone.as_mut().unwrap().child.kill().unwrap();
    }
    fn restart(&mut self) {
        // The old one unmounts as it goes, so it has to go before the new one starts.
        self.rclone = None;
        self.rclone = Some(start(self.dir.path(), &self.mount, &self.extra));
    }
    /// Polls until `path` is announced. Whenever it's said to be on Google, its contents must be there.
    fn until_finished(&self, e: &mut Engine, path: &str, contents: &[u8]) -> Outcome {
        let begun = Instant::now();
        loop {
            let u = e.poll(&self.mount).unwrap();
            if let Some(f) = u.finished.iter().find(|f| f.path == path) {
                if f.outcome == Outcome::OnGoogle {
                    assert!(fs::read(self.remote(path)).unwrap() == contents, "{path} was called safe too early");
                }
                return f.outcome;
            }
            assert!(begun.elapsed() < Duration::from_secs(30), "{path} never finished: {:?}", u.files.get(path));
            sleep(Duration::from_millis(100));
        }
    }
    fn progress(&self, e: &mut Engine) -> BTreeMap<String, Progress> {
        progress::of(&e.poll(&self.mount).unwrap().files, self.mount.socket.as_deref().unwrap())
    }
    /// Asks until `path` has progress that `wanted` accepts.
    fn until_progress(&self, e: &mut Engine, path: &str, wanted: impl Fn(&Progress) -> bool) -> Progress {
        let begun = Instant::now();
        let mut seen = vec![];
        loop {
            let live = self.progress(e);
            if seen.last() != Some(&live) {
                seen.push(live.clone());
            }
            if let Some(p) = live.get(path).filter(|p| wanted(p)) {
                return p.clone();
            }
            assert!(begun.elapsed() < Duration::from_secs(20), "{path}: {seen:#?}");
            sleep(Duration::from_millis(100));
        }
    }
    fn state(&self, e: &mut Engine, path: &str) -> Option<State> {
        e.poll(&self.mount).unwrap().files.get(path).map(|f| f.state)
    }
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn upload_edit_and_restart() {
    let mut s = Sandbox::new(&["--bwlimit", "4M"]);
    let mut e = s.engine();
    let big = vec![b'x'; 8_000_000];
    fs::write(s.file("my file"), &big).unwrap();
    assert_eq!(s.state(&mut e, "my file"), Some(State::Waiting));
    assert_eq!(s.until_finished(&mut e, "my file", &big), Outcome::OnGoogle);

    // Edit it, and kill rclone before the edit is uploaded. SKDrive is closed and reopened too.
    let mut f = OpenOptions::new().write(true).open(s.file("my file")).unwrap();
    f.write_all(b"NEW").unwrap();
    f.sync_all().unwrap();
    assert_eq!(s.state(&mut e, "my file"), Some(State::Waiting));
    s.kill();
    drop(f);
    drop(e);
    s.restart();
    let mut edited = big;
    edited[..3].copy_from_slice(b"NEW");
    assert_eq!(s.until_finished(&mut s.engine(), "my file", &edited), Outcome::OnGoogle);
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn rename_delete_and_failed_upload() {
    let s = Sandbox::new(&[]);
    let mut e = s.engine();
    fs::write(s.file("a"), "one").unwrap();
    fs::write(s.file("gone"), "two").unwrap();
    e.poll(&s.mount).unwrap();
    fs::rename(s.file("a"), s.file("b")).unwrap();
    fs::remove_file(s.file("gone")).unwrap();
    let u = e.poll(&s.mount).unwrap();
    assert_eq!(u.finished.len(), 2);
    assert!(u.finished.iter().all(|f| f.outcome == Outcome::Unconfirmed));
    assert_eq!(s.until_finished(&mut e, "b", b"one"), Outcome::OnGoogle);

    let lock = |mode| fs::set_permissions(s.dir.path().join("remote"), fs::Permissions::from_mode(mode)).unwrap();
    lock(0o555);
    fs::write(s.file("c"), "three").unwrap();
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_secs(5) {
        let u = e.poll(&s.mount).unwrap();
        assert!(u.finished.is_empty());
        assert_eq!(u.files["c"].state, State::Waiting);
        sleep(Duration::from_millis(200));
    }
    lock(0o755);
    assert_eq!(s.until_finished(&mut e, "c", b"three"), Outcome::OnGoogle);
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn records_kept_under_another_name_are_noticed() {
    let s = Sandbox::new(&[]);
    let mut e = s.engine();
    assert!(e.poll(&s.mount).unwrap().files.is_empty(), "a mount nothing was written to yet is fine");
    // As with an alias, whose records go under the name of the remote it points to.
    let mut alias = s.mount.clone();
    alias.meta_root = s.dir.path().join("cache/vfsMeta/alias");
    fs::write(s.file("f"), "x").unwrap();
    assert!(e.poll(&alias).is_err());
    assert_eq!(buffer::state_of(&alias.meta_root, "f"), Some(State::Unknown));
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn reading_is_not_uploading_and_an_emptied_buffer_is_not_missing() {
    let s = Sandbox::new(&["--vfs-cache-max-age", "3s", "--vfs-cache-poll-interval", "1s"]);
    let mut e = s.engine();
    fs::create_dir(s.remote("d")).unwrap();
    fs::write(s.remote("d/old"), vec![b'x'; 3_000_000]).unwrap();
    let begun = Instant::now();
    let (mut seen, mut read) = (false, false);
    while begun.elapsed() < Duration::from_secs(8) {
        if !read && s.file("d/old").exists() {
            fs::read(s.file("d/old")).unwrap();
            read = true;
        }
        let u = e.poll(&s.mount).unwrap();
        assert!(u.finished.is_empty(), "a file that was only read was announced");
        assert!(u.files.values().all(|f| f.state != State::Waiting));
        seen |= !u.files.is_empty();
        sleep(Duration::from_millis(20));
    }
    assert!(seen, "the read was never buffered, so this proved nothing");
    assert!(e.poll(&s.mount).unwrap().files.is_empty(), "the buffer wasn't emptied");
    // Files are still followed after rclone has tidied its folders away.
    fs::write(s.file("new"), "x").unwrap();
    e.poll(&s.mount).unwrap();
    fs::remove_file(s.file("new")).unwrap();
    assert_eq!(s.until_finished(&mut e, "new", b""), Outcome::Unconfirmed);
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn a_file_deleted_while_open_does_not_stay_in_the_list() {
    let s = Sandbox::new(&[]);
    let mut e = s.engine();
    // It depends on the moment, so several files are tried.
    for n in 0..10 {
        let at = s.file(&format!("held {n}"));
        let mut held = fs::File::create(&at).unwrap();
        held.write_all(b"soon gone").unwrap();
        sleep(Duration::from_millis(30 * n));
        fs::remove_file(&at).unwrap();
        held.write_all(b", more").unwrap();
    }
    sleep(Duration::from_secs(3));
    let left: Vec<String> = fs::read_dir(&s.mount.meta_root).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
    let name = left.first().expect("rclone no longer leaves records, so rule 10 may not be needed");
    let old = std::time::SystemTime::now() - Duration::from_secs(120);
    let files = e.poll(&s.mount).unwrap().files;
    for name in &left {
        assert_eq!(files[name].state, State::Unknown, "{name} is still new");
        assert!(!s.mount.buffered(name).exists());
        OpenOptions::new().write(true).open(s.mount.meta_root.join(name)).unwrap().set_modified(old).unwrap();
    }
    let u = e.poll(&s.mount).unwrap();
    assert!(u.files.is_empty() && u.finished.is_empty(), "{u:?}");

    // The same name can be used again.
    fs::write(s.file(name), "back").unwrap();
    assert_eq!(s.until_finished(&mut e, name, b"back"), Outcome::OnGoogle);
}

fn percent(p: &Progress) -> Option<u8> {
    if let Progress::Uploading { percent, .. } = p { *percent } else { None }
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn progress_tells_uploads_and_downloads_apart() {
    let s = Sandbox::with_progress(&["--bwlimit", "4M"]);
    let mut e = s.engine();
    fs::write(s.remote("down"), vec![b'd'; 6_000_000]).unwrap();
    for d in ["a b", "x", "y"] {
        fs::create_dir(s.file(d)).unwrap();
    }
    let sizes = BTreeMap::from([("a b/\u{e9}t\u{e9}.bin", 8_000_000), ("x/same", 4_000_000), ("y/same", 3_000_000)]);
    for (name, size) in &sizes {
        fs::write(s.file(name), vec![b'u'; *size]).unwrap();
    }
    let mut reading = Command::new("cksum").arg(s.file("down")).stdout(std::process::Stdio::null()).spawn().unwrap();
    let mut best: BTreeMap<String, u8> = BTreeMap::new();
    let (mut done, mut speeds, mut downs) = (0, 0, 0);
    let begun = Instant::now();
    while done < sizes.len() {
        let u = e.poll(&s.mount).unwrap();
        for (name, p) in progress::of(&u.files, s.mount.socket.as_deref().unwrap()) {
            if name == "down" {
                assert!(matches!(p, Progress::Downloading { percent: Some(..=99), .. }), "{p:?}");
                downs += 1;
                assert!(progress::is_moving(s.mount.socket.as_deref().unwrap()));
                continue;
            }
            assert!(!matches!(p, Progress::Downloading { .. }), "{name} is an upload");
            let size = sizes[name.as_str()] as u64;
            assert_eq!(u.files[&name].state, State::Waiting);
            let Progress::Uploading { percent: Some(p), sent, speed, .. } = p else { continue };
            assert!(p <= 99 && sent <= size, "{name}: {p}% {sent}");
            assert!(u64::from(p) == (sent * 100 / size).min(99), "{name}: {p}% isn't {sent} of {size}");
            speeds += usize::from(speed.is_some());
            let b = best.entry(name).or_default();
            *b = p.max(*b);
        }
        done += u.finished.iter().filter(|f| f.outcome == Outcome::OnGoogle).count();
        assert!(begun.elapsed() < Duration::from_secs(40), "{best:?}");
        sleep(Duration::from_millis(100));
    }
    assert!(reading.wait().unwrap().success(), "the download didn't work, so this proved less");
    assert!(best.len() == 3 && best.values().all(|p| *p > 50) && speeds > 0 && downs > 0, "{best:?} {speeds} {downs}");
    sleep(Duration::from_secs(1));
    assert!(!progress::is_moving(s.mount.socket.as_deref().unwrap()));
    assert!(s.progress(&mut e).is_empty());
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn progress_through_a_failure_an_edit_and_a_kill() {
    let mut s = Sandbox::with_progress(&["--bwlimit", "4M"]);
    let mut e = s.engine();
    let lock = |s: &Sandbox, mode| fs::set_permissions(s.dir.path().join("remote"), fs::Permissions::from_mode(mode)).unwrap();
    lock(&s, 0o555);
    fs::write(s.file("fails"), "x").unwrap();
    s.until_progress(&mut e, "fails", |p| matches!(p, Progress::Retrying { tries: 2.. }));
    lock(&s, 0o755);
    assert_eq!(s.until_finished(&mut e, "fails", b"x"), Outcome::OnGoogle);

    // rclone sends about 5 MB in one burst when an upload starts, so the file must be much bigger
    // than that for its progress to be seen going back.
    let mut big = vec![b'x'; 40_000_000];
    fs::write(s.file("big"), &big).unwrap();
    s.until_progress(&mut e, "big", |p| percent(p) >= Some(40));
    let mut f = OpenOptions::new().write(true).open(s.file("big")).unwrap();
    f.write_all(b"NEW").unwrap();
    drop(f);
    s.until_progress(&mut e, "big", |p| percent(p).is_some_and(|p| p < 30));

    // With rclone gone there is no progress, and the states carry on. It resumes afterwards.
    s.kill();
    s.rclone.as_mut().unwrap().child.wait().unwrap();
    assert!(s.progress(&mut e).is_empty());
    assert_eq!(s.state(&mut e, "big"), Some(State::Waiting));
    s.restart();
    s.until_progress(&mut e, "big", |p| percent(p).is_some());
    big[..3].copy_from_slice(b"NEW");
    assert_eq!(s.until_finished(&mut e, "big", &big), Outcome::OnGoogle);
}
