//! Ties it together: scan a mount's buffer, work out what finished, and save before saying so.
use crate::{
    buffer::{self, Scan, State},
    mounts::{is_connected, Mount},
    tracker::{Finished, Tracker},
};
use std::{
    io,
    path::PathBuf,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

pub struct Engine {
    state: PathBuf,
    tracker: Tracker,
}

#[derive(Debug)]
pub struct Update {
    /// Every file in the mount's buffer, without the blank records of files that have gone (rule 10).
    pub files: Scan,
    /// What has just finished. Each is reported once.
    pub finished: Vec<Finished>,
}

impl Engine {
    /// Opens the saved state, creating its folder if needed. The second value is where damaged
    /// state was moved to (rule 9): tell the user, because files waiting earlier are forgotten.
    pub fn open(state: PathBuf) -> io::Result<(Self, Option<PathBuf>)> {
        if let Some(dir) = state.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let loaded = Tracker::load(&state)?;
        Ok((Self { state, tracker: loaded.tracker }, loaded.damaged))
    }

    /// Looks at one mount. Call it for each mount every few seconds.
    ///
    /// On an error nothing is forgotten, and the next call tries again.
    pub fn poll(&mut self, mount: &Mount) -> io::Result<Update> {
        let mut files = match buffer::scan(&mount.meta_root) {
            // rclone makes this folder before it connects, so its records must be somewhere else.
            Err(e) if e.kind() == io::ErrorKind::NotFound && is_connected(&mount.path) => {
                return Err(io::Error::other(format!("rclone keeps no records in {}. Is {} an alias for another remote?", mount.meta_root.display(), mount.remote)));
            }
            // Nothing has been buffered yet.
            Err(e) if e.kind() == io::ErrorKind::NotFound && !self.tracker.follows_any(&mount.id) => Scan::new(),
            scan => scan?,
        };
        files.retain(|path, f| f.state != State::Unknown || !buffer::is_leftover(&mount.meta_root.join(path), &mount.buffered(path)));
        let at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let mut next = self.tracker.clone();
        let (finished, changed) = next.update(&mount.id, &files, Instant::now(), at);
        if changed {
            // If this fails, the old state stays and the same files are reported next time.
            next.save(&self.state)?;
        }
        self.tracker = next;
        for (path, f) in files.iter_mut().filter(|(_, f)| f.state == State::OnGoogle) {
            if self.tracker.follows(&mount.id, path) {
                f.state = State::Finishing; // rule 11
            }
        }
        Ok(Update { files, finished })
    }

    /// The last 200 files that finished, newest first.
    pub fn history(&self) -> impl Iterator<Item = &Finished> {
        self.tracker.history()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracker::{Outcome, SETTLE};
    use std::{fs, thread};

    const WAITING: &str = r#"{"Size":5,"Dirty":true,"Fingerprint":""}"#;
    const UPLOADED: &str = r#"{"Size":5,"Dirty":false,"Fingerprint":"5,x"}"#;

    fn setup() -> (tempfile::TempDir, Mount) {
        let d = tempfile::tempdir().unwrap();
        let m = Mount { hides: Some(vec![]), id: "p".into(), label: "P".into(), path: "/none".into(), meta_root: d.path().join("meta"), socket: None, remote: "g:".into(), rclone: "rclone".into(), config: None, cache: d.path().into() };
        (d, m)
    }

    #[test]
    fn nothing_buffered_yet_is_fine() {
        let (d, m) = setup();
        let (mut e, _) = Engine::open(d.path().join("state/s.json")).unwrap();
        assert!(e.poll(&m).unwrap().files.is_empty());
    }

    #[test]
    fn rule_7_a_missing_buffer_forgets_nothing() {
        let (d, m) = setup();
        let away = d.path().join("away");
        fs::create_dir(&m.meta_root).unwrap();
        fs::write(m.meta_root.join("a"), WAITING).unwrap();
        let (mut e, _) = Engine::open(d.path().join("s.json")).unwrap();
        e.poll(&m).unwrap();
        fs::rename(&m.meta_root, &away).unwrap();
        assert!(e.poll(&m).is_err());
        // Still followed after a restart, too.
        let (mut e, _) = Engine::open(d.path().join("s.json")).unwrap();
        assert!(e.poll(&m).is_err());
        fs::rename(&away, &m.meta_root).unwrap();
        fs::write(m.meta_root.join("a"), UPLOADED).unwrap();
        let first = e.poll(&m).unwrap();
        assert!(first.finished.is_empty());
        assert_eq!(first.files["a"].state, State::Finishing, "rule 11");
        thread::sleep(SETTLE);
        let second = e.poll(&m).unwrap();
        assert_eq!((second.finished[0].outcome, second.files["a"].state), (Outcome::OnGoogle, State::OnGoogle));
        assert!(e.poll(&m).unwrap().finished.is_empty());
        assert_eq!(e.history().count(), 1);
    }

    #[test]
    fn rule_11_a_file_that_was_already_there_is_not_finishing() {
        let (d, m) = setup();
        fs::create_dir(&m.meta_root).unwrap();
        fs::write(m.meta_root.join("a"), UPLOADED).unwrap();
        let (mut e, _) = Engine::open(d.path().join("s.json")).unwrap();
        assert_eq!(e.poll(&m).unwrap().files["a"].state, State::OnGoogle);
    }

    #[test]
    fn a_failed_save_reports_it_again_next_time() {
        let (d, m) = setup();
        fs::create_dir(&m.meta_root).unwrap();
        fs::write(m.meta_root.join("a"), WAITING).unwrap();
        let (mut e, _) = Engine::open(d.path().join("s.json")).unwrap();
        e.poll(&m).unwrap();
        fs::remove_file(m.meta_root.join("a")).unwrap();
        let block = d.path().join("s.json.tmp");
        fs::create_dir(&block).unwrap();
        assert!(e.poll(&m).is_err());
        fs::remove_dir(&block).unwrap();
        assert_eq!(e.poll(&m).unwrap().finished.len(), 1);
    }
}
