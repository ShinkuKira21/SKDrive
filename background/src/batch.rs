//! A batch: the files uploading together, and the words that describe them.
//! See docs/feats/upload-status/design-notifications.md.
use serde::{Deserialize, Serialize};
use skdrive_engine::{
    buffer::{Scan, State},
    policy::is_temporary,
    tracker::{Finished, Outcome},
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

/// The engine normally reports each file once. If the program was killed between the engine saving
/// that and the batch being saved, the report is lost, so the record is trusted after this long.
const LOST_REPORT: Duration = Duration::from_secs(10);
/// How long a record may stay unreadable before the file counts as not confirmed.
const UNREADABLE: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Waiting,
    OnGoogle,
    Unconfirmed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Member {
    size: u64,
    stage: Stage,
    /// What the record has said, and since when, while no report has come.
    #[serde(skip)]
    odd: Option<(Option<State>, Instant)>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Batch {
    /// Mount id, then path.
    files: BTreeMap<String, BTreeMap<String, Member>>,
    /// Seconds since 1970.
    pub started: u64,
    /// The progress notification was dismissed.
    pub hidden: bool,
}

#[derive(Debug, Default, PartialEq)]
pub struct Counts {
    pub files: usize,
    pub on_google: usize,
    pub unconfirmed: usize,
    pub bytes: u64,
    pub bytes_on_google: u64,
}

#[derive(Debug, PartialEq)]
pub struct Text {
    pub title: String,
    pub body: String,
}

impl Batch {
    /// Takes in one complete look at a mount. Returns whether anything that gets saved changed.
    pub fn update(&mut self, mount: &str, scan: &Scan, finished: &[Finished], now: Instant, at: u64) -> bool {
        let was_empty = self.is_empty();
        let files = self.files.entry(mount.into()).or_default();
        let mut changed = false;

        for f in finished.iter().filter(|f| !is_temporary(&f.path)) {
            let stage = match f.outcome {
                Outcome::OnGoogle => Stage::OnGoogle,
                Outcome::Unconfirmed => Stage::Unconfirmed,
            };
            // An unreadable record that goes away was never known to be an upload.
            if files.contains_key(&f.path) || stage == Stage::OnGoogle {
                files.insert(f.path.clone(), Member { size: f.size, stage, odd: None });
                changed = true;
            }
        }

        for (path, e) in scan.iter().filter(|(p, e)| e.state == State::Waiting && !is_temporary(p)) {
            let m = files.entry(path.clone()).or_insert_with(|| {
                changed = true;
                Member { size: e.size, stage: Stage::Waiting, odd: None }
            });
            changed |= m.stage != Stage::Waiting || m.size != e.size;
            *m = Member { size: e.size, stage: Stage::Waiting, odd: None };
        }

        for (path, m) in files.iter_mut().filter(|(_, m)| m.stage == Stage::Waiting) {
            let state = scan.get(path).map(|e| e.state);
            let (stage, patience) = match state {
                Some(State::Waiting) => continue,
                Some(State::Finishing) => {
                    m.odd = None;
                    continue;
                }
                Some(State::OnGoogle) => (Stage::OnGoogle, LOST_REPORT),
                Some(State::Unknown) => (Stage::Unconfirmed, UNREADABLE),
                None => (Stage::Unconfirmed, LOST_REPORT),
            };
            let since = match m.odd {
                Some((s, since)) if s == state => since,
                _ => {
                    m.odd = Some((state, now));
                    now
                }
            };
            if now.saturating_duration_since(since) >= patience {
                m.stage = stage;
                changed = true;
            }
        }

        if was_empty && !self.is_empty() {
            self.started = at;
        }
        changed
    }

    /// The person cancelled this upload.
    pub fn forget(&mut self, mount: &str, path: &str) {
        if let Some(f) = self.files.get_mut(mount) {
            f.remove(path);
        }
    }

    /// The mount's service is gone, so nothing more will be heard about its files.
    pub fn forget_other_mounts(&mut self, known: impl Fn(&str) -> bool) -> bool {
        let mut changed = false;
        for (_, files) in self.files.iter_mut().filter(|(m, _)| !known(m)) {
            for m in files.values_mut().filter(|m| m.stage == Stage::Waiting) {
                m.stage = Stage::Unconfirmed;
                changed = true;
            }
        }
        changed
    }

    pub fn is_empty(&self) -> bool {
        self.files.values().all(|f| f.is_empty())
    }

    /// Something was uploading, and nothing is any more.
    pub fn is_finished(&self) -> bool {
        !self.is_empty() && !self.files.keys().any(|m| self.waits_on(m))
    }

    pub fn waits_on(&self, mount: &str) -> bool {
        self.files.get(mount).is_some_and(|f| f.values().any(|m| m.stage == Stage::Waiting))
    }

    pub fn counts(&self) -> Counts {
        let mut c = Counts::default();
        for m in self.files.values().flat_map(|f| f.values()) {
            c.files += 1;
            c.bytes += m.size;
            match m.stage {
                Stage::Waiting => {}
                Stage::OnGoogle => {
                    c.on_google += 1;
                    c.bytes_on_google += m.size;
                }
                Stage::Unconfirmed => c.unconfirmed += 1,
            }
        }
        c
    }
}

impl Counts {
    pub fn progress(&self) -> Text {
        let title = "Uploading to Google Drive".into();
        if self.on_google == 0 {
            // "0 MB" for hours looks stuck.
            let size = if self.bytes == 0 { String::new() } else { format!(", {}", size(self.bytes)) };
            return Text { title, body: format!("{}{size}", files(self.files)) };
        }
        let full = self.on_google * 10 / self.files;
        let bar = "▓".repeat(full) + &"░".repeat(10 - full);
        // One line, because GNOME shows only the first until the notification is expanded.
        let body = format!(
            "{bar} {}/{} | {}/{}",
            self.on_google,
            files(self.files),
            size(self.bytes_on_google),
            size(self.bytes)
        );
        Text { title, body }
    }

    pub fn finished(&self) -> Text {
        let on_google = match self.on_google {
            0 => String::new(),
            1 => "1 file is on Google.".into(),
            n => format!("{n} files are on Google."),
        };
        let (title, rest) = match self.unconfirmed {
            0 if self.on_google == 1 => ("Uploaded to Google Drive".into(), "The original is safe to delete.".into()),
            0 => ("Uploaded to Google Drive".into(), "The originals are safe to delete.".into()),
            1 => (
                "Uploads finished, 1 not confirmed".into(),
                "1 was renamed, deleted or can't be confirmed, so keep its original.".into(),
            ),
            n => (
                format!("Uploads finished, {n} not confirmed"),
                format!("{n} were renamed, deleted or can't be confirmed, so keep their originals."),
            ),
        };
        Text { title, body: format!("{on_google} {rest}").trim_start().into() }
    }
}

fn files(n: usize) -> String {
    if n == 1 { "1 file".into() } else { format!("{n} files") }
}

/// In thousands, like GNOME Files.
fn size(bytes: u64) -> String {
    let mut n = bytes as f64;
    let mut unit = "bytes";
    for u in ["KB", "MB", "GB", "TB"] {
        if n < 999.5 {
            break;
        }
        n /= 1000.0;
        unit = u;
    }
    let one = (n * 10.0).round() / 10.0;
    if unit == "bytes" || one >= 10.0 || one.fract() == 0.0 {
        format!("{n:.0} {unit}")
    } else {
        format!("{one:.1} {unit}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use skdrive_engine::buffer::Entry;

    fn scan(files: &[(&str, State, u64)]) -> Scan {
        files.iter().map(|&(p, state, size)| (p.into(), Entry { size, state, modified: String::new(), edit: false })).collect()
    }
    fn done(path: &str, size: u64, outcome: Outcome) -> Finished {
        Finished { mount: "p".into(), path: path.into(), size, outcome, at: 0 }
    }
    fn after(t: Instant, secs: u64) -> Instant {
        t + Duration::from_secs(secs)
    }
    use State::{Finishing as F, OnGoogle as G, Unknown as U, Waiting as W};

    #[test]
    fn files_join_and_the_batch_ends_once_all_are_on_google() {
        let (mut b, t) = (Batch::default(), Instant::now());
        assert!(!b.update("p", &scan(&[("old", G, 9)]), &[], t, 1));
        assert!(b.is_empty() && !b.is_finished());
        assert!(b.update("p", &scan(&[("a", W, 30)]), &[], t, 5));
        assert_eq!(b.counts().progress().body, "1 file, 30 bytes");
        b.update("p", &scan(&[("a", G, 30), ("b", W, 70)]), &[done("a", 30, Outcome::OnGoogle)], t, 8);
        assert_eq!(b.started, 5);
        assert_eq!(b.counts().progress().body, "▓▓▓▓▓░░░░░ 1/2 files | 30 bytes/100 bytes");
        assert!(!b.is_finished());
        b.update("p", &scan(&[("a", G, 30), ("b", G, 70)]), &[done("b", 70, Outcome::OnGoogle)], t, 9);
        assert!(b.is_finished());
        assert_eq!(b.counts().finished().body, "2 files are on Google. The originals are safe to delete.");
    }

    #[test]
    fn an_edit_puts_a_file_back_to_waiting() {
        let (mut b, t) = (Batch::default(), Instant::now());
        b.update("p", &scan(&[("a", W, 1), ("b", W, 1)]), &[], t, 0);
        b.update("p", &scan(&[("a", G, 1), ("b", W, 1)]), &[done("a", 1, Outcome::OnGoogle)], t, 0);
        assert!(b.update("p", &scan(&[("a", W, 2), ("b", W, 1)]), &[], t, 0));
        assert_eq!(b.counts().on_google, 0);
    }

    #[test]
    fn a_finishing_file_is_still_waited_for() {
        let (mut b, t) = (Batch::default(), Instant::now());
        b.update("p", &scan(&[("a", W, 1)]), &[], t, 0);
        b.update("p", &scan(&[("a", F, 1)]), &[], after(t, 3), 0);
        b.update("p", &scan(&[("a", F, 1)]), &[], after(t, 60), 0);
        assert!(!b.is_finished());
        b.update("p", &scan(&[("a", G, 1)]), &[done("a", 1, Outcome::OnGoogle)], after(t, 63), 0);
        assert_eq!((b.is_finished(), b.counts().on_google), (true, 1));
    }

    #[test]
    fn looking_uploaded_is_not_enough_without_the_engines_report() {
        let (mut b, t) = (Batch::default(), Instant::now());
        b.update("p", &scan(&[("a", W, 1)]), &[], t, 0);
        b.update("p", &scan(&[("a", G, 1)]), &[], t, 0);
        b.update("p", &scan(&[("a", G, 1)]), &[], after(t, 9), 0);
        assert!(!b.is_finished());
        // Flickering starts the wait again.
        b.update("p", &scan(&[("a", W, 1)]), &[], after(t, 9), 0);
        b.update("p", &scan(&[("a", G, 1)]), &[], after(t, 11), 0);
        assert!(!b.is_finished());
        b.update("p", &scan(&[("a", G, 1)]), &[], after(t, 21), 0);
        assert_eq!(b.counts().on_google, 1);
    }

    #[test]
    fn a_vanished_or_unreadable_file_is_never_called_safe() {
        let (mut b, t) = (Batch::default(), Instant::now());
        b.update("p", &scan(&[("a", W, 1), ("b", W, 1), ("c", W, 1)]), &[], t, 0);
        let s = scan(&[("b", U, 0), ("c", G, 1)]);
        let f = [done("a", 1, Outcome::Unconfirmed), done("c", 1, Outcome::OnGoogle)];
        b.update("p", &s, &f, t, 0);
        b.update("p", &s, &[], after(t, 59), 0);
        assert!(!b.is_finished());
        b.update("p", &s, &[], after(t, 60), 0);
        let text = b.counts().finished();
        assert_eq!(text.title, "Uploads finished, 2 not confirmed");
        assert_eq!(
            text.body,
            "1 file is on Google. 2 were renamed, deleted or can't be confirmed, so keep their originals."
        );
    }

    #[test]
    fn a_batch_survives_a_restart_and_a_lost_report() {
        let (mut b, t) = (Batch::default(), Instant::now());
        b.update("p", &scan(&[("a", W, 1), ("gone", W, 1)]), &[], t, 7);
        let mut b: Batch = serde_json::from_slice(&serde_json::to_vec(&b).unwrap()).unwrap();
        assert_eq!(b.started, 7);
        b.update("p", &scan(&[("a", G, 1)]), &[], t, 0);
        assert!(!b.is_finished());
        assert!(b.update("p", &scan(&[("a", G, 1)]), &[], after(t, 10), 0));
        assert_eq!((b.counts().on_google, b.counts().unconfirmed), (1, 1));
        assert!(b.is_finished());
    }

    #[test]
    fn an_upload_that_finished_while_closed_is_still_announced() {
        let mut b = Batch::default();
        b.update("p", &scan(&[("a", G, 1)]), &[done("a", 1, Outcome::OnGoogle)], Instant::now(), 0);
        assert!(b.is_finished());
        assert_eq!(b.counts().finished().body, "1 file is on Google. The original is safe to delete.");
    }

    #[test]
    fn lock_files_are_left_out() {
        let mut b = Batch::default();
        let s = scan(&[("d/.~lock.a.odt#", W, 1), ("~$a.docx", W, 1), (".goutputstream-X1", W, 1), ("d/.a.swp", W, 1)]);
        b.update("p", &s, &[done("d/.~lock.b.odt#", 1, Outcome::OnGoogle)], Instant::now(), 0);
        assert!(b.is_empty());
    }

    #[test]
    fn a_removed_mount_does_not_hold_the_batch_open() {
        let (mut b, t) = (Batch::default(), Instant::now());
        b.update("p", &scan(&[("a", W, 1)]), &[], t, 0);
        b.update("q", &scan(&[("a", G, 1)]), &[done("a", 1, Outcome::OnGoogle)], t, 0);
        assert!(b.waits_on("p") && !b.waits_on("q"));
        assert!(!b.forget_other_mounts(|_| true));
        assert!(b.forget_other_mounts(|m| m == "q"));
        assert_eq!((b.counts().on_google, b.counts().unconfirmed), (1, 1));
    }

    #[test]
    fn the_bar_is_never_full_early() {
        let c = Counts { files: 1000, on_google: 999, bytes: 1, ..Counts::default() };
        assert!(c.progress().body.starts_with("▓▓▓▓▓▓▓▓▓░ 999/1000 files"));
    }

    #[test]
    fn sizes_read_naturally() {
        for (n, s) in [(0, "0 bytes"), (999, "999 bytes"), (1000, "1 KB"), (1_250_000, "1.3 MB"), (30_000_000, "30 MB"), (999_999, "1 MB"), (5_000_000_000, "5 GB")] {
            assert_eq!(size(n), s);
        }
    }
}
