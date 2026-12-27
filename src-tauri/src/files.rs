//! Lists folders and gets files ready to open. It never changes, moves or deletes a file:
//! only `change.rs` does that.
use rustix::fs::statvfs;
use serde::Serialize;
use std::{
    fs, io,
    io::Read,
    os::unix::{fs::MetadataExt, process::CommandExt},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant, UNIX_EPOCH},
};

/// Kept free beyond the download itself, so the buffer's drive never fills up completely.
pub const SPARE: u64 = 200 << 20;
/// Questions a drive may leave unanswered before SKDrive stops asking it more.
const UNANSWERED: usize = 4;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "detail")]
pub enum Trouble {
    /// The drive isn't mounted. This never means a folder is empty.
    Disconnected,
    /// The drive didn't answer in time.
    Slow,
    Missing,
    Stopped,
    NoRoom { needed: u64, free: u64 },
    NoApp,
    /// This desktop has no app chooser, or it couldn't be shown.
    NoChooser,
    /// VS Code couldn't be started.
    NoCode,
    /// The new name is already used in that folder. Nothing was changed.
    NameTaken,
    BadName,
    /// It is, or holds, a shortcut to a folder somewhere else. Deleting it would delete the real files.
    Shortcut(String),
    /// Google couldn't be asked about shortcuts, so nothing was deleted.
    Unchecked(String),
    /// Deleting a folder failed part-way.
    Partly(String),
    /// The desktop couldn't show its list of folders.
    NoFolders,
    /// Shared with me is only read.
    ReadOnly,
    /// Downloads can't go into a cloud drive.
    InCloud,
    /// The background program isn't running, and only it can do this.
    NoBackground,
    Other(String),
}

impl From<io::Error> for Trouble {
    fn from(e: io::Error) -> Self {
        const NOT_CONNECTED: i32 = 107;
        match e.kind() {
            io::ErrorKind::NotFound => Self::Missing,
            _ if e.raw_os_error() == Some(NOT_CONNECTED) => Self::Disconnected,
            _ => Self::Other(e.to_string()),
        }
    }
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Item {
    pub name: String,
    pub dir: bool,
    /// 0 for a folder.
    pub size: u64,
    /// Milliseconds since 1970.
    pub modified: u64,
}

/// `path` comes from the window, so it may only lead further inside the drive.
pub fn within(root: &Path, path: &str) -> Result<PathBuf, Trouble> {
    let inside = Path::new(path).components().all(|c| matches!(c, Component::Normal(_)));
    if inside { Ok(root.join(path)) } else { Err(Trouble::Missing) }
}

/// Reads names, sizes and dates only, so it never downloads a file.
pub fn list(folder: &Path, connected: impl Fn() -> bool) -> Result<Vec<Item>, Trouble> {
    // Checked on both sides: the folder left behind by a lost mount is empty.
    let still = || if connected() { Ok(()) } else { Err(Trouble::Disconnected) };
    still()?;
    let read = || {
        let mut items = vec![];
        for e in fs::read_dir(folder)? {
            let e = e?;
            let m = match e.metadata() {
                Ok(m) => m,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            let modified = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).unwrap_or_default();
            items.push(Item {
                name: e.file_name().to_string_lossy().into_owned(),
                dir: m.is_dir(),
                size: if m.is_dir() { 0 } else { m.len() },
                modified: modified.as_millis() as u64,
            });
        }
        Ok(items)
    };
    let items = read();
    still()?;
    Ok(items?)
}

/// Runs something that can hang on a dead mount. A hung call can't be stopped, so it is left
/// behind, and `unanswered` keeps them from piling up.
pub fn in_time<T: Send + 'static>(
    unanswered: &Arc<AtomicUsize>,
    limit: Duration,
    work: impl FnOnce() -> Result<T, Trouble> + Send + 'static,
) -> Result<T, Trouble> {
    if unanswered.load(Ordering::Relaxed) >= UNANSWERED {
        return Err(Trouble::Slow);
    }
    let (to, from) = mpsc::channel();
    unanswered.fetch_add(1, Ordering::Relaxed);
    let count = unanswered.clone();
    thread::spawn(move || {
        let done = work();
        count.fetch_sub(1, Ordering::Relaxed);
        let _ = to.send(done);
    });
    from.recv_timeout(limit).unwrap_or(Err(Trouble::Slow))
}

