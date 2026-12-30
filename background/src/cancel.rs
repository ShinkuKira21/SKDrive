//! Answers the panel's cancel buttons: see docs/feats/upload-status/design-cancel.md.
use crate::notify::Event;
use skdrive_engine::{
    ask::{Answer, Question},
    cancel::{self, Program},
    keep::Keeper,
    mounts::Folders,
};
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::{mpsc::Sender, Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

/// How long a program has to end before the panel says that it didn't.
const PATIENCE: Duration = Duration::from_secs(4);

type Key = (String, String);

pub struct Cancels {
    /// Uploads being taken back. True once the file is about to leave the drive.
    busy: Mutex<HashMap<Key, bool>>,
    copies: PathBuf,
    state: PathBuf,
    events: Sender<Event>,
}

fn failed(why: &str) -> Answer {
    Answer::Failed { why: why.into() }
}

/// The person's own Downloads folder, whatever it is called in their language.
fn downloads(home: &str) -> PathBuf {
    let set = fs::read_to_string(Path::new(home).join(".config/user-dirs.dirs")).unwrap_or_default();
    let named = set.lines().find_map(|l| l.trim().strip_prefix("XDG_DOWNLOAD_DIR=\"")?.strip_suffix('"').map(|v| v.replace("$HOME", home)));
    named.map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| Path::new(home).join("Downloads"))
}

impl Cancels {
    pub fn new(folders: &Folders, state: PathBuf, events: Sender<Event>) -> Self {
        Self { busy: Mutex::default(), copies: downloads(&folders.home).join("Cancelled uploads"), state, events }
    }

    fn busy(&self) -> MutexGuard<'_, HashMap<Key, bool>> {
        self.busy.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn is_leaving(&self, drive: &str, path: &str) -> bool {
        self.busy().get(&(drive.into(), path.into())) == Some(&true)
    }

    pub fn over(&self, drive: &str, path: &str) {
        self.busy().remove(&(drive.into(), path.into()));
    }

    pub fn answer(self: &Arc<Self>, question: Question, keeper: &Arc<Keeper>) -> Answer {
        let places = |files: &[Key]| -> BTreeSet<PathBuf> {
            files.iter().filter_map(|(d, p)| Some(cancel::places(&keeper.mount(d)?, [p.clone()].iter()))).flatten().collect()
        };
        match question {
            Question::Readers { files } => Answer::Readers { programs: cancel::readers(&places(&files)) },
            Question::StopReading { files, programs } => self.stop(places(&files), files, &programs),
            Question::CancelUpload { drive, path } => self.take_back(drive, path, keeper),
            _ => failed("this isn't about cancelling"),
        }
    }

    fn stop(&self, places: BTreeSet<PathBuf>, files: Vec<Key>, programs: &[Program]) -> Answer {
        if programs.iter().any(|p| p.own) {
            let _ = self.events.send(Event::StopDownloads(files));
        }
        cancel::stop(&places, programs);
        let end = Instant::now() + PATIENCE;
        loop {
            let mut left = cancel::readers(&places);
            left.retain(|l| programs.iter().any(|p| (p.pid, p.started) == (l.pid, l.started)));
            if left.is_empty() || Instant::now() >= end {
                return Answer::Readers { programs: left };
            }
            thread::sleep(Duration::from_millis(200));
        }
    }

    fn take_back(self: &Arc<Self>, drive: String, path: String, keeper: &Arc<Keeper>) -> Answer {
        let Some(mount) = keeper.mount(&drive) else { return failed("SKDrive doesn’t know this drive.") };
        if let Err(e) = cancel::can_take_back(&mount, &path) {
            return failed(&e.to_string());
        }
        let key = (drive.clone(), path.clone());
        if self.busy().contains_key(&key) {
            return failed("It is already being cancelled.");
        }
        self.busy().insert(key.clone(), false);
        let (me, keeper) = (self.clone(), keeper.clone());
        // The copy of a large file takes longer than an answer may.
        thread::spawn(move || {
            let name = SCRATCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let scratch = me.state.join(format!("cancel-{name}.list"));
            let saved = cancel::take_back(&mount, &path, &me.copies, &scratch, || {
                me.busy().insert(key, true);
            });
            if saved.is_ok() {
                // Its storage choice goes too, or a later file of that name would get it.
                keeper.answer(Question::Deleted { drive: drive.clone(), path: path.clone() });
            }
            let _ = me.events.send(Event::TakenBack { drive, path, saved });
        });
        Answer::Done { before: vec![] }
    }
}

static SCRATCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_downloads_folder_is_the_persons_own() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().to_str().unwrap();
        assert_eq!(downloads(home), d.path().join("Downloads"));
        fs::create_dir(d.path().join(".config")).unwrap();
        fs::write(d.path().join(".config/user-dirs.dirs"), "# x\nXDG_DOWNLOAD_DIR=\"$HOME/Lawrlwythiadau\"\n").unwrap();
        assert_eq!(downloads(home), d.path().join("Lawrlwythiadau"));
    }
}
