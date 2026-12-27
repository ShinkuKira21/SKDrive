//! Opens folders outside SKDrive, in a file explorer or a terminal installed on this PC.
//! The page may only name an app from the list, so it can never have a command of its own run.
use crate::files::{self, Trouble};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    env,
    ffi::OsString,
    fs, io,
    os::unix::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// Terminals that come with a desktop, preferred when nothing else says which is the default.
const USUAL: [&str; 5] = ["org.gnome.Ptyxis", "app.devsuite.Ptyxis", "org.gnome.Console", "org.gnome.Terminal", "org.kde.konsole"];
/// Long enough to see an app fail to start.
const SETTLE: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Files,
    Terminal,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct App {
    pub id: String,
    pub name: String,
    #[serde(skip)]
    exec: Vec<String>,
    /// What comes before a folder to open a terminal in it, when the app's own entry says.
    #[serde(skip)]
    dir_flag: Option<String>,
}

#[derive(Serialize)]
pub struct Choice {
    /// The system default's name, when it is known.
    standard: Option<String>,
    list: Vec<App>,
}

#[derive(Serialize)]
pub struct Installed {
    files: Choice,
    terminal: Choice,
}

pub fn installed() -> Installed {
    let (files, terminal) = (find(Kind::Files, &places()), find(Kind::Terminal, &places()));
    let explorer = Command::new("xdg-mime").args(["query", "default", "inode/directory"]).output().ok();
    let explorer = explorer.map(|o| String::from_utf8_lossy(&o.stdout).trim().trim_end_matches(".desktop").to_string());
    Installed {
        files: Choice { standard: files.iter().find(|a| Some(&a.id) == explorer.as_ref()).map(|a| a.name.clone()), list: files },
        terminal: Choice {
            standard: if on_path("xdg-terminal-exec") { None } else { usual(&terminal).map(|a| a.name.clone()) },
            list: terminal,
        },
    }
}

/// `chosen` is an id from the list. One that isn't there any more means the system default.
pub fn open(kind: Kind, folder: &Path, chosen: Option<&str>) -> Result<(), Trouble> {
    let list = find(kind, &places());
    if let Some(app) = list.iter().find(|a| Some(a.id.as_str()) == chosen) {
        return start(command(app, kind, folder));
    }
    match kind {
        Kind::Files => files::open_in_app(folder),
        Kind::Terminal if on_path("xdg-terminal-exec") => {
            let mut c = Command::new("xdg-terminal-exec");
            c.current_dir(folder);
            start(c)
        }
        Kind::Terminal => start(command(usual(&list).ok_or(Trouble::NoApp)?, kind, folder)),
    }
}

fn usual(list: &[App]) -> Option<&App> {
    USUAL.iter().find_map(|id| list.iter().find(|a| a.id == *id)).or(list.first())
}

fn on_path(name: &str) -> bool {
    env::var_os("PATH").is_some_and(|p| env::split_paths(&p).any(|d| d.join(name).is_file()))
}

/// Where apps are listed, most important first.
fn places() -> Vec<PathBuf> {
    let var = |k| env::var_os(k).filter(|v| !v.is_empty());
    let own = var("XDG_DATA_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(var("HOME")?).join(".local/share")));
    let shared = var("XDG_DATA_DIRS").unwrap_or("/usr/local/share:/usr/share".into());
    own.into_iter().chain(env::split_paths(&shared)).map(|d| d.join("applications")).collect()
}

fn find(kind: Kind, places: &[PathBuf]) -> Vec<App> {
    let (mut seen, mut found) = (HashSet::new(), vec![]);
    for file in places.iter().filter_map(|p| fs::read_dir(p).ok()).flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        let Some(id) = name.strip_suffix(".desktop") else { continue };
        // The first entry with an id wins, even one that only hides the app.
        if seen.insert(id.to_string()) {
            found.extend(fs::read_to_string(file.path()).ok().and_then(|text| read(kind, id, &text)));
        }
    }
    found.sort_by_key(|a| a.name.to_lowercase());
    found
}

