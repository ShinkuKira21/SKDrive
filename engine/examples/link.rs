//! Stands in for the background program when trying the window out: scans every 3 seconds and
//! tells any window what it sees. It shows no notifications. It looks after the storage choices too.
//! `cargo run --example link -- STATE_FILE`. Never give it the real program's state file.
use skdrive_engine::{
    ask,
    downloads::Downloads,
    engine::Engine,
    here::Checker,
    keep::{choices_in, Keeper},
    link::{socket_in, Server},
    mounts::{discover, is_connected, Folders},
    progress,
};
use std::{env, error::Error, path::Path, sync::Arc, thread, time::{Duration, SystemTime, UNIX_EPOCH}};

fn main() -> Result<(), Box<dyn Error>> {
    let state = env::args().nth(1).ok_or("give a file to keep the state in")?;
    let folders = Folders::from_env();
    let units = Path::new(&folders.home).join(".config/systemd/user");
    let (mut engine, _) = Engine::open(state.into())?;
    let (mut checker, mut downloads) = (Checker::default(), Downloads::default());
    let link = Server::open(&socket_in(Path::new(&folders.runtime)))?;
    std::fs::create_dir_all(folders.state())?;
    let keeper = Arc::new(Keeper::open(choices_in(&folders.state()))?.0);
    let k = keeper.clone();
    ask::serve(&ask::socket_in(Path::new(&folders.runtime)), move |q| k.answer(q))?;
    let k = keeper.clone();
    thread::spawn(move || k.run(|note| println!("{note:?}")));
    loop {
        let found = discover(&units, &folders)?;
        let seen: Vec<_> = found.mounts.iter().map(|m| (m, engine.poll(m).ok().filter(|_| is_connected(&m.path)))).collect();
        keeper.set_mounts(&found.mounts);
        for (m, u) in seen.iter().filter_map(|(m, u)| Some((m, u.as_ref()?))) {
            keeper.saw(m, &u.files, !u.finished.is_empty())?;
        }
        let (place, drives) = keeper.view();
        link.show_kept(place, drives);
        let look = seen.iter().map(|(m, u)| {
            let u = u.as_ref().map(|u| (&u.files, m.socket.as_deref().map(|s| progress::of(&u.files, s)).unwrap_or_default()));
            if let Some((files, live)) = &u {
                let at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
                downloads.update(m, files, live, at);
            }
            (m.id.as_str(), u)
        });
        let look = look.chain(found.problems.iter().map(|p| (p.id(), None))).collect();
        link.show_downloaded(downloads.ended());
        let connected: Vec<_> = seen.iter().filter(|(_, u)| u.is_some()).map(|(m, _)| (m.id.as_str(), m.path.as_path())).collect();
        link.show(look, checker.check(&connected, engine.history()));
        thread::sleep(Duration::from_secs(3));
    }
}
