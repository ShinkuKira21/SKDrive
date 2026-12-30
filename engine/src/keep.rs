//! Keeps copies of files on this PC, and clears them when it is safe to. What each choice does, and
//! every rule named here, is in docs/feats/keep-choices/design-keep-choices.md.
//!
//! One `Keeper` belongs to the background program. Its `pass` compares the kept copies with Google and
//! puts right what differs. Anything it can't be sure of is left as it is until a later pass.
use crate::{
    ask::{Answer, Item, Question},
    buffer::{self, Scan, State},
    google::{self, Copy},
    mounts::{is_connected, Mount},
    opens::Opens,
    policy::{applies, is_in, is_temporary, Choice, Policy, THIRTY},
};
use md5::{Digest, Md5};
use rustix::{
    fs::{access, renameat_with, statvfs, Access, RenameFlags, CWD},
    process::geteuid,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs::{self, File},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Condvar, Mutex, MutexGuard,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Left free on the drive holding the kept folder.
pub const SPARE: u64 = 20 << 30;
const FOLDER: &str = "SKDrive Kept";
/// Shows that a folder really is the kept folder, and not the empty place of a drive that isn't connected.
const MARK: &str = ".skdrive-kept";
const INCOMING: &str = ".skdrive-incoming";
/// Everything is compared this often, and sooner when something happens.
const EVERY: Duration = Duration::from_secs(15 * 60);
/// How soon to try again when something had to wait.
const RETRY: Duration = Duration::from_secs(60);
/// A copy saved more recently than this may still be being written.
const SETTLED: u64 = 5;
/// Opens may have been missed when nobody was watching for longer than this.
const GAP: u64 = 60 * 60;
/// How long something must be missing from the drive before its choice is forgotten.
const FORGET: u64 = 60 * 60;
const BATCH: usize = 100;
const BATCH_BYTES: u64 = 1 << 30;
const ASK_LIMIT: Duration = Duration::from_secs(2);

/// Enough to notice any change to a local file without reading it. A program can't set `changed`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Mark {
    size: u64,
    inode: u64,
    modified: i64,
    changed: i64,
}

impl Mark {
    fn of(path: &Path) -> io::Result<Option<Self>> {
        let m = match fs::symlink_metadata(path) {
            Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => return Ok(None),
            m => m?,
        };
        if !m.is_file() {
            return Err(io::Error::other("something that isn't a file is in its place"));
        }
        let nanos = |s: i64, n: i64| s.saturating_mul(1_000_000_000).saturating_add(n);
        Ok(Some(Self { size: m.len(), inode: m.ino(), modified: nanos(m.mtime(), m.mtime_nsec()), changed: nanos(m.ctime(), m.ctime_nsec()) }))
    }
}

/// What Google had when the kept copy last matched it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Base {
    size: u64,
    md5: String,
    modified: i64,
    mark: Mark,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Kept {
    /// `None` once its 30 days are over and the copy is gone.
    base: Option<Base>,
    /// Seconds since 1970, or 0 if it hasn't been opened since its copy was cleared.
    opened: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Drive {
    #[serde(default)]
    choices: BTreeMap<String, Choice>,
    #[serde(default)]
    files: BTreeMap<String, Kept>,
    /// New files whose policy has been decided and that are still uploading, so a later choice stands.
    #[serde(default)]
    decided: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    folder: Option<PathBuf>,
    #[serde(default = "Saved::for_new_files")]
    new_files: Policy,
    #[serde(default)]
    drives: BTreeMap<String, Drive>,
    /// When opens were last being watched.
    #[serde(default)]
    watched: u64,
    /// Bytes a second, from the last download worth measuring.
    #[serde(default)]
    speed: Option<u64>,
}

impl Default for Saved {
    fn default() -> Self {
        Self { folder: None, new_files: Self::for_new_files(), drives: BTreeMap::new(), watched: 0, speed: None }
    }
}

impl Saved {
    fn for_new_files() -> Policy {
        Policy::Keep
    }
    fn load(at: &Path) -> io::Result<(Self, Option<PathBuf>)> {
        let bytes = match fs::read(at) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((Self::default(), None)),
            read => read?,
        };
        if let Ok(saved) = serde_json::from_slice(&bytes) {
            return Ok((saved, None));
        }
        let aside = at.with_extension(format!("damaged-{}", now()));
        fs::rename(at, &aside)?;
        Ok((Self::default(), Some(aside)))
    }
    fn save(&self, at: &Path) -> io::Result<()> {
        let tmp = at.with_extension("tmp");
        let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        f.write_all(&serde_json::to_vec(self)?)?;
        f.sync_all()?;
        fs::rename(&tmp, at)?;
        File::open(at.parent().unwrap_or(Path::new(".")))?.sync_all()
    }
    /// The policy for a path, and whether a copy belongs on this PC now.
    fn wants(&self, drive: &str, path: &str, now: u64) -> (Policy, bool) {
        let Some(d) = self.drives.get(drive) else { return (Policy::Auto, false) };
        let policy = applies(&d.choices, path).0;
        let recent = || d.files.get(path).is_none_or(|k| k.opened > 0 && now.saturating_sub(k.opened) < THIRTY);
        (policy, policy == Policy::Keep || (policy == Policy::Thirty && recent()))
    }
}

/// What is happening to one file's kept copy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "is")]
pub enum Doing {
    Kept,
    Downloading,
    Sending,
    /// It has to wait: for an upload, for Google to answer, or for an app to finish with it.
    Later,
    NoRoom { needed: u64, free: u64 },
    /// Google has no ordinary file to keep, such as for a Google Doc.
    CantKeep,
    /// The 30 days are over and the copy is gone.
    Cleared,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DriveView {
    pub choices: BTreeMap<String, Policy>,
    pub files: BTreeMap<String, Doing>,
}

/// About the kept folder as a whole.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub new_files: Policy,
    pub folder: Option<PathBuf>,
    /// False when the drive holding it isn't connected.
    pub available: bool,
    pub held: u64,
    /// Files someone put in the kept folder themselves. They are not on Google.
    pub strays: u64,
    pub speed: Option<u64>,
}

/// Something a person should be told.
#[derive(Debug, Clone, PartialEq)]
pub enum Note {
    BothChanged { name: String, copy: String },
    SentAgain { name: String },
    NoRoom { name: String },
}

#[derive(Default)]
struct Progress {
    files: BTreeMap<String, BTreeMap<String, Doing>>,
    available: bool,
    held: u64,
    strays: u64,
}