/// How much of the file rclone already holds. Its buffer files have holes where nothing has
/// been downloaded, so the blocks in use are counted. If this is too low, the file is only read.
pub fn held(buffered: &Path, size: u64) -> u64 {
    fs::metadata(buffered).map_or(0, |m| (m.blocks() * 512).min(size))
}

pub fn free_near(path: &Path) -> io::Result<u64> {
    let there = path.ancestors().find(|p| p.exists()).unwrap_or(Path::new("/"));
    let s = statvfs(there)?;
    Ok(s.f_bavail * s.f_frsize)
}

/// Reads the whole file through the mount, so rclone holds it before an app opens it.
/// `buffered` is where rclone keeps its copy. `progress` gets a percentage now and then.
pub fn download(file: &Path, buffered: &Path, stop: &AtomicBool, progress: impl FnMut(u8)) -> Result<(), Trouble> {
    let size = fs::metadata(file)?.len();
    let needed = size - held(buffered, size);
    if needed == 0 {
        return Ok(());
    }
    let free = free_near(buffered)?;
    if free < needed + SPARE {
        return Err(Trouble::NoRoom { needed, free });
    }
    read_all(fs::File::open(file)?, size, stop, |_| Ok(()), progress)
}

/// `take` gets each part as it arrives.
pub fn read_all(
    mut from: impl Read + Send + 'static,
    size: u64,
    stop: &AtomicBool,
    mut take: impl FnMut(&[u8]) -> io::Result<()>,
    mut progress: impl FnMut(u8),
) -> Result<(), Trouble> {
    let (to, parts) = mpsc::sync_channel::<io::Result<Vec<u8>>>(0);
    // A read can wait on the internet for minutes, so it gets a thread, and stopping is immediate.
    thread::spawn(move || {
        let mut part = vec![0; 1 << 20];
        loop {
            let read = from.read(&mut part).map(|n| part[..n].to_vec());
            let last = !matches!(&read, Ok(p) if !p.is_empty());
            if to.send(read).is_err() || last {
                return;
            }
        }
    });
    let (mut done, mut told, mut last) = (0u64, Instant::now(), None);
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(Trouble::Stopped);
        }
        match parts.recv_timeout(Duration::from_millis(100)) {
            Ok(Ok(part)) if part.is_empty() => return Ok(()),
            Ok(Ok(part)) => {
                take(&part)?;
                done += part.len() as u64;
            }
            Ok(Err(e)) => return Err(e.into()),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Trouble::Other("the download stopped".into())),
        }
        // Short downloads show nothing, so opening a small file doesn't flicker.
        if told.elapsed() >= Duration::from_millis(300) {
            let percent = (u128::from(done) * 100 / u128::from(size.max(1))).min(99) as u8;
            if last != Some(percent) {
                progress(percent);
                last = Some(percent);
            }
            told = Instant::now();
        }
    }
}

/// Hands the file to its default app. The app gets no share of SKDrive's terminal, so its messages
/// don't appear there and Ctrl+C there doesn't close it.
pub fn open_in_app(file: &Path) -> Result<(), Trouble> {
    if hand_to("xdg-open", file)? { Ok(()) } else { Err(Trouble::NoApp) }
}

const CODE: &str = "code";

/// Whether VS Code is installed.
pub fn has_code() -> bool {
    std::env::var_os("PATH").is_some_and(|all| std::env::split_paths(&all).any(|p| p.join(CODE).is_file()))
}

/// Opens a file or a folder in VS Code.
pub fn open_in_code(at: &Path) -> Result<(), Trouble> {
    if matches!(hand_to(CODE, at), Ok(true)) { Ok(()) } else { Err(Trouble::NoCode) }
}

