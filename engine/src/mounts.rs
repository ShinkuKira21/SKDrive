//! Finds the Google Drive mounts from their systemd user services (gdrive-*.service).
use serde::Serialize;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Mount {
    /// The service's name without `gdrive-` and `.service`.
    pub id: String,
    pub label: String,
    pub path: PathBuf,
    /// Folder holding the buffer records for this mount's files.
    pub meta_root: PathBuf,
    /// Where rclone answers questions about progress, if that is turned on for this mount.
    pub socket: Option<PathBuf>,
    /// What rclone calls the folder this mount shows, such as `gdrive:Work`.
    pub remote: String,
    pub rclone: PathBuf,
    /// Only when the service names one.
    pub config: Option<PathBuf>,
    pub cache: PathBuf,
}

impl Mount {
    /// rclone keeps `<cache>/vfsMeta/<remote>/…` for records and `<cache>/vfs/<remote>/…` for contents.
    pub fn buffered(&self, path: &str) -> PathBuf {
        let inside = self.meta_root.strip_prefix(self.cache.join("vfsMeta")).expect("records are always in the cache folder");
        self.cache.join("vfs").join(inside).join(path)
    }
}

/// A service that looks like a Google mount but can't be understood. Tell the user about it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Problem {
    pub service: String,
    pub reason: String,
}

#[derive(Debug, Default)]
pub struct Found {
    pub mounts: Vec<Mount>,
    pub problems: Vec<Problem>,
}

/// Values for systemd's `%h` and `%t`.
pub struct Folders {
    pub home: String,
    pub runtime: String,
}

impl Folders {
    pub fn from_env() -> Self {
        let get = |k| env::var(k).unwrap_or_default();
        Self { home: get("HOME"), runtime: get("XDG_RUNTIME_DIR") }
    }

    /// Where SKDrive remembers things.
    pub fn state(&self) -> PathBuf {
        let base = env::var_os("XDG_STATE_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
        base.unwrap_or_else(|| Path::new(&self.home).join(".local/state")).join("skdrive")
    }
}

/// `unit_dir` is normally `~/.config/systemd/user`.
pub fn discover(unit_dir: &Path, folders: &Folders) -> io::Result<Found> {
    let mut found = Found::default();
    let entries = match fs::read_dir(unit_dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(found),
        Err(e) => return Err(e),
    };
    for e in entries {
        let e = e?;
        let Ok(service) = e.file_name().into_string() else { continue };
        let Some(id) = service.strip_prefix("gdrive-").and_then(|s| s.strip_suffix(".service")) else { continue };
        let mount = has_override(unit_dir, &service)
            .and_then(|()| fs::read_to_string(e.path()).map_err(|e| e.to_string()))
            .and_then(|unit| parse_unit(id, &unit, folders));
        match mount {
            Ok(m) => found.mounts.push(m),
            Err(reason) => found.problems.push(Problem { service, reason }),
        }
    }
    found.mounts.sort_by(|a, b| a.id.cmp(&b.id));
    found.problems.sort_by(|a, b| a.service.cmp(&b.service));
    Ok(found)
}

/// A drop-in file can replace the command, and then the service file no longer tells the truth.
fn has_override(unit_dir: &Path, service: &str) -> Result<(), String> {
    let Ok(files) = fs::read_dir(unit_dir.join(format!("{service}.d"))) else { return Ok(()) };
    for f in files.flatten().filter(|f| f.path().extension().is_some_and(|x| x == "conf")) {
        let text = fs::read_to_string(f.path()).map_err(|e| e.to_string())?;
        if logical_lines(&text).iter().any(|l| setting(l, "ExecStart").is_some()) {
            return Err("a drop-in file changes its command".into());
        }
    }
    Ok(())
}

pub fn parse_unit(id: &str, unit: &str, folders: &Folders) -> Result<Mount, String> {
    let mut commands: Vec<String> = vec![];
    for line in logical_lines(unit) {
        match setting(&line, "ExecStart") {
            Some("") => commands.clear(),
            Some(c) => commands.push(c.into()),
            None => {}
        }
    }
    let [command] = commands.as_slice() else {
        return Err(format!("expected one ExecStart command, found {}", commands.len()));
    };
    let args = split(command.trim_start_matches(['-', '@', ':', '+', '!']), folders)?;
    if args.first().and_then(|a| Path::new(a).file_name()).is_none_or(|n| n != "rclone") {
        return Err("its command isn't rclone".into());
    }
    let at = args.iter().position(|a| a == "mount").ok_or("its command isn't rclone mount")?;
    // Which options take a value isn't known here, so only the usual order is accepted.
    let (Some(remote), Some(path)) = (args.get(at + 1), args.get(at + 2)) else {
        return Err("the remote or folder is missing".into());
    };
    if remote.starts_with('-') || !path.starts_with('/') {
        return Err("the remote and folder must come straight after mount".into());
    }
    let (name, sub) = remote.split_once(':').ok_or("the remote has no name")?;
    if name.is_empty() || name.contains(',') {
        return Err("the remote has options in its name".into());
    }
    let cache = value(&args, "--cache-dir").ok_or("it has no --cache-dir")?;
    if !cache.starts_with('/') {
        return Err("--cache-dir isn't a full path".into());
    }
    let path = PathBuf::from(path);
    let config = value(&args, "--config");
    if config.is_some_and(|c| !c.starts_with('/')) {
        return Err("--config isn't a full path".into());
    }
    Ok(Mount {
        id: id.into(),
        remote: remote.clone(),
        rclone: PathBuf::from(&args[0]),
        config: config.map(PathBuf::from),
        cache: cache.into(),
        label: path.file_name().map_or_else(|| id.into(), |n| n.to_string_lossy().into_owned()),
        meta_root: Path::new(cache).join("vfsMeta").join(name).join(sub.trim_matches('/')),
        path,
        socket: (!folders.runtime.is_empty())
            .then(|| Path::new(&folders.runtime).join(format!("gdrive-{id}")).join("rclone.sock")),
    })
}

fn setting<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let (k, v) = line.split_once('=')?;
    (k.trim() == key).then(|| v.trim())
}

