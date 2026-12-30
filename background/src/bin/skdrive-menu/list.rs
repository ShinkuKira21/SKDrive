//! What the panel says, worked out from what the background program reports. It must agree with the
//! window's Transfers list, which ui/states.js works out from the same messages.
//! Rule numbers refer to docs/feats/upload-status/design-window-link.md.
use skdrive_engine::{
    buffer::{Scan, State},
    cancel::Program,
    downloads::Downloaded,
    here::{Here, Past},
    link::{Live, Lost, Message},
    progress::Progress,
    tracker::Outcome,
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

pub const MOST: usize = 30;

#[derive(Debug, Clone, PartialEq)]
pub enum Is {
    Uploading { percent: Option<u8>, seconds_left: Option<u64> },
    /// Coming from the drive to this PC.
    Downloading { percent: Option<u8>, seconds_left: Option<u64> },
    Downloaded(u64),
    /// Uploaded, and waiting for the engine's second look.
    Finishing,
    Retrying(u32),
    Waiting,
    Unknown,
    /// Seconds since 1970.
    OnGoogle(u64),
    /// Uploaded, but it can't be seen in the drive now, or hasn't been looked for.
    NotChecked(u64),
    Gone,
    NotConfirmed(u64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub drive: String,
    pub path: String,
    pub is: Is,
    /// It gets an X. An edit of a file already on Google doesn't.
    pub cancel: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tone {
    Quiet,
    Warn,
}

#[derive(Debug, PartialEq)]
pub struct Shown {
    pub top: String,
    pub tone: Tone,
    pub rows: Vec<Row>,
    /// How many didn't fit.
    pub more: usize,
    /// When the newest entry that Clear would take away ended. `None` when there is nothing to clear.
    pub ended: Option<u64>,
    /// Every file coming from a drive, also those that didn't fit: its drive and path.
    pub downloading: Vec<(String, String)>,
}

#[derive(Default)]
pub struct Picture {
    lost: bool,
    checked: bool,
    drives: BTreeMap<String, (Scan, Live)>,
    unread: BTreeSet<String>,
    finished: Vec<Past>,
    downloaded: Vec<Downloaded>,
}

impl Picture {
    /// Rule 1: once the link is gone, nothing it said is still believed.
    pub fn lost(&mut self, _: Lost) {
        *self = Self { lost: true, ..Self::default() };
    }

    pub fn apply(&mut self, message: Message) {
        self.lost = false;
        match message {
            Message::Files { drive, files } => self.drives.entry(drive).or_default().0 = files,
            Message::Progress { drive, files } => self.drives.entry(drive).or_default().1 = files,
            Message::Finished { files } => self.finished = files,
            Message::Downloaded { files } => self.downloaded = files,
            Message::Checked { read, unread } => {
                self.checked = true;
                self.drives.retain(|id, _| read.contains(id) || unread.contains(id));
                self.unread = unread.into_iter().collect();
            }
            Message::Hello { .. } | Message::Kept { .. } | Message::Place { .. } | Message::StopDownloads { .. } => {}
        }
    }

    pub fn shown(&self) -> Shown {
        let (mut uploading, mut finishing, mut waiting, mut unknown) = (vec![], vec![], vec![], vec![]);
        let (mut busy, mut downloading) = (BTreeSet::new(), vec![]);
        for (id, (files, live)) in self.drives.iter().filter(|(id, _)| !self.unread.contains(*id)) {
            for (path, file) in files.iter().filter(|(_, f)| f.state != State::OnGoogle) {
                busy.insert((id.as_str(), path.as_str()));
                let (to, is) = match (file.state, live.get(path)) {
                    (State::Unknown, _) => (&mut unknown, Is::Unknown),
                    (State::Finishing, _) => (&mut finishing, Is::Finishing),
                    (_, Some(Progress::Uploading { percent, seconds_left, .. })) => {
                        (&mut uploading, Is::Uploading { percent: *percent, seconds_left: *seconds_left })
                    }
                    (_, Some(Progress::Retrying { tries })) => (&mut waiting, Is::Retrying(*tries)),
                    _ => (&mut waiting, Is::Waiting),
                };
                let cancel = file.state == State::Waiting && !file.edit;
                to.push(Row { drive: id.clone(), path: path.clone(), is, cancel });
            }
            for (path, p) in live {
                if let Progress::Downloading { percent, seconds_left } = p {
                    downloading.push(Row { drive: id.clone(), path: path.clone(), is: Is::Downloading { percent: *percent, seconds_left: *seconds_left }, cancel: true });
                }
            }
        }
        let count = uploading.len() + finishing.len() + waiting.len();
        let (top, tone) = self.top(count, unknown.len());
        // An earlier version being on Google says nothing about the one still waiting.
        let finished = self.finished.iter().filter(|p| !busy.contains(&(p.file.mount.as_str(), p.file.path.as_str()))).map(|Past { file: f, here }| (f.at, Row {
            drive: f.mount.clone(),
            path: f.path.clone(),
            is: match (f.outcome, here) {
                (Outcome::Unconfirmed, _) => Is::NotConfirmed(f.at),
                (Outcome::OnGoogle, Here::Yes) => Is::OnGoogle(f.at),
                (Outcome::OnGoogle, Here::Gone) => Is::Gone,
                (Outcome::OnGoogle, Here::Unchecked) => Is::NotChecked(f.at),
            },
            cancel: false,
        }));
        let again = |d: &Downloaded| downloading.iter().any(|r| (&r.drive, &r.path) == (&d.mount, &d.path));
        let downloaded = self.downloaded.iter().filter(|d| !again(d)).map(|d| (d.at, Row { drive: d.mount.clone(), path: d.path.clone(), is: Is::Downloaded(d.at), cancel: false }));
        let mut ended: Vec<_> = finished.chain(downloaded).collect();
        ended.sort_by_key(|(at, _)| Reverse(*at));
        let newest = ended.first().map(|(at, _)| *at);
        let coming = downloading.iter().map(|r| (r.drive.clone(), r.path.clone())).collect();
        let mut rows: Vec<Row> = uploading.into_iter().chain(finishing).chain(waiting).chain(downloading).chain(unknown).chain(ended.into_iter().map(|(_, row)| row)).collect();
        let more = rows.len().saturating_sub(MOST);
        rows.truncate(MOST);
        Shown { top, tone, rows, more, ended: newest, downloading: coming }
    }

    fn top(&self, count: usize, unknown: usize) -> (String, Tone) {
        if self.lost {
            return ("Can’t check uploads. Keep the originals".into(), Tone::Warn);
        }
        let blind = match self.unread.len() {
            0 => None,
            1 => Some("1 drive can’t be checked".to_string()),
            n => Some(format!("{n} drives can’t be checked")),
        };
        let files = |n: usize, what: &str| if n == 1 { format!("1 file {what}") } else { format!("{n} files {what}") };
        match (count, blind) {
            (0, Some(blind)) => (blind, Tone::Warn),
            (0, None) if !self.checked => ("Checking".into(), Tone::Quiet),
            (0, None) if unknown > 0 => (files(unknown, "can’t be checked"), Tone::Warn),
            (0, None) => ("No uploads waiting".into(), Tone::Quiet),
            (n, None) => (files(n, "not on Google yet"), Tone::Warn),
            (n, Some(blind)) => (format!("{}. {blind}", files(n, "not on Google yet")), Tone::Warn),
        }
    }
}

/// `when` turns a time into words.
pub fn words(is: &Is, when: impl Fn(u64) -> String) -> String {
    match is {
        Is::Uploading { percent, seconds_left } => moving("Uploading", *percent, *seconds_left),
        Is::Downloading { percent, seconds_left } => moving("Downloading", *percent, *seconds_left),
        Is::Downloaded(at) => format!("Downloaded, {}", when(*at)),
        Is::Retrying(1) => "Failed once, will retry".into(),
        Is::Retrying(n) => format!("Failed {n} times, will retry"),
        Is::Finishing => "Finishing".into(),
        Is::Waiting => "Waiting to upload".into(),
        Is::Unknown => "Unknown".into(),
        Is::OnGoogle(at) => format!("On Google, {}", when(*at)),
        Is::NotConfirmed(at) => format!("Not confirmed, {}", when(*at)),
        Is::NotChecked(at) => format!("Uploaded {}, not checked since", when(*at)),
        Is::Gone => "No longer in the drive".into(),
    }
}

fn moving(what: &str, percent: Option<u8>, seconds_left: Option<u64>) -> String {
    let done = percent.map_or(what.into(), |p| format!("{what} {p}%"));
    seconds_left.map_or(done.clone(), |s| format!("{done}, {} left", time(s)))
}

/// What the strip asks before it stops these programs. `None` when nothing but SKDrive's own download would stop.
pub fn question(programs: &[Program]) -> Option<String> {
    let mut names: Vec<_> = programs.iter().filter(|p| !p.own).map(|p| p.name.as_str()).collect();
    names.sort();
    names.dedup();
    let (last, others) = names.split_last()?;
    let all = if others.is_empty() { last.to_string() } else { format!("{} and {last}", others.join(", ")) };
    Some(match (&names[..], programs.len()) {
        (["Files"], _) => "Stop Files? All its windows close, and anything else it is doing stops too.".into(),
        (_, 1) => format!("Stop {all}? It closes, and anything else it is doing stops too."),
        _ => format!("Stop {all}? They close, and anything else they are doing stops too."),
    })
}

/// Where a file is: files in different folders often have the same name.
pub fn place(drive: &str, path: &str) -> String {
    let folders = path.rsplit_once('/').map_or("", |(folders, _)| folders);
    std::iter::once(drive).chain(folders.split('/').filter(|f| !f.is_empty())).collect::<Vec<_>>().join(" / ")
}

/// The same words as `time` in ui/states.js.
fn time(s: u64) -> String {
    let near = |unit: u64| (s + unit / 2) / unit;
    match s {
        0..5 => "a few seconds".into(),
        5..90 => format!("about {s} seconds"),
        90..5400 => format!("about {} minutes", near(60)),
        _ => format!("about {} hours", near(3600)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use skdrive_engine::{buffer::Entry, tracker::Finished};

    fn files(drive: &str, of: &[(&str, State)]) -> Message {
        let files = of.iter().map(|(p, s)| (p.to_string(), Entry { size: 5, state: *s, modified: String::new(), edit: false })).collect();
        Message::Files { drive: drive.into(), files }
    }
    fn checked(read: &[&str], unread: &[&str]) -> Message {
        let own = |a: &[&str]| a.iter().map(|s| s.to_string()).collect();
        Message::Checked { read: own(read), unread: own(unread) }
    }
    fn done(path: &str, outcome: Outcome) -> Past {
        Past { file: Finished { mount: "p".into(), path: path.into(), size: 5, outcome, at: 7 }, here: Here::Yes }
    }
    fn paths(s: &Shown) -> Vec<&str> {
        s.rows.iter().map(|r| r.path.as_str()).collect()
    }

    #[test]
    fn nothing_is_promised_before_the_first_check_or_after_the_link_is_lost() {
        let mut p = Picture::default();
        assert_eq!(p.shown().top, "Checking");
        p.apply(files("p", &[("a", State::OnGoogle)]));
        assert_eq!(p.shown().top, "Checking");
        p.apply(checked(&["p"], &[]));
        assert_eq!(p.shown().top, "No uploads waiting");
        p.apply(Message::Finished { files: vec![done("a", Outcome::OnGoogle)] });
        p.lost(Lost::Silent);
        let s = p.shown();
        assert_eq!((s.top.as_str(), s.tone, s.rows.len()), ("Can’t check uploads. Keep the originals", Tone::Warn, 0));
    }

    #[test]
    fn it_lists_what_is_moving_first_and_an_older_upload_never_hides_a_new_one() {
        let mut p = Picture::default();
        p.apply(files("p", &[("a", State::Unknown), ("b", State::Waiting), ("c", State::Waiting), ("d", State::Waiting), ("e", State::OnGoogle)]));
        let live = Live::from([
            ("d".into(), Progress::Uploading { percent: Some(40), sent: 2, speed: None, seconds_left: Some(3) }),
            ("c".into(), Progress::Retrying { tries: 2 }),
        ]);
        p.apply(Message::Progress { drive: "p".into(), files: live });
        p.apply(Message::Finished { files: vec![done("e", Outcome::OnGoogle), done("b", Outcome::OnGoogle), done("f", Outcome::Unconfirmed)] });
        p.apply(checked(&["p"], &[]));
        let s = p.shown();
        assert_eq!(paths(&s), ["d", "b", "c", "a", "e", "f"]);
        assert_eq!(s.top, "3 files not on Google yet");
        let said: Vec<_> = s.rows.iter().map(|r| words(&r.is, |at| at.to_string())).collect();
        assert_eq!(said, ["Uploading 40%, a few seconds left", "Waiting to upload", "Failed 2 times, will retry", "Unknown", "On Google, 7", "Not confirmed, 7"]);
    }

    #[test]
    fn only_a_file_still_in_its_drive_is_called_on_google() {
        let mut p = Picture::default();
        let said = |outcome, here| Past { here, ..done("a", outcome) };
        for (outcome, here, expected) in [
            (Outcome::OnGoogle, Here::Yes, "On Google, 7"),
            (Outcome::OnGoogle, Here::Gone, "No longer in the drive"),
            (Outcome::OnGoogle, Here::Unchecked, "Uploaded 7, not checked since"),
            (Outcome::Unconfirmed, Here::Yes, "Not confirmed, 7"),
        ] {
            p.apply(Message::Finished { files: vec![said(outcome, here)] });
            assert_eq!(words(&p.shown().rows[0].is, |at| at.to_string()), expected);
        }
    }

    #[test]
    fn downloads_are_listed_and_only_what_ended_can_be_cleared() {
        let mut p = Picture::default();
        p.apply(files("p", &[("up", State::Waiting), ("down", State::OnGoogle)]));
        p.apply(checked(&["p"], &[]));
        assert_eq!(p.shown().ended, None);
        p.apply(Message::Progress { drive: "p".into(), files: Live::from([("down".into(), Progress::Downloading { percent: Some(40), seconds_left: Some(3) })]) });
        assert_eq!(p.shown().ended, None);
        let ended = |path: &str, at| Downloaded { mount: "p".into(), path: path.into(), size: 5, at };
        // The last one is being downloaded again.
        p.apply(Message::Downloaded { files: vec![ended("new", 9), ended("old", 3), ended("down", 2)] });
        p.apply(Message::Finished { files: vec![done("a", Outcome::OnGoogle)] });
        let s = p.shown();
        assert_eq!(paths(&s), ["up", "down", "new", "a", "old"]);
        assert_eq!((s.top.as_str(), s.ended), ("1 file not on Google yet", Some(9)));
        let said: Vec<_> = s.rows[1..3].iter().map(|r| words(&r.is, |at| at.to_string())).collect();
        assert_eq!(said, ["Downloading 40%, a few seconds left", "Downloaded, 9"]);
    }

    #[test]
    fn only_downloads_and_new_uploads_can_be_cancelled() {
        let mut p = Picture::default();
        let entry = |state, edit| Entry { size: 5, state, modified: String::new(), edit };
        let files = Scan::from([("new".into(), entry(State::Waiting, false)), ("edit".into(), entry(State::Waiting, true)), ("end".into(), entry(State::Finishing, false)), ("odd".into(), entry(State::Unknown, false))]);
        p.apply(Message::Files { drive: "p".into(), files });
        p.apply(Message::Progress { drive: "p".into(), files: Live::from([("down".into(), Progress::Downloading { percent: None, seconds_left: None })]) });
        p.apply(Message::Finished { files: vec![done("old", Outcome::OnGoogle)] });
        let s = p.shown();
        assert_eq!(s.rows.iter().filter(|r| r.cancel).map(|r| r.path.as_str()).collect::<Vec<_>>(), ["new", "down"]);
        assert_eq!(s.downloading, [("p".to_string(), "down".to_string())]);
        p.lost(Lost::Silent);
        assert_eq!(p.shown().downloading, []);
    }

    #[test]
    fn a_program_is_named_before_it_is_stopped() {
        let program = |name: &str, own| Program { pid: 1, started: 1, name: name.into(), own };
        assert_eq!(question(&[program("SKDrive", true)]), None);
        assert!(question(&[program("Files", false), program("SKDrive", true)]).unwrap().starts_with("Stop Files? All its windows"));
        assert!(question(&[program("mpv", false)]).unwrap().starts_with("Stop mpv? It closes"));
        assert!(question(&[program("mpv", false), program("vlc", false), program("Files", false), program("mpv", false)]).unwrap().starts_with("Stop Files, mpv and vlc? They close"));
    }

    #[test]
    fn a_row_says_which_folder_its_file_is_in() {
        assert_eq!([place("Personal", "a.txt"), place("Personal", "x/y/a.txt")], ["Personal", "Personal / x / y"]);
    }

    #[test]
    fn a_finishing_file_stays_listed_and_is_not_called_on_google() {
        let mut p = Picture::default();
        p.apply(files("p", &[("a", State::Waiting), ("b", State::Finishing)]));
        // An earlier version of the same file finished before.
        p.apply(Message::Finished { files: vec![done("b", Outcome::OnGoogle)] });
        p.apply(checked(&["p"], &[]));
        let s = p.shown();
        assert_eq!((s.top.as_str(), paths(&s)), ("2 files not on Google yet", vec!["b", "a"]));
        assert_eq!(words(&s.rows[0].is, |_| String::new()), "Finishing");
    }

    #[test]
    fn a_drive_that_cant_be_read_is_named_and_its_old_files_are_not_believed() {
        let mut p = Picture::default();
        p.apply(files("p", &[("a", State::Waiting)]));
        p.apply(files("q", &[("b", State::Waiting)]));
        p.apply(checked(&["p"], &["q"]));
        assert_eq!((p.shown().top.as_str(), paths(&p.shown())), ("1 file not on Google yet. 1 drive can’t be checked", vec!["a"]));
        p.apply(files("p", &[]));
        assert_eq!(p.shown().top, "1 drive can’t be checked");
        // Every drive is one SKDrive can't use.
        p.apply(checked(&[], &["q"]));
        assert_eq!((p.shown().top.as_str(), p.shown().tone), ("1 drive can’t be checked", Tone::Warn));
        // No longer watched at all.
        p.apply(checked(&["p"], &[]));
        assert_eq!(p.shown().top, "No uploads waiting");
    }

    #[test]
    fn a_long_list_is_cut_but_all_of_it_is_counted() {
        let names: Vec<_> = (0..100).map(|n| format!("{n:03}")).collect();
        let mut p = Picture::default();
        p.apply(files("p", &names.iter().map(|n| (n.as_str(), State::Waiting)).collect::<Vec<_>>()));
        let s = p.shown();
        assert_eq!((s.top.as_str(), s.rows.len(), s.more), ("100 files not on Google yet", MOST, 70));
    }
}