/// Reads an app's entry, if it is this kind of app and is meant to be shown.
fn read(kind: Kind, id: &str, text: &str) -> Option<App> {
    let main = text.lines().skip_while(|l| l.trim() != "[Desktop Entry]").skip(1).take_while(|l| !l.starts_with('['));
    let pairs: Vec<_> = main.filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim(), v.trim())).collect();
    let get = |key| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
    let category = if kind == Kind::Files { "FileManager" } else { "TerminalEmulator" };
    let shown = get("Hidden") != Some("true") && get("NoDisplay") != Some("true");
    if !shown || !get("Categories")?.split(';').any(|c| c == category) {
        return None;
    }
    let exec = words(get("Exec")?);
    let there = |program: &str| if program.contains('/') { Path::new(program).is_file() } else { on_path(program) };
    if !there(exec.first()?) || get("TryExec").is_some_and(|t| !there(t)) {
        return None;
    }
    let dir_flag = get("TerminalArgDir").or(get("X-TerminalArgDir")).filter(|f| !f.is_empty()).map(Into::into);
    Some(App { id: id.into(), name: get("Name")?.into(), exec, dir_flag })
}

/// Splits an Exec line the way the desktop entry standard says to.
fn words(line: &str) -> Vec<String> {
    let line = line.replace("\\\\", "\\");
    let (mut all, mut word, mut quoted) = (vec![], None::<String>, false);
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                word.get_or_insert_default();
            }
            '\\' if quoted => word.get_or_insert_default().extend(chars.next()),
            ' ' if !quoted => all.extend(word.take()),
            c => word.get_or_insert_default().push(c),
        }
    }
    all.extend(word);
    all
}

fn command(app: &App, kind: Kind, folder: &Path) -> Command {
    let mut c = Command::new(&app.exec[0]);
    let mut told = false;
    for word in &app.exec[1..] {
        match (word.as_str(), kind) {
            ("%f" | "%F", Kind::Files) => {
                c.arg(folder);
                told = true;
            }
            ("%u" | "%U", Kind::Files) => {
                c.arg(uri(folder));
                told = true;
            }
            (w, _) if w.len() == 2 && w.starts_with('%') && w != "%%" => {}
            (w, _) => {
                c.arg(w.replace("%%", "%"));
            }
        }
    }
    match kind {
        Kind::Files if !told => {
            c.arg(folder);
        }
        Kind::Files => {}
        Kind::Terminal => {
            c.args(terminal_args(app, folder)).current_dir(folder);
        }
    }
    c
}

/// Most terminals start in the folder they are run from. These may hand over to a copy that is
/// already running, or run in a sandbox, so they have to be told.
fn terminal_args(app: &App, folder: &Path) -> Vec<OsString> {
    let joined = |flag: &str| {
        let mut all = OsString::from(flag);
        all.push(folder);
        vec![all]
    };
    let who = format!("{} {}", app.id, app.exec[0]).to_lowercase();
    let is = |names: &[&str]| names.iter().any(|n| who.contains(n));
    // It ignores the folder without --new-window, which its own entry doesn't mention.
    if is(&["ptyxis"]) {
        let mut all = vec!["--new-window".into()];
        all.extend(joined("--working-directory="));
        return all;
    }
    if let Some(flag) = &app.dir_flag {
        return if flag.ends_with('=') { joined(flag) } else { vec![flag.into(), folder.into()] };
    }
    if is(&["kgx", "gnome-terminal", "org.gnome.terminal", "ghostty", "xfce4-terminal", "tilix", "terminator"]) {
        joined("--working-directory=")
    } else if is(&["konsole"]) {
        vec!["--workdir".into(), folder.into()]
    } else {
        vec![]
    }
}

