//! The SKDrive window. What it does is described in docs/feats/interface/design-interface.md,
//! and where the upload states come from in docs/feats/upload-status/design-window-link.md.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod apps;
mod change;
mod chooser;
mod files;
mod instance;
mod save;

use apps::Kind;
use files::{Item, Trouble};
use serde::{Deserialize, Serialize};
use skdrive_engine::{
    ask::{self, Answer, Item as Choice, Question},
    google, keep,
    link::{self, Lost, Message},
    mounts::{discover, is_connected, Folders, Mount, Problem},
    policy::{is_in, Policy},
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex, MutexGuard,
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{async_runtime::spawn_blocking, AppHandle, Emitter, Manager, State, Window, WindowEvent};

const LISTING: Duration = Duration::from_secs(30);
/// How long Google may take to say what a folder holds.
const ASKING: Duration = Duration::from_secs(20);
/// How long closing waits for a dead drive.
const CLOSING: Duration = Duration::from_secs(10);
const RECONNECT: Duration = Duration::from_secs(2);
const SERVICE: &str = "skdrive-background.service";

#[derive(Default)]
struct App {
    mounts: Mutex<Vec<Mount>>,
    /// Calls each drive has not answered yet.
    unanswered: Mutex<HashMap<String, Arc<AtomicUsize>>>,
    /// Downloads that can be stopped, by drive and path.
    opening: Mutex<HashMap<(String, String), Arc<AtomicBool>>>,
    /// "Checked" messages so far. Tells whether a scan came after a folder was listed.
    checks: AtomicU64,
    /// Goes up when the page is loaded again, so the earlier page's link ends.
    page: AtomicU64,
    /// Downloads, renames and deletes that are running.
    busy: AtomicUsize,
}

/// Counts as busy until it is dropped.
struct Busy<'a>(&'a AtomicUsize);
impl<'a> Busy<'a> {
    fn new(app: &'a App) -> Self {
        app.busy.fetch_add(1, Ordering::SeqCst);
        Self(&app.busy)
    }
}
impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl App {
    fn is_busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst) > 0
    }
    fn mount(&self, drive: &str) -> Result<Mount, Trouble> {
        lock(&self.mounts).iter().find(|m| m.id == drive).cloned().ok_or(Trouble::Disconnected)
    }
    /// The drive, if things in it may be changed.
    fn own(&self, drive: &str) -> Result<Mount, Trouble> {
        self.mount(drive).and_then(|m| if m.shared { Err(Trouble::ReadOnly) } else { Ok(m) })
    }
    fn waiting_on(&self, drive: &str) -> Arc<AtomicUsize> {
        lock(&self.unanswered).entry(drive.into()).or_default().clone()
    }
}

#[derive(Serialize)]
struct Drive {
    id: String,
    label: String,
    connected: bool,
    /// Google's Shared with me, which is only read.
    shared: bool,
}

#[derive(Serialize)]
struct Drives {
    drives: Vec<Drive>,
    problems: Vec<Problem>,
    /// Whether VS Code can be offered.
    code: bool,
}

/// What a file is opened with.
#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum With {
    Default,
    /// Whatever is picked in the system's app chooser.
    Chooser,
    Code,
}

#[derive(Serialize)]
struct Listing {
    items: Vec<Item>,
    /// How many scans had been reported once the listing was finished.
    checks: u64,
    /// The drive can't be reached, so only what is kept on this PC is listed.
    kept_only: bool,
}

/// What Google has in a folder that the mounted one doesn't show yet.
#[derive(Serialize)]
#[serde(rename_all = "snake_case", tag = "is", content = "missing")]
enum OnGoogle {
    Compared(Vec<google::Named>),
    /// The mount hides files in a way that can't be followed, so a difference would mean nothing.
    Unsure,
}

/// What the window is told about the link.
#[derive(Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "is")]
enum Link {
    Message { message: Message, checks: u64 },
    Lost { why: Lost },
}

#[derive(Clone, Serialize)]
struct Downloading {
    drive: String,
    path: String,
    percent: u8,
}

/// Runs work that may take a while away from the window's own thread.
async fn away<T: Send + 'static>(work: impl FnOnce() -> Result<T, Trouble> + Send + 'static) -> Result<T, Trouble> {
    spawn_blocking(work).await.unwrap_or_else(|e| Err(Trouble::Other(e.to_string())))
}