/// Joins lines that end in a backslash and drops comments, as systemd does.
fn logical_lines(unit: &str) -> Vec<String> {
    let (mut out, mut open) = (vec![], None::<String>);
    for line in unit.lines() {
        if line.trim_start().starts_with(['#', ';']) {
            continue;
        }
        let (text, more) = line.strip_suffix('\\').map_or((line, false), |t| (t, true));
        let mut whole = open.take().map_or_else(String::new, |o| o + " ");
        whole.push_str(text);
        if more {
            open = Some(whole);
        } else {
            out.push(whole);
        }
    }
    out.extend(open);
    out
}

/// Splits a command the way systemd does. Anything not handled is an error, never a guess.
fn split(command: &str, folders: &Folders) -> Result<Vec<String>, String> {
    let (mut args, mut arg, mut quote) = (vec![], None::<String>, None::<char>);
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match c {
            _ if quote == Some(c) => quote = None,
            '"' | '\'' if quote.is_none() => {
                quote = Some(c);
                arg.get_or_insert_default();
            }
            c if c.is_whitespace() && quote.is_none() => args.extend(arg.take()),
            '\\' => match chars.next() {
                Some(e @ ('\\' | '"' | '\'' | ' ')) => arg.get_or_insert_default().push(e),
                e => return Err(format!("its command uses \\{}", e.unwrap_or(' '))),
            },
            '%' => {
                let text = match chars.next() {
                    Some('h') if !folders.home.is_empty() => &folders.home,
                    Some('t') if !folders.runtime.is_empty() => &folders.runtime,
                    Some('%') => "%",
                    e => return Err(format!("its command uses %{}", e.unwrap_or(' '))),
                };
                arg.get_or_insert_default().push_str(text);
            }
            '$' => match chars.next() {
                Some('$') => arg.get_or_insert_default().push('$'),
                _ => return Err("its command uses a variable".into()),
            },
            c => arg.get_or_insert_default().push(c),
        }
    }
    if quote.is_some() {
        return Err("its command has an unclosed quote".into());
    }
    args.extend(arg);
    Ok(args)
}

/// The value of an option given as `--name value` or `--name=value`. The last one wins.
fn value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().enumerate().rev().find_map(|(i, a)| match a.strip_prefix(name)? {
        "" => args.get(i + 1).map(String::as_str),
        rest => rest.strip_prefix('='),
    })
}

/// Is this folder really connected, according to the kernel?
pub fn is_connected(path: &Path) -> bool {
    fs::read_to_string("/proc/self/mounts").is_ok_and(|m| connected_in(&m, path))
}

fn connected_in(mounts: &str, path: &Path) -> bool {
    mounts.lines().any(|l| {
        let mut f = l.split(' ').skip(1);
        f.next().map(unescape).as_deref() == path.to_str() && f.next() == Some("fuse.rclone")
    })
}