fn uri(path: &Path) -> String {
    let safe = |b: u8| b.is_ascii_alphanumeric() || b"/-._~".contains(&b);
    let text: String = path.as_os_str().as_bytes().iter().map(|&b| if safe(b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("file://{text}")
}

/// Starts an app that carries on after SKDrive closes.
fn start(mut c: Command) -> Result<(), Trouble> {
    let mut child = match c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(Trouble::NoApp),
        other => other?,
    };
    let begun = Instant::now();
    while begun.elapsed() < SETTLE {
        if let Some(status) = child.try_wait()? {
            return if status.success() { Ok(()) } else { Err(Trouble::NoApp) };
        }
        thread::sleep(Duration::from_millis(20));
    }
    thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: Kind, id: &str, rest: &str) -> Option<App> {
        read(kind, id, &format!("[Desktop Entry]\nName=An App\n{rest}\n[Desktop Action new]\nName=Other\nExec=sh other\n"))
    }
    fn line(c: &Command) -> Vec<String> {
        c.get_args().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn only_shown_and_installed_apps_of_the_kind_are_listed() {
        let ok = "Categories=System;TerminalEmulator;\nExec=sh";
        let app = entry(Kind::Terminal, "a", ok).unwrap();
        assert_eq!((app.id.as_str(), app.name.as_str(), app.exec.len()), ("a", "An App", 1));
        assert_eq!(entry(Kind::Files, "a", ok), None);
        for no in ["Hidden=true", "NoDisplay=true", "TryExec=not-a-real-program"] {
            assert_eq!(entry(Kind::Terminal, "a", &format!("{ok}\n{no}")), None, "{no}");
        }
        assert_eq!(entry(Kind::Terminal, "a", "Categories=TerminalEmulator;\nExec=not-a-real-program"), None);
    }

    #[test]
    fn a_users_own_entry_replaces_or_hides_the_systems() {
        let d = tempfile::tempdir().unwrap();
        let (own, shared) = (d.path().join("own"), d.path().join("shared"));
        for (p, name, more) in [(&shared, "One", ""), (&own, "Mine", "")] {
            fs::create_dir(p).unwrap();
            fs::write(p.join("t.desktop"), format!("[Desktop Entry]\nName={name}\nCategories=TerminalEmulator;\nExec=sh\n{more}")).unwrap();
        }
        let names = || find(Kind::Terminal, &[own.clone(), shared.clone()]).into_iter().map(|a| a.name).collect::<Vec<_>>();
        assert_eq!(names(), ["Mine"]);
        fs::write(own.join("t.desktop"), "[Desktop Entry]\nHidden=true\n").unwrap();
        assert!(names().is_empty());
    }

    #[test]
    fn folders_reach_a_file_explorer_whole() {
        let folder = Path::new("/d/My $(x) 100% ü");
        let args = |exec: &str| line(&command(&entry(Kind::Files, "f", &format!("Categories=FileManager;\nExec={exec}")).unwrap(), Kind::Files, folder));
        assert_eq!(args("sh --new %U"), ["--new", "file:///d/My%20%24%28x%29%20100%25%20%C3%BC"]);
        assert_eq!(args("sh %f %i"), ["/d/My $(x) 100% ü"]);
        assert_eq!(args("sh"), ["/d/My $(x) 100% ü"]);
        assert_eq!(args(r#"sh "a \"b\" c" 5%%"#), [r#"a "b" c"#, "5%", "/d/My $(x) 100% ü"]);
    }

    #[test]
    fn terminals_are_told_the_folder_their_own_way() {
        let folder = Path::new("/d/a b");
        let args = |id: &str, more: &str| {
            let c = command(&entry(Kind::Terminal, id, &format!("Categories=TerminalEmulator;\nExec=sh %U\n{more}")).unwrap(), Kind::Terminal, folder);
            assert_eq!(c.get_current_dir(), Some(folder));
            line(&c)
        };
        assert!(args("xterm", "").is_empty());
        assert_eq!(args("org.gnome.Terminal", ""), ["--working-directory=/d/a b"]);
        assert_eq!(args("org.gnome.Ptyxis", ""), ["--new-window", "--working-directory=/d/a b"]);
        let its_own = "X-TerminalArgDir=--working-directory";
        assert_eq!(args("org.gnome.Ptyxis", its_own), ["--new-window", "--working-directory=/d/a b"]);
        assert_eq!(args("org.kde.konsole", ""), ["--workdir", "/d/a b"]);
        assert_eq!(args("x", "X-TerminalArgDir=--in="), ["--in=/d/a b"]);
        assert_eq!(args("x", "TerminalArgDir=-d"), ["-d", "/d/a b"]);
    }

    #[test]
    fn the_desktops_own_terminal_comes_first() {
        let app = |id: &str| App { id: id.into(), name: id.into(), exec: vec!["sh".into()], dir_flag: None };
        assert_eq!(usual(&[app("a"), app("org.gnome.Console")]).unwrap().id, "org.gnome.Console");
        assert_eq!(usual(&[app("a"), app("b")]).unwrap().id, "a");
        assert_eq!(usual(&[]), None);
    }

    #[test]
    fn an_app_that_will_not_start_is_reported() {
        assert_eq!(start(Command::new("not-a-real-program")), Err(Trouble::NoApp));
        assert_eq!(start(Command::new("false")), Err(Trouble::NoApp));
        assert_eq!(start(Command::new("true")), Ok(()));
    }
}