#[tauri::command]
async fn drives(app: AppHandle) -> Result<Drives, Trouble> {
    away(move || {
        let folders = Folders::from_env();
        let found = discover(&Path::new(&folders.home).join(".config/systemd/user"), &folders)?;
        let drives = found
            .mounts
            .iter()
            .map(|m| Drive { id: m.id.clone(), label: m.label.clone(), connected: is_connected(&m.path), shared: m.shared })
            .collect();
        *lock(&app.state::<App>().mounts) = found.mounts;
        Ok(Drives { drives, problems: found.problems, code: files::has_code() })
    })
    .await
}

#[tauri::command]
async fn list(app: AppHandle, drive: String, path: String) -> Result<Listing, Trouble> {
    away(move || {
        let state = app.state::<App>();
        let mount = state.mount(&drive)?;
        let folder = files::within(&mount.path, &path)?;
        let kept = keep::folder_for(&choices(), &mount, &lock(&state.mounts)).map(|f| f.join(&path));
        let listed = files::in_time(&state.waiting_on(&drive), LISTING, move || {
            files::list(&folder, || is_connected(&mount.path))
        });
        let checks = state.checks.load(Ordering::SeqCst);
        match (listed, kept) {
            (Ok(items), _) => Ok(Listing { items, checks, kept_only: false }),
            // Unless the folder is really gone: then an old copy of it would mislead.
            (Err(trouble), Some(kept)) if trouble != Trouble::Missing => {
                // With nothing kept here, say why the drive can't be shown. It must never look empty.
                match files::list(&kept, || true) {
                    Ok(items) if !items.is_empty() => Ok(Listing { items, checks, kept_only: true }),
                    _ => Err(trouble),
                }
            }
            (Err(trouble), _) => Err(trouble),
        }
    })
    .await
}

/// Asks Google itself, because the mounted folder can show a list that is minutes old. It changes nothing.
#[tauri::command]
async fn on_google(app: AppHandle, drive: String, path: String) -> Result<OnGoogle, Trouble> {
    away(move || {
        let state = app.state::<App>();
        let mount = state.mount(&drive)?;
        let folder = files::within(&mount.path, &path)?;
        let here = || {
            let (folder, root) = (folder.clone(), mount.path.clone());
            files::in_time(&state.waiting_on(&drive), LISTING, move || files::list(&folder, || is_connected(&root)))
        };
        // Listed on both sides, so a file that comes or goes while Google answers isn't called missing.
        let mut shown = here()?;
        let Some(there) = google::names_in(&mount, &path, ASKING)? else { return Ok(OnGoogle::Unsure) };
        shown.extend(here()?);
        let shown: HashSet<_> = shown.into_iter().map(|i| i.name).collect();
        Ok(OnGoogle::Compared(there.into_iter().filter(|n| !shown.contains(&n.name)).collect()))
    })
    .await
}

#[tauri::command]
async fn open_file(app: AppHandle, drive: String, path: String, with: With) -> Result<(), Trouble> {
    away(move || {
        let state = app.state::<App>();
        let mount = state.mount(&drive)?;
        let file = files::within(&mount.path, &path)?;
        if let Some(kept) = kept_copy(&state, &mount, &path) {
            return open_with(&kept, with);
        }
        if !is_connected(&mount.path) {
            return Err(Trouble::Disconnected);
        }
        if with == With::Code && file.is_dir() {
            return files::open_in_code(&file);
        }
        let key = (drive.clone(), path.clone());
        let stop = Arc::new(AtomicBool::new(false));
        if lock(&state.opening).contains_key(&key) {
            return Ok(());
        }
        lock(&state.opening).insert(key.clone(), stop.clone());
        let got = files::download(&file, &mount.buffered(&path), &stop, |percent| {
            let _ = app.emit("downloading", Downloading { drive: drive.clone(), path: path.clone(), percent });
        });
        lock(&state.opening).remove(&key);
        got?;
        open_with(&file, with)
    })
    .await
}

fn open_with(file: &Path, with: With) -> Result<(), Trouble> {
    match with {
        With::Default => match files::open_in_app(file) {
            // No app knows this kind of file, so ask which one to use.
            Err(Trouble::NoApp) => chooser::show(file),
            done => done,
        },
        With::Chooser => chooser::show(file),
        With::Code => files::open_in_code(file),
    }
}