pub struct Keeper {
    at: PathBuf,
    /// Tests use less than `SPARE`.
    pub spare: u64,
    /// Moves a file to the bin.
    pub bin: fn(&Path) -> io::Result<()>,
    saved: Mutex<Saved>,
    progress: Mutex<Progress>,
    opens: Mutex<Option<Opens>>,
    /// Waiting files that have been looked at, so their records aren't read again on every scan.
    looked: Mutex<HashMap<String, HashSet<String>>>,
    missing: Mutex<HashMap<(String, String), u64>>,
    mounts: Mutex<Vec<Mount>>,
    /// The last trouble with each drive, so that being offline is reported once.
    trouble: Mutex<HashMap<String, String>>,
    /// A copy was saved moments ago, so look again as soon as that has settled.
    soon: AtomicBool,
    asked: Mutex<bool>,
    wake: Condvar,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn to_bin(path: &Path) -> io::Result<()> {
    let done = Command::new("gio").arg("trash").arg("--").arg(path).output()?;
    if done.status.success() { Ok(()) } else { Err(io::Error::other(String::from_utf8_lossy(&done.stderr).trim().to_string())) }
}

fn md5_of(path: &Path) -> io::Result<String> {
    let (mut f, mut sum, mut part) = (File::open(path)?, Md5::new(), vec![0; 1 << 20]);
    loop {
        match f.read(&mut part)? {
            0 => return Ok(sum.finalize().iter().map(|b| format!("{b:02x}")).collect()),
            n => sum.update(&part[..n]),
        }
    }
}

/// Whether any of this user's programs has the file open.
fn is_open(mark: &Mark, path: &Path) -> bool {
    let Ok(device) = fs::metadata(path).map(|m| m.dev()) else { return false };
    let Ok(programs) = fs::read_dir("/proc") else { return true };
    let me = std::process::id().to_string();
    programs.flatten().filter(|p| p.file_name().to_str().is_some_and(|n| n != me && n.bytes().all(|b| b.is_ascii_digit()))).any(|p| {
        let files = fs::read_dir(p.path().join("fd")).into_iter().flatten().flatten();
        files.filter_map(|f| fs::metadata(f.path()).ok()).any(|m| (m.ino(), m.dev()) == (mark.inode, device))
    })
}

fn private_folder(at: &Path) -> io::Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(at)
}

/// The highest folder above the buffer that is this person's own, on the same drive.
fn best_place(cache: &Path) -> io::Result<PathBuf> {
    let device = fs::metadata(cache)?.dev();
    let mine = |p: &&Path| fs::metadata(p).is_ok_and(|m| m.dev() == device && m.uid() == geteuid().as_raw()) && access(*p, Access::WRITE_OK).is_ok();
    cache.ancestors().skip(1).take_while(mine).last().map(|p| p.join(FOLDER)).ok_or_else(|| io::Error::other("there is nowhere to keep files on the buffer's drive"))
}

/// Where a drive's files are inside the kept folder.
fn drive_folder(root: &Path, mount: &Mount, mounts: &[Mount]) -> PathBuf {
    let shared = mounts.iter().any(|m| m.id != mount.id && m.label == mount.label);
    root.join(if shared { format!("{} ({})", mount.label, mount.id) } else { mount.label.clone() })
}

/// Where the choices are saved.
pub fn choices_in(state: &Path) -> PathBuf {
    state.join("choices.json")
}

fn is_ready(root: &Path) -> bool {
    root.join(MARK).is_file()
}

/// For the window, which only reads: where a drive's kept files are, also while the drive or the
/// background program is away.
pub fn folder_for(state: &Path, mount: &Mount, mounts: &[Mount]) -> Option<PathBuf> {
    let saved: Saved = serde_json::from_slice(&fs::read(state).ok()?).ok()?;
    let root = saved.folder.filter(|r| is_ready(r))?;
    Some(drive_folder(&root, mount, mounts))
}

/// For the window: the kept copy of a file, if there is a finished one.
pub fn copy_of(state: &Path, mount: &Mount, mounts: &[Mount], path: &str) -> Option<PathBuf> {
    let saved: Saved = serde_json::from_slice(&fs::read(state).ok()?).ok()?;
    saved.drives.get(&mount.id)?.files.get(path)?.base.as_ref()?;
    let root = saved.folder.filter(|r| is_ready(r))?;
    Some(drive_folder(&root, mount, mounts).join(path)).filter(|p| p.is_file())
}

/// What the mount shows for a file. It is only a hint: Google is asked before anything is changed.
struct Hint {
    size: u64,
    modified: i64,
}

enum Local {
    Missing,
    Same,
    /// Its contents, and the state they were read in.
    Changed { md5: String, mark: Mark },
}

struct Download {
    copy: Copy,
    /// The copy this one replaces.
    over: Option<Mark>,
}

impl Keeper {
    /// The second value is where damaged choices were moved to. Nothing is cleared because of it,
    /// because copies without a record are never removed.
    pub fn open(at: PathBuf) -> io::Result<(Self, Option<PathBuf>)> {
        let (saved, damaged) = Saved::load(&at)?;
        let keeper = Self {
            at,
            spare: SPARE,
            bin: to_bin,
            saved: Mutex::new(saved),
            progress: Mutex::default(),
            opens: Mutex::new(Opens::new().ok()),
            looked: Mutex::default(),
            missing: Mutex::default(),
            mounts: Mutex::default(),
            trouble: Mutex::default(),
            soon: AtomicBool::new(false),
            asked: Mutex::new(true),
            wake: Condvar::new(),
        };
        Ok((keeper, damaged))
    }

    /// Changes what is saved. If saving fails, nothing has changed.
    fn change<T>(&self, change: impl FnOnce(&mut Saved) -> T) -> io::Result<T> {
        let mut saved = lock(&self.saved);
        let mut next = saved.clone();
        let result = change(&mut next);
        if next != *saved {
            next.save(&self.at)?;
            *saved = next;
        }
        Ok(result)
    }

    fn ask_for_a_pass(&self) {
        *lock(&self.asked) = true;
        self.wake.notify_all();
    }

    /* ---------- what the rest of the background program tells it ---------- */

    pub fn set_mounts(&self, mounts: &[Mount]) {
        *lock(&self.mounts) = mounts.to_vec();
    }

