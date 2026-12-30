//! Stops downloads and takes back new uploads, when a person asks for it.
//! Rule numbers here refer to docs/feats/upload-status/design-cancel.md.
use crate::{
    buffer::{self, State},
    google,
    mounts::{is_cloud, is_connected, Mount},
};
use md5::{Digest, Md5};
use rustix::{
    fs::{renameat_with, statvfs, RenameFlags, CWD},
    process::{geteuid, pidfd_open, pidfd_send_signal, Pid, PidfdFlags, Signal},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Read, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// Left free beside the copy.
const SPARE: u64 = 200 << 20;
const ASK_GOOGLE: Duration = Duration::from_secs(60);
/// Rule 3. As the kernel has them: the first 15 letters.
const NEVER: [&str; 13] = [
    "systemd", "(sd-pam)", "gnome-shell", "gnome-session-b", "gnome-session-s", "kwin_wayland", "kwin_x11", "plasmashell", "Xorg", "Xwayland",
    "dbus-daemon", "dbus-broker", "rclone",
];
/// SKDrive's window stops its own downloads.
const OWN: &str = "skdrive";
const RUNNERS: [&str; 7] = ["python", "node", "perl", "ruby", "bash", "sh", "zsh"];

/// A program that is reading a file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Program {
    pub pid: i32,
    /// Numbers are used again, so this tells two programs with the same one apart.
    pub started: u64,
    pub name: String,
    /// SKDrive's own window.
    pub own: bool,
}

fn started(pid: i32) -> Option<u64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name can hold spaces and brackets, so count from after it.
    stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()
}

fn name_of(pid: i32, comm: &str) -> String {
    if comm == "nautilus" {
        return "Files".into();
    }
    let runs = |r: &&str| comm.strip_prefix(*r).is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_digit() || b == b'.'));
    let given = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let script = given.split(|b| *b == 0).nth(1).map(String::from_utf8_lossy).filter(|s| !s.is_empty() && !s.starts_with('-'));
    match script {
        Some(s) if RUNNERS.iter().any(runs) => format!("{} ({comm})", s.rsplit('/').next().unwrap_or(&s)),
        _ => comm.into(),
    }
}

fn holds(pid: i32, files: &BTreeSet<PathBuf>) -> bool {
    let open = fs::read_dir(format!("/proc/{pid}/fd")).into_iter().flatten().flatten();
    // Only the link is read. Looking at the file itself could hang on a stuck drive.
    if open.filter_map(|f| fs::read_link(f.path()).ok()).any(|at| files.contains(&at)) {
        return true;
    }
    // A program can map a file and close it, as the ones that run AI models do.
    let maps = fs::read(format!("/proc/{pid}/maps")).unwrap_or_default();
    String::from_utf8_lossy(&maps).lines().filter_map(|l| l.find('/').map(|i| &l[i..])).any(|at| files.contains(Path::new(at)))
}

/// Which of this person's programs have any of the files open, without those of rule 3.
pub fn readers(files: &BTreeSet<PathBuf>) -> Vec<Program> {
    let me = std::process::id() as i32;
    let programs = fs::read_dir("/proc").into_iter().flatten().flatten();
    let mut found: Vec<_> = programs
        .filter_map(|p| Some((p.file_name().to_str()?.parse::<i32>().ok()?, p.metadata().ok()?.uid())))
        .filter(|(pid, uid)| *pid != me && *uid == geteuid().as_raw() && holds(*pid, files))
        .filter_map(|(pid, _)| {
            let comm = fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
            let comm = comm.trim_end();
            (!NEVER.contains(&comm)).then_some(())?;
            Some(Program { pid, started: started(pid)?, own: comm == OWN, name: if comm == OWN { "SKDrive".into() } else { name_of(pid, comm) } })
        })
        .collect();
    found.sort();
    found
}

