//! Looks for finished files in their drives, so a file that has gone isn't still called On Google.
//! It only looks at names, and never opens a file.
//!
//! See "Finished files" in docs/feats/upload-status/design-window-link.md.
use crate::{
    mounts::is_connected,
    tracker::{Finished, Outcome},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{
        mpsc::{sync_channel, Receiver, SyncSender},
        Arc, Condvar, Mutex, MutexGuard,
    },
    thread,
    time::{Duration, Instant},
};

const AGAIN: Duration = Duration::from_secs(60);
/// An older answer is not believed: the drive has stopped answering.
const STALE: Duration = Duration::from_secs(180);
/// Most answers arrive well within this, so a new entry rarely has to say it wasn't checked.
const WAIT: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Here {
    Yes,
    /// The drive answered that there is no such file.
    Gone,
    Unchecked,
}

/// A finished file, and whether it is still in its drive.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Past {
    #[serde(flatten)]
    pub file: Finished,
    pub here: Here,
}

/// A path, and when it finished: an answer about an earlier upload says nothing about a later one.
type Key = (String, u64);
type Look = Arc<dyn Fn(&Path, &str) -> Here + Send + Sync>;

#[derive(Default)]
struct Answers {
    busy: bool,
    known: BTreeMap<Key, (Here, Instant)>,
}

#[derive(Default)]
struct Board {
    answers: Mutex<Answers>,
    done: Condvar,
}

impl Board {
    fn lock(&self) -> MutexGuard<'_, Answers> {
        self.answers.lock().unwrap_or_else(|e| e.into_inner())
    }
}

struct Drive {
    root: PathBuf,
    ask: SyncSender<BTreeSet<Key>>,
    board: Arc<Board>,
    asked: Option<Instant>,
}

pub struct Checker {
    look: Look,
    drives: BTreeMap<String, Drive>,
}

impl Default for Checker {
    fn default() -> Self {
        Self { look: Arc::new(look), drives: BTreeMap::new() }
    }
}

impl Checker {
    /// Call it after every scan, with the drives that are connected. It never waits for a drive that is stuck.
    pub fn check<'f>(&mut self, connected: &[(&str, &Path)], finished: impl Iterator<Item = &'f Finished>) -> Vec<Past> {
        let finished: Vec<_> = finished.collect();
        // Nothing found before a drive went away is believed when it comes back.
        self.drives.retain(|id, d| connected.iter().any(|(i, root)| i == id && *root == d.root));
        let until = Instant::now() + WAIT;
        let mut waiting = vec![];
        for (id, root) in connected {
            let wanted: BTreeSet<Key> = finished
                .iter()
                .filter(|f| f.mount == *id && f.outcome == Outcome::OnGoogle)
                .map(|f| (f.path.clone(), f.at))
                .collect();
            if wanted.is_empty() {
                continue;
            }
            let look = &self.look;
            let drive = self.drives.entry(id.to_string()).or_insert_with(|| Drive::new(root, look.clone()));
            if drive.start(wanted) {
                waiting.push(drive.board.clone());
            }
        }
        for board in waiting {
            let left = until.saturating_duration_since(Instant::now());
            drop(board.done.wait_timeout_while(board.lock(), left, |a| a.busy));
        }
        finished.into_iter().map(|f| Past { file: f.clone(), here: self.here(f) }).collect()
    }

    fn here(&self, f: &Finished) -> Here {
        let Some(drive) = self.drives.get(&f.mount) else { return Here::Unchecked };
        match drive.board.lock().known.get(&(f.path.clone(), f.at)) {
            Some((here, at)) if at.elapsed() < STALE => *here,
            _ => Here::Unchecked,
        }
    }
}

impl Drive {
    fn new(root: &Path, look: Look) -> Self {
        let (ask, asks) = sync_channel(1);
        let board = Arc::new(Board::default());
        let (at, b) = (root.to_path_buf(), board.clone());
        thread::spawn(move || answer(&at, &look, &asks, &b));
        Self { root: root.into(), ask, board, asked: None }
    }

    /// Whether a new look has begun.
    fn start(&mut self, wanted: BTreeSet<Key>) -> bool {
        let mut a = self.board.lock();
        let due = self.asked.is_none_or(|t| t.elapsed() >= AGAIN) || wanted.iter().any(|k| !a.known.contains_key(k));
        if a.busy || !due {
            return false;
        }
        a.busy = self.ask.try_send(wanted).is_ok();
        self.asked = Some(Instant::now());
        a.busy
    }
}

/// Runs on the drive's own thread, because looking can hang.
fn answer(root: &Path, look: &Look, asks: &Receiver<BTreeSet<Key>>, board: &Board) {
    for wanted in asks {
        for key in &wanted {
            let here = look(root, &key.0);
            board.lock().known.insert(key.clone(), (here, Instant::now()));
        }
        let mut a = board.lock();
        a.known.retain(|k, _| wanted.contains(k));
        a.busy = false;
        board.done.notify_all();
    }
}