fn choices() -> PathBuf {
    keep::choices_in(&Folders::from_env().state())
}

fn ask(question: &Question) -> std::io::Result<Answer> {
    ask::ask(&ask::socket_in(Path::new(&Folders::from_env().runtime)), question)
}

/// The copy to open instead of the one on the drive. The background program says whether Google has
/// something newer. Without it, the kept copy is the best there is.
fn kept_copy(state: &App, mount: &Mount, path: &str) -> Option<PathBuf> {
    let kept = keep::copy_of(&choices(), mount, &lock(&state.mounts), path)?;
    match ask(&Question::Open { drive: mount.id.clone(), path: path.into() }) {
        Ok(Answer::Open { kept }) => kept,
        _ => Some(kept),
    }
}

/// Changes storage choices, and gives back what they were. Only the background program saves them.
#[tauri::command]
async fn choose(drive: String, items: Vec<Choice>) -> Result<Vec<Choice>, Trouble> {
    away(move || {
        if items.iter().any(|(p, _)| p.is_empty() || files::within(Path::new("/"), p).is_err()) {
            return Err(Trouble::Missing);
        }
        changed(&Question::Choose { drive, items })
    })
    .await
}

#[tauri::command]
async fn choose_for_new_files(policy: Policy) -> Result<(), Trouble> {
    away(move || changed(&Question::ForNewFiles { policy }).map(drop)).await
}

fn changed(question: &Question) -> Result<Vec<Choice>, Trouble> {
    match ask(question) {
        Ok(Answer::Done { before }) => Ok(before),
        Ok(Answer::Failed { why }) => Err(Trouble::Other(why)),
        Ok(other) => Err(Trouble::Other(format!("an unexpected answer: {other:?}"))),
        Err(_) => Err(Trouble::NoBackground),
    }
}

/// How many bytes some items hold, to say how long downloading them again would take.
#[tauri::command]
async fn measure(app: AppHandle, drive: String, paths: Vec<String>) -> Result<u64, Trouble> {
    away(move || {
        let state = app.state::<App>();
        let mount = state.mount(&drive)?;
        // Counted apart, so that measuring a huge folder never stops the drive from being listed.
        files::in_time(&state.waiting_on(&format!("{drive}, measuring")), LISTING, move || {
            let mut total = 0;
            for path in paths {
                let mut todo = vec![files::within(&mount.path, &path)?];
                while let Some(at) = todo.pop() {
                    let m = std::fs::symlink_metadata(&at)?;
                    if m.is_dir() {
                        for e in std::fs::read_dir(&at)? {
                            todo.push(e?.path());
                        }
                    } else {
                        total += m.len();
                    }
                }
            }
            if is_connected(&mount.path) { Ok(total) } else { Err(Trouble::Disconnected) }
        })
    })
    .await
}

/// Shows the kept folder in the file explorer.
#[tauri::command]
async fn open_kept_folder(app: AppHandle, chosen: Option<String>) -> Result<(), Trouble> {
    away(move || {
        let state = app.state::<App>();
        let mounts = lock(&state.mounts).clone();
        let folder = mounts.first().and_then(|m| keep::folder_for(&choices(), m, &mounts)).ok_or(Trouble::Missing)?;
        apps::open(Kind::Files, folder.parent().ok_or(Trouble::Missing)?, chosen.as_deref())
    })
    .await
}

/// What a download came to.
#[derive(Serialize)]
struct Saved {
    /// The folder's name, for the message.
    folder: String,
    /// The names the items were given there.
    names: Vec<String>,
    /// Google documents that were left out.
    online: usize,
}

