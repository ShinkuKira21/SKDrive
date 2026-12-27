//! Asks Google about files, and downloads and uploads them, by running rclone. Nothing here goes
//! through the mount or its buffer, so an answer is about Google and not about this PC.
use crate::{mounts::Mount, policy::millis};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, PartialEq)]
pub struct Copy {
    pub size: u64,
    /// `None` for Google Docs and the like, which have no ordinary contents.
    pub md5: Option<String>,
    /// Milliseconds since 1970.
    pub modified: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Listed {
    path: String,
    size: i64,
    mod_time: String,
    #[serde(default)]
    hashes: Option<BTreeMap<String, String>>,
}

fn rclone(mount: &Mount) -> Command {
    let mut c = Command::new(&mount.rclone);
    // The mount's own remote control must not be started a second time.
    c.env_remove("RCLONE_RC").env_remove("RCLONE_RC_ADDR").stdin(Stdio::null());
    if let Some(config) = &mount.config {
        c.arg("--config").arg(config);
    }
    if mount.shared {
        // Without it rclone looks in My Drive, where the same path is another file or none.
        c.arg("--drive-shared-with-me");
    }
    c
}

/// Runs it until it ends or `keep_going` says no. The error is rclone's last line.
fn run(command: &mut Command, keep_going: impl Fn() -> bool) -> io::Result<Vec<u8>> {
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let drain = |from: Option<Box<dyn Read + Send>>| {
        thread::spawn(move || {
            let mut all = vec![];
            let _ = from.map(|mut f| f.read_to_end(&mut all));
            all
        })
    };
    let out = drain(child.stdout.take().map(|o| Box::new(o) as _));
    let errors = drain(child.stderr.take().map(|e| Box::new(e) as _));
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if !keep_going() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::ErrorKind::Interrupted.into());
        }
        thread::sleep(Duration::from_millis(20));
    };
    let (out, errors) = (out.join().unwrap_or_default(), errors.join().unwrap_or_default());
    if status.success() {
        return Ok(out);
    }
    let errors = String::from_utf8_lossy(&errors);
    Err(io::Error::other(errors.lines().last().unwrap_or("rclone failed").to_string()))
}

/// A list of names for rclone, which must be plain lines.
fn write_list<'a>(at: &Path, paths: impl Iterator<Item = &'a String>) -> io::Result<()> {
    fs::write(at, paths.fold(String::new(), |all, p| all + p + "\n"))
}

pub fn can_be_listed(path: &str) -> bool {
    !path.contains(['\n', '\r'])
}

/// What Google has under each path. One it doesn't have is left out. An error means nothing is known,
/// and never that a file is missing.
pub fn look<'a>(mount: &Mount, paths: impl Iterator<Item = &'a String>, scratch: &Path, limit: Option<Duration>) -> io::Result<BTreeMap<String, Copy>> {
    let begun = Instant::now();
    write_list(scratch, paths)?;
    let mut c = rclone(mount);
    c.args(["lsjson", &mount.remote, "-R", "--files-only", "--no-mimetype", "--hash", "--hash-type", "md5", "--files-from-raw"]).arg(scratch);
    let out = run(&mut c, || limit.is_none_or(|l| begun.elapsed() < l));
    let _ = fs::remove_file(scratch);
    let listed: Vec<Listed> = serde_json::from_slice(&out?)?;
    let copy = |l: Listed| {
        let md5 = l.hashes.and_then(|mut h| h.remove("md5")).filter(|h| h.len() == 32 && l.size >= 0);
        let modified = millis(&l.mod_time).ok_or_else(|| io::Error::other("rclone gave a time that can't be read"))?;
        Ok((l.path, Copy { size: l.size.max(0) as u64, md5, modified }))
    };
    listed.into_iter().map(copy).collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Folder {
    path: String,
    #[serde(default, rename = "ID")]
    id: String,
}

impl Folder {
    /// For a shortcut, rclone gives the ID of what it points to, a tab, and its own.
    fn is_shortcut(&self) -> bool {
        self.id.contains('\t')
    }
}

/// The first folder at or under `path` that is only a shortcut to a folder somewhere else. The mount
/// shows one as an ordinary folder, so deleting what is in it would delete the real files.
pub fn shortcut_in(mount: &Mount, path: &str) -> io::Result<Option<String>> {
    let folders = |of: &str, more: &[&str]| -> io::Result<Vec<Folder>> {
        let mut c = rclone(mount);
        c.args(["lsjson", &inside(mount, of), "--dirs-only", "--no-modtime", "--no-mimetype"]).args(more);
        Ok(serde_json::from_slice(&run(&mut c, || true)?)?)
    };
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    let itself = folders(parent, &[])?.into_iter().find(|f| f.path == name).ok_or_else(|| io::Error::other("Google doesn't list this folder yet"))?;
    if itself.is_shortcut() {
        return Ok(Some(path.into()));
    }
    Ok(folders(path, &["-R"])?.into_iter().find(Folder::is_shortcut).map(|f| format!("{path}/{}", f.path)))
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all(deserialize = "PascalCase"))]
pub struct Named {
    pub name: String,
    #[serde(rename(deserialize = "IsDir", serialize = "dir"))]
    pub dir: bool,
}

/// The names Google has in one folder, without asking the mount, whose own list can be minutes old. `None` when
/// the mount hides files in a way that can't be followed. An error means nothing is known, never that it is empty.
pub fn names_in(mount: &Mount, folder: &str, limit: Duration) -> io::Result<Option<Vec<Named>>> {
    let Some(hides) = mount.hides_in(folder) else { return Ok(None) };
    let begun = Instant::now();
    let mut c = rclone(mount);
    c.args(["lsjson", &inside(mount, folder), "--no-modtime", "--no-mimetype"]);
    c.args(hides.iter().flat_map(|rule| ["--exclude", rule]));
    Ok(Some(serde_json::from_slice(&run(&mut c, || begun.elapsed() < limit)?)?))
}

fn inside(mount: &Mount, path: &str) -> String {
    let gap = if path.is_empty() || mount.remote.ends_with([':', '/']) { "" } else { "/" };
    format!("{}{gap}{path}", mount.remote)
}

/// Downloads files into `to`, keeping their folders.
pub fn fetch<'a>(mount: &Mount, paths: impl Iterator<Item = &'a String>, to: &Path, scratch: &Path, keep_going: impl Fn() -> bool) -> io::Result<()> {
    write_list(scratch, paths)?;
    let mut c = rclone(mount);
    c.args(["copy", &mount.remote]).arg(to).arg("--no-traverse").arg("--files-from-raw").arg(scratch);
    let done = run(&mut c, keep_going);
    let _ = fs::remove_file(scratch);
    done.map(drop)
}

/// Uploads one file as `path`. Google keeps the old contents until all of the new ones have arrived.
pub fn send(mount: &Mount, from: &Path, path: &str) -> io::Result<()> {
    if mount.shared {
        return Err(io::Error::other("Shared with me is only read"));
    }
    let mut c = rclone(mount);
    c.arg("copyto").arg(from).arg(inside(mount, path)).arg("--no-traverse");
    run(&mut c, || true).map(drop)
}
