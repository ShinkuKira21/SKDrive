//! How the background program tells the window what it sees: one JSON message a line, over a
//! private Unix socket. It goes one way only, so a window can't change what has been announced.
//!
//! Rule numbers here refer to docs/feats/upload-status/design-window-link.md.
use crate::{
    buffer::Scan,
    downloads::Downloaded,
    here::Past,
    keep::{DriveView, Place},
    progress::Progress,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    net::Shutdown,
    os::unix::{
        fs::{DirBuilderExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{sync_channel, SyncSender},
        Arc, Mutex, MutexGuard,
    },
    thread,
    time::{Duration, Instant},
};

/// Raise this when a message changes in a way an older window would misread (rule 3).
pub const VERSION: u32 = 6;
/// Rule 1.
pub const SILENCE: Duration = Duration::from_secs(10);
/// Rule 4: how many messages a window may be behind.
const BEHIND: usize = 256;
/// Rule 4: how long a window may read nothing. It can run twice, because a write that stops
/// part-way first reports the part it sent.
const SEND_LIMIT: Duration = Duration::from_secs(2);
const LONGEST_MESSAGE: usize = 64 << 20;

pub type Live = BTreeMap<String, Progress>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Message {
    Hello { version: u32 },
    /// Everything in one drive's buffer, never a list of changes.
    Files { drive: String, files: Scan },
    Progress { drive: String, files: Live },
    /// One drive's storage choices, and what is happening to its kept copies.
    Kept { drive: String, kept: DriveView },
    /// The kept folder, and the policy for new files.
    Place { place: Place },
    /// Newest first.
    Finished { files: Vec<Past> },
    /// Newest first.
    Downloaded { files: Vec<Downloaded> },
    /// Sent after every scan. A drive in neither list is no longer watched.
    Checked { read: Vec<String>, unread: Vec<String> },
    /// The person cancelled these downloads, so a window that is making one stops it. Never repeated.
    StopDownloads { files: Vec<(String, String)> },
}

/// `$XDG_RUNTIME_DIR/skdrive/status.sock`
pub fn socket_in(runtime: &Path) -> PathBuf {
    runtime.join("skdrive/status.sock")
}

/// What one scan saw. `None` for a drive that couldn't be read (rule 2).
pub type Look<'a> = Vec<(&'a str, Option<(&'a Scan, Live)>)>;

type Line = Arc<str>;

#[derive(Default)]
struct Shared {
    /// The latest message of each kind that a new window needs, in the order they are sent.
    current: BTreeMap<String, Line>,
    windows: Vec<SyncSender<Line>>,
}

impl Shared {
    fn send(&mut self, line: &Line) {
        // Never waits. A window that has fallen too far behind is dropped (rule 4).
        self.windows.retain(|w| w.try_send(line.clone()).is_ok());
    }
    fn update(&mut self, key: String, message: &Message) {
        let line = encode(message);
        if self.current.get(&key) != Some(&line) {
            self.send(&line);
            self.current.insert(key, line);
        }
    }
}

fn encode(message: &Message) -> Line {
    // Only maps with text keys, numbers and text, so this can't fail.
    let mut line = serde_json::to_string(message).expect("a message is always valid JSON");
    line.push('\n');
    line.into()
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// The background program's end.
pub struct Server {
    at: PathBuf,
    shared: Arc<Mutex<Shared>>,
    closing: Arc<AtomicBool>,
}

impl Server {
    /// Only call this while holding the background program's lock: a socket already there is
    /// taken to be a leftover, and is replaced.
    pub fn open(at: &Path) -> io::Result<Self> {
        let dir = at.parent().ok_or_else(|| io::Error::other("the socket needs a folder"))?;
        fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        match fs::remove_file(at) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let listener = UnixListener::bind(at)?;
        fs::set_permissions(at, fs::Permissions::from_mode(0o600))?;

        let shared = Arc::new(Mutex::new(Shared::default()));
        let closing = Arc::new(AtomicBool::new(false));
        let (s, c) = (shared.clone(), closing.clone());
        thread::spawn(move || {
            for window in listener.incoming() {
                if c.load(Ordering::Relaxed) {
                    return;
                }
                match window {
                    Ok(w) => welcome(w, &s),
                    // Out of file handles, for example. Don't spin.
                    Err(_) => thread::sleep(Duration::from_secs(1)),
                }
            }
        });
        Ok(Self { at: at.into(), shared, closing })
    }

    /// The storage choices. Call it before `show`, for the drives that are watched.
    pub fn show_kept(&self, place: Place, drives: BTreeMap<String, DriveView>) {
        let mut s = lock(&self.shared);
        s.update("place".into(), &Message::Place { place });
        for (drive, kept) in drives {
            s.update(format!("c:{drive}"), &Message::Kept { drive, kept });
        }
    }

    /// Downloads that ended. Call it before `show`.
    pub fn show_downloaded(&self, files: Vec<Downloaded>) {
        lock(&self.shared).update("downloaded".into(), &Message::Downloaded { files });
    }

    pub fn stop_downloads(&self, files: Vec<(String, String)>) {
        lock(&self.shared).send(&encode(&Message::StopDownloads { files }));
    }

    /// Call this after every scan, about every 3 seconds.
    pub fn show(&self, look: Look, finished: Vec<Past>) {
        let mut s = lock(&self.shared);
        let watched = |key: &str| ["finished", "downloaded", "place"].contains(&key) || look.iter().any(|(id, _)| key[2..] == **id);
        s.current.retain(|key, _| watched(key));
        let (mut read, mut unread) = (vec![], vec![]);
        for (id, seen) in look {
            let drive = id.to_string();
            match seen {
                Some((files, live)) => {
                    s.update(format!("a:{id}"), &Message::Files { drive: drive.clone(), files: files.clone() });
                    s.update(format!("b:{id}"), &Message::Progress { drive: drive.clone(), files: live });
                    read.push(drive);
                }
                None => unread.push(drive),
            }
        }
        s.update("finished".into(), &Message::Finished { files: finished });
        s.send(&encode(&Message::Checked { read, unread }));
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Relaxed);
        // Wakes the thread that is waiting for windows.
        let _ = UnixStream::connect(&self.at);
        let _ = fs::remove_file(&self.at);
        lock(&self.shared).windows.clear();
    }
}

fn welcome(mut window: UnixStream, shared: &Mutex<Shared>) {
    if window.set_write_timeout(Some(SEND_LIMIT)).is_err() {
        return;
    }
    let (to, lines) = sync_channel::<Line>(BEHIND);
    let mut s = lock(shared);
    // "Checked" is never repeated to a new window: that scan came before it was listening.
    for line in std::iter::once(&encode(&Message::Hello { version: VERSION })).chain(s.current.values()) {
        if to.try_send(line.clone()).is_err() {
            return;
        }
    }
    s.windows.push(to);
    drop(s);
    thread::spawn(move || {
        for line in lines {
            if window.write_all(line.as_bytes()).is_err() {
                break;
            }
        }
        let _ = window.shutdown(Shutdown::Both);
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Lost {
    /// Nothing is listening: the background program isn't running.
    NotRunning,
    /// It stopped checking, went away, or sent something unclear.
    Silent,
    /// The two halves are from different versions of SKDrive.
    OtherVersion,
}

/// The window's end. Reads until the link is lost, and says why. Call it again to reconnect.
/// Stops early, as `Silent`, once `keep` returns false.
pub fn follow(at: &Path, keep: impl Fn() -> bool, mut each: impl FnMut(Message)) -> Lost {
    let Ok(mut socket) = UnixStream::connect(at) else { return Lost::NotRunning };
    if socket.set_read_timeout(Some(Duration::from_millis(500))).is_err() {
        return Lost::Silent;
    }
    let (mut waiting, mut part) = (Vec::new(), vec![0; 64 << 10]);
    let (mut checked, mut greeted) = (Instant::now(), false);
    while keep() && checked.elapsed() < SILENCE {
        let n = match socket.read(&mut part) {
            Ok(0) => return Lost::Silent,
            Ok(n) => n,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => continue,
            Err(_) => return Lost::Silent,
        };
        // Only the new part can hold the end of a line.
        let mut from = waiting.len();
        waiting.extend_from_slice(&part[..n]);
        let mut done = 0;
        while let Some(end) = waiting[from..].iter().position(|b| *b == b'\n').map(|i| from + i) {
            let message = serde_json::from_slice::<Message>(&waiting[done..end]);
            (done, from) = (end + 1, end + 1);
            match message {
                Ok(Message::Hello { version }) if version == VERSION => greeted = true,
                Ok(Message::Hello { .. }) => return Lost::OtherVersion,
                Ok(m) if greeted => {
                    if matches!(m, Message::Checked { .. }) {
                        checked = Instant::now();
                    }
                    each(m);
                }
                _ => return Lost::Silent,
            }
        }
        waiting.drain(..done);
        if waiting.len() > LONGEST_MESSAGE {
            return Lost::Silent;
        }
    }
    Lost::Silent
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        buffer::{Entry, State},
        here::Here,
        tracker::{Finished, Outcome},
    };
    use std::sync::mpsc::{channel, Receiver};

    fn files(n: usize, state: State) -> Scan {
        (0..n).map(|i| (format!("Folder/File ü {i}"), Entry { size: 5, state, modified: String::new(), edit: false })).collect()
    }
    fn window(at: &Path) -> Receiver<Result<Message, Lost>> {
        let (to, from) = channel();
        let at = at.to_path_buf();
        thread::spawn(move || {
            let lost = follow(&at, || true, |m| drop(to.send(Ok(m))));
            let _ = to.send(Err(lost));
        });
        from
    }
    fn next(w: &Receiver<Result<Message, Lost>>) -> Result<Message, Lost> {
        w.recv_timeout(Duration::from_secs(15)).expect("nothing arrived")
    }
    fn checked(read: &[&str], unread: &[&str]) -> Result<Message, Lost> {
        let own = |a: &[&str]| a.iter().map(|s| s.to_string()).collect();
        Ok(Message::Checked { read: own(read), unread: own(unread) })
    }
    fn setup() -> (tempfile::TempDir, PathBuf, Server) {
        let d = tempfile::tempdir().unwrap();
        let at = socket_in(d.path());
        let s = Server::open(&at).unwrap();
        (d, at, s)
    }

    #[test]
    fn a_window_gets_the_whole_picture_then_only_what_changes() {
        let (_d, at, s) = setup();
        let (waiting, done) = (files(2, State::Waiting), files(2, State::OnGoogle));
        let live = Live::from([("Folder/File ü 0".into(), Progress::Uploading { percent: Some(40), sent: 2, speed: None, seconds_left: None })]);
        s.show(vec![("p", Some((&waiting, live.clone())))], vec![]);
        let w = window(&at);
        assert_eq!(next(&w), Ok(Message::Files { drive: "p".into(), files: waiting.clone() }));
        assert_eq!(next(&w), Ok(Message::Progress { drive: "p".into(), files: live.clone() }));
        assert_eq!(next(&w), Ok(Message::Finished { files: vec![] }));
        // The scan before it connected is not reported as a new one.
        s.show(vec![("p", Some((&waiting, live)))], vec![]);
        assert_eq!(next(&w), checked(&["p"], &[]));
        let f = Past { file: Finished { mount: "p".into(), path: "x".into(), size: 5, outcome: Outcome::OnGoogle, at: 1 }, here: Here::Yes };
        s.show(vec![("p", Some((&done, Live::new())))], vec![f.clone()]);
        assert_eq!(next(&w), Ok(Message::Files { drive: "p".into(), files: done }));
        assert_eq!(next(&w), Ok(Message::Progress { drive: "p".into(), files: Live::new() }));
        assert_eq!(next(&w), Ok(Message::Finished { files: vec![f] }));
        assert_eq!(next(&w), checked(&["p"], &[]));
    }

    #[test]
    fn rule_2_an_unread_drive_is_named_and_the_others_carry_on() {
        let (_d, at, s) = setup();
        let w = window(&at);
        while lock(&s.shared).windows.is_empty() {
            thread::sleep(Duration::from_millis(5));
        }
        let one = files(1, State::OnGoogle);
        s.show(vec![("good", Some((&one, Live::new()))), ("bad", None)], vec![]);
        assert!(matches!(next(&w), Ok(Message::Files { drive, .. }) if drive == "good"));
        next(&w).unwrap();
        next(&w).unwrap();
        assert_eq!(next(&w), checked(&["good"], &["bad"]));
    }

    #[test]
    fn a_drive_that_is_gone_is_not_told_to_new_windows() {
        let (_d, _at, s) = setup();
        s.show(vec![("old", Some((&files(1, State::OnGoogle), Live::new())))], vec![]);
        s.show(vec![], vec![]);
        assert_eq!(lock(&s.shared).current.keys().collect::<Vec<_>>(), ["finished"]);
    }

    #[test]
    fn rule_1_silence_and_a_closed_link_are_lost() {
        let (_d, at, s) = setup();
        let w = window(&at);
        let begun = Instant::now();
        assert_eq!(next(&w), Err(Lost::Silent));
        assert!(begun.elapsed() >= Duration::from_secs(9) && begun.elapsed() < Duration::from_secs(12));
        // The first one is still in the list, because nothing has been sent since it left.
        let w = window(&at);
        while lock(&s.shared).windows.len() < 2 {
            thread::sleep(Duration::from_millis(5));
        }
        drop(s);
        assert_eq!(next(&w), Err(Lost::Silent));
        assert_eq!(next(&window(&at)), Err(Lost::NotRunning));
    }

    #[test]
    fn rule_3_another_version_or_nonsense_is_not_believed() {
        for (says, lost) in [
            ("{\"type\":\"hello\",\"version\":999}\n", Lost::OtherVersion),
            ("{\"type\":\"checked\",\"read\":[],\"unread\":[]}\n", Lost::Silent),
            ("nonsense\n", Lost::Silent),
            ("{\"type\":\"hello\",\"version\":6}\n{\"type\":\"new\"}\n", Lost::Silent),
        ] {
            let d = tempfile::tempdir().unwrap();
            let at = d.path().join("s");
            let l = UnixListener::bind(&at).unwrap();
            thread::spawn(move || {
                let (mut c, _) = l.accept().unwrap();
                c.write_all(says.as_bytes()).unwrap();
                thread::sleep(Duration::from_secs(3));
            });
            assert_eq!(next(&window(&at)), Err(lost), "{says}");
        }
    }

    #[test]
    fn rule_4_a_stuck_window_is_dropped_and_never_holds_up_a_scan() {
        let (_d, at, s) = setup();
        let _stuck = UnixStream::connect(&at).unwrap();
        while lock(&s.shared).windows.is_empty() {
            thread::sleep(Duration::from_millis(5));
        }
        let big = [files(5000, State::Waiting), files(5000, State::OnGoogle)];
        let begun = Instant::now();
        while !lock(&s.shared).windows.is_empty() {
            assert!(begun.elapsed() < Duration::from_secs(10), "it was never dropped");
            for f in &big {
                let one = Instant::now();
                s.show(vec![("p", Some((f, Live::new())))], vec![]);
                assert!(one.elapsed() < Duration::from_millis(500), "{:?}", one.elapsed());
            }
            thread::sleep(Duration::from_millis(200));
        }
        // A good window still gets everything.
        let w = window(&at);
        assert!(matches!(next(&w), Ok(Message::Files { files, .. }) if files.len() == 5000));
    }

    #[test]
    fn only_this_user_can_reach_it_and_a_leftover_is_replaced() {
        let (_d, at, s) = setup();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(at.parent().unwrap()), mode(&at)), (0o700, 0o600));
        std::mem::forget(s); // killed, so its socket file stays
        let s = Server::open(&at).unwrap();
        let w = window(&at);
        s.show(vec![], vec![]);
        assert!(next(&w).is_ok());
    }
}
