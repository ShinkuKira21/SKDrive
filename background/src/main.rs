//! Runs in the background from sign-in. Watches the Google Drive mounts and shows uploads as
//! notifications and in the tray. It only reads: it never changes a mount or a user's file.
//!
//! The behaviour is described in docs/feats/upload-status/design-notifications.md.
mod batch;
mod notify;
mod tray;

use batch::{size, Batch, Text};
use notify::{Desktop, Event, Shown};
use serde::{Deserialize, Serialize};
use skdrive_engine::{
    engine::Engine,
    mounts::{discover, is_connected, Folders, Found},
    tracker::Outcome,
};
use std::{
    collections::HashMap,
    env,
    error::Error,
    fs, io,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::mpsc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tray::View;

/// Shorter than the 5 seconds rclone waits before uploading, so a small file is seen waiting.
const EVERY: Duration = Duration::from_secs(3);
const LOOK_FOR_MOUNTS: Duration = Duration::from_secs(60);
/// A shorter batch than this gets no progress notification.
const SHORT_BATCH: u64 = 10;
const TROUBLE: Duration = Duration::from_secs(30);
const LISTED: usize = 10;

/// What is kept across a restart.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct Saved {
    batch: Batch,
    progress: Option<Shown>,
}

impl Saved {
    fn load(path: &Path) -> io::Result<Self> {
        let bytes = match fs::read(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            read => read?,
        };
        serde_json::from_slice(&bytes).or_else(|e| {
            // Files still waiting join a new batch by themselves.
            let aside = path.with_extension(format!("damaged-{}", now()));
            eprintln!("the saved batch was damaged ({e}) and moved to {}", aside.display());
            fs::rename(path, aside)?;
            Ok(Self::default())
        })
    }

    /// A forced shutdown leaves either the old file or the new one, never half of it.
    fn save(&self, path: &Path) -> io::Result<()> {
        let tmp = path.with_extension("tmp");
        let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        f.write_all(&serde_json::to_vec(self)?)?;
        f.sync_all()?;
        fs::rename(&tmp, path)?;
        fs::File::open(path.parent().unwrap_or(Path::new(".")))?.sync_all()
    }
}

/// Prints an error once, not every 3 seconds.
#[derive(Default)]
struct Log(HashMap<String, String>);

impl Log {
    fn note<T, E: std::fmt::Display>(&mut self, what: &str, result: Result<T, E>) -> Option<T> {
        match result {
            Ok(t) => {
                self.0.remove(what);
                Some(t)
            }
            Err(e) => {
                let e = e.to_string();
                if self.0.get(what) != Some(&e) {
                    eprintln!("{what}: {e}");
                    self.0.insert(what.into(), e);
                }
                None
            }
        }
    }
}

struct Trouble {
    since: Instant,
    told: bool,
}

struct App {
    engine: Engine,
    saved: Saved,
    saved_at: PathBuf,
    unsaved: bool,
    desktop: Desktop,
    found: Found,
    /// Mounts that can't be checked.
    trouble: HashMap<String, Trouble>,
    last_text: Option<Text>,
    log: Log,
}

impl App {
    fn look(&mut self) {
        let at = now();
        for m in &self.found.mounts {
            let polled = self.engine.poll(m);
            if let Some(u) = self.log.note(&format!("can't check {}", m.id), polled) {
                self.unsaved |= self.saved.batch.update(&m.id, &u.files, &u.finished, Instant::now(), at);
                if is_connected(&m.path) {
                    self.trouble.remove(&m.id);
                    continue;
                }
            }
            self.trouble.entry(m.id.clone()).or_insert(Trouble { since: Instant::now(), told: false });
        }
    }

    fn tell(&mut self) {
        let batch = &self.saved.batch;
        for (mount, t) in &mut self.trouble {
            if !t.told && t.since.elapsed() >= TROUBLE && batch.waits_on(mount) {
                let text = Text {
                    title: "Can't check uploads".into(),
                    body: "Keep the originals until SKDrive can check again.".into(),
                };
                let sent = self.desktop.announce(&text, "dialog-warning-symbolic");
                t.told = self.log.note("can't show a warning", sent).is_some();
            }
        }

        if batch.is_finished() {
            let counts = batch.counts();
            let icon = if counts.unconfirmed == 0 { "object-select-symbolic" } else { "dialog-warning-symbolic" };
            // Until the desktop has taken it, the batch is kept and this is tried again.
            let sent = self.desktop.announce(&counts.finished(), icon);
            if self.log.note("can't show a notification", sent).is_some() {
                self.close_progress();
                self.saved = Saved::default();
                self.unsaved = true;
            }
        } else if !batch.is_empty() && !batch.hidden && now().saturating_sub(batch.started) >= SHORT_BATCH {
            let text = batch.counts().progress();
            if self.last_text.as_ref() != Some(&text) {
                let shown = self.desktop.progress(&text, self.saved.progress.as_ref());
                if let Some(shown) = self.log.note("can't show progress", shown) {
                    self.unsaved |= self.saved.progress.as_ref() != Some(&shown);
                    self.saved.progress = Some(shown);
                    self.last_text = Some(text);
                }
            }
        }
    }

    fn close_progress(&mut self) {
        self.last_text = None;
        if let Some(shown) = self.saved.progress.take() {
            self.unsaved = true;
            let closed = self.desktop.close(&shown);
            self.log.note("can't close a notification", closed);
        }
    }

