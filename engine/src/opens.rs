//! Notices when any app opens or saves a file in the kept folder.
use rustix::{
    fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags},
    io::Errno,
};
use std::{
    collections::{BTreeSet, HashMap},
    io,
    mem::MaybeUninit,
    os::fd::OwnedFd,
    path::{Path, PathBuf},
};

pub struct Opens {
    fd: OwnedFd,
    folders: HashMap<i32, PathBuf>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Seen {
    pub opened: BTreeSet<PathBuf>,
    /// Some were missed, so nothing can be said about any file.
    pub missed: bool,
}

impl Opens {
    pub fn new() -> io::Result<Self> {
        Ok(Self { fd: inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC)?, folders: HashMap::new() })
    }

    /// Watching a folder twice does no harm.
    pub fn watch(&mut self, folder: &Path) -> io::Result<()> {
        let id = inotify::add_watch(&self.fd, folder, WatchFlags::OPEN | WatchFlags::CLOSE_WRITE | WatchFlags::ONLYDIR)?;
        self.folders.insert(id, folder.into());
        Ok(())
    }

    pub fn read(&mut self) -> Seen {
        let mut seen = Seen::default();
        let mut space = [const { MaybeUninit::uninit() }; 8192];
        let mut events = inotify::Reader::new(&self.fd, &mut space);
        loop {
            match events.next() {
                Ok(e) if e.events().contains(ReadFlags::QUEUE_OVERFLOW) => seen.missed = true,
                Ok(e) if e.events().contains(ReadFlags::IGNORED) => drop(self.folders.remove(&e.wd())),
                Ok(e) if e.events().contains(ReadFlags::ISDIR) => {}
                Ok(e) => {
                    if let (Some(folder), Some(name)) = (self.folders.get(&e.wd()), e.file_name()) {
                        seen.opened.insert(folder.join(name.to_string_lossy().as_ref()));
                    }
                }
                Err(Errno::INTR) => {}
                Err(Errno::AGAIN) => return seen,
                Err(_) => {
                    seen.missed = true;
                    return seen;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn an_open_is_seen_and_a_listing_is_not() {
        let d = tempfile::tempdir().unwrap();
        for f in ["a", "b"] {
            fs::write(d.path().join(f), f).unwrap();
        }
        let mut o = Opens::new().unwrap();
        o.watch(d.path()).unwrap();
        fs::read_dir(d.path()).unwrap().for_each(|e| assert!(e.unwrap().metadata().unwrap().is_file()));
        assert_eq!(o.read(), Seen::default());
        fs::read(d.path().join("b")).unwrap();
        assert_eq!(o.read().opened, BTreeSet::from([d.path().join("b")]));
        assert_eq!(o.read(), Seen::default());
    }
}
