//! Kills a process again and again while it saves. The saved state must be whole every time.
use skdrive_engine::{
    buffer::{Entry, Scan, State},
    tracker::Tracker,
};
use std::{
    env, path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const STATE: &str = "SKDRIVE_TEST_STATE";

/// Not a test by itself: the process that gets killed. Does nothing when run normally.
#[test]
fn child_saves_forever() {
    let Ok(state) = env::var(STATE) else { return };
    let mut t = Tracker::default();
    for round in 0..u64::MAX {
        let scan: Scan = (0..3000)
            .map(|i| (format!("folder/{round}/{i}"), Entry { size: i, state: State::Waiting, modified: String::new(), edit: false }))
            .collect();
        t.update("p", &scan, Instant::now(), round);
        t.save(Path::new(&state)).unwrap();
    }
}

#[test]
fn state_is_whole_after_every_kill() {
    let d = tempfile::tempdir().unwrap();
    let state = d.path().join("s.json");
    let mut half_written = 0;
    for round in 0..60u64 {
        let mut child = Command::new(env::current_exe().unwrap())
            .args(["--exact", "child_saves_forever"])
            .env(STATE, &state)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        // Different moments each time, once there is something to damage.
        while !state.exists() {
            thread::sleep(Duration::from_millis(5));
        }
        thread::sleep(Duration::from_millis(40 + round * 7 % 60));
        child.kill().unwrap();
        child.wait().unwrap();
        half_written += d.path().join("s.json.tmp").exists() as u32;
        let loaded = Tracker::load(&state).unwrap();
        assert!(loaded.damaged.is_none(), "damaged in round {round}");
        assert!(loaded.tracker.follows_any("p"));
    }
    println!("killed 60 times, {half_written} of them part-way through a save");
    assert!(half_written > 0, "never hit a save, so this proved nothing");
}
