//! Prints what the engine sees, every 2 seconds: `cargo run --example watch -- STATE_FILE [TEXT]`
//! With TEXT, only files whose path contains it are printed.
use skdrive_engine::{
    engine::Engine,
    mounts::{discover, is_connected, Folders},
    progress,
};
use std::{collections::BTreeMap, env, error::Error, path::Path, thread, time::Duration};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args().skip(1);
    let state = args.next().ok_or("give a file to keep the state in")?;
    let filter = args.next().unwrap_or_default();
    let folders = Folders::from_env();
    let found = discover(&Path::new(&folders.home).join(".config/systemd/user"), &folders)?;
    for p in &found.problems {
        println!("can't use {}: {}", p.service, p.reason);
    }
    for m in &found.mounts {
        println!("mount {} connected={}", m.id, is_connected(&m.path));
    }
    let (mut engine, damaged) = Engine::open(state.into())?;
    if let Some(d) = damaged {
        println!("saved state was damaged and moved to {}", d.display());
    }
    let mut last = BTreeMap::new();
    loop {
        for m in &found.mounts {
            match engine.poll(m) {
                Ok(u) => {
                    for (path, e) in u.files.iter().filter(|(p, _)| p.contains(&filter)) {
                        let now = (e.state, e.size);
                        if last.insert((m.id.clone(), path.clone()), now) != Some(now) {
                            println!("{}: {:?} {} bytes: {path}", m.id, e.state, e.size);
                        }
                    }
                    let live = m.socket.as_deref().map(|s| progress::of(&u.files, s)).unwrap_or_default();
                    for (path, p) in live.iter().filter(|(p, _)| p.contains(&filter)) {
                        println!("{}: {p:?}: {path}", m.id);
                    }
                    for f in u.finished.iter().filter(|f| f.path.contains(&filter)) {
                        println!("{}: FINISHED {:?} {} bytes: {}", f.mount, f.outcome, f.size, f.path);
                    }
                }
                Err(e) => println!("{}: {e}", m.id),
            }
        }
        thread::sleep(Duration::from_secs(2));
    }
}