    /// After every scan. New files get the policy for new files.
    pub fn saw(&self, mount: &Mount, files: &Scan, something_finished: bool) -> io::Result<()> {
        let waiting = |p: &str| files.get(p).is_some_and(|e| e.state != State::OnGoogle);
        let new: Vec<String> = {
            let mut all = lock(&self.looked);
            let looked = all.entry(mount.id.clone()).or_default();
            looked.retain(|p| waiting(p));
            let fresh: Vec<_> = files.iter().filter(|(p, e)| e.state == State::Waiting && !looked.contains(*p) && !is_temporary(p)).map(|(p, _)| p.clone()).collect();
            // One that can't be read is looked at again on the next scan.
            let read = fresh.into_iter().filter_map(|p| Some((buffer::is_new(&mount.meta_root, &p)?, p)));
            read.filter_map(|(new, p)| { looked.insert(p.clone()); new.then_some(p) }).collect()
        };
        let stale = lock(&self.saved).drives.get(&mount.id).is_some_and(|d| d.decided.iter().any(|p| !waiting(p)));
        let mut chosen = false;
        if stale || !new.is_empty() {
            self.change(|s| {
                let policy = s.new_files;
                let d = s.drives.entry(mount.id.clone()).or_default();
                d.decided.retain(|p| waiting(p));
                for path in new {
                    if policy != Policy::Auto && !d.decided.contains(&path) && applies(&d.choices, &path).1.is_none() {
                        d.choices.insert(path.clone(), Choice { policy, by_default: true });
                        chosen = true;
                    }
                    d.decided.insert(path);
                }
            })?;
        }
        if chosen || something_finished {
            self.ask_for_a_pass();
        }
        Ok(())
    }

    pub fn mount(&self, id: &str) -> Option<Mount> {
        lock(&self.mounts).iter().find(|m| m.id == id).cloned()
    }

    pub fn answer(&self, question: Question) -> Answer {
        let done = |result: io::Result<Vec<Item>>| {
            self.ask_for_a_pass();
            result.map_or_else(|e| Answer::Failed { why: e.to_string() }, |before| Answer::Done { before })
        };
        match question {
            Question::Choose { drive, .. } if lock(&self.mounts).iter().any(|m| m.id == drive && m.shared) => {
                Answer::Failed { why: "Shared with me is only read, so its files can't be kept".into() }
            }
            Question::Choose { drive, items } => done(self.change(|s| {
                let d = s.drives.entry(drive.clone()).or_default();
                let at = now();
                items
                    .into_iter()
                    .map(|(path, policy)| {
                        let before = d.choices.get(&path).map(|c| c.policy);
                        match policy.filter(|p| *p != Policy::Auto) {
                            Some(policy) => drop(d.choices.insert(path.clone(), Choice { policy, by_default: false })),
                            None => drop(d.choices.remove(&path)),
                        }
                        if policy == Some(Policy::Thirty) {
                            d.files.iter_mut().filter(|(p, _)| is_in(p, &path)).for_each(|(_, k)| k.opened = at);
                        }
                        (path, before)
                    })
                    .collect()
            })),
            Question::ForNewFiles { policy } => done(self.change(|s| {
                s.new_files = policy;
                vec![]
            })),
            Question::Renamed { drive, from, to } => done(self.renamed(&drive, &from, &to).map(|()| vec![])),
            Question::Deleted { drive, path } => done(self.deleted(&drive, &path).map(|()| vec![])),
            // The background program answers this one itself.
            Question::ClearEnded { .. } | Question::Readers { .. } | Question::StopReading { .. } | Question::CancelUpload { .. } => {
                Answer::Failed { why: "this isn't about a storage choice".into() }
            }
            Question::Open { drive, path } => Answer::Open { kept: self.for_opening(&drive, &path) },
        }
    }

    fn renamed(&self, drive: &str, from: &str, to: &str) -> io::Result<()> {
        let mounts = lock(&self.mounts).clone();
        let mount = mounts.iter().find(|m| m.id == drive);
        self.change(|s| {
            let folder = s.folder.clone().filter(|r| is_ready(r)).and_then(|r| Some(drive_folder(&r, mount?, &mounts)));
            let Some(d) = s.drives.get_mut(drive) else { return };
            let new = |p: &str| p.strip_prefix(from).filter(|_| is_in(p, from)).map(|rest| format!("{to}{rest}"));
            d.choices = std::mem::take(&mut d.choices).into_iter().map(|(p, c)| (new(&p).unwrap_or(p), c)).collect();
            d.decided = std::mem::take(&mut d.decided).into_iter().map(|p| new(&p).unwrap_or(p)).collect();
            let moves = d.files.keys().any(|p| is_in(p, from));
            let (Some(folder), true) = (folder, moves) else { return };
            let (old, fresh) = (folder.join(from), folder.join(to));
            // Renaming a file changes its mark, but only if it was unchanged may the new one be trusted.
            let same = d.files.get(from).and_then(|k| k.base.as_ref()).is_some_and(|b| Mark::of(&old).ok().flatten() == Some(b.mark));
            let parent = fresh.parent().map_or(Ok(()), private_folder);
            if parent.and_then(|()| Ok(renameat_with(CWD, &old, CWD, &fresh, RenameFlags::NOREPLACE)?)).is_err() {
                // The copies stay under their old names. The next pass sees to them.
                return;
            }
            d.files = std::mem::take(&mut d.files).into_iter().map(|(p, k)| (new(&p).unwrap_or(p), k)).collect();
            if let (true, Some(b), Ok(Some(mark))) = (same, d.files.get_mut(to).and_then(|k| k.base.as_mut()), Mark::of(&fresh)) {
                b.mark = mark;
            }
        })
    }

    /// A person deleted it, so an edit that wasn't sent yet must not put it back on Google. The copy goes
    /// to the bin, edits and all.
    fn deleted(&self, drive: &str, path: &str) -> io::Result<()> {
        let mounts = lock(&self.mounts).clone();
        let root = lock(&self.saved).folder.clone().filter(|r| is_ready(r));
        let folder = root.and_then(|r| Some(drive_folder(&r, mounts.iter().find(|m| m.id == drive)?, &mounts)));
        // Forgotten first: a copy without a record is never sent anywhere.
        self.change(|s| {
            let Some(d) = s.drives.get_mut(drive) else { return };
            d.choices.retain(|p, _| !is_in(p, path));
            d.files.retain(|p, _| !is_in(p, path));
            d.decided.retain(|p| !is_in(p, path));
        })?;
        if let Some(f) = lock(&self.progress).files.get_mut(drive) {
            f.retain(|p, _| !is_in(p, path));
        }
        let Some(folder) = folder else { return Ok(()) };
        let copy = folder.join(path);
        if fs::symlink_metadata(&copy).is_ok() {
            (self.bin)(&copy)?;
            tidy(&copy, &folder);
        }
        Ok(())
    }

