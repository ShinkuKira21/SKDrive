//! Opens SKDrive's window.
use std::{
    env,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
};

/// The window is installed beside this program.
pub fn installed() -> Option<PathBuf> {
    env::current_exe().ok().map(|me| me.with_file_name("skdrive")).filter(|w| w.is_file())
}

/// If a window is open already, it shows that instead.
pub fn open() {
    let Some(window) = installed() else {
        return eprintln!("SKDrive's window isn't installed beside this program. Run src-tauri/install.sh");
    };
    thread::spawn(move || {
        // As its own unit. Started directly, it would close whenever this service stops.
        let alone = Command::new("systemd-run").args(["--user", "--collect", "--quiet", "--"]).arg(&window).status();
        if !alone.is_ok_and(|s| s.success()) {
            directly(&window);
        }
    });
}

fn directly(window: &Path) {
    let started = Command::new(window).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn();
    match started {
        Ok(mut child) => drop(child.wait()),
        Err(e) => eprintln!("can't open SKDrive's window: {e}"),
    }
}
