//! Remembers which downloads ended, for the lists. It says nothing about what is on Google.
//! See "Downloads" in docs/feats/upload-status/design-window-link.md.
use crate::{
    buffer::{Scan, State},
    link::Live,
    mounts::Mount,
    progress::Progress,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, collections::VecDeque, fs, os::unix::fs::MetadataExt, path::Path};

const MOST: usize = 50;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Downloaded {
    /// The mount's id.
    pub mount: String,
    pub path: String,
    pub size: u64,
    /// Seconds since 1970.
    pub at: u64,
}

#[derive(Default)]
pub struct Downloads {
    moving: BTreeSet<(String, String)>,
    /// Newest first.
    ended: VecDeque<Downloaded>,
}

/// Does rclone hold all of the file? Parts that were never read are holes, which use no blocks.
fn is_whole(contents: &Path, size: u64) -> bool {
    fs::metadata(contents).is_ok_and(|m| m.len() == size && m.blocks() * 512 >= size)
}

impl Downloads {
    /// Call it after each scan of a mount.
    pub fn update(&mut self, mount: &Mount, files: &Scan, live: &Live, at: u64) {
        let now: BTreeSet<_> = live
            .iter()
            .filter(|(_, p)| matches!(p, Progress::Downloading { .. }))
            .map(|(path, _)| (mount.id.clone(), path.clone()))
            .collect();
        let (before, others) = std::mem::take(&mut self.moving).into_iter().partition(|(id, _)| *id == mount.id);
        self.moving = others;
        let before: BTreeSet<_> = before;
        for (id, path) in before.difference(&now) {
            // Read only in part, or edited meanwhile: neither is a download that ended.
            let Some(f) = files.get(path).filter(|f| f.state == State::OnGoogle && is_whole(&mount.buffered(path), f.size)) else { continue };
            self.ended.retain(|d| (&d.mount, &d.path) != (id, path));
            self.ended.push_front(Downloaded { mount: id.clone(), path: path.clone(), size: f.size, at });
        }
        self.ended.truncate(MOST);
        self.moving.extend(now);
    }

    pub fn ended(&self) -> Vec<Downloaded> {
        self.ended.iter().cloned().collect()
    }

    /// Forgets what ended up to that time.
    pub fn clear(&mut self, until: u64) {
        self.ended.retain(|d| d.at > until);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::Entry;

    #[test]
    fn only_a_whole_download_is_listed_until_it_is_cleared() {
        let d = tempfile::tempdir().unwrap();
        let m = Mount { shared: false, hides: Some(vec![]), id: "p".into(), label: "P".into(), path: "/none".into(), meta_root: d.path().join("vfsMeta/g"), socket: None, remote: "g:".into(), rclone: "rclone".into(), config: None, cache: d.path().into() };
        let put = |name: &str, held: usize| {
            let at = m.buffered(name);
            fs::create_dir_all(at.parent().unwrap()).unwrap();
            fs::write(&at, vec![1; held]).unwrap();
            fs::File::options().write(true).open(&at).unwrap().set_len(100_000).unwrap();
        };
        put("whole", 100_000);
        put("part", 5_000);
        put("edited", 100_000);
        let file = |state| Entry { size: 100_000, state, modified: String::new(), edit: false };
        let files = Scan::from([("whole".into(), file(State::OnGoogle)), ("part".into(), file(State::OnGoogle)), ("edited".into(), file(State::Waiting))]);
        let down = Progress::Downloading { percent: Some(5), seconds_left: None };
        let live: Live = ["whole", "part", "edited"].map(|n| (n.to_string(), down.clone())).into();
        let paths = |all: &Downloads| all.ended().into_iter().map(|d| (d.path, d.at)).collect::<Vec<_>>();

        let mut all = Downloads::default();
        all.update(&m, &files, &live, 1);
        assert_eq!(paths(&all), []);
        // Another drive's scan ends nothing here.
        all.update(&Mount { id: "q".into(), ..m.clone() }, &files, &Live::new(), 2);
        assert_eq!(paths(&all), []);
        all.update(&m, &files, &Live::new(), 3);
        assert_eq!(paths(&all), [("whole".to_string(), 3)]);
        // Again: listed once, with the newest time.
        all.update(&m, &files, &live, 4);
        all.update(&m, &files, &Live::new(), 5);
        assert_eq!(paths(&all), [("whole".to_string(), 5)]);
        all.clear(4);
        assert_eq!(paths(&all).len(), 1);
        all.clear(5);
        assert_eq!(paths(&all), []);
    }
}