    /// The kept copy, unless Google has something newer that hasn't been fetched yet.
    fn for_opening(&self, drive: &str, path: &str) -> Option<PathBuf> {
        let mounts = lock(&self.mounts).clone();
        let mount = mounts.iter().find(|m| m.id == drive)?;
        let kept = copy_of(&self.at, mount, &mounts, path)?;
        let base = lock(&self.saved).drives.get(drive)?.files.get(path)?.base.clone()?;
        if Mark::of(&kept).ok().flatten() != Some(base.mark) {
            return Some(kept); // Edited here, and not sent yet.
        }
        if matches!(buffer::state_of(&mount.meta_root, path), Some(State::Waiting | State::Unknown)) {
            return None;
        }
        let scratch = self.at.with_extension(format!("open-{}", rand()));
        match google::look(mount, [path.to_string()].iter(), &scratch, Some(ASK_LIMIT)) {
            Ok(found) if found.get(path).and_then(|c| c.md5.as_ref()) != Some(&base.md5) => {
                self.ask_for_a_pass();
                None
            }
            _ => Some(kept),
        }
    }

    pub fn view(&self) -> (Place, BTreeMap<String, DriveView>) {
        let (saved, progress) = (lock(&self.saved), lock(&self.progress));
        let place = Place {
            new_files: saved.new_files,
            folder: saved.folder.clone(),
            available: saved.folder.is_none() || progress.available,
            held: progress.held,
            strays: progress.strays,
            speed: saved.speed,
        };
        let drives = saved.drives.iter().map(|(id, d)| {
            let choices = d.choices.iter().map(|(p, c)| (p.clone(), c.policy)).collect();
            (id.clone(), DriveView { choices, files: progress.files.get(id).cloned().unwrap_or_default() })
        });
        (place, drives.collect())
    }

    /// How many edits made to kept copies are not on Google yet.
    pub fn unsent(&self) -> usize {
        let mounts = lock(&self.mounts).clone();
        let saved = lock(&self.saved).clone();
        let Some(root) = saved.folder.filter(|r| is_ready(r)) else { return 0 };
        let changed = |m: &Mount, d: &Drive| {
            let folder = drive_folder(&root, m, &mounts);
            d.files.iter().filter(|(p, k)| k.base.as_ref().is_some_and(|b| Mark::of(&folder.join(p)).ok().flatten().is_some_and(|now| now != b.mark))).count()
        };
        mounts.iter().filter_map(|m| Some(changed(m, saved.drives.get(&m.id)?))).sum()
    }

    /* ---------- the work ---------- */

    /// Runs for as long as the program does.
    pub fn run(&self, tell: impl Fn(Note)) {
        self.watch_from(now(), booted());
        let (mut last, mut again) = (None::<Instant>, false);
        loop {
            {
                let mut asked = lock(&self.asked);
                if !*asked {
                    asked = self.wake.wait_timeout(asked, Duration::from_secs(SETTLED)).unwrap_or_else(|e| e.into_inner()).0;
                }
                let wait = if self.soon.load(Ordering::Relaxed) { Duration::from_secs(SETTLED) } else if again { RETRY } else { EVERY };
                let due = last.is_none_or(|l| l.elapsed() >= wait);
                let saved = self.note_opens(now());
                if !std::mem::take(&mut *asked) && !saved && !due {
                    continue;
                }
            }
            let mounts = lock(&self.mounts).clone();
            if mounts.is_empty() {
                continue;
            }
            self.soon.store(false, Ordering::Relaxed);
            let notes = self.pass(&mounts, now());
            // A second copy put on Google may have to be kept too, once the drive lists it.
            let second = notes.iter().any(|n| matches!(n, Note::BothChanged { .. }));
            notes.into_iter().for_each(&tell);
            again = second || lock(&self.progress).files.values().flatten().any(|(_, d)| matches!(d, Doing::Later | Doing::Downloading | Doing::Sending));
            last = Some(Instant::now());
        }
    }

    /// Starts the 30 days again if opens could have been missed since they were last watched.
    fn watch_from(&self, now: u64, booted: u64) {
        let _ = self.change(|s| {
            if now.saturating_sub(s.watched.max(booted)) > GAP {
                s.drives.values_mut().flat_map(|d| d.files.values_mut()).filter(|k| k.base.is_some()).for_each(|k| k.opened = now);
            }
            s.watched = now;
        });
    }

    /// Records opens in the kept folder. Says whether one of those files may have been saved.
    fn note_opens(&self, now: u64) -> bool {
        let seen = lock(&self.opens).as_mut().map(Opens::read).unwrap_or_default();
        let mounts = lock(&self.mounts).clone();
        let mut edited = false;
        let old = lock(&self.saved).watched;
        // The clock went back, or jumped so far ahead that the 30 days would end at once.
        let jumped = now < old || now - old >= THIRTY;
        if !seen.missed && !jumped && seen.opened.is_empty() && now - old < 10 * 60 {
            return false;
        }
        let _ = self.change(|s| {
            let root = s.folder.clone();
            for (id, d) in &mut s.drives {
                let folder = root.as_ref().and_then(|r| Some(drive_folder(r, mounts.iter().find(|m| m.id == *id)?, &mounts)));
                for (path, k) in &mut d.files {
                    let at = folder.as_ref().map(|f| f.join(path));
                    let opened = at.as_ref().is_some_and(|a| seen.opened.contains(a));
                    if (opened || seen.missed || jumped) && k.base.is_some() {
                        k.opened = now;
                    }
                    if let (true, Some(a), Some(b)) = (opened, at, &k.base) {
                        edited |= Mark::of(&a).ok().flatten() != Some(b.mark);
                    }
                }
            }
            s.watched = now;
        });
        edited
    }

    /// The kept folder, made the first time it is needed. `None` while its drive is away.
    fn root(&self, mounts: &[Mount]) -> Option<PathBuf> {
        let (known, needed) = {
            let s = lock(&self.saved);
            let keeps = |c: &Choice| matches!(c.policy, Policy::Keep | Policy::Thirty);
            (s.folder.clone(), s.drives.values().any(|d| d.choices.values().any(keeps)))
        };
        if let Some(root) = known {
            return Some(root).filter(|r| is_ready(r));
        }
        if !needed {
            return None;
        }
        let first = best_place(&mounts.first()?.cache).ok()?;
        let taken = |p: &Path| fs::read_dir(p).is_ok_and(|mut f| f.next().is_some());
        let root = (1..100).map(|n| if n == 1 { first.clone() } else { first.with_file_name(format!("{FOLDER} {n}")) }).find(|p| is_ready(p) || !taken(p))?;
        private_folder(&root).ok()?;
        fs::write(root.join(MARK), "SKDrive keeps copies of your cloud files here.\n").ok()?;
        self.change(|s| s.folder = Some(root.clone())).ok()?;
        Some(root)
    }

