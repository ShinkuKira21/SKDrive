//! Reads rclone's buffer records: one small JSON file for each file in the buffer.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    thread,
    time::{Duration, SystemTime},
};

/// Rule 2: rclone rewrites records in place, so one can be caught half-written.
const REREADS: usize = 3;
const REREAD_DELAY: Duration = Duration::from_millis(50);
/// Rule 10: a record younger than this may still be being filled in.
const LEFT_ALONE: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Only on this PC. The original must be kept.
    Waiting,
    /// rclone finished the upload and recorded Google's copy.
    OnGoogle,
    /// It says `OnGoogle`, but hasn't said so for long enough to be believed (rules 3 and 11).
    /// `scan` never gives this: only the engine, which knows what is being followed.
    Finishing,
    /// The record can't be read or isn't clear, so nothing is promised.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// 0 while a new file is still being written.
    pub size: u64,
    pub state: State,
    pub modified: String,
    /// Waiting, and its record remembers an earlier version on Google. Without this it may still have one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub edit: bool,
}

pub type Scan = BTreeMap<String, Entry>;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Record {
    size: i64,
    dirty: bool,
    #[serde(default)]
    fingerprint: String,
    #[serde(default)]
    mod_time: String,
}

/// Rule 1. `None` means the record is damaged or incomplete.
fn parse(json: &[u8]) -> Option<Entry> {
    let r: Record = serde_json::from_slice(json).ok()?;
    Some(Entry {
        size: r.size.max(0) as u64,
        // An edited file keeps its old fingerprint, so `dirty` always wins.
        state: match (r.dirty, r.fingerprint.is_empty()) {
            (true, _) => State::Waiting,
            (false, false) => State::OnGoogle,
            (false, true) => State::Unknown,
        },
        modified: r.mod_time,
        edit: r.dirty && !r.fingerprint.is_empty(),
    })
}

enum Read {
    Entry(Entry),
    Unreadable,
    Gone,
}

fn read(path: &Path) -> Read {
    match fs::read(path) {
        Ok(json) => parse(&json).map_or(Read::Unreadable, Read::Entry),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Read::Gone,
        Err(_) => Read::Unreadable,
    }
}

/// One file's record. `None` when it isn't in the buffer.
pub fn state_of(meta_root: &Path, path: &str) -> Option<State> {
    let at = meta_root.join(path);
    for _ in 0..REREADS {
        match read(&at) {
            Read::Entry(e) => return Some(e.state),
            // Without the folder itself, the records are away or somewhere else.
            Read::Gone => return (!meta_root.is_dir()).then_some(State::Unknown),
            Read::Unreadable => thread::sleep(REREAD_DELAY),
        }
    }
    Some(State::Unknown)
}

#[derive(Deserialize)]
struct Times {
    #[serde(rename = "ATime", default)]
    opened: String,
}

/// When any app last opened the file through the mount, in seconds since 1970.
pub fn opened(meta_root: &Path, path: &str) -> Option<u64> {
    let t: Times = serde_json::from_slice(&fs::read(meta_root.join(path)).ok()?).ok()?;
    u64::try_from(crate::policy::millis(&t.opened)? / 1000).ok()
}

/// Whether the file has never been on Google: an edited one keeps its old fingerprint. `None` when the
/// record can't be read just now.
pub fn is_new(meta_root: &Path, path: &str) -> Option<bool> {
    let record: Record = serde_json::from_slice(&fs::read(meta_root.join(path)).ok()?).ok()?;
    Some(record.dirty && record.fingerprint.is_empty())
}

/// Rule 10: is this only a blank record that rclone left behind, with nothing on this PC to upload?
/// `contents` is where the buffer would keep the file itself. Any doubt is a no.
pub fn is_leftover(record: &Path, contents: &Path) -> bool {
    let blank = || serde_json::from_slice::<Record>(&fs::read(record).ok()?).ok().map(|r| !r.dirty && r.fingerprint.is_empty());
    let age = || SystemTime::now().duration_since(fs::metadata(record).ok()?.modified().ok()?).ok();
    let gone = || fs::symlink_metadata(contents).is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
    age().is_some_and(|a| a >= LEFT_ALONE) && gone() && blank() == Some(true)
}

/// Every file in the buffer, keyed by its path inside the mount.
///
/// An error means the picture is incomplete (rule 7), so callers must not treat files missing
/// from an earlier scan as finished. A missing `meta_root` is `ErrorKind::NotFound`.
pub fn scan(meta_root: &Path) -> io::Result<Scan> {
    let root_id = |m: fs::Metadata| (m.dev(), m.ino());
    let before = root_id(fs::metadata(meta_root)?);

    let mut out = Scan::new();
    let mut unreadable: Vec<(String, PathBuf)> = vec![];
    let mut dirs = vec![meta_root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            // rclone removes empty folders as it tidies up.
            Err(e) if e.kind() == io::ErrorKind::NotFound && dir != meta_root => continue,
            Err(e) => return Err(e),
        };
        for e in entries {
            let e = e?;
            let kind = match e.file_type() {
                Ok(k) => k,
                Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
                Err(err) => return Err(err),
            };
            if kind.is_dir() {
                dirs.push(e.path());
            } else if kind.is_file() {
                let path = e.path();
                let name = name_in(meta_root, &path);
                match read(&path) {
                    Read::Entry(entry) => drop(out.insert(name, entry)),
                    Read::Unreadable => unreadable.push((name, path)),
                    Read::Gone => {}
                }
            }
        }
    }

    // Read the unreadable ones again together, so many bad records don't add up to a long wait.
    for _ in 0..REREADS {
        if unreadable.is_empty() {
            break;
        }
        thread::sleep(REREAD_DELAY);
        unreadable.retain(|(name, path)| match read(path) {
            Read::Entry(entry) => {
                out.insert(name.clone(), entry);
                false
            }
            Read::Unreadable => true,
            Read::Gone => false,
        });
    }
    for (name, _) in unreadable {
        out.insert(name, Entry { size: 0, state: State::Unknown, modified: String::new(), edit: false });
    }

    // The drive holding the buffer may have been disconnected part-way through.
    if root_id(fs::metadata(meta_root)?) != before {
        return Err(io::Error::other("the buffer folder was replaced during the scan"));
    }
    Ok(out)
}

