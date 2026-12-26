//! Copies files and folders from a drive to a folder on this PC.
//! The rules are in docs/feats/interface/design-interface.md, "Download".
use crate::{
    change::move_new,
    files::{free_near, held, read_all, Trouble, SPARE},
};
use std::{
    ffi::OsStr,
    fs, io,
    io::Write,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime},
};

/// Google's own documents have no size on the drive, and can come out as empty files.
const ONLINE: [&str; 7] = ["docx", "xlsx", "pptx", "odt", "ods", "odp", "svg"];

struct File {
    /// Inside the item. Empty when the item is the file itself.
    at: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
}

/// One file or folder to download.
pub struct Item {
    pub path: String,
    from: PathBuf,
    dir: bool,
    folders: Vec<PathBuf>,
    files: Vec<File>,
    /// Google documents that were left out.
    pub online: usize,
}

impl Item {
    /// Looks at names and sizes only.
    pub fn look(from: PathBuf, path: String, stop: &AtomicBool) -> Result<Self, Trouble> {
        let mut item = Self { path, dir: fs::metadata(&from)?.is_dir(), from, folders: vec![], files: vec![], online: 0 };
        let mut next = vec![PathBuf::new()];
        while let Some(at) = next.pop() {
            if stop.load(Ordering::Relaxed) {
                return Err(Trouble::Stopped);
            }
            let whole = under(&item.from, &at);
            let m = fs::symlink_metadata(&whole)?;
            if m.is_dir() {
                for e in fs::read_dir(&whole)? {
                    next.push(at.join(e?.file_name()));
                }
                item.folders.push(at);
            } else if !m.is_file() {
                return Err(Trouble::Other(format!("{} isn’t an ordinary file", whole.file_name().unwrap_or_default().to_string_lossy())));
            } else if m.len() == 0 && whole.extension().and_then(OsStr::to_str).is_some_and(|e| ONLINE.contains(&e.to_lowercase().as_str())) {
                item.online += 1;
            } else {
                item.files.push(File { at, size: m.len(), modified: m.modified().ok() });
            }
        }
        Ok(item)
    }

    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    /// What rclone still has to download into its buffer. `buffered` is where it keeps this item.
    pub fn missing(&self, buffered: &Path) -> u64 {
        self.files.iter().map(|f| f.size - held(&under(buffered, &f.at), f.size)).sum()
    }

    /// A single Google document, which leaves nothing to copy.
    pub fn is_only_online(&self) -> bool {
        !self.dir && self.files.is_empty()
    }

    /// Returns the name it was given in `to`.
    pub fn save(&self, to: &Path, stop: &AtomicBool, progress: impl FnMut(u8)) -> Result<String, Trouble> {
        let part = Part::new(to, self.dir)?;
        // The first one is the item itself.
        for f in self.folders.iter().skip(1) {
            fs::create_dir_all(part.at.join(f))?;
        }
        let mut meter = Meter { size: self.size(), done: 0, told: Instant::now(), last: None, progress };
        for f in &self.files {
            copy(&under(&self.from, &f.at), &under(&part.at, &f.at), f, stop, &mut meter)?;
        }
        place(&part.at, to, self.from.file_name().ok_or(Trouble::Missing)?, self.dir)
    }
}

/// Joining an empty path would add a slash, which a file can't have.
fn under(root: &Path, at: &Path) -> PathBuf {
    if at.as_os_str().is_empty() { root.into() } else { root.join(at) }
}