    pub fn pass(&self, mounts: &[Mount], now: u64) -> Vec<Note> {
        let mut notes = vec![];
        let root = self.root(mounts);
        lock(&self.progress).available = root.is_some();
        let Some(root) = root else { return notes };
        // Left by a run that was stopped part-way. Nothing in it was ever offered as a kept copy.
        let _ = fs::remove_dir_all(root.join(INCOMING));
        // An edited copy from Shared with me could never be sent back.
        for mount in mounts.iter().filter(|m| !m.shared && is_connected(&m.path)) {
            // Interrupted means that a new choice stopped a download, so nothing is wrong.
            let failed = self.pass_one(mount, mounts, &root, now, &mut notes).err().filter(|e| e.kind() != io::ErrorKind::Interrupted);
            let why = failed.map(|e| e.to_string()).unwrap_or_default();
            let before = lock(&self.trouble).insert(mount.id.clone(), why.clone());
            if !why.is_empty() && before.is_none_or(|b| b.is_empty()) {
                eprintln!("kept files on {} have to wait: {why}", mount.id);
            }
        }
        self.measure(&root, mounts);
        notes
    }

    fn show(&self, drive: &str, path: &str, doing: Doing) {
        lock(&self.progress).files.entry(drive.into()).or_default().insert(path.into(), doing);
    }

    fn pass_one(&self, mount: &Mount, mounts: &[Mount], root: &Path, now: u64, notes: &mut Vec<Note>) -> io::Result<()> {
        let id = mount.id.as_str();
        let folder = drive_folder(root, mount, mounts);
        let at = |path: &str| folder.join(path);
        let scratch = root.join(format!("{INCOMING}.list"));

        // An open through the Google folder counts too.
        self.change(|s| {
            let Some(d) = s.drives.get_mut(id) else { return };
            for (path, k) in &mut d.files {
                if let (Policy::Thirty, Some(t)) = (applies(&d.choices, path).0, buffer::opened(&mount.meta_root, path)) {
                    k.opened = k.opened.max(t.min(now));
                }
            }
        })?;
        let saved = lock(&self.saved).clone();
        let Some(drive) = saved.drives.get(id) else { return Ok(()) };

        // What the choices cover. A folder that can't be read makes its files unknown, never missing.
        let (mut hints, mut gone, mut unread) = (BTreeMap::new(), vec![], vec![]);
        for (path, choice) in &drive.choices {
            let keeps = matches!(choice.policy, Policy::Keep | Policy::Thirty);
            walk(&mount.path, path, keeps, &mut hints, &mut gone, &mut unread);
        }
        self.forget_missing(id, &gone, &drive.choices, now)?;

        let kept = drive.files.iter().filter(|(_, k)| k.base.is_some()).map(|(p, _)| p.clone());
        let wanted = hints.keys().filter(|p| saved.wants(id, p, now).1).cloned();
        let paths: BTreeSet<String> = kept.chain(wanted).collect();

        let mut shown: BTreeMap<String, Doing> = BTreeMap::new();
        let (mut locals, mut question) = (BTreeMap::new(), vec![]);
        for path in &paths {
            if !google::can_be_listed(path) {
                shown.insert(path.clone(), Doing::CantKeep);
                continue;
            }
            if unread.iter().any(|u| is_in(path, u)) || matches!(buffer::state_of(&mount.meta_root, path), Some(State::Waiting | State::Unknown)) {
                shown.insert(path.clone(), Doing::Later);
                continue;
            }
            let base = drive.files.get(path).and_then(|k| k.base.as_ref());
            let local = match self.local(id, path, &at(path), base, now) {
                Ok(Some(l)) => l,
                Ok(None) => {
                    shown.insert(path.clone(), Doing::Later);
                    continue;
                }
                Err(e) => {
                    eprintln!("can't check a kept copy: {e}");
                    shown.insert(path.clone(), Doing::Later);
                    continue;
                }
            };
            // What the mount lists says whether Google may have something new. Files outside every
            // choice were not listed above, so they are looked up here.
            if !hints.contains_key(path) && !gone.contains(path) {
                if let Ok(m) = fs::metadata(mount.path.join(path)) {
                    hints.insert(path.clone(), Hint::of(&m));
                }
            }
            let as_before = |h: &Hint| base.is_some_and(|b| h.size == b.size && (h.modified - b.modified).abs() <= 2);
            let quiet = matches!(local, Local::Same) && hints.get(path).is_some_and(as_before) && saved.wants(id, path, now).1;
            if quiet {
                shown.insert(path.clone(), Doing::Kept);
            } else {
                question.push(path.clone());
                shown.insert(path.clone(), if base.is_some() { Doing::Kept } else { Doing::Later });
            }
            locals.insert(path.clone(), local);
        }
        for (path, k) in &drive.files {
            if k.base.is_none() && applies(&drive.choices, path).0 == Policy::Thirty && !paths.contains(path) {
                shown.insert(path.clone(), Doing::Cleared);
            }
        }
        lock(&self.progress).files.insert(id.into(), shown);
        if question.is_empty() {
            return Ok(());
        }

        private_folder(&root.join(INCOMING))?;
        let google = match google::look(mount, question.iter(), &scratch, None) {
            Ok(g) => g,
            Err(e) => {
                question.iter().for_each(|p| self.show(id, p, Doing::Later));
                return Err(e);
            }
        };
        let mut downloads: BTreeMap<String, Download> = BTreeMap::new();
        for path in question {
            let base = drive.files.get(&path).and_then(|k| k.base.as_ref());
            let wants = saved.wants(id, &path, now).1;
            let there = google.get(&path);
            // Still listed by the mount, so Google and the mount disagree. Wait until they don't.
            if there.is_none() && hints.contains_key(&path) {
                self.show(id, &path, Doing::Later);
                continue;
            }
            let md5 = there.and_then(|c| c.md5.clone());
            if let (Some(_), None) = (there, &md5) {
                self.show(id, &path, Doing::CantKeep);
                continue;
            }
            let done = match (&locals[&path], there, md5) {
                (Local::Missing, None, _) => self.change(|s| s.forget(id, &path)),
                (Local::Missing, Some(c), _) if wants => {
                    downloads.insert(path.clone(), Download { copy: c.clone(), over: None });
                    Ok(())
                }
                (Local::Missing, Some(_), _) => self.change(|s| s.cleared(id, &path)),
                // It matches what Google had, or has.
                (Local::Same, Some(_), Some(_)) if !wants => self.clear(mount, &path, &at(&path), &folder, now).map(drop),
                (Local::Same, Some(c), Some(md5)) if base.is_some_and(|b| b.md5 == md5) => self.change(|s| s.rebase(id, &path, c, None, now)),
                (Local::Same, Some(c), _) => {
                    downloads.insert(path.clone(), Download { copy: c.clone(), over: base.map(|b| b.mark) });
                    Ok(())
                }
                (Local::Same, None, _) => self.to_bin(id, &path, &at(&path), &folder),
                // Edited to the same thing in both places, or a crash came before it was recorded.
                (Local::Changed { md5: here, mark }, Some(c), Some(md5)) if *here == md5 => self.change(|s| s.rebase(id, &path, c, Some(*mark), now)),
                (Local::Changed { md5: here, mark }, None, _) => {
                    let sent = self.send(mount, &path, &path, &at(&path), here, mark, &scratch, now);
                    if sent.is_ok() && base.is_some() {
                        notes.push(Note::SentAgain { name: name_of(&path).into() });
                    }
                    sent
                }
                (Local::Changed { md5: here, mark }, Some(_), Some(md5)) if base.is_some_and(|b| b.md5 == md5) => {
                    self.send(mount, &path, &path, &at(&path), here, mark, &scratch, now)
                }
                (Local::Changed { md5: here, mark }, Some(c), _) => {
                    let copy = beside(&path, now);
                    let sent = self.send(mount, &path, &copy, &at(&path), here, mark, &scratch, now);
                    if sent.is_ok() {
                        notes.push(Note::BothChanged { name: name_of(&path).into(), copy: name_of(&copy).into() });
                        downloads.insert(path.clone(), Download { copy: c.clone(), over: Some(*mark) });
                    }
                    sent
                }
            };
            if let Err(e) = done {
                self.show(id, &path, Doing::Later);
                eprintln!("a kept file has to wait: {e}");
            }
        }
        self.download(mount, &folder, root, downloads, &scratch, now, notes)
    }