fn unescape(s: &str) -> String {
    s.replace("\\040", " ").replace("\\011", "\t").replace("\\012", "\n").replace("\\134", "\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders() -> Folders {
        Folders { home: "/home/me".into(), runtime: "/run/user/1".into() }
    }
    fn parse(command: &str) -> Result<Mount, String> {
        parse_unit("x", &format!("[Service]\nExecStart={command}\n"), &folders())
    }

    #[test]
    fn reads_a_service() {
        let m = parse("/usr/bin/rclone mount gdrive:Work /mnt/cloud/Work --cache-dir /c/work --umask 077").unwrap();
        assert_eq!((m.id.as_str(), m.label.as_str()), ("x", "Work"));
        assert_eq!(m.path, Path::new("/mnt/cloud/Work"));
        assert_eq!(m.meta_root, Path::new("/c/work/vfsMeta/gdrive/Work"));
        assert_eq!((m.remote.as_str(), &m.config), ("gdrive:Work", &None));
        assert_eq!(m.buffered("a/b.txt"), Path::new("/c/work/vfs/gdrive/Work/a/b.txt"));
        assert_eq!(m.socket.unwrap(), Path::new("/run/user/1/gdrive-x/rclone.sock"));
        assert_eq!(parse("rclone mount g: /vfsMeta --cache-dir /vfsMeta").unwrap().buffered("f"), Path::new("/vfsMeta/vfs/g/f"));
    }

    #[test]
    fn a_whole_drive_has_no_folder_after_the_remote() {
        for remote in ["g:", "g:/"] {
            let m = parse(&format!("rclone mount {remote} /mnt/d --cache-dir=/c")).unwrap();
            assert_eq!(m.meta_root, Path::new("/c/vfsMeta/g"));
        }
    }

    #[test]
    fn reads_quotes_shortcuts_and_split_lines() {
        let m = parse("-/usr/bin/rclone --cache-dir \"%h/my cache\" \\\n# a comment\n  mount 'g:My Files' %h/My\\ Drive").unwrap();
        assert_eq!(m.path, Path::new("/home/me/My Drive"));
        assert_eq!(m.meta_root, Path::new("/home/me/my cache/vfsMeta/g/My Files"));
        assert_eq!(parse("rclone mount g: /d --cache-dir %t/100%%").unwrap().meta_root, Path::new("/run/user/1/100%/vfsMeta/g"));
    }

    #[test]
    fn what_it_cannot_understand_is_an_error() {
        for c in [
            "/usr/bin/sleep 5",
            "rclone serve g: /d",
            "rclone mount g: /d",
            "rclone mount g:",
            "rclone mount --read-only g: /d --cache-dir /c",
            "rclone mount g,x=y: /d --cache-dir /c",
            "rclone mount /local /d --cache-dir /c",
            "rclone mount g: /d --cache-dir ${CACHE}",
            "rclone mount g: /d --cache-dir %S/c",
            "rclone mount g: \"/d --cache-dir /c",
            "",
        ] {
            assert!(parse(c).is_err(), "{c}");
        }
    }

    #[test]
    fn problems_are_reported_beside_good_mounts() {
        let d = tempfile::tempdir().unwrap();
        let good = "[Service]\nExecStart=rclone mount g: /d --cache-dir /c\n";
        for n in ["gdrive-b.service", "gdrive-a.service", "gdrive-changed.service", "other.service"] {
            fs::write(d.path().join(n), good).unwrap();
        }
        // Turning progress on doesn't change the command, so the mount is still understood.
        fs::create_dir(d.path().join("gdrive-a.service.d")).unwrap();
        fs::write(d.path().join("gdrive-a.service.d/skdrive-progress.conf"), "[Service]\nRuntimeDirectory=%N\n").unwrap();
        fs::write(d.path().join("gdrive-odd.service"), "[Service]\nExecStart=sleep 5\n").unwrap();
        fs::create_dir(d.path().join("gdrive-changed.service.d")).unwrap();
        fs::write(d.path().join("gdrive-changed.service.d/x.conf"), "[Service]\nExecStart=\nExecStart=true\n").unwrap();
        let f = discover(d.path(), &folders()).unwrap();
        assert_eq!(f.mounts.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(f.problems.iter().map(|p| p.service.as_str()).collect::<Vec<_>>(), ["gdrive-changed.service", "gdrive-odd.service"]);
        assert!(discover(&d.path().join("none"), &folders()).unwrap().mounts.is_empty());
    }

    #[test]
    fn asks_the_kernel_what_is_connected() {
        let m = "g: /mnt/My\\040Drive fuse.rclone rw 0 0\n/dev/sda /mnt/disk ext4 rw 0 0\n";
        assert!(connected_in(m, Path::new("/mnt/My Drive")));
        assert!(!connected_in(m, Path::new("/mnt/disk")));
        assert!(!connected_in(m, Path::new("/mnt")));
    }
}