fn name_in(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    // Escape names that aren't valid text, so that two of them can't be taken for one file.
    rel.to_str().map_or_else(|| format!("{rel:?}"), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(dirty: bool, fp: &str) -> String {
        format!(r#"{{"ModTime":"2026-12-25T08:16:10Z","Size":92,"Rs":[],"Fingerprint":"{fp}","Dirty":{dirty}}}"#)
    }
    fn state(json: &str) -> Option<State> {
        parse(json.as_bytes()).map(|e| e.state)
    }

    #[test]
    fn rule_1_states() {
        assert_eq!(state(&rec(true, "")), Some(State::Waiting));
        assert_eq!(state(&rec(true, "old")), Some(State::Waiting), "edited after an earlier upload");
        assert_eq!(state(&rec(false, "92,abc")), Some(State::OnGoogle));
        assert_eq!(state(&rec(false, "")), Some(State::Unknown));
    }

    #[test]
    fn rule_10_only_an_old_blank_record_with_no_contents_is_a_leftover() {
        let t = tempfile::tempdir().unwrap();
        let (record, contents) = (t.path().join("record"), t.path().join("contents"));
        let old = SystemTime::now() - LEFT_ALONE * 2;
        let leftover = |json: &str, at: SystemTime| {
            fs::write(&record, json).unwrap();
            fs::File::options().write(true).open(&record).unwrap().set_modified(at).unwrap();
            is_leftover(&record, &contents)
        };
        assert!(leftover(&rec(false, ""), old));
        assert!(!leftover(&rec(false, ""), SystemTime::now()), "too new");
        assert!(!leftover(&rec(false, ""), SystemTime::now() + LEFT_ALONE * 2), "the clock went back");
        for (json, why) in [(rec(true, ""), "waiting"), (rec(true, "old"), "edited"), (rec(false, "x"), "on Google")] {
            assert!(!leftover(&json, old), "{why}");
        }
        for damaged in ["", "{", r#"{"Size":1}"#] {
            assert!(!leftover(damaged, old), "damaged: {damaged}");
        }
        fs::write(&contents, "").unwrap();
        assert!(!leftover(&rec(false, ""), old), "the contents are still here");
        fs::remove_file(&record).unwrap();
        assert!(!is_leftover(&record, &contents));
    }

    #[test]
    fn damaged_records_are_never_safe() {
        let t = tempfile::tempdir().unwrap();
        let whole = rec(false, "92,abc");
        for cut in 0..whole.len() {
            fs::write(t.path().join(format!("{cut}")), &whole[..cut]).unwrap();
        }
        fs::write(t.path().join("no-dirty"), r#"{"Size":1,"Fingerprint":"x"}"#).unwrap();
        fs::write(t.path().join("not-text"), [0xff, 0xfe]).unwrap();
        let s = scan(t.path()).unwrap();
        assert_eq!(s.len(), whole.len() + 2);
        assert!(s.values().all(|e| e.state == State::Unknown));
    }

    #[test]
    fn rule_2_a_half_written_record_is_read_again() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("f");
        fs::write(&f, "").unwrap();
        let writer = thread::spawn({
            let f = f.clone();
            move || {
                thread::sleep(Duration::from_millis(70));
                fs::write(f, rec(true, "")).unwrap();
            }
        });
        assert_eq!(scan(t.path()).unwrap()["f"].state, State::Waiting);
        writer.join().unwrap();
    }

    #[test]
    fn scans_folders() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir_all(t.path().join("a b/c")).unwrap();
        fs::write(t.path().join("a b/c/f.txt"), rec(true, "")).unwrap();
        let s = scan(t.path()).unwrap();
        assert_eq!(s["a b/c/f.txt"].state, State::Waiting);
        assert_eq!(s["a b/c/f.txt"].size, 92);
    }

    #[test]
    fn rule_7_a_missing_buffer_is_an_error() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(scan(&t.path().join("x")).unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn names_that_are_not_text_stay_apart() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join(OsStr::from_bytes(b"\xff")), rec(true, "")).unwrap();
        fs::write(t.path().join(OsStr::from_bytes(b"\xfe")), rec(false, "x")).unwrap();
        assert_eq!(scan(t.path()).unwrap().len(), 2);
    }
}