    /// `None` while it may still be being saved.
    fn local(&self, drive: &str, path: &str, at: &Path, base: Option<&Base>, now: u64) -> io::Result<Option<Local>> {
        let Some(mark) = Mark::of(at)? else { return Ok(Some(Local::Missing)) };
        if base.is_some_and(|b| b.mark == mark) {
            return Ok(Some(Local::Same));
        }
        let age = i128::from(now) * 1_000_000_000 - i128::from(mark.modified.max(mark.changed));
        // `now` is in whole seconds, so a file saved this second looks a little newer than that. One
        // dated far ahead must not wait for ever.
        if (-1_000_000_000..i128::from(SETTLED) * 1_000_000_000).contains(&age) {
            self.soon.store(true, Ordering::Relaxed);
            return Ok(None);
        }
        let md5 = md5_of(at)?;
        if Mark::of(at)? != Some(mark) {
            self.soon.store(true, Ordering::Relaxed);
            return Ok(None);
        }
        if base.is_some_and(|b| b.md5 == md5) {
            // Only touched, or on a drive that was copied.
            self.change(|s| s.remark(drive, path, mark))?;
            return Ok(Some(Local::Same));
        }
        Ok(Some(Local::Changed { md5, mark }))
    }

    /// Sends a kept copy to Google as `to`, and looks again to see that it arrived.
    #[allow(clippy::too_many_arguments)]
    fn send(&self, mount: &Mount, path: &str, to: &str, at: &Path, md5: &str, mark: &Mark, scratch: &Path, now: u64) -> io::Result<()> {
        self.show(&mount.id, path, Doing::Sending);
        google::send(mount, at, to)?;
        let found = google::look(mount, [to.to_string()].iter(), scratch, None)?;
        let arrived = found.get(to).filter(|c| c.md5.as_deref() == Some(md5)).ok_or_else(|| io::Error::other("Google doesn't have the same contents"))?;
        if Mark::of(at)? != Some(*mark) {
            return Err(io::Error::other("it was saved again meanwhile"));
        }
        if path == to {
            self.change(|s| s.rebase(&mount.id, path, arrived, Some(*mark), now))?;
            // One that shouldn't stay is cleared by the next pass, which comes sooner for this.
            let stays = lock(&self.saved).wants(&mount.id, path, now).1;
            self.show(&mount.id, path, if stays { Doing::Kept } else { Doing::Later });
        }
        Ok(())
    }

    /// Removes a kept copy, checking every rule again at that moment. Says whether it did.
    fn clear(&self, mount: &Mount, path: &str, at: &Path, folder: &Path, now: u64) -> io::Result<bool> {
        // Held throughout, so a new choice can't come between the checks and the removal.
        let mut saved = lock(&self.saved);
        let base = saved.drives.get(&mount.id).and_then(|d| d.files.get(path)?.base.clone());
        let Some(base) = base else { return Ok(false) };
        let still = !saved.wants(&mount.id, path, now).1
            && Mark::of(at)? == Some(base.mark)
            && !matches!(buffer::state_of(&mount.meta_root, path), Some(State::Waiting | State::Unknown))
            && !is_open(&base.mark, at);
        if !still {
            drop(saved);
            self.show(&mount.id, path, Doing::Later);
            return Ok(false);
        }
        fs::remove_file(at)?;
        tidy(at, folder);
        let mut next = saved.clone();
        next.cleared(&mount.id, path);
        next.save(&self.at)?;
        let comes_back = next.drives.get(&mount.id).is_some_and(|d| d.files.contains_key(path));
        *saved = next;
        drop(saved);
        if comes_back {
            self.show(&mount.id, path, Doing::Cleared);
        } else if let Some(f) = lock(&self.progress).files.get_mut(&mount.id) {
            f.remove(path);
        }
        Ok(true)
    }