/// Asks the agreed programs to end, if they still have one of the files (rules 1 and 2). SKDrive's own
/// window is left out: it is told in another way.
pub fn stop(files: &BTreeSet<PathBuf>, agreed: &[Program]) {
    for p in readers(files).into_iter().filter(|p| !p.own && agreed.iter().any(|a| (a.pid, a.started) == (p.pid, p.started))) {
        // Once it is held, the number can't pass to another program. So the check comes after.
        let Some(held) = Pid::from_raw(p.pid).and_then(|pid| pidfd_open(pid, PidfdFlags::empty()).ok()) else { continue };
        if started(p.pid) == Some(p.started) {
            let _ = pidfd_send_signal(&held, Signal::TERM);
        }
    }
}

/// Where the files are in the mounted folder, as the kernel names them.
pub fn places<'a>(mount: &Mount, paths: impl Iterator<Item = &'a String>) -> BTreeSet<PathBuf> {
    // Not the mount itself, which can hang.
    let above = mount.path.parent().and_then(|p| fs::canonicalize(p).ok());
    let root = above.and_then(|p| Some(p.join(mount.path.file_name()?))).unwrap_or_else(|| mount.path.clone());
    paths.map(|p| root.join(p)).collect()
}

/// The unfinished copy, cleared away unless it was given its real name.
struct Part(PathBuf);
impl Drop for Part {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn no<T>(why: &str) -> io::Result<T> {
    Err(io::Error::other(why))
}

fn copy(mut from: impl Read, mut to: impl Write) -> io::Result<(u64, Vec<u8>)> {
    let (mut size, mut sum, mut part) = (0, Md5::new(), vec![0; 1 << 20]);
    loop {
        match from.read(&mut part) {
            Ok(0) => return Ok((size, sum.finalize().to_vec())),
            Ok(n) => {
                sum.update(&part[..n]);
                to.write_all(&part[..n])?;
                size += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// The size and date of a file, to notice a change.
pub type Look = (u64, Option<SystemTime>);

/// Rules 7 and 8, and what a quick look can tell of rule 6.
pub fn can_take_back(mount: &Mount, path: &str) -> io::Result<Look> {
    if mount.shared || !google::can_be_listed(path) || !Path::new(path).components().all(|c| matches!(c, std::path::Component::Normal(_))) {
        return no("This file can’t be cancelled.");
    }
    if !is_connected(&mount.path) {
        return no("The drive isn’t connected.");
    }
    match buffer::state_of(&mount.meta_root, path) {
        Some(State::Waiting) => {}
        Some(State::Unknown) => return no("SKDrive can’t tell whether it is still uploading."),
        _ => return no("It has already been uploaded."),
    }
    if buffer::is_new(&mount.meta_root, path) != Some(true) {
        return no("It is an edit of a file already on Google, and cancelling could delete Google’s version.");
    }
    if !readers(&places(mount, [path.to_string()].iter())).is_empty() {
        return no("A program still has it open.");
    }
    let m = fs::symlink_metadata(mount.path.join(path))?;
    if m.is_file() { Ok((m.len(), m.modified().ok())) } else { no("This file can’t be cancelled.") }
}

/// Saves a copy of a new upload in `to`, and only then takes the file off the drive. `scratch` is a file
/// for rclone's list of names. `before` is called just before the removal. Returns where the copy is.
/// After any error the file is still on the drive, and still uploading.
pub fn take_back(mount: &Mount, path: &str, to: &Path, scratch: &Path, before: impl FnOnce()) -> io::Result<PathBuf> {
    let from = mount.path.join(path);
    let seen = can_take_back(mount, path)?;
    // Rule 6: the records can't always tell, so Google is asked, here and again at the end.
    let not_on_google = || match google::look(mount, [path.to_string()].iter(), scratch, Some(ASK_GOOGLE)) {
        Ok(there) if there.is_empty() => Ok(()),
        Ok(_) => no("Google already has a file with this name, and cancelling could delete it."),
        Err(_) => no("Google couldn’t be asked whether it already has this file."),
    };
    not_on_google()?;

    fs::create_dir_all(to)?;
    if is_cloud(&fs::canonicalize(to)?) {
        return no("The Downloads folder is on a cloud drive.");
    }
    let disk = statvfs(to)?;
    if disk.f_bavail.saturating_mul(disk.f_frsize) < seen.0.saturating_add(SPARE) {
        return no("There isn’t enough room on this PC for a copy.");
    }
    let part = Part(to.join(format!(".skdrive-{}-{}.part", std::process::id(), crate::keep::now())));
    let mut out = File::create_new(&part.0)?;
    let copied = copy(File::open(&from)?, &mut out)?;
    if let Some(at) = seen.1 {
        let _ = out.set_modified(at);
    }
    out.sync_all()?;
    // Rule 5.
    if copied.0 != seen.0 || copy(File::open(&part.0)?, io::sink())? != copied {
        return no("The copy didn’t match.");
    }
    not_on_google()?;
    if can_take_back(mount, path)? != seen {
        return no("It changed while it was being copied.");
    }
    let saved = place(&part.0, to, path.rsplit('/').next().unwrap_or(path))?;
    File::open(to)?.sync_all()?;
    before();
    if let Err(e) = fs::remove_file(&from) {
        // It is still on the drive, so the copy isn't needed.
        if fs::symlink_metadata(&from).is_ok() {
            let _ = fs::remove_file(&saved);
        }
        return Err(e);
    }
    Ok(saved)
}

/// Gives the copy its name, or the first free one with a number.
fn place(part: &Path, to: &Path, name: &str) -> io::Result<PathBuf> {
    let (stem, end) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    for n in 0..1000 {
        let at = to.join(if n == 0 { name.to_string() } else { format!("{stem} ({n}){end}") });
        match renameat_with(CWD, part, CWD, &at, RenameFlags::NOREPLACE) {
            Ok(()) => return Ok(at),
            Err(rustix::io::Errno::EXIST) => {}
            Err(e) => return Err(e.into()),
        }
    }
    no("Too many copies have this name.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Child, Command, Stdio};

    struct Ends(Child);
    impl Drop for Ends {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    fn reading(at: &Path) -> Ends {
        let c = Command::new("sleep").arg("30").stdin(Stdio::from(File::open(at).unwrap())).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(100));
        Ends(c)
    }

    #[test]
    fn rule_1_only_an_agreed_program_that_still_reads_the_file_is_stopped() {
        let d = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(d.path()).unwrap();
        let [a, b] = ["a b", "other"].map(|n| root.join(n));
        fs::write(&a, "x").unwrap();
        fs::write(&b, "x").unwrap();
        let (mut one, mut two, mut other) = (reading(&a), reading(&a), reading(&b));
        let files = BTreeSet::from([a]);
        let found = readers(&files);
        let pid = |c: &Ends| c.0.id() as i32;
        assert_eq!(found.iter().map(|p| p.pid).collect::<BTreeSet<_>>(), BTreeSet::from([pid(&one), pid(&two)]));
        assert!(found.iter().all(|p| p.name == "sleep" && !p.own));

        let first = found.iter().find(|p| p.pid == pid(&one)).unwrap().clone();
        let elsewhere = readers(&BTreeSet::from([b]));
        stop(&files, &[Program { started: first.started + 1, ..first.clone() }, elsewhere[0].clone()]);
        std::thread::sleep(Duration::from_millis(200));
        assert!([&mut one, &mut two, &mut other].into_iter().all(|c| c.0.try_wait().unwrap().is_none()));
        stop(&files, &[first]);
        one.0.wait().unwrap();
        assert!([&mut two, &mut other].into_iter().all(|c| c.0.try_wait().unwrap().is_none()));
    }

    #[test]
    fn a_copy_never_replaces_another() {
        let d = tempfile::tempdir().unwrap();
        for (given, expected) in [("a.txt", "a.txt"), ("a.txt", "a (1).txt"), (".x", ".x"), (".x", ".x (1)")] {
            let part = d.path().join("part");
            fs::write(&part, expected).unwrap();
            assert_eq!(place(&part, d.path(), given).unwrap(), d.path().join(expected));
        }
        assert_eq!(fs::read(d.path().join("a.txt")).unwrap(), b"a.txt");
    }
}
