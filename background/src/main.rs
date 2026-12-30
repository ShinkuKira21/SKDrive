//! Runs in the background from sign-in. Watches the Google Drive mounts and shows uploads as
//! notifications. That part only reads: it never changes a mount or a user's file.
//! It stops downloads and takes back uploads when the panel asks, as docs/feats/upload-status/design-cancel.md says.
//! It also keeps copies of files on this PC, as docs/feats/keep-choices/design-keep-choices.md says.
//!
//! The notifications are described in docs/feats/upload-status/design-notifications.md.
mod batch;
mod cancel;
mod notify;
mod tray;
mod window;

use batch::{Batch, Text};
use cancel::Cancels;
use notify::{Desktop, Event, Shown};
use serde::{Deserialize, Serialize};
use signal_hook::{consts::SIGTERM, iterator::Signals};
use skdrive_engine::{
    ask::{self, Answer, Question},
    downloads::Downloads,
    engine::Engine,
    here::Checker,
    keep::{self, Keeper, Note},
    link::{socket_in, Server},
    mounts::{discover, is_connected, Folders, Found, Mount},
    progress,
    tracker::Outcome,
};
use std::{
    collections::HashMap,
    error::Error,
    fs, io,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{mpsc, Arc},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Shorter than the 5 seconds rclone waits before uploading, so a small file is seen waiting.
const EVERY: Duration = Duration::from_secs(3);
/// Between scans, for the icon only.
const GLANCE: Duration = Duration::from_secs(1);
const LOOK_FOR_MOUNTS: Duration = Duration::from_secs(60);
/// A shorter batch than this gets no progress notification.
const SHORT_BATCH: u64 = 10;
const TROUBLE: Duration = Duration::from_secs(30);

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
    /// Tells SKDrive's window what was seen. Notifications don't depend on it.
    link: Option<Server>,
    /// Whether finished files are still in their drives.
    checker: Checker,
    downloads: Downloads,
    keeper: Arc<Keeper>,
    cancels: Arc<Cancels>,
    log: Log,
}

/// What to say about a kept copy.
fn about(note: &Note) -> Text {
    let (title, body) = match note {
        Note::BothChanged { name, copy } => ("Changed in two places", format!("{name} was changed here and on Google. Google's keeps its name, and yours is beside it as {copy}.")),
        Note::SentAgain { name } => ("Put back on Google", format!("{name} was deleted on Google after you changed it here, so your version was uploaded again.")),
        Note::NoRoom { name } => ("Not kept on this PC", format!("There isn't enough room to keep {name}. It is still on Google.")),
    };
    Text { title: title.into(), body }
}

impl App {
    fn look(&mut self) {
        let at = now();
        let mut seen = vec![];
        for m in &self.found.mounts {
            let polled = self.engine.poll(m);
            if let Some(mut u) = self.log.note(&format!("can't check {}", m.id), polled) {
                // Seen gone before the news of it arrived.
                u.finished.retain(|f| f.outcome == Outcome::OnGoogle || !self.cancels.is_leaving(&m.id, &f.path));
                let saw = self.keeper.saw(m, &u.files, !u.finished.is_empty());
                self.log.note("can't save the storage choices", saw);
                self.unsaved |= self.saved.batch.update(&m.id, &u.files, &u.finished, Instant::now(), at);
                if is_connected(&m.path) {
                    self.trouble.remove(&m.id);
                    let live = m.socket.as_deref().map(|s| progress::of(&u.files, s)).unwrap_or_default();
                    self.downloads.update(m, &u.files, &live, at);
                    seen.push((m.id.as_str(), Some((u.files, live))));
                    continue;
                }
            }
            seen.push((m.id.as_str(), None));
            self.trouble.entry(m.id.clone()).or_insert(Trouble { since: Instant::now(), told: false });
        }
        if let Some(link) = &self.link {
            let (place, mut drives) = self.keeper.view();
            drives.retain(|id, _| self.found.mounts.iter().any(|m| m.id == *id));
            link.show_kept(place, drives);
            link.show_downloaded(self.downloads.ended());
            let look = seen.iter().map(|(id, s)| (*id, s.as_ref().map(|(files, live)| (files, live.clone()))));
            let refused = self.found.problems.iter().map(|p| (p.id(), None));
            let read = |m: &&Mount| seen.iter().any(|(id, s)| *id == m.id && s.is_some());
            let connected: Vec<_> = self.found.mounts.iter().filter(read).map(|m| (m.id.as_str(), m.path.as_path())).collect();
            link.show(look.chain(refused).collect(), self.checker.check(&connected, self.engine.history()));
        }
    }

    fn clear(&mut self, until: u64) {
        self.downloads.clear(until);
        let cleared = self.engine.clear(until);
        self.log.note("can't clear the list", cleared);
    }

    fn taken_back(&mut self, drive: &str, path: &str, saved: io::Result<PathBuf>) {
        let name = path.rsplit('/').next().unwrap_or(path);
        let (title, body, icon) = match saved {
            Ok(at) => {
                let forgotten = self.engine.forget(drive, path);
                self.log.note("can't forget a cancelled upload", forgotten);
                self.saved.batch.forget(drive, path);
                if self.saved.batch.is_empty() {
                    self.close_progress();
                    self.saved = Saved::default();
                }
                self.unsaved = true;
                ("Upload cancelled", format!("{name} is not on Google. It was moved to {} on this PC.", at.display()), "dialog-information-symbolic")
            }
            Err(e) => ("Upload not cancelled", format!("{name} is still in the drive. {e}"), "dialog-warning-symbolic"),
        };
        self.cancels.over(drive, path);
        let sent = self.desktop.announce(&Text { title: title.into(), body }, icon);
        self.log.note("can't show a notification", sent);
    }

