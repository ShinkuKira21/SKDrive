//! Stands in for the background program when trying the window out: scans every 3 seconds and
//! tells any window what it sees. It shows no notifications.
//! `cargo run --example link -- STATE_FILE`. Never give it the real program's state file.
use skdrive_engine::{
    engine::Engine,
    link::{socket_in, Server},
    mounts::{discover, is_connected, Folders},
    progress,
};
use std::{env, error::Error, path::Path, thread, time::Duration};

fn main() -> Result<(), Box<dyn Error>> {
    let state = env::args().nth(1).ok_or("give a file to keep the state in")?;
    let folders = Folders::from_env();
    let units = Path::new(&folders.home).join(".config/systemd/user");
    let (mut engine, _) = Engine::open(state.into())?;
    let link = Server::open(&socket_in(Path::new(&folders.runtime)))?;
    loop {
        let found = discover(&units, &folders)?;
        let seen: Vec<_> = found.mounts.iter().map(|m| (m, engine.poll(m).ok().filter(|_| is_connected(&m.path)))).collect();
        let look = seen.iter().map(|(m, u)| {
            let live = |u: &skdrive_engine::engine::Update| m.socket.as_deref().map(|s| progress::of(&u.files, s)).unwrap_or_default();
            (m.id.as_str(), u.as_ref().map(|u| (&u.files, live(u))))
        });
        link.show(look.collect(), engine.history());
        thread::sleep(Duration::from_secs(3));
    }
}