    fn dismissed(&mut self, id: u32) {
        if self.saved.progress.as_ref().is_some_and(|p| p.is(id)) {
            self.saved.progress = None;
            self.saved.batch.hidden = true;
            self.unsaved = true;
        }
    }

    fn save(&mut self) {
        if self.unsaved {
            let done = self.saved.save(&self.saved_at);
            self.unsaved = self.log.note("can't save the batch", done).is_none();
        }
    }

    fn look_for_mounts(&mut self, folders: &Folders) {
        let units = Path::new(&folders.home).join(".config/systemd/user");
        let Some(found) = self.log.note("can't look for mounts", discover(&units, folders)) else { return };
        for p in &found.problems {
            self.log.note::<(), _>(&format!("can't use {}", p.service), Err(&p.reason));
        }
        let known = |id: &str| {
            found.mounts.iter().any(|m| m.id == id)
                || found.problems.iter().any(|p| p.service == format!("gdrive-{id}.service"))
        };
        self.unsaved |= self.saved.batch.forget_other_mounts(known);
        self.trouble.retain(|id, _| known(id));
        self.found = found;
    }

    fn view(&self) -> View {
        let counts = self.saved.batch.counts();
        let mut waiting: Vec<_> = self.saved.batch.waiting().collect();
        let uploading = !waiting.is_empty();
        let more = waiting.len().saturating_sub(LISTED);
        waiting.truncate(LISTED);
        let mut waiting: Vec<_> = waiting
            .into_iter()
            .map(|(path, n)| if n == 0 { name(path) } else { format!("{} ({})", name(path), size(n)) })
            .collect();
        if more > 0 {
            waiting.push(format!("and {more} more"));
        }
        let status = match (uploading, counts.files) {
            (false, _) if self.found.mounts.is_empty() => "No Google Drive found".into(),
            (false, _) => "Nothing is uploading".into(),
            (true, 1) => "Uploading: 1 file".into(),
            (true, n) => format!("Uploading: {} of {n} files", counts.on_google),
        };
        let recent = self.engine.history().take(LISTED).map(|f| {
            let outcome = match f.outcome {
                Outcome::OnGoogle => "On Google",
                Outcome::Unconfirmed => "Not confirmed",
            };
            format!("{}: {outcome}", name(&f.path))
        });
        let troubled = self.found.mounts.iter().filter(|m| self.trouble.contains_key(&m.id));
        let problems = troubled
            .map(|m| {
                let why = if is_connected(&m.path) { "can't be checked" } else { "is disconnected" };
                format!("{} {why}", m.label)
            })
            .chain(self.found.problems.iter().map(|p| format!("Can't use {}: {}", p.service, p.reason)));
        View { uploading, status, waiting, recent: recent.collect(), problems: problems.collect() }
    }
}

/// The file's name, short enough for a menu.
fn name(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    if name.chars().count() <= 40 {
        return name.into();
    }
    // Keep the end, because that is where the kind of file is.
    let end: Vec<_> = name.chars().rev().take(12).collect();
    name.chars().take(27).chain(['…']).chain(end.into_iter().rev()).collect()
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn state_dir(home: &str) -> PathBuf {
    let base = env::var_os("XDG_STATE_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    base.unwrap_or_else(|| Path::new(home).join(".local/state")).join("skdrive")
}

fn run() -> Result<(), Box<dyn Error>> {
    let folders = Folders::from_env();
    if folders.home.is_empty() {
        return Err("HOME is not set".into());
    }
    let dir = state_dir(&folders.home);
    fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    // Two copies would overwrite each other's record of what has been announced. Held until exit.
    let lock = fs::OpenOptions::new().write(true).create(true).truncate(false).open(dir.join("lock"))?;
    if let Err(e) = lock.try_lock() {
        return Err(format!("SKDrive is already running ({e})").into());
    }

    let (engine, damaged) = Engine::open(dir.join("uploads.json"))?;
    if let Some(d) = damaged {
        eprintln!("the record of earlier uploads was damaged and moved to {}", d.display());
    }
    let saved_at = dir.join("batch.json");
    let (events, inbox) = mpsc::channel();
    let mut app = App {
        engine,
        saved: Saved::load(&saved_at)?,
        saved_at,
        unsaved: false,
        desktop: Desktop::connect(events.clone())?,
        found: Found::default(),
        trouble: HashMap::new(),
        last_text: None,
        log: Log::default(),
    };
    app.look_for_mounts(&folders);
    let mut looked = Instant::now();
    let mut view = app.view();
    let icon = tray::start(view.clone(), events);
    let icon = app.log.note("no tray icon", icon);

    loop {
        if looked.elapsed() >= LOOK_FOR_MOUNTS {
            app.look_for_mounts(&folders);
            looked = Instant::now();
        }
        app.look();
        // Saved before telling, so being killed here can repeat a notification but not lose one.
        app.save();
        app.tell();
        app.save();
        let new = app.view();
        if let Some(icon) = icon.as_ref().filter(|_| new != view) {
            icon.update(|t| t.show(new.clone()));
            view = new;
        }

        let next = Instant::now() + EVERY;
        while let Ok(event) = inbox.recv_timeout(next.saturating_duration_since(Instant::now())) {
            match event {
                Event::Dismissed(id) => app.dismissed(id),
                Event::Lost => return Err("the desktop session ended".into()),
                Event::Quit => {
                    app.close_progress();
                    app.save();
                    if let Some(icon) = icon {
                        icon.shutdown().wait();
                    }
                    return Ok(());
                }
            }
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