/// The unfinished copy. It only ever stands for something this download made itself, and is
/// cleared away unless it has been moved to its real name.
struct Part {
    at: PathBuf,
    dir: bool,
}
impl Part {
    fn new(to: &Path, dir: bool) -> io::Result<Self> {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let at = to.join(format!(".skdrive-{}-{}.part", process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        // Both of these fail if something is there already.
        if dir { fs::create_dir(&at)? } else { drop(fs::File::create_new(&at)?) }
        Ok(Self { at, dir })
    }
}
impl Drop for Part {
    fn drop(&mut self) {
        let _ = if self.dir { fs::remove_dir_all(&self.at) } else { fs::remove_file(&self.at) };
    }
}

struct Meter<P> {
    size: u64,
    done: u64,
    told: Instant,
    last: Option<u8>,
    progress: P,
}
impl<P: FnMut(u8)> Meter<P> {
    fn add(&mut self, n: usize) {
        self.done += n as u64;
        let percent = (u128::from(self.done) * 100 / u128::from(self.size.max(1))).min(99) as u8;
        if self.told.elapsed() >= Duration::from_millis(300) && self.last != Some(percent) {
            (self.progress)(percent);
            self.last = Some(percent);
            self.told = Instant::now();
        }
    }
}

fn copy(from: &Path, into: &Path, f: &File, stop: &AtomicBool, meter: &mut Meter<impl FnMut(u8)>) -> Result<(), Trouble> {
    let mut out = fs::File::create(into)?;
    let mut got = 0;
    read_all(
        fs::File::open(from)?,
        f.size,
        stop,
        |part| {
            out.write_all(part)?;
            got += part.len() as u64;
            meter.add(part.len());
            Ok(())
        },
        |_| {},
    )?;
    if got != f.size {
        return Err(Trouble::Other("It changed while it was downloading. Try again".into()));
    }
    if let Some(at) = f.modified {
        // Not every disk can keep the date, and the file is whole without it.
        let _ = out.set_modified(at);
    }
    Ok(out.sync_all()?)
}

/// Moves the finished copy to its name, or to the first free name with a number.
fn place(part: &Path, to: &Path, name: &OsStr, dir: bool) -> Result<String, Trouble> {
    let whole = Path::new(name);
    let (stem, end) = match whole.extension() {
        Some(e) if !dir => (whole.file_stem().unwrap_or(name).to_string_lossy(), format!(".{}", e.to_string_lossy())),
        _ => (name.to_string_lossy(), String::new()),
    };
    for n in 0..1000 {
        let name = if n == 0 { name.to_string_lossy().into_owned() } else { format!("{stem} ({n}){end}") };
        match move_new(part, &to.join(&name)) {
            Ok(()) => return Ok(name),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(Trouble::NameTaken)
}

/// Checks room for everything at once: `size` where it is going, and `missing` in the buffer.
pub fn check_room(to: &Path, size: u64, buffer: &Path, missing: u64) -> Result<(), Trouble> {
    let disk = |p: &Path| p.ancestors().find_map(|p| fs::metadata(p).ok()).map(|m| m.dev());
    let shared = disk(to) == disk(buffer);
    for (at, needed) in [(to, if shared { size.saturating_add(missing) } else { size }), (buffer, missing)] {
        let free = free_near(at)?;
        if needed > 0 && free < needed.saturating_add(SPARE) {
            return Err(Trouble::NoRoom { needed, free });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(t: &Path, path: &str) -> Item {
        Item::look(t.join(path), path.into(), &AtomicBool::new(false)).unwrap()
    }
    fn go(i: &Item, to: &Path) -> Result<String, Trouble> {
        i.save(to, &AtomicBool::new(false), |_| {})
    }
    fn names(at: &Path) -> Vec<String> {
        let mut n: Vec<_> = fs::read_dir(at).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        n.sort();
        n
    }

    #[test]
    fn copies_whole_items_and_never_overwrites() {
        let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fs::create_dir_all(from.path().join("v1.2/in/empty")).unwrap();
        fs::write(from.path().join("v1.2/in/x"), "x").unwrap();
        fs::write(from.path().join("a.txt"), "new").unwrap();
        fs::write(to.path().join("a.txt"), "mine").unwrap();
        assert_eq!(go(&look(from.path(), "a.txt"), to.path()).unwrap(), "a (1).txt");
        assert_eq!(go(&look(from.path(), "a.txt"), to.path()).unwrap(), "a (2).txt");
        assert_eq!(go(&look(from.path(), "v1.2"), to.path()).unwrap(), "v1.2");
        assert_eq!(go(&look(from.path(), "v1.2"), to.path()).unwrap(), "v1.2 (1)");
        assert_eq!(names(to.path()), ["a (1).txt", "a (2).txt", "a.txt", "v1.2", "v1.2 (1)"]);
        assert_eq!(fs::read(to.path().join("a.txt")).unwrap(), b"mine");
        assert_eq!(fs::read(to.path().join("v1.2 (1)/in/x")).unwrap(), b"x");
        assert!(to.path().join("v1.2/in/empty").is_dir());
        let date = |p: PathBuf| fs::metadata(p).unwrap().modified().unwrap();
        assert_eq!(date(from.path().join("a.txt")), date(to.path().join("a (1).txt")));
    }

    #[test]
    fn leaves_nothing_behind_when_stopped_or_changed() {
        let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fs::create_dir(from.path().join("d")).unwrap();
        fs::write(from.path().join("d/x"), "x").unwrap();
        let item = look(from.path(), "d");
        assert_eq!(item.save(to.path(), &AtomicBool::new(true), |_| {}), Err(Trouble::Stopped));
        fs::write(from.path().join("d/x"), "longer").unwrap();
        assert!(matches!(go(&item, to.path()), Err(Trouble::Other(_))));
        assert!(names(to.path()).is_empty());
    }

    #[test]
    fn leaves_out_google_documents() {
        let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fs::create_dir(from.path().join("d")).unwrap();
        for f in ["d/Plan.docx", "d/empty.txt"] {
            fs::write(from.path().join(f), "").unwrap();
        }
        assert!(look(from.path(), "d/Plan.docx").is_only_online());
        let item = look(from.path(), "d");
        assert_eq!((item.online, go(&item, to.path()).unwrap().as_str()), (1, "d"));
        assert_eq!(names(&to.path().join("d")), ["empty.txt"]);
    }

    #[test]
    fn refuses_when_there_is_no_room() {
        let t = tempfile::tempdir().unwrap();
        assert!(check_room(t.path(), 1, t.path(), 1).is_ok());
        assert!(matches!(check_room(t.path(), 1 << 60, t.path(), 0), Err(Trouble::NoRoom { .. })));
        assert!(matches!(check_room(t.path(), 0, t.path(), 1 << 60), Err(Trouble::NoRoom { .. })));
    }
}
