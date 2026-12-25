//! Runs the engine against a real rclone mount of a local folder. Nothing goes to the internet.
//! Needs rclone and FUSE: `cargo test --test real_rclone -- --ignored`
use skdrive_engine::{
    buffer::State,
    engine::Engine,
    mounts::{is_connected, parse_unit, Folders, Mount},
    tracker::Outcome,
};
use std::{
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
    let child = Command::new("rclone")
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
        let dir = tempfile::tempdir().unwrap();
        for d in ["remote", "mnt", "cache"] {
            fs::create_dir(dir.path().join(d)).unwrap();
        }
        fs::write(dir.path().join("conf"), "[t]\ntype = local\n").unwrap();
        // Read the mount from a service, so where rclone really keeps its records is tested too.
        let p = dir.path().display();
        let unit = format!("[Service]\nExecStart=/usr/bin/rclone mount t:{p}/remote {p}/mnt --cache-dir {p}/cache\n");
        let none = Folders { home: String::new(), runtime: String::new() };
        let mount = parse_unit("t", &unit, &none).unwrap();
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