fn hand_to(program: &str, file: &Path) -> io::Result<bool> {
    let status = Command::new(program)
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .status()?;
    Ok(status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_cannot_leave_the_drive() {
        let root = Path::new("/drive");
        assert_eq!(within(root, "").unwrap(), root);
        assert_eq!(within(root, "a b/ü").unwrap(), Path::new("/drive/a b/ü"));
        for bad in ["..", "a/../../b", "/etc", "./a"] {
            assert!(within(root, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn lists_names_sizes_and_folders() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.txt"), "hello").unwrap();
        fs::create_dir(d.path().join("sub")).unwrap();
        let mut items = list(d.path(), || true).unwrap();
        items.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!((items[0].name.as_str(), items[0].size, items[0].dir), ("a.txt", 5, false));
        assert!(items[0].modified > 0);
        assert_eq!((items[1].name.as_str(), items[1].size, items[1].dir), ("sub", 0, true));
        assert_eq!(list(&d.path().join("gone"), || true), Err(Trouble::Missing));
    }

    #[test]
    fn a_drive_lost_before_or_during_a_listing_is_never_an_empty_folder() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(list(d.path(), || false), Err(Trouble::Disconnected));
        let asked = AtomicUsize::new(0);
        let lost_part_way = || asked.fetch_add(1, Ordering::Relaxed) == 0;
        assert_eq!(list(d.path(), lost_part_way), Err(Trouble::Disconnected));
    }

    #[test]
    fn a_hung_drive_is_given_up_and_not_asked_for_ever() {
        let waiting = Arc::new(AtomicUsize::new(0));
        let hang = || {
            thread::sleep(Duration::from_millis(400));
            Ok(())
        };
        for _ in 0..UNANSWERED {
            assert_eq!(in_time(&waiting, Duration::from_millis(10), hang), Err(Trouble::Slow));
        }
        let begun = Instant::now();
        assert_eq!(in_time(&waiting, Duration::from_secs(9), || Ok(())), Err(Trouble::Slow));
        assert!(begun.elapsed() < Duration::from_millis(100));
        thread::sleep(Duration::from_millis(600));
        assert_eq!(in_time(&waiting, Duration::from_secs(9), || Ok(5)), Ok(5));
    }

    #[test]
    fn a_file_already_here_is_not_read_again() {
        let d = tempfile::tempdir().unwrap();
        let (file, held_whole) = (d.path().join("f"), d.path().join("b"));
        fs::write(&file, vec![7; 300_000]).unwrap();
        fs::write(&held_whole, vec![7; 300_000]).unwrap();
        fs::File::open(&held_whole).unwrap().sync_all().unwrap();
        // Stopping only matters once reading starts, so this shows which path was taken.
        let stop = AtomicBool::new(true);
        assert_eq!(download(&file, &held_whole, &stop, |_| ()), Ok(()));
        assert_eq!(download(&file, &d.path().join("none"), &stop, |_| ()), Err(Trouble::Stopped));
        assert_eq!(download(&file, &d.path().join("none"), &AtomicBool::new(false), |_| ()), Ok(()));
    }

    #[test]
    fn a_download_with_no_room_never_starts() {
        let d = tempfile::tempdir().unwrap();
        let huge = d.path().join("huge");
        fs::File::create(&huge).unwrap().set_len(1 << 43).unwrap();
        assert!(matches!(download(&huge, &d.path().join("none"), &AtomicBool::new(false), |_| ()), Err(Trouble::NoRoom { .. })));
    }

    struct Slow(u32);
    impl Read for Slow {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            thread::sleep(Duration::from_millis(100));
            self.0 = self.0.saturating_sub(1);
            Ok(if self.0 > 0 { 10.min(b.len()) } else { 0 })
        }
    }

    #[test]
    fn a_slow_download_reports_progress_and_never_says_100() {
        let mut seen = vec![];
        read_all(Slow(11), 100, &AtomicBool::new(false), |_| Ok(()), |p| seen.push(p)).unwrap();
        assert!(!seen.is_empty() && seen.is_sorted() && seen.iter().all(|p| *p < 100), "{seen:?}");
    }
}