/// Copies files and folders to the desktop, or to a folder the person picks. `None` means they
/// closed the folder list. The page can never name a folder itself.
#[tauri::command]
async fn download(app: AppHandle, drive: String, paths: Vec<String>, choose: bool) -> Result<Option<Saved>, Trouble> {
    away(move || {
        let state = app.state::<App>();
        let mount = state.mount(&drive)?;
        let to = if choose {
            let Some(to) = chooser::pick_folder("Download to")? else { return Ok(None) };
            to
        } else {
            let to = app.path().desktop_dir().unwrap_or_else(|_| Path::new(&Folders::from_env().home).join("Desktop"));
            std::fs::create_dir_all(&to)?;
            to
        };
        let _busy = Busy::new(&state);
        let real = std::fs::canonicalize(&to)?;
        if lock(&state.mounts).iter().any(|m| real.starts_with(&m.path)) {
            return Err(Trouble::InCloud);
        }
        if !is_connected(&mount.path) {
            return Err(Trouble::Disconnected);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let keys: Vec<_> = paths.iter().map(|p| (drive.clone(), p.clone())).collect();
        {
            let mut opening = lock(&state.opening);
            if keys.iter().any(|k| opening.contains_key(k)) {
                return Err(Trouble::Other("It is already downloading".into()));
            }
            // Stopping any of them stops the whole download.
            opening.extend(keys.iter().map(|k| (k.clone(), stop.clone())));
        }
        let done = save_all(&app, &mount, &paths, &to, &stop);
        lock(&state.opening).retain(|k, _| !keys.contains(k));
        let (names, online) = done?;
        let folder = to.file_name().map_or_else(|| "/".into(), |n| n.to_string_lossy().into_owned());
        Ok(Some(Saved { folder, names, online }))
    })
    .await
}

fn save_all(app: &AppHandle, mount: &Mount, paths: &[String], to: &Path, stop: &AtomicBool) -> Result<(Vec<String>, usize), Trouble> {
    let look = |p: &String| save::Item::look(files::within(&mount.path, p)?, p.clone(), stop);
    let items = paths.iter().map(look).collect::<Result<Vec<_>, _>>()?;
    let missing = items.iter().map(|i| i.missing(&mount.buffered(&i.path))).sum();
    save::check_room(to, items.iter().map(save::Item::size).sum(), &mount.buffered(""), missing)?;
    let mut names = vec![];
    for i in items.iter().filter(|i| !i.is_only_online()) {
        names.push(i.save(to, stop, |percent| {
            let _ = app.emit("downloading", Downloading { drive: mount.id.clone(), path: i.path.clone(), percent });
        })?);
    }
    Ok((names, items.iter().map(|i| i.online).sum()))
}

#[tauri::command]
async fn rename_item(app: AppHandle, drive: String, path: String, name: String) -> Result<(), Trouble> {
    away(move || {
        let state = app.state::<App>();
        let _busy = Busy::new(&state);
        let mount = state.own(&drive)?;
        change::rename(&mount.path, &path, &name, || is_connected(&mount.path))?;
        // If the background program is off, there is nobody to tell, and the new name has no choice.
        let to = path.rfind('/').map_or_else(|| name.clone(), |i| format!("{}/{name}", &path[..i]));
        let _ = ask(&Question::Renamed { drive, from: path, to });
        Ok(())
    })
    .await
}

/// Deletes one item. The page asks the person first.
#[tauri::command]
async fn delete_item(app: AppHandle, drive: String, path: String) -> Result<(), Trouble> {
    away(move || {
        let state = app.state::<App>();
        let _busy = Busy::new(&state);
        let mount = state.own(&drive)?;
        change::delete(&mount.path, &path, || is_connected(&mount.path), || google::shortcut_in(&mount, &path))?;
        // Without the background program, the next one finds the file gone and bins an unchanged copy.
        let _ = ask(&Question::Deleted { drive, path });
        Ok(())
    })
    .await
}

#[tauri::command]
fn stop_opening(state: State<App>, drive: String, path: String) {
    if let Some(stop) = lock(&state.opening).get(&(drive, path)) {
        stop.store(true, Ordering::Relaxed);
    }
}

#[tauri::command]
async fn installed_apps() -> Result<apps::Installed, Trouble> {
    away(|| Ok(apps::installed())).await
}

/// Opens a folder in the file explorer or a terminal. For a file, that is the folder it is in.
#[tauri::command]
async fn open_outside(app: AppHandle, drive: String, path: String, kind: Kind, chosen: Option<String>) -> Result<(), Trouble> {
    away(move || {
        let state = app.state::<App>();
        let mount = state.mount(&drive)?;
        let at = files::within(&mount.path, &path)?;
        // Starting an app in a folder can hang on a dead mount, just as listing it can.
        files::in_time(&state.waiting_on(&drive), LISTING, move || {
            if !is_connected(&mount.path) {
                return Err(Trouble::Disconnected);
            }
            let folder = if std::fs::metadata(&at)?.is_dir() { &at } else { at.parent().ok_or(Trouble::Missing)? };
            apps::open(kind, folder, chosen.as_deref())
        })
    })
    .await
}

/// Cancelled in the panel. What is being downloaded may be a folder with the file inside it.
fn stop_downloads(state: &App, files: &[(String, String)]) {
    for ((drive, path), stop) in lock(&state.opening).iter() {
        if files.iter().any(|(d, p)| d == drive && is_in(p, path)) {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

/// Starts telling the page about uploads. The page calls this once it is listening.
#[tauri::command]
fn follow_uploads(app: AppHandle) {
    let page = app.state::<App>().page.fetch_add(1, Ordering::SeqCst) + 1;
    thread::spawn(move || {
        let state = app.state::<App>();
        let at = link::socket_in(Path::new(&Folders::from_env().runtime));
        let current = || state.page.load(Ordering::SeqCst) == page;
        while current() {
            let why = link::follow(&at, current, |message| {
                if let Message::StopDownloads { files } = &message {
                    stop_downloads(&state, files);
                    return;
                }
                let checks = match message {
                    Message::Checked { .. } => state.checks.fetch_add(1, Ordering::SeqCst) + 1,
                    _ => state.checks.load(Ordering::SeqCst),
                };
                let _ = app.emit("link", Link::Message { message, checks });
            });
            if current() {
                let _ = app.emit("link", Link::Lost { why });
                thread::sleep(RECONNECT);
            }
        }
    });
}

#[derive(Serialize)]
struct Background {
    installed: bool,
    /// Starts at sign-in.
    on: bool,
    running: bool,
}

#[tauri::command]
async fn background() -> Result<Background, Trouble> {
    away(|| {
        let ask = |question: &str| -> std::io::Result<String> {
            let out = Command::new("systemctl").args(["--user", question, SERVICE]).output()?;
            Ok(String::from_utf8_lossy(&out.stdout).trim().into())
        };
        let enabled = ask("is-enabled")?;
        // It says nothing at all when systemd can't be asked.
        Ok(Background { installed: !matches!(&*enabled, "" | "not-found"), on: enabled == "enabled", running: ask("is-active")? == "active" })
    })
    .await
}

/// Turns SKDrive's background program on or off, now and at sign-in. The drives have services of
/// their own, which this never touches.
#[tauri::command]
async fn set_background(on: bool) -> Result<(), Trouble> {
    away(move || {
        let out = Command::new("systemctl").args(["--user", if on { "enable" } else { "disable" }, "--now", SERVICE]).output()?;
        if out.status.success() { Ok(()) } else { Err(Trouble::Other(String::from_utf8_lossy(&out.stderr).trim().into())) }
    })
    .await
}

/// Only ever run because someone pressed the button (rule 5 of the link's design).
#[tauri::command]
async fn start_background() -> Result<(), Trouble> {
    away(|| {
        let out = Command::new("systemctl").args(["--user", "start", SERVICE]).output()?;
        if out.status.success() {
            return Ok(());
        }
        // systemctl's code for a unit that doesn't exist.
        Err(if out.status.code() == Some(5) { Trouble::Missing } else { Trouble::Other(String::from_utf8_lossy(&out.stderr).trim().into()) })
    })
    .await
}

/// Stops downloads, so they can clear away their unfinished copies, and lets a rename or delete finish.
fn close_tidily(window: Window) {
    let _ = window.hide();
    thread::spawn(move || {
        let state = window.state::<App>();
        let end = Instant::now() + CLOSING;
        while state.is_busy() && Instant::now() < end {
            // Again each time, because one may only just have started.
            lock(&state.opening).values().for_each(|stop| stop.store(true, Ordering::Relaxed));
            thread::sleep(Duration::from_millis(50));
        }
        let _ = window.destroy();
    });
}

fn main() {
    let Some(_only) = instance::claim() else { return };
    tauri::Builder::default()
        .manage(App::default())
        .invoke_handler(tauri::generate_handler![drives, list, on_google, open_file, stop_opening, download, rename_item, delete_item, installed_apps, open_outside, follow_uploads, background, set_background, start_background, choose, choose_for_new_files, measure, open_kept_folder])
        .setup(|app| {
            instance::ready(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.state::<App>().is_busy() {
                    api.prevent_close();
                    close_tidily(window.clone());
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("the SKDrive window could not start");
}