    /// Only while holding the lock, because it replaces a socket left by an earlier run.
    fn open_link(&mut self, folders: &Folders) {
        if self.link.is_none() && !folders.runtime.is_empty() {
            let opened = Server::open(&socket_in(Path::new(&folders.runtime)));
            self.link = self.log.note("can't tell the window about uploads", opened);
        }
    }

    fn is_moving(&self) -> bool {
        self.found.mounts.iter().filter_map(|m| m.socket.as_deref()).any(progress::is_moving)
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
                || found.problems.iter().any(|p| p.id() == id)
        };
        self.unsaved |= self.saved.batch.forget_other_mounts(known);
        self.trouble.retain(|id, _| known(id));
        self.keeper.set_mounts(&found.mounts);
        self.found = found;
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn run() -> Result<(), Box<dyn Error>> {
    let folders = Folders::from_env();
    if folders.home.is_empty() {
        return Err("HOME is not set".into());
    }
    let dir = folders.state();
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
    let (keeper, damaged) = Keeper::open(keep::choices_in(&dir))?;
    if let Some(d) = damaged {
        eprintln!("the storage choices were damaged and moved to {}. No copy is cleared because of it", d.display());
    }
    let keeper = Arc::new(keeper);
    let saved_at = dir.join("batch.json");
    let (events, inbox) = mpsc::channel();
    let cancels = Arc::new(Cancels::new(&folders, dir.clone(), events.clone()));
    // Stopped by systemd, for example when it is turned off in Settings.
    let (mut stops, stop) = (Signals::new([SIGTERM])?, events.clone());
    thread::spawn(move || stops.forever().for_each(|_| drop(stop.send(Event::Stop))));
    let mut app = App {
        engine,
        saved: Saved::load(&saved_at)?,
        saved_at,
        unsaved: false,
        desktop: Desktop::connect(events.clone())?,
        found: Found::default(),
        trouble: HashMap::new(),
        last_text: None,
        link: None,
        checker: Checker::default(),
        downloads: Downloads::default(),
        keeper: keeper.clone(),
        cancels: cancels.clone(),
        log: Log::default(),
    };
    app.open_link(&folders);
    app.look_for_mounts(&folders);
    if !folders.runtime.is_empty() {
        let (k, tell) = (keeper.clone(), events.clone());
        let served = ask::serve(&ask::socket_in(Path::new(&folders.runtime)), move |q| match q {
            Question::ClearEnded { until } => match tell.send(Event::Clear(until)) {
                Ok(()) => Answer::Done { before: vec![] },
                Err(e) => Answer::Failed { why: e.to_string() },
            },
            q @ (Question::Readers { .. } | Question::StopReading { .. } | Question::CancelUpload { .. }) => cancels.answer(q, &k),
            q => k.answer(q),
        });
        app.log.note("the window can't change storage choices", served);
    }
    let (k, tell) = (keeper.clone(), events.clone());
    // Downloads can take hours, so they never hold up the scans.
    thread::spawn(move || k.run(|note| drop(tell.send(Event::Kept(note)))));
    let tray = tray::start(events, move || keeper.unsent());
    let mut looked = Instant::now();

    loop {
        if looked.elapsed() >= LOOK_FOR_MOUNTS {
            app.look_for_mounts(&folders);
            app.open_link(&folders);
            looked = Instant::now();
        }
        app.look();
        // Saved before telling, so being killed here can repeat a notification but not lose one.
        app.save();
        app.tell();
        app.save();
        let batch = &app.saved.batch;
        let waiting = !batch.is_empty() && !batch.is_finished();
        tray.show_busy(waiting || app.is_moving());

        let next = Instant::now() + EVERY;
        loop {
            let left = next.saturating_duration_since(Instant::now());
            let Ok(event) = inbox.recv_timeout(left.min(GLANCE)) else {
                if Instant::now() >= next {
                    break;
                }
                tray.show_busy(waiting || app.is_moving());
                continue;
            };
            match event {
                Event::Dismissed(id) => app.dismissed(id),
                Event::Open => window::open(),
                Event::Clear(until) => {
                    app.clear(until);
                    // Looks again now, which shows the emptier list.
                    break;
                }
                Event::StopDownloads(files) => {
                    if let Some(link) = &app.link {
                        link.stop_downloads(files);
                    }
                }
                Event::TakenBack { drive, path, saved } => {
                    app.taken_back(&drive, &path, saved);
                    break;
                }
                Event::Kept(note) => {
                    let sent = app.desktop.announce(&about(&note), "dialog-information-symbolic");
                    app.log.note("can't show a notification", sent);
                }
                Event::Exit | Event::Stop => {
                    if matches!(event, Event::Exit) {
                        app.desktop.close_window();
                    }
                    // Left there, it would never change again.
                    app.close_progress();
                    app.save();
                    return Ok(());
                }
                Event::Lost => return Err("the desktop session ended".into()),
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
