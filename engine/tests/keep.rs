//! Runs the storage choices against a real rclone mount of a local folder. Nothing goes to the
//! internet. Needs rclone and FUSE: `cargo test --test keep -- --ignored`
use skdrive_engine::{
    ask::{Answer, Question},
    google,
    keep::{now, Doing, Keeper, Note},
    buffer,
    mounts::{is_connected, parse_unit, Folders, Mount},
    policy::{Policy, DAY},
};
use std::{
    fs::{self, File},
    io::{Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::Arc,
    thread::{self, sleep},
    time::{Duration, Instant},
};

struct Box_ {
    rclone: Option<Child>,
    mount: Mount,
    keeper: Arc<Keeper>,
    dir: tempfile::TempDir,
}

impl Drop for Box_ {
    fn drop(&mut self) {
        self.stop();
    }
}

fn bin(path: &Path) -> std::io::Result<()> {
    let to = path.ancestors().find(|p| p.join("binned").is_dir()).unwrap().join("binned");
    fs::rename(path, to.join(path.file_name().unwrap()))
}

impl Box_ {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for d in ["google", "Drive", "cache", "kept", "binned"] {
            fs::create_dir(dir.path().join(d)).unwrap();
        }
        let p = dir.path().display();
        fs::write(dir.path().join("conf"), "[t]\ntype = local\n").unwrap();
        // Stands in for losing the internet: rclone fails while a file called `offline` is there.
        let script = format!("#!/bin/sh\necho \"$1 $2 $3\" >> '{p}/calls'\n[ -e '{p}/slow' ] && sleep 3\n[ -e '{p}/offline' ] && {{ echo 'no such host' >&2; exit 1; }}\nexec rclone \"$@\"\n");
        fs::write(dir.path().join("rclone"), script).unwrap();
        fs::set_permissions(dir.path().join("rclone"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(dir.path().join("kept/.skdrive-kept"), "").unwrap();
        fs::write(dir.path().join("choices.json"), format!("{{\"folder\":\"{p}/kept\"}}")).unwrap();
        let unit = format!("[Service]\nExecStart={p}/rclone mount t:{p}/google {p}/Drive --cache-dir {p}/cache --vfs-cache-mode full --config {p}/conf\n");
        let mount = parse_unit("t", &unit, &Folders { home: String::new(), runtime: String::new() }).unwrap();
        let keeper = Self::keeper(dir.path(), &mount);
        let mut b = Self { rclone: None, mount, keeper, dir };
        b.start();
        b
    }
    fn keeper(dir: &Path, mount: &Mount) -> Arc<Keeper> {
        let (mut k, damaged) = Keeper::open(dir.join("choices.json")).unwrap();
        assert!(damaged.is_none());
        (k.spare, k.bin) = (0, bin);
        k.set_mounts(std::slice::from_ref(mount));
        Arc::new(k)
    }
    /// As if the program had been killed and started again.
    fn again(&mut self) {
        self.keeper = Self::keeper(self.dir.path(), &self.mount);
    }
    fn start(&mut self) {
        let m = &self.mount;
        let c = Command::new("rclone").env_remove("RCLONE_RC").env_remove("RCLONE_RC_ADDR")
            .args(["--config"]).arg(m.config.as_ref().unwrap()).args(["mount", &m.remote]).arg(&m.path).arg("--cache-dir").arg(&m.cache)
            .args(["--vfs-cache-mode", "full", "--vfs-write-back", "1s", "--dir-cache-time", "100ms", "--attr-timeout", "10ms"]).spawn().unwrap();
        self.rclone = Some(c);
        self.until("the mount", || is_connected(&m.path));
    }
    fn stop(&mut self) {
        if let Some(mut c) = self.rclone.take() {
            let _ = c.kill();
            let _ = c.wait();
            let _ = Command::new("fusermount3").arg("-uzq").arg(&self.mount.path).status();
        }
    }
    fn at(&self, p: &str) -> PathBuf {
        self.dir.path().join(p)
    }
    fn google(&self, p: &str, text: &str) {
        let to = self.at("google").join(p);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::write(to, text).unwrap();
        sleep(Duration::from_millis(150)); // The mount lists it afresh after this.
    }
    /// Saves a kept copy as an editor would, dated so that it counts as finished.
    fn edit(&self, p: &str, text: &str) {
        fs::write(self.at("kept/Drive").join(p), text).unwrap();
    }
    fn read(&self, p: &str) -> String {
        fs::read_to_string(self.at(p)).unwrap_or_else(|_| "-".into())
    }
    fn choose(&self, p: &str, policy: Policy) {
        let q = Question::Choose { drive: "t".into(), items: vec![(p.into(), Some(policy))] };
        assert!(matches!(self.keeper.answer(q), Answer::Done { .. }));
    }
    /// A pass a little later, so what was just saved counts as finished.
    fn pass(&self) -> Vec<Note> {
        self.pass_in(10)
    }
    fn pass_in(&self, seconds: u64) -> Vec<Note> {
        self.keeper.pass(std::slice::from_ref(&self.mount), now() + seconds)
    }
    fn doing(&self, p: &str) -> Option<Doing> {
        self.keeper.view().1["t"].files.get(p).cloned()
    }
    fn until(&self, what: &str, done: impl Fn() -> bool) {
        let begun = Instant::now();
        while !done() {
            assert!(begun.elapsed() < Duration::from_secs(15), "{what} took too long");
            sleep(Duration::from_millis(50));
        }
    }
    fn uploaded(&self, p: &str) {
        self.until("the upload", || buffer::state_of(&self.mount.meta_root, p) == Some(buffer::State::OnGoogle));
    }
    fn calls(&self) -> usize {
        self.read("calls").lines().count()
    }
    fn names(&self, folder: &str) -> Vec<String> {
        let mut n: Vec<_> = fs::read_dir(self.at(folder)).into_iter().flatten().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        n.sort();
        n
    }
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn keeps_refreshes_and_clears() {
    let b = Box_::new();
    b.google("a/one ü.txt", "one");
    b.google("a/in/two.txt", "two");
    b.google("a/#three.txt", "three");
    b.google("other.txt", "other");
    b.choose("a", Policy::Keep);
    b.choose("a/#three.txt", Policy::Cloud);
    assert_eq!(b.pass(), []);
    assert_eq!((b.read("kept/Drive/a/one ü.txt"), b.read("kept/Drive/a/in/two.txt")), ("one".into(), "two".into()));
    assert_eq!((b.names("kept/Drive"), b.names("kept/Drive/a")), (vec!["a".into()], vec!["in".into(), "one ü.txt".into()]));
    assert_eq!(b.doing("a/in/two.txt"), Some(Doing::Kept));
    // Nothing changed, so Google isn't asked again.
    let calls = b.calls();
    b.pass();
    assert_eq!(b.calls(), calls);

    // Changed on Google, and a file added there.
    b.google("a/one ü.txt", "one, changed");
    b.google("a/new.txt", "new");
    b.pass();
    assert_eq!((b.read("kept/Drive/a/one ü.txt"), b.read("kept/Drive/a/new.txt")), ("one, changed".into(), "new".into()));

    // Deleted from the kept folder: Google keeps it, and it comes back.
    fs::remove_file(b.at("kept/Drive/a/new.txt")).unwrap();
    b.pass();
    assert_eq!((b.read("kept/Drive/a/new.txt"), b.read("google/a/new.txt")), ("new".into(), "new".into()));

    // Deleted on Google: the copy goes to the bin.
    fs::remove_file(b.at("google/a/new.txt")).unwrap();
    sleep(Duration::from_millis(150));
    b.pass();
    assert_eq!((b.names("binned"), b.read("kept/Drive/a/new.txt")), (vec!["new.txt".into()], "-".into()));

    // Cloud only clears every copy, but nothing on Google.
    b.choose("a", Policy::Cloud);
    b.pass();
    assert_eq!(b.names("kept/Drive"), [] as [&str; 0]);
    assert_eq!((b.read("google/a/one ü.txt"), b.read("google/a/in/two.txt")), ("one, changed".into(), "two".into()));
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn edits_go_to_google_and_nothing_is_lost_when_both_change() {
    let b = Box_::new();
    b.google("d/f.txt", "first");
    b.choose("d", Policy::Keep);
    b.pass();
    b.edit("d/f.txt", "edited here");
    // It may still be being written.
    b.pass_in(0);
    assert_eq!(b.read("google/d/f.txt"), "first");
    assert_eq!(b.pass(), []);
    assert_eq!((b.read("google/d/f.txt"), b.doing("d/f.txt")), ("edited here".into(), Some(Doing::Kept)));

    b.edit("d/f.txt", "again here");
    b.google("d/f.txt", "changed there");
    let notes = b.pass();
    let [Note::BothChanged { name, copy }] = &notes[..] else { panic!("{notes:?}") };
    assert_eq!(name, "f.txt");
    assert_eq!((b.read("google/d/f.txt"), b.read(&format!("google/d/{copy}"))), ("changed there".into(), "again here".into()));
    assert_eq!(b.read("kept/Drive/d/f.txt"), "changed there");
    sleep(Duration::from_millis(150));
    assert_eq!(b.pass(), []);
    assert_eq!(b.names("google/d").len(), 2, "only one extra copy is ever made");

    // Edited here and deleted there: it goes back.
    b.edit("d/f.txt", "last words");
    fs::remove_file(b.at("google/d/f.txt")).unwrap();
    sleep(Duration::from_millis(150));
    assert_eq!(b.pass(), [Note::SentAgain { name: "f.txt".into() }]);
    assert_eq!(b.read("google/d/f.txt"), "last words");

    // The same edit in both places is no conflict.
    b.edit("d/f.txt", "same");
    b.google("d/f.txt", "same");
    assert_eq!(b.pass(), []);
    assert_eq!(b.names("google/d").len(), 2);
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn offline_nothing_is_cleared_or_taken_for_deleted() {
    let mut b = Box_::new();
    b.google("d/f.txt", "first");
    b.google("d/g.txt", "second");
    b.choose("d", Policy::Keep);
    b.pass();
    fs::write(b.at("offline"), "").unwrap();
    b.edit("d/f.txt", "edited offline");
    b.choose("d", Policy::Cloud);
    for f in ["f.txt", "g.txt"] {
        fs::rename(b.at("google/d").join(f), b.at("google").join(f)).unwrap(); // looks deleted to the mount
    }
    sleep(Duration::from_millis(150));
    b.pass();
    assert_eq!((b.read("kept/Drive/d/f.txt"), b.read("kept/Drive/d/g.txt")), ("edited offline".into(), "second".into()));
    assert_eq!((b.names("binned").len(), b.keeper.unsent()), (0, 1));
    assert!(matches!(b.keeper.answer(Question::Open { drive: "t".into(), path: "d/g.txt".into() }), Answer::Open { kept: Some(_) }));
    for f in ["f.txt", "g.txt"] {
        fs::rename(b.at("google").join(f), b.at("google/d").join(f)).unwrap();
    }
    // Restarted, and with the drive itself gone too.
    b.again();
    b.stop();
    b.pass();
    assert_eq!(b.read("kept/Drive/d/f.txt"), "edited offline");
    fs::remove_file(b.at("offline")).unwrap();
    b.start();
    b.pass();
    assert_eq!((b.read("google/d/f.txt"), b.read("kept/Drive/d/g.txt")), ("edited offline".into(), "-".into()));
    b.pass();
    assert_eq!((b.names("kept/Drive"), b.keeper.unsent()), (vec![], 0));
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn cloud_only_waits_for_an_upload_and_for_an_app() {
    let b = Box_::new();
    b.google("f.txt", "first");
    b.choose("f.txt", Policy::Keep);
    b.pass();
    // Edited through the Google folder, and not uploaded yet.
    let mut open = File::options().append(true).open(b.at("Drive/f.txt")).unwrap();
    open.write_all(b", more").unwrap();
    b.choose("f.txt", Policy::Cloud);
    b.until("the edit", || buffer::state_of(&b.mount.meta_root, "f.txt") == Some(buffer::State::Waiting));
    b.pass();
    assert_eq!((b.read("kept/Drive/f.txt"), b.doing("f.txt")), ("first".into(), Some(Doing::Later)));
    drop(open);
    b.uploaded("f.txt");
    let mut reader = Command::new("sleep").arg("30").stdin(File::open(b.at("kept/Drive/f.txt")).unwrap()).spawn().unwrap();
    b.pass();
    assert_eq!(b.read("kept/Drive/f.txt"), "first", "an app has it open");
    reader.kill().unwrap();
    reader.wait().unwrap();
    b.pass();
    assert_eq!((b.read("kept/Drive/f.txt"), b.read("google/f.txt")), ("-".into(), "first, more".into()));
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn new_files_get_the_chosen_policy() {
    let b = Box_::new();
    b.google("old.txt", "old");
    b.google("cloud/x", "x");
    b.choose("cloud", Policy::Cloud);
    let look = || {
        let scan = buffer::scan(&b.mount.meta_root).unwrap();
        b.keeper.saw(&b.mount, &scan, false).unwrap();
    };
    for f in ["new.txt", "cloud/new.txt", "auto.txt"] {
        fs::write(b.at("Drive").join(f), "new").unwrap();
    }
    File::options().append(true).open(b.at("Drive/old.txt")).unwrap().write_all(b"!").unwrap();
    b.until("the records", || {
        look();
        b.keeper.view().1["t"].choices.len() == 3
    });
    let choices = b.keeper.view().1["t"].choices.clone();
    assert_eq!(choices.keys().collect::<Vec<_>>(), ["auto.txt", "cloud", "new.txt"]);
    // A person's choice stands, although it is still uploading.
    b.choose("auto.txt", Policy::Auto);
    look();
    assert!(!b.keeper.view().1["t"].choices.contains_key("auto.txt"));
    for f in ["new.txt", "auto.txt", "cloud/new.txt", "old.txt"] {
        b.uploaded(f);
    }
    look();
    let calls = b.read("calls").matches("copy").count();
    b.pass();
    assert_eq!((b.read("kept/Drive/new.txt"), b.names("kept/Drive")), ("new".into(), vec!["new.txt".into()]));
    assert_eq!(b.read("calls").matches("copy").count(), calls, "it came from the buffer, not from Google");
    // Not enough room: it goes back to Automatic, and says so.
    let mut small = Keeper::open(b.at("choices.json")).unwrap().0;
    small.spare = u64::MAX;
    fs::write(b.at("Drive/big.txt"), "big").unwrap();
    b.until("its record", || {
        small.saw(&b.mount, &buffer::scan(&b.mount.meta_root).unwrap(), false).unwrap();
        small.view().1["t"].choices.contains_key("big.txt")
    });
    b.uploaded("big.txt");
    assert_eq!(small.pass(std::slice::from_ref(&b.mount), now() + 10), [Note::NoRoom { name: "big.txt".into() }]);
    assert!(!small.view().1["t"].choices.contains_key("big.txt"));
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn no_room_is_found_before_anything_is_downloaded() {
    let b = Box_::new();
    b.google("d/a", "aaaa");
    b.google("d/b", "bbbb");
    b.choose("d", Policy::Keep);
    let mut k = Keeper::open(b.at("choices.json")).unwrap().0;
    k.spare = u64::MAX;
    k.pass(std::slice::from_ref(&b.mount), now());
    assert_eq!(k.view().1["t"].files["d/a"], Doing::NoRoom { needed: 8, free: 0 });
    assert_eq!(b.names("kept"), [".skdrive-incoming", ".skdrive-kept"]);
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn thirty_days_from_the_last_open_in_either_place() {
    let b = Box_::new();
    for f in ["d/unopened", "d/drive", "single"] {
        b.google(f, f);
    }
    b.choose("d", Policy::Thirty);
    b.choose("single", Policy::Thirty);
    b.pass();
    assert_eq!(b.names("kept/Drive/d"), ["drive", "unopened"]);
    b.pass_in(29 * DAY);
    assert_eq!(b.names("kept/Drive/d"), ["drive", "unopened"]);
    b.pass_in(31 * DAY);
    assert_eq!((b.names("kept/Drive"), b.doing("d/unopened")), (vec![], Some(Doing::Cleared)));
    let choices = b.keeper.view().1["t"].choices.clone();
    assert_eq!((choices["single"], choices["d"]), (Policy::Cloud, Policy::Thirty));
    // Opened again through the Google folder, so it is kept again. The other one isn't.
    File::open(b.at("Drive/d/drive")).unwrap().read_to_end(&mut vec![]).unwrap();
    b.until("the record", || buffer::opened(&b.mount.meta_root, "d/drive").is_some_and(|t| t + 5 > now()));
    b.pass();
    assert_eq!(b.names("kept/Drive/d"), ["drive"]);
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn a_rename_takes_the_choice_and_the_copy_with_it() {
    let b = Box_::new();
    b.google("d/f.txt", "f");
    b.google("s.txt", "s");
    b.choose("d", Policy::Keep);
    b.choose("s.txt", Policy::Keep);
    b.pass();
    for (from, to) in [("d", "e"), ("s.txt", "z.txt")] {
        fs::rename(b.at("Drive").join(from), b.at("Drive").join(to)).unwrap();
        b.keeper.answer(Question::Renamed { drive: "t".into(), from: from.into(), to: to.into() });
    }
    sleep(Duration::from_millis(150));
    let copies = b.read("calls").matches("copy").count();
    b.pass();
    assert_eq!((b.read("kept/Drive/e/f.txt"), b.read("kept/Drive/z.txt"), b.names("kept/Drive")), ("f".into(), "s".into(), vec!["e".into(), "z.txt".into()]));
    assert_eq!((b.read("calls").matches("copy").count(), b.names("binned").len()), (copies, 0));
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn a_lost_record_or_kept_drive_loses_nothing() {
    let mut b = Box_::new();
    b.google("d/f.txt", "f");
    b.google("d/g.txt", "g");
    b.choose("d", Policy::Keep);
    let before = fs::read(b.at("choices.json")).unwrap();
    b.pass();
    // Killed after the copies were put in place and before that was saved. One was then edited.
    fs::write(b.at("choices.json"), before).unwrap();
    b.edit("d/g.txt", "edited");
    b.again();
    let notes = b.pass();
    assert_eq!((b.read("google/d/f.txt"), b.read("google/d/g.txt"), notes.len()), ("f".into(), "g".into(), 1));
    assert!(b.names("google/d").iter().any(|n| b.read(&format!("google/d/{n}")) == "edited"));
    // The drive holding the kept folder is away: an empty folder is in its place.
    fs::rename(b.at("kept"), b.at("away")).unwrap();
    fs::create_dir(b.at("kept")).unwrap();
    b.pass();
    assert!(!b.keeper.view().0.available);
    assert_eq!((b.names("kept").len(), b.names("google/d").len()), (0, 3));
    fs::remove_dir(b.at("kept")).unwrap();
    fs::rename(b.at("away"), b.at("kept")).unwrap();
    b.pass();
    assert_eq!((b.keeper.view().0.available, b.doing("d/f.txt")), (true, Some(Doing::Kept)));
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn a_change_of_mind_stops_a_download_and_opening_knows_what_is_newer() {
    let b = Box_::new();
    b.google("f.txt", "first");
    b.choose("f.txt", Policy::Keep);
    b.pass();
    let open = || match b.keeper.answer(Question::Open { drive: "t".into(), path: "f.txt".into() }) {
        Answer::Open { kept } => kept.is_some(),
        other => panic!("{other:?}"),
    };
    assert!(open());
    b.google("f.txt", "newer");
    assert!(!open());
    // Too slow to say, so the kept copy is used.
    fs::write(b.at("slow"), "").unwrap();
    let begun = Instant::now();
    assert!(open());
    assert!(begun.elapsed() < Duration::from_millis(2600), "{:?}", begun.elapsed());

    b.google("big", "big");
    b.choose("big", Policy::Keep);
    let (k, m) = (b.keeper.clone(), b.mount.clone());
    let pass = thread::spawn(move || k.pass(&[m], now()));
    b.until("the download", || b.doing("big") == Some(Doing::Downloading));
    b.choose("big", Policy::Auto);
    b.choose("f.txt", Policy::Auto);
    pass.join().unwrap();
    assert_eq!(b.read("kept/Drive/big"), "-");
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn deleting_takes_the_choice_and_even_an_unsent_edit_with_it() {
    let b = Box_::new();
    for f in ["d/f.txt", "d/in/g.txt", "dd.txt"] {
        b.google(f, f);
        b.choose(f, Policy::Keep);
    }
    b.choose("d", Policy::Keep);
    b.pass();
    b.edit("d/f.txt", "not sent yet");
    fs::remove_dir_all(b.at("Drive/d")).unwrap();
    b.keeper.answer(Question::Deleted { drive: "t".into(), path: "d".into() });
    sleep(Duration::from_millis(150));
    assert_eq!(b.pass(), []);
    assert_eq!((b.names("google"), b.names("kept/Drive")), (vec!["dd.txt".into()], vec!["dd.txt".into()]));
    assert_eq!(b.read("binned/d/f.txt"), "not sent yet");
    assert_eq!(b.keeper.view().1["t"].choices.keys().collect::<Vec<_>>(), ["dd.txt"]);
}

/// rclone is replaced here, because a local folder has no shortcuts.
#[test]
#[ignore = "needs rclone and FUSE"]
fn a_folder_shortcut_is_found_at_any_depth() {
    let b = Box_::new();
    let look = |script: &str, path: &str| {
        let m = Mount { rclone: b.at("fake"), ..b.mount.clone() };
        fs::write(b.at("fake"), format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(b.at("fake"), fs::Permissions::from_mode(0o755)).unwrap();
        google::shortcut_in(&m, path)
    };
    let says = |parent: &str, inside: &str| format!("case \"$*\" in *-R*) printf '%s' '{inside}';; *) printf '%s' '{parent}';; esac");
    let plain = r#"[{"Path":"a","ID":"1"},{"Path":"b","ID":"2"}]"#;
    let link = r#"[{"Path":"a","ID":"9\\t1"}]"#.replace("\\\\", "\\");
    assert_eq!(look(&says(plain, plain), "x/a").unwrap(), None);
    assert_eq!(look(&says(&link, "[]"), "x/a").unwrap(), Some("x/a".into()));
    assert_eq!(look(&says(plain, &link), "x/b").unwrap(), Some("x/b/a".into()));
    // Not listed, or no answer: never taken for "no shortcuts".
    assert!(look(&says(plain, "[]"), "x/c").is_err());
    assert!(look("exit 1", "x/a").is_err());
    // The real rclone on ordinary folders.
    b.google("p/q/r.txt", "r");
    assert_eq!(google::shortcut_in(&b.mount, "p").unwrap(), None);
    assert_eq!(google::shortcut_in(&b.mount, "p/q").unwrap(), None);
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn google_is_asked_what_a_folder_holds() {
    let mut b = Box_::new();
    let names = |b: &Box_, folder: &str| {
        let found = google::names_in(&b.mount, folder, Duration::from_secs(20)).map_err(|_| ())?;
        let mut n: Vec<_> = found.unwrap().into_iter().map(|n| (n.name, n.dir)).collect();
        n.sort();
        Ok::<_, ()>(n)
    };
    fs::create_dir_all(b.at("google/Work/old")).unwrap();
    fs::create_dir_all(b.at("google/Apex")).unwrap();
    for f in ["Work/ünï [1] & more.txt", "Work/old/x", "Apex/x", "top"] {
        fs::write(b.at("google").join(f), "x").unwrap();
    }
    let has = |n: &[(&str, bool)]| Ok(n.iter().map(|(n, d)| (n.to_string(), *d)).collect::<Vec<_>>());
    assert_eq!(names(&b, ""), has(&[("Apex", true), ("Work", true), ("top", false)]));
    b.mount.hides = Some(vec!["/Apex/**".into(), "/Work/old/**".into()]);
    assert_eq!(names(&b, ""), has(&[("Work", true), ("top", false)]));
    assert_eq!(names(&b, "Work"), has(&[("ünï [1] & more.txt", false)]));
    b.mount.hides = None;
    assert_eq!(google::names_in(&b.mount, "", Duration::from_secs(20)).unwrap(), None);
    b.mount.hides = Some(vec![]);
    assert_eq!(names(&b, "nowhere"), Err(()));
    fs::write(b.at("offline"), "").unwrap();
    assert_eq!(names(&b, ""), Err(()));
    fs::remove_file(b.at("offline")).unwrap();
    fs::write(b.at("slow"), "").unwrap();
    let begun = Instant::now();
    assert!(google::names_in(&b.mount, "", Duration::from_millis(500)).is_err());
    assert!(begun.elapsed() < Duration::from_secs(5));
}

#[test]
#[ignore = "needs rclone and FUSE"]
fn shared_with_me_is_asked_for_by_name_and_never_changed() {
    let mut b = Box_::new();
    b.google("f.txt", "theirs");
    b.choose("f.txt", Policy::Keep);
    b.pass();
    b.edit("f.txt", "edited here");
    sleep(Duration::from_millis(150));
    b.mount.shared = true;
    b.again();
    // An edit and a choice from before it was Shared with me go nowhere.
    assert_eq!(b.pass(), []);
    assert_eq!(b.read("google/f.txt"), "theirs");
    assert!(google::send(&b.mount, &b.at("kept/Drive/f.txt"), "f.txt").is_err());
    assert_eq!((b.read("google/f.txt"), b.names("google")), ("theirs".into(), vec!["f.txt".to_string()]));
    let asked = b.keeper.answer(Question::Choose { drive: "t".into(), items: vec![("f.txt".into(), Some(Policy::Cloud))] });
    assert!(matches!(asked, Answer::Failed { .. }));
    // Every question to Google says which list it is about.
    fs::write(b.at("fake"), format!("#!/bin/sh\necho \"$*\" >> '{}'\necho '[]'\n", b.at("asked").display())).unwrap();
    fs::set_permissions(b.at("fake"), fs::Permissions::from_mode(0o755)).unwrap();
    let m = Mount { rclone: b.at("fake"), ..b.mount.clone() };
    google::names_in(&m, "", Duration::from_secs(5)).unwrap().unwrap();
    google::look(&m, ["f.txt".to_string()].iter(), &b.at("list"), None).unwrap();
    google::fetch(&m, ["f.txt".to_string()].iter(), &b.at("to"), &b.at("list"), || true).unwrap();
    let asked = b.read("asked");
    assert_eq!(asked.lines().count(), 3);
    assert!(asked.lines().all(|l| l.contains("--drive-shared-with-me")), "{asked}");
}