    /// Google no longer has it, and the copy wasn't changed here.
    fn to_bin(&self, drive: &str, path: &str, at: &Path, folder: &Path) -> io::Result<()> {
        (self.bin)(at)?;
        tidy(at, folder);
        self.change(|s| s.forget(drive, path))?;
        if let Some(f) = lock(&self.progress).files.get_mut(drive) {
            f.remove(path);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn download(&self, mount: &Mount, folder: &Path, root: &Path, mut all: BTreeMap<String, Download>, scratch: &Path, now: u64, notes: &mut Vec<Note>) -> io::Result<()> {
        let id = mount.id.as_str();
        // The whole of each choice has to fit before any of it is downloaded.
        let mut groups: BTreeMap<String, u64> = BTreeMap::new();
        let choices = lock(&self.saved).drives.get(id).map(|d| d.choices.clone()).unwrap_or_default();
        let made_on = |path: &str| applies(&choices, path).1.unwrap_or(path).to_string();
        for (path, d) in &all {
            *groups.entry(made_on(path)).or_default() += d.copy.size;
        }
        let space = statvfs(root)?;
        let mut free = (space.f_bavail * space.f_frsize).saturating_sub(self.spare);
        for (group, needed) in groups {
            if needed <= free {
                free -= needed;
                continue;
            }
            all.retain(|path, _| {
                let out = made_on(path) == group;
                if out {
                    self.show(id, path, Doing::NoRoom { needed, free });
                }
                !out
            });
            if choices.get(&group).is_some_and(|c| c.by_default) {
                self.change(|s| s.drives.get_mut(id).map(|d| d.choices.remove(&group)))?;
                notes.push(Note::NoRoom { name: name_of(&group).into() });
            }
        }

        let incoming = root.join(INCOMING);
        let mut all: Vec<_> = all.into_iter().collect();
        while !all.is_empty() {
            let mut bytes = 0;
            let fits = all.iter().take(BATCH).take_while(|(_, d)| {
                let first = bytes == 0;
                bytes += d.copy.size;
                first || bytes <= BATCH_BYTES
            });
            let batch: Vec<_> = { let n = fits.count(); all.drain(..n).collect() };
            private_folder(&incoming)?;
            batch.iter().for_each(|(p, _)| self.show(id, p, Doing::Downloading));
            // A file that was just uploaded is still in the buffer.
            let far: Vec<&String> = batch.iter().filter(|(p, d)| !from_buffer(mount, p, &d.copy, &incoming.join(p))).map(|(p, _)| p).collect();
            let begun = Instant::now();
            let wanted = || {
                let s = lock(&self.saved);
                far.iter().any(|p| s.wants(id, p, now).1)
            };
            let fetched = if far.is_empty() { Ok(()) } else { google::fetch(mount, far.iter().copied(), &incoming, scratch, wanted) };
            let size: u64 = batch.iter().filter(|(p, _)| far.contains(&p)).map(|(_, d)| d.copy.size).sum();
            if fetched.is_ok() && size >= 4 << 20 {
                let speed = (size as f64 / begun.elapsed().as_secs_f64().max(0.001)) as u64;
                self.change(|s| s.speed = Some(speed))?;
            }
            // Some may have arrived even if others failed. Each is checked by itself.
            let mut ready = vec![];
            for (path, d) in &batch {
                match self.install(mount, path, d, &incoming.join(path), &folder.join(path), now) {
                    Ok(Some(mark)) => ready.push((path, &d.copy, mark)),
                    Ok(None) => self.show(id, path, Doing::Later),
                    Err(e) => {
                        self.show(id, path, Doing::Later);
                        if fetched.is_ok() {
                            eprintln!("a file couldn't be kept: {e}");
                        }
                    }
                }
            }
            // Only now are they called kept. If this is lost, the next pass finds them unchanged.
            self.change(|s| ready.iter().for_each(|(p, c, mark)| s.rebase(id, p, c, Some(*mark), now)))?;
            ready.iter().for_each(|(p, ..)| self.show(id, p, Doing::Kept));
            let _ = fs::remove_dir_all(&incoming);
            fetched?;
        }
        Ok(())
    }

    /// Puts a finished download in place in one step. `None` if something has changed meanwhile.
    fn install(&self, mount: &Mount, path: &str, d: &Download, from: &Path, to: &Path, now: u64) -> io::Result<Option<Mark>> {
        if Some(md5_of(from)?) != d.copy.md5 {
            return Err(io::Error::other("the download doesn't match Google's checksum"));
        }
        File::open(from)?.sync_all()?;
        let saved = lock(&self.saved);
        if !saved.wants(&mount.id, path, now).1 || Mark::of(to)? != d.over {
            return Ok(None);
        }
        if d.over.is_some_and(|mark| is_open(&mark, to)) {
            return Ok(None);
        }
        let parent = to.parent().ok_or_else(|| io::Error::other("it has no folder"))?;
        private_folder(parent)?;
        self.watch(parent);
        if d.over.is_some() {
            fs::rename(from, to)?;
        } else {
            renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?;
        }
        File::open(parent)?.sync_all()?;
        Mark::of(to)
    }

    fn watch(&self, folder: &Path) {
        if let Some(o) = &mut *lock(&self.opens) {
            if let Err(e) = o.watch(folder) {
                eprintln!("opens in the kept folder can't be seen: {e}");
            }
        }
    }

    /// Forgets choices on things that have been gone from the drive for a while.
    fn forget_missing(&self, drive: &str, gone: &[String], choices: &BTreeMap<String, Choice>, now: u64) -> io::Result<()> {
        let old: Vec<String> = {
            let mut missing = lock(&self.missing);
            missing.retain(|(d, p), _| d != drive || gone.contains(p));
            gone.iter().filter(|p| choices.contains_key(*p) && now.saturating_sub(*missing.entry((drive.into(), (*p).clone())).or_insert(now)) >= FORGET).cloned().collect()
        };
        if old.is_empty() {
            return Ok(());
        }
        self.change(|s| {
            if let Some(d) = s.drives.get_mut(drive) {
                d.choices.retain(|p, _| !old.contains(p));
            }
        })
    }

    /// Adds up the kept folder, and watches it for opens.
    fn measure(&self, root: &Path, mounts: &[Mount]) {
        let saved = lock(&self.saved).clone();
        let (mut held, mut strays) = (0, 0);
        for mount in mounts {
            let folder = drive_folder(root, mount, mounts);
            let ours = saved.drives.get(&mount.id);
            let mut todo = vec![folder.clone()];
            while let Some(dir) = todo.pop() {
                let Ok(entries) = fs::read_dir(&dir) else { continue };
                self.watch(&dir);
                for e in entries.flatten() {
                    let Ok(m) = e.metadata() else { continue };
                    if m.is_dir() {
                        todo.push(e.path());
                        continue;
                    }
                    held += m.len();
                    let name = e.file_name();
                    let inside = e.path().strip_prefix(&folder).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                    // Apps leave lock files and backups beside what they have open.
                    let working = is_temporary(&inside) || name.to_string_lossy().ends_with('~');
                    if !working && ours.is_none_or(|d| !d.files.contains_key(&inside)) {
                        strays += 1;
                    }
                }
            }
        }
        let mut p = lock(&self.progress);
        (p.held, p.strays) = (held, strays);
    }
}

impl Saved {
    fn forget(&mut self, drive: &str, path: &str) {
        if let Some(d) = self.drives.get_mut(drive) {
            d.files.remove(path);
            d.choices.remove(path);
        }
    }
    /// The copy is gone from this PC, and Google has the file.
    fn cleared(&mut self, drive: &str, path: &str) {
        let Some(d) = self.drives.get_mut(drive) else { return };
        if applies(&d.choices, path).0 != Policy::Thirty {
            d.files.remove(path);
            return;
        }
        match d.choices.get_mut(path) {
            Some(own) => {
                *own = Choice { policy: Policy::Cloud, by_default: false };
                d.files.remove(path);
            }
            // Remembered, so that opening it again keeps it again.
            None => {
                let k = d.files.entry(path.into()).or_default();
                k.base = None;
                k.opened = 0;
            }
        }
    }
    fn rebase(&mut self, drive: &str, path: &str, copy: &Copy, mark: Option<Mark>, now: u64) {
        let k = self.drives.entry(drive.into()).or_default().files.entry(path.into()).or_insert_with(|| Kept { base: None, opened: now });
        let Some(mark) = mark.or(k.base.as_ref().map(|b| b.mark)) else { return };
        k.base = Some(Base { size: copy.size, md5: copy.md5.clone().unwrap_or_default(), modified: copy.modified, mark });
    }
    fn remark(&mut self, drive: &str, path: &str, mark: Mark) {
        if let Some(b) = self.drives.get_mut(drive).and_then(|d| d.files.get_mut(path)?.base.as_mut()) {
            b.mark = mark;
        }
    }
}

impl Hint {
    fn of(m: &fs::Metadata) -> Self {
        Self { size: m.len(), modified: m.mtime() * 1000 + m.mtime_nsec() / 1_000_000 }
    }
}

/// Lists the files a choice covers. Reads names, sizes and dates only.
fn walk(root: &Path, path: &str, keeps: bool, files: &mut BTreeMap<String, Hint>, gone: &mut Vec<String>, unread: &mut Vec<String>) {
    let m = match fs::symlink_metadata(root.join(path)) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return gone.push(path.into()),
        Err(_) => return unread.push(path.into()),
    };
    if !keeps {
        return;
    }
    if m.is_file() {
        files.insert(path.into(), Hint::of(&m));
    }
    if !m.is_dir() {
        return;
    }
    let mut todo = vec![path.to_string()];
    while let Some(dir) = todo.pop() {
        let read = fs::read_dir(root.join(&dir)).and_then(|entries| {
            for e in entries {
                let e = e?;
                let m = match e.metadata() {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                    m => m?,
                };
                // A name that isn't plain text can't be handed to rclone.
                let Ok(name) = e.file_name().into_string() else { continue };
                let inside = format!("{dir}/{name}");
                if m.is_dir() {
                    todo.push(inside);
                } else if m.is_file() {
                    files.insert(inside, Hint::of(&m));
                }
            }
            Ok(())
        });
        if read.is_err() {
            unread.push(dir);
        }
    }
}

/// Copies a file out of rclone's buffer if all of it is there. Only a matching checksum counts.
fn from_buffer(mount: &Mount, path: &str, copy: &Copy, to: &Path) -> bool {
    let from = mount.buffered(path);
    let whole = fs::metadata(&from).is_ok_and(|m| m.len() == copy.size && m.blocks() * 512 >= copy.size);
    if !whole || buffer::state_of(&mount.meta_root, path) != Some(State::OnGoogle) {
        return false;
    }
    let done = || -> io::Result<bool> {
        private_folder(to.parent().unwrap_or(Path::new("/")))?;
        fs::copy(&from, to)?;
        if Some(md5_of(to)?) != copy.md5 {
            return Ok(false);
        }
        let modified = UNIX_EPOCH + Duration::from_millis(copy.modified.max(0) as u64);
        File::options().write(true).open(to)?.set_modified(modified)?;
        Ok(true)
    };
    let good = done().unwrap_or(false);
    if !good {
        let _ = fs::remove_file(to);
    }
    good
}

/// Removes folders that a cleared copy leaves empty.
fn tidy(gone: &Path, folder: &Path) {
    for dir in gone.ancestors().skip(1).take_while(|d| *d != folder && d.starts_with(folder)) {
        if fs::remove_dir(dir).is_err() {
            return;
        }
    }
}

fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `Report (from this PC, 26 Dec 2026 14.05.09).pdf`
fn beside(path: &str, now: u64) -> String {
    let when = Command::new("date").env("LC_ALL", "C").args(["-d", &format!("@{now}"), "+%-d %b %Y %H.%M.%S"]).output();
    let when = when.ok().filter(|o| o.status.success()).map_or_else(|| now.to_string(), |o| String::from_utf8_lossy(&o.stdout).trim().into());
    let from = path.len() - name_of(path).len();
    let dot = path[from..].rfind('.').filter(|d| *d > 0).map_or(path.len(), |d| from + d);
    format!("{} (from this PC, {when}){}", &path[..dot], &path[dot..])
}

fn booted() -> u64 {
    let stat = fs::read_to_string("/proc/stat").unwrap_or_default();
    stat.lines().find_map(|l| l.strip_prefix("btime ")?.trim().parse().ok()).unwrap_or(0)
}

fn rand() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::DAY;

