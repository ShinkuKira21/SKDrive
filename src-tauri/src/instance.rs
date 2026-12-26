//! Keeps to one SKDrive window. Starting it again brings the open one to the front.
use std::sync::OnceLock;
use tauri::{AppHandle, Manager};
use zbus::{
    blocking::Connection,
    fdo::{self, RequestNameFlags, RequestNameReply},
};

const NAME: &str = "io.github.shinkukira21.SKDrive";
const PATH: &str = "/io/github/shinkukira21/SKDrive";

static APP: OnceLock<AppHandle> = OnceLock::new();

struct Window;

#[zbus::interface(name = "io.github.shinkukira21.SKDrive")]
impl Window {
    fn show(&self) {
        // Before the app is ready there is nothing to do: its window is about to open.
        if let Some(app) = APP.get() {
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                let Some(w) = handle.get_webview_window("main") else { return };
                if !w.is_focused().unwrap_or(false) {
                    // Wayland won't let a program raise its own window, but a window that has just
                    // appeared comes to the front. Hiding it keeps everything in it.
                    let _ = w.hide().and_then(|_| w.show()).and_then(|_| w.set_focus());
                }
            });
        }
    }

    /// The same as pressing the window's close button, which tests/ui/window.mjs can't reach.
    #[cfg(debug_assertions)]
    fn press_close(&self) {
        if let Some(w) = APP.get().and_then(|app| app.get_webview_window("main")) {
            let _ = w.close();
        }
    }

    /// Closes the window as if the person had. Refuses while something would be cut off.
    fn quit(&self) -> fdo::Result<()> {
        let Some(app) = APP.get() else { return Err(fdo::Error::Failed("SKDrive is still starting".into())) };
        if app.state::<crate::App>().is_busy() {
            return Err(fdo::Error::Failed("A download, rename or delete is still running".into()));
        }
        app.get_webview_window("main").map_or(Ok(()), |w| w.close()).map_err(|e| fdo::Error::Failed(e.to_string()))
    }
}

/// Held for as long as this is the only window. `None` without a message bus.
pub struct Only(#[allow(dead_code)] Option<Connection>);

/// `None` when another SKDrive is open and has been shown instead.
pub fn claim() -> Option<Only> {
    match only() {
        Ok(only) => only,
        Err(e) => {
            eprintln!("can't check whether SKDrive is already open: {e}");
            Some(Only(None))
        }
    }
}

fn only() -> zbus::Result<Option<Only>> {
    let bus = Connection::session()?;
    bus.object_server().at(PATH, Window)?;
    if bus.request_name_with_flags(NAME, RequestNameFlags::DoNotQueue.into()).is_ok_and(|r| r == RequestNameReply::PrimaryOwner) {
        return Ok(Some(Only(Some(bus))));
    }
    bus.call_method(Some(NAME), PATH, Some(NAME), "Show", &())?;
    eprintln!("SKDrive is already open, so that window was shown.");
    Ok(None)
}

pub fn ready(app: AppHandle) {
    let _ = APP.set(app);
}