fn look(root: &Path, path: &str) -> Here {
    // Without the mount, its empty folder would say that everything has gone.
    if !is_connected(root) {
        return Here::Unchecked;
    }
    let found = found(fs::symlink_metadata(root.join(path)));
    if is_connected(root) { found } else { Here::Unchecked }
}

fn found(looked: io::Result<fs::Metadata>) -> Here {
    match looked {
        Ok(m) if m.is_dir() => Here::Gone,
        Ok(_) => Here::Yes,
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => Here::Gone,
        Err(_) => Here::Unchecked,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn done(mount: &str, path: &str, at: u64) -> Finished {
        Finished { mount: mount.into(), path: path.into(), size: 5, outcome: Outcome::OnGoogle, at }
    }
    fn checker(look: impl Fn(&Path, &str) -> Here + Send + Sync + 'static) -> Checker {
        Checker { look: Arc::new(look), drives: BTreeMap::new() }
    }
    fn heres(past: &[Past]) -> Vec<Here> {
        past.iter().map(|p| p.here).collect()
    }

    #[test]
    fn only_a_clear_answer_counts() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("file"), "x").unwrap();
        fs::create_dir(d.path().join("dir")).unwrap();
        let at = |p: &str| found(fs::symlink_metadata(d.path().join(p)));
        assert_eq!([at("file"), at("dir"), at("none"), at("none/x"), at("file/x")], [Here::Yes, Here::Gone, Here::Gone, Here::Gone, Here::Gone]);
        assert_eq!(found(Err(io::Error::other("offline"))), Here::Unchecked);
        assert_eq!(look(d.path(), "file"), Here::Unchecked, "it isn't a mount");
    }

    #[test]
    fn a_drive_that_is_away_is_unchecked_and_looked_at_afresh_when_it_is_back() {
        let mut c = checker(|_, p| if p == "a" { Here::Yes } else { Here::Gone });
        let files = [done("p", "a", 1), done("p", "b", 1), Finished { outcome: Outcome::Unconfirmed, ..done("p", "a", 0) }];
        let on = [("p", Path::new("/p"))];
        assert_eq!(heres(&c.check(&on, files.iter())), [Here::Yes, Here::Gone, Here::Unchecked]);
        assert_eq!(heres(&c.check(&[], files.iter())), [Here::Unchecked; 3]);
        assert!(c.drives.is_empty());
        assert_eq!(heres(&c.check(&on, files.iter()))[0], Here::Yes);
    }

    #[test]
    fn a_new_upload_of_the_same_path_is_looked_for_again() {
        let there = Arc::new(Mutex::new(Here::Gone));
        let t = there.clone();
        let mut c = checker(move |_, _| *t.lock().unwrap());
        let on = [("p", Path::new("/p"))];
        assert_eq!(heres(&c.check(&on, [done("p", "a", 1)].iter())), [Here::Gone]);
        *there.lock().unwrap() = Here::Yes;
        assert_eq!(heres(&c.check(&on, [done("p", "a", 1)].iter())), [Here::Gone], "not due yet");
        assert_eq!(heres(&c.check(&on, [done("p", "a", 2)].iter())), [Here::Yes]);
    }

    #[test]
    fn a_stuck_drive_holds_up_nothing_else() {
        let (free, stuck) = channel::<()>();
        let stuck = Mutex::new(stuck);
        let mut c = checker(move |root, _| {
            if root == Path::new("/stuck") {
                let _ = stuck.lock().unwrap().recv();
            }
            Here::Yes
        });
        let on = [("bad", Path::new("/stuck")), ("good", Path::new("/good"))];
        let files = [done("bad", "a", 1), done("good", "a", 1)];
        assert_eq!(heres(&c.check(&on, files.iter())), [Here::Unchecked, Here::Yes]);
        // It isn't waited for, or asked, a second time.
        let begun = Instant::now();
        assert_eq!(heres(&c.check(&on, files.iter())), [Here::Unchecked, Here::Yes]);
        assert!(begun.elapsed() < WAIT / 2, "{:?}", begun.elapsed());
        drop(free);
        let begun = Instant::now();
        while heres(&c.check(&on, files.iter()))[0] != Here::Yes {
            assert!(begun.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn an_old_answer_is_not_believed() {
        let mut c = checker(|_, _| Here::Yes);
        let f = done("p", "a", 1);
        c.check(&[("p", Path::new("/p"))], [f.clone()].iter());
        assert_eq!(c.here(&f), Here::Yes);
        let Some(long_ago) = Instant::now().checked_sub(STALE) else { return };
        c.drives["p"].board.lock().known.values_mut().for_each(|v| v.1 = long_ago);
        assert_eq!(c.here(&f), Here::Unchecked);
    }
}