    #[test]
    fn a_second_copy_gets_its_own_name() {
        for (path, start, end) in [("a/b.c/Report.pdf", "a/b.c/Report (from this PC, ", ").pdf"), ("a.b/file", "a.b/file (from this PC, ", ")"), (".hidden", ".hidden (from this PC, ", ")")] {
            let name = beside(path, 1_798_264_775);
            assert!(name.starts_with(start) && name.ends_with(end) && name.contains("2026"), "{name}");
        }
    }

    #[test]
    fn opens_that_may_have_been_missed_start_the_30_days_again() {
        let d = tempfile::tempdir().unwrap();
        let (k, _) = Keeper::open(d.path().join("choices.json")).unwrap();
        let mark = Mark { size: 1, inode: 1, modified: 1, changed: 1 };
        let base = Some(Base { size: 1, md5: "x".into(), modified: 1, mark });
        let set = |watched| k.change(|s| { s.watched = watched; s.drives.entry("p".into()).or_default().files.insert("f".into(), Kept { base: base.clone(), opened: 5 }); }).unwrap();
        let opened = || lock(&k.saved).drives["p"].files["f"].opened;
        let t = 100 * DAY;
        set(t - GAP);
        k.watch_from(t, 0);
        assert_eq!(opened(), 5, "a short gap hides nothing for long");
        set(t - GAP - 1);
        k.watch_from(t, t - 60);
        assert_eq!(opened(), 5, "the PC was off");
        set(t - GAP - 1);
        k.watch_from(t, 0);
        assert_eq!(opened(), t);
        set(t + 5);
        k.note_opens(t);
        assert_eq!(opened(), t, "the clock went back");
        set(t - THIRTY);
        k.note_opens(t);
        assert_eq!(opened(), t, "the clock jumped ahead");
    }

    #[test]
    fn damaged_choices_are_set_aside() {
        let d = tempfile::tempdir().unwrap();
        let at = d.path().join("choices.json");
        fs::write(&at, "{\"drives\":").unwrap();
        let (k, aside) = Keeper::open(at).unwrap();
        assert_eq!(fs::read(aside.unwrap()).unwrap(), b"{\"drives\":");
        assert_eq!(k.view().0.new_files, Policy::Keep);
    }
}
