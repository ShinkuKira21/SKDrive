//! The SKDrive window. What it does is described in docs/feats/interface/design-interface.md,
//! and where the upload states come from in docs/feats/upload-status/design-window-link.md.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod apps;
mod chooser;
mod files;
mod instance;

use apps::Kind;
use files::{Item, Trouble};
use serde::{Deserialize, Serialize};
use skdrive_engine::{
    link::{self, Lost, Message},
    mounts::{discover, is_connected, Folders, Mount, Problem},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex, MutexGuard,
    },
    thread,
    time::Duration,
};
use tauri::{async_runtime::spawn_blocking, AppHandle, Emitter, Manager, State};

const LISTING: Duration = Duration::from_secs(30);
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
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl App {
    fn mount(&self, drive: &str) -> Result<Mount, Trouble> {
        lock(&self.mounts).iter().find(|m| m.id == drive).cloned().ok_or(Trouble::Disconnected)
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
            .map(|m| Drive { id: m.id.clone(), label: m.label.clone(), connected: is_connected(&m.path) })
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
        let items = files::in_time(&state.waiting_on(&drive), LISTING, move || {
            files::list(&folder, || is_connected(&mount.path))
        })?;
        Ok(Listing { items, checks: state.checks.load(Ordering::SeqCst) })
    })
    .await
}

/// rclone keeps `<cache>/vfsMeta/<remote>/…` for records and `<cache>/vfs/<remote>/…` for contents.
fn buffered(meta_root: &Path, path: &str) -> PathBuf {
    let mut swapped = false;
    let parts: Vec<_> = meta_root.components().collect();
    let last = parts.iter().rposition(|c| c.as_os_str() == "vfsMeta");
    let root: PathBuf = parts
        .iter()
        .enumerate()
        .map(|(i, c)| {
            if Some(i) == last {
                swapped = true;
                "vfs".as_ref()
            } else {
                c.as_os_str()
            }
        })
        .collect();
    debug_assert!(swapped, "a mount's records are always under vfsMeta");
    root.join(path)
}

#[tauri::command]
async fn open_file(app: AppHandle, drive: String, path: String, with: With) -> Result<(), Trouble> {
    away(move || {
        let state = app.state::<App>();
        let mount = state.mount(&drive)?;
        if !is_connected(&mount.path) {
            return Err(Trouble::Disconnected);
        }
        let file = files::within(&mount.path, &path)?;
        if with == With::Code && file.is_dir() {
            return files::open_in_code(&file);
        }
        let key = (drive.clone(), path.clone());
        let stop = Arc::new(AtomicBool::new(false));
        if lock(&state.opening).contains_key(&key) {
            return Ok(());
        }
        lock(&state.opening).insert(key.clone(), stop.clone());
        let got = files::download(&file, &buffered(&mount.meta_root, &path), &stop, |percent| {
            let _ = app.emit("downloading", Downloading { drive: drive.clone(), path: path.clone(), percent });
        });
        lock(&state.opening).remove(&key);
        got?;
        match with {
            With::Default => match files::open_in_app(&file) {
                // No app knows this kind of file, so ask which one to use.
                Err(Trouble::NoApp) => chooser::show(&file),
                done => done,
            },
            With::Chooser => chooser::show(&file),
            With::Code => files::open_in_code(&file),
        }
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

fn main() {
    let Some(_only) = instance::claim() else { return };
    tauri::Builder::default()
        .manage(App::default())
        .invoke_handler(tauri::generate_handler![drives, list, open_file, stop_opening, installed_apps, open_outside, follow_uploads, start_background])
        .setup(|app| {
            instance::ready(app.handle().clone());
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("the SKDrive window could not start");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_rclones_own_copy() {
        let at = buffered(Path::new("/c/vfsMeta/gdrive/Sub"), "a/b.txt");
        assert_eq!(at, Path::new("/c/vfs/gdrive/Sub/a/b.txt"));
        assert_eq!(buffered(Path::new("/vfsMeta/vfsMeta/r"), "f"), Path::new("/vfsMeta/vfs/r/f"));
    }
}
