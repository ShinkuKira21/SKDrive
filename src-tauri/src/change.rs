//! Renames. Everything that changes a file on a drive is in here.
//! The rules are in docs/feats/interface/design-interface.md, "Rename and Delete".
use crate::files::{within, Trouble};
use rustix::{
    fs::{renameat_with, RenameFlags, CWD},
    io::Errno,
};
use std::{fs, io, path::Path};

const LONGEST: usize = 255;

/// Gives `from` the name `to`, and never replaces anything.
pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        // rclone can't refuse by itself, so the name is looked up just before.
        Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) => {
            if is_there(to)? {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            fs::rename(from, to)
        }
        done => Ok(done?),
    }
}

fn is_there(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// A lost mount leaves an ordinary local folder behind, which must never be touched.
fn still(connected: &impl Fn() -> bool) -> Result<(), Trouble> {
    if connected() { Ok(()) } else { Err(Trouble::Disconnected) }
}

pub fn rename(root: &Path, path: &str, name: &str, connected: impl Fn() -> bool) -> Result<(), Trouble> {
    // An empty path is the drive itself.
    let from = if path.is_empty() { Err(Trouble::Missing) } else { within(root, path) }?;
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']) || name.len() > LONGEST {
        return Err(Trouble::BadName);
    }
    let to = from.with_file_name(name);
    still(&connected)?;
    move_new(&from, &to).map_err(|e| if e.kind() == io::ErrorKind::AlreadyExists { Trouble::NameTaken } else { e.into() })?;
    let renamed = is_there(&to)? && !is_there(&from)?;
    still(&connected)?;
    if renamed { Ok(()) } else { Err(Trouble::Other("The drive still shows the old name".into())) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir_all(t.path().join("dir/in")).unwrap();
        for f in ["a", "b", "dir/in/c"] {
            fs::write(t.path().join(f), f).unwrap();
        }
        t
    }
    fn names(t: &tempfile::TempDir) -> Vec<String> {
        let mut n: Vec<_> = fs::read_dir(t.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        n.sort();
        n
    }

    #[test]
    fn renames_but_never_over_something_else() {
        let t = sample();
        assert_eq!(rename(t.path(), "a", "b", || true), Err(Trouble::NameTaken));
        assert_eq!(rename(t.path(), "a", "dir", || true), Err(Trouble::NameTaken));
        assert_eq!(fs::read(t.path().join("b")).unwrap(), b"b");
        rename(t.path(), "a", "z", || true).unwrap();
        rename(t.path(), "dir/in/c", "d", || true).unwrap();
        assert_eq!(names(&t), ["b", "dir", "z"]);
        assert_eq!(fs::read(t.path().join("dir/in/d")).unwrap(), b"dir/in/c");
    }

    #[test]
    fn a_name_can_not_lead_somewhere_else() {
        let t = sample();
        for bad in ["", ".", "..", "x/y", "../a", "/x", "a\0", &"x".repeat(256)] {
            assert_eq!(rename(t.path(), "a", bad, || true), Err(Trouble::BadName), "{bad}");
        }
        assert_eq!(rename(t.path(), "", "z", || true), Err(Trouble::Missing));
        assert_eq!(names(&t), ["a", "b", "dir"]);
    }

    #[test]
    fn a_lost_drive_changes_nothing() {
        let t = sample();
        assert_eq!(rename(t.path(), "a", "z", || false), Err(Trouble::Disconnected));
        assert_eq!(names(&t), ["a", "b", "dir"]);
    }
}
