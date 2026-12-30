//! Remembers which files were waiting, so an upload that finishes is noticed, even if SKDrive
//! was closed at the time.
use crate::buffer::{Scan, State};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    ffi::OsString,
    fs,
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const HISTORY: usize = 200;
/// Rule 3: an edit that has just begun can look uploaded for a moment.
pub const SETTLE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Seen waiting, then recorded as uploaded: the original is safe to delete.
    OnGoogle,
    /// Its record went away first: renamed, deleted, or uploaded and cleared while SKDrive was
    /// closed. Nothing is promised.
    Unconfirmed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finished {
    /// The mount's id.
    pub mount: String,
    pub path: String,
    pub size: u64,
    pub outcome: Outcome,
    /// Seconds since 1970.
    pub at: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Followed {
    size: u64,
    /// It has been seen waiting. If not, its record was only ever unclear.
    #[serde(default)]
    waited: bool,
    /// When this run first saw it on Google. Not saved: a new run has to see it twice for itself.
    #[serde(skip)]
    on_google_since: Option<Instant>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Tracker {
    followed: BTreeMap<String, BTreeMap<String, Followed>>,
    /// Newest first.
    history: VecDeque<Finished>,
}

/// What `Tracker::load` found.
pub struct Loaded {
    pub tracker: Tracker,
    /// Rule 9: the saved state was damaged, and was moved here.
    pub damaged: Option<PathBuf>,
}

impl Tracker {
    /// An error means the state may still be good but can't be reached, so it must not be replaced.
    pub fn load(path: &Path) -> io::Result<Loaded> {
        let bytes = match fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(Loaded { tracker: Self::default(), damaged: None })
            }
            Err(e) => return Err(e),
        };
        if let Ok(tracker) = serde_json::from_slice(&bytes) {
            return Ok(Loaded { tracker, damaged: None });
        }
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let aside = with_suffix(path, &format!(".damaged-{nanos}"));
        fs::rename(path, &aside)?;
        Ok(Loaded { tracker: Self::default(), damaged: Some(aside) })
    }

    /// Rule 8: a forced shutdown leaves either the old state or the new one, never half of it.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let tmp = with_suffix(path, ".tmp");
        // The state holds file names, so only this user may read it.
        let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        f.write_all(&serde_json::to_vec(self)?)?;
        f.sync_all()?;
        fs::rename(&tmp, path)?;
        let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        fs::File::open(dir)?.sync_all()
    }

    pub fn follows_any(&self, mount: &str) -> bool {
        self.followed.get(mount).is_some_and(|f| !f.is_empty())
    }

    /// Rule 11: still waiting for its second look.
    pub fn follows(&self, mount: &str, path: &str) -> bool {
        self.followed.get(mount).is_some_and(|f| f.contains_key(path))
    }

    /// Newest first, and each path once: an earlier result says nothing about the newest version.
    pub fn history(&self) -> impl Iterator<Item = &Finished> {
        let mut listed = HashSet::new();
        self.history.iter().filter(move |f| listed.insert((&f.mount, &f.path)))
    }

    /// Forgets what finished up to that time. Files still being followed stay.
    pub fn clear(&mut self, until: u64) {
        self.history.retain(|f| f.at > until);
    }

    /// The person cancelled this upload, so there is nothing to report about it.
    pub fn forget(&mut self, mount: &str, path: &str) {
        if let Some(f) = self.followed.get_mut(mount) {
            f.remove(path);
        }
        self.history.retain(|f| f.outcome != Outcome::Unconfirmed || (f.mount.as_str(), f.path.as_str()) != (mount, path));
    }

    /// Compare a complete scan with the files being followed. Returns what has just finished, and
    /// whether anything that gets saved has changed.
    pub fn update(&mut self, mount: &str, scan: &Scan, now: Instant, at: u64) -> (Vec<Finished>, bool) {
        let followed = self.followed.entry(mount.into()).or_default();
        let mut done = vec![];
        let mut changed = false;

        followed.retain(|path, f| {
            let outcome = match scan.get(path) {
                None if !f.waited => {
                    changed = true;
                    return false; // rule 6
                }
                None => Outcome::Unconfirmed, // rule 6
                Some(e) => {
                    // Unknown may just be a bad read, so keep the last size that was read.
                    if e.state != State::Unknown && e.size != f.size {
                        f.size = e.size;
                        changed = true;
                    }
                    if e.state == State::Waiting && !f.waited {
                        f.waited = true;
                        changed = true;
                    }
                    if e.state != State::OnGoogle {
                        f.on_google_since = None; // rule 4
                        return true;
                    }
                    let since = *f.on_google_since.get_or_insert(now);
                    if now.saturating_duration_since(since) < SETTLE {
                        return true; // rule 3
                    }
                    Outcome::OnGoogle
                }
            };
            done.push(Finished { mount: mount.into(), path: path.clone(), size: f.size, outcome, at });
            false
        });

        for (path, e) in scan {
            // Rule 5: an unknown file is followed too.
            if e.state != State::OnGoogle && !followed.contains_key(path) {
                followed.insert(path.clone(), Followed { size: e.size, waited: e.state == State::Waiting, on_google_since: None });
                changed = true;
            }
        }

        for f in &done {
            self.history.push_front(f.clone());
        }
        self.history.truncate(HISTORY);
        changed |= !done.is_empty();
        (done, changed)
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(suffix);
    name.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::Entry;
    use State::{OnGoogle, Unknown, Waiting};

    fn map(v: &[(&str, State)]) -> Scan {
        v.iter().map(|(p, s)| (p.to_string(), Entry { size: 5, state: *s, modified: String::new(), edit: false })).collect()
    }
    /// Feeds scans of one file, `gap` apart, and returns (scan number, outcome) for each announcement.
    fn run(scans: &[Option<State>], gap: Duration) -> Vec<(usize, Outcome)> {
        let (mut t, start, mut out) = (Tracker::default(), Instant::now(), vec![]);
        for (i, s) in scans.iter().enumerate() {
            let scan = s.map_or_else(Scan::new, |s| map(&[("a", s)]));
            let (done, _) = t.update("p", &scan, start + gap * i as u32, 0);
            out.extend(done.iter().map(|f| (i + 1, f.outcome)));
        }
        out
    }

    #[test]
    fn worked_examples() {
        let (w, g, u) = (Some(Waiting), Some(OnGoogle), Some(Unknown));
        let on = |n| vec![(n, Outcome::OnGoogle)];
        for (scans, expected) in [
            (vec![w, g, g, g], on(3)),
            (vec![w, g, w], vec![]),
            (vec![w, g, w, g, g], on(5)),
            (vec![w, u, g, g], on(4)),
            (vec![w, g, u, g, g], on(5)),
            (vec![u, g, g], on(3)),
            (vec![g, g, g], vec![]),
            (vec![w, None, None], vec![(2, Outcome::Unconfirmed)]),
            (vec![w, g, None], vec![(3, Outcome::Unconfirmed)]),
            (vec![w, u, None], vec![(3, Outcome::Unconfirmed)]),
            (vec![u, w, None], vec![(3, Outcome::Unconfirmed)]),
            (vec![u, None, None], vec![]),
        ] {
            assert_eq!(run(&scans, SETTLE), expected, "{scans:?}");
        }
    }

    #[test]
    fn rule_3_fast_scans_wait_for_two_seconds() {
        let (w, g) = (Some(Waiting), Some(OnGoogle));
        assert_eq!(run(&[w, g, g, g, g, g], Duration::from_millis(500)), vec![(6, Outcome::OnGoogle)]);
    }

    #[test]
    fn a_rename_is_unconfirmed_and_the_new_name_is_followed() {
        let (mut t, now) = (Tracker::default(), Instant::now());
        t.update("p", &map(&[("a", Waiting)]), now, 0);
        let (done, _) = t.update("p", &map(&[("b", Waiting)]), now, 0);
        assert_eq!((done.len(), done[0].path.as_str(), done[0].outcome), (1, "a", Outcome::Unconfirmed));
        t.update("p", &map(&[("b", OnGoogle)]), now, 0);
        assert_eq!(t.update("p", &map(&[("b", OnGoogle)]), now + SETTLE, 0).0[0].path, "b");
    }

    #[test]
    fn a_path_is_listed_once_with_its_newest_result() {
        let (mut t, now) = (Tracker::default(), Instant::now());
        for mount in ["p", "q"] {
            t.update(mount, &map(&[("a", Waiting)]), now, 1);
            t.update(mount, &map(&[("a", OnGoogle)]), now, 1);
            t.update(mount, &map(&[("a", OnGoogle)]), now + SETTLE, 1);
        }
        t.update("p", &map(&[("a", Waiting)]), now, 2);
        t.update("p", &map(&[]), now, 2);
        let listed: Vec<_> = t.history().map(|f| (f.mount.as_str(), f.outcome, f.at)).collect();
        assert_eq!(listed, [("p", Outcome::Unconfirmed, 2), ("q", Outcome::OnGoogle, 1)]);
    }

    #[test]
    fn mounts_do_not_mix() {
        let (mut t, now) = (Tracker::default(), Instant::now());
        t.update("p", &map(&[("a", Waiting)]), now, 0);
        assert!(t.update("q", &map(&[]), now, 0).0.is_empty());
        assert!(t.follows_any("p") && !t.follows_any("q"));
    }

    #[test]
    fn only_real_changes_need_saving() {
        let (mut t, now) = (Tracker::default(), Instant::now());
        assert!(t.update("p", &map(&[("a", Waiting)]), now, 0).1);
        assert!(!t.update("p", &map(&[("a", Waiting)]), now, 0).1);
        assert!(!t.update("p", &map(&[("a", OnGoogle)]), now, 0).1);
    }

    #[test]
    fn a_restart_has_to_see_it_twice_again() {
        let d = tempfile::tempdir().unwrap();
        let (f, now) = (d.path().join("s.json"), Instant::now());
        let mut t = Tracker::default();
        t.update("p", &map(&[("a", Waiting)]), now, 0);
        t.update("p", &map(&[("a", OnGoogle)]), now, 0);
        t.save(&f).unwrap();
        let mut t = Tracker::load(&f).unwrap().tracker;
        assert!(t.update("p", &map(&[("a", OnGoogle)]), now + SETTLE, 0).0.is_empty());
        assert_eq!(t.update("p", &map(&[("a", OnGoogle)]), now + SETTLE * 2, 0).0.len(), 1);
    }

    #[test]
    fn rule_9_damaged_state_is_kept_and_reported() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("s.json");
        assert!(Tracker::load(&f).unwrap().damaged.is_none(), "no state yet is normal");
        fs::write(&f, "{half").unwrap();
        let aside = Tracker::load(&f).unwrap().damaged.unwrap();
        assert_eq!(fs::read_to_string(aside).unwrap(), "{half");
        fs::create_dir(&f).unwrap();
        assert!(Tracker::load(&f).is_err(), "state that can't be reached is not replaced");
    }
}
