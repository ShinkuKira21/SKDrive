//! SKDrive's icon in the top bar. It shows whether files are moving, a click shows a panel of
//! uploads, and a right-click a menu.
//!
//! GNOME's Status Icons extension shows only the older X11 kind of icon: a tiny window that asks
//! the tray to take it in. Everything here is optional, so a failure only means there is no icon.
//!
//! Never give the icon real transparency. GNOME Shell 51 crashes, and ends the session, when it takes
//! in an icon whose colours aren't the screen's own kind (a 32-bit visual).
use crate::{notify::Event as Told, window};
use std::{
    env,
    io::{self, Read},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
        Arc, Mutex, PoisonError,
    },
    thread,
    time::Duration,
};
use x11rb::{
    connection::Connection,
    properties::WmSizeHints,
    protocol::{
        xproto::{
            AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateGCAux, CreateWindowAux, EventMask, ImageFormat, PropMode,
            Window, WindowClass,
        },
        Event,
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

/// X11 may start later than this program, or restart.
const AGAIN: Duration = Duration::from_secs(30);
/// What the icon asks for. The tray decides.
const SIZE: u16 = 32;
const REQUEST_DOCK: u32 = 0;
/// Enter, Space and the number pad's Enter.
const OPEN_KEYS: [u8; 3] = [36, 65, 104];

macro_rules! pictures {
    ($name:literal) => {
        [
            include_bytes!(concat!("../icons/", $name, "-16.png")),
            include_bytes!(concat!("../icons/", $name, "-22.png")),
            include_bytes!(concat!("../icons/", $name, "-24.png")),
            include_bytes!(concat!("../icons/", $name, "-32.png")),
        ]
    };
}
const IDLE: [&[u8]; 4] = pictures!("idle");
const UPLOADING: [&[u8]; 4] = pictures!("uploading");

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_SYSTEM_TRAY_OPCODE,
        _NET_WM_NAME,
        _XEMBED_INFO,
        MANAGER,
        UTF8_STRING,
    }
}

type Unsent = Arc<dyn Fn() -> usize + Send + Sync>;
type Failure = Box<dyn std::error::Error>;

#[derive(Default)]
struct Shared {
    busy: AtomicBool,
    icon: Mutex<Option<(Arc<RustConnection>, Window)>>,
}

impl Shared {
    fn set_icon(&self, icon: Option<(Arc<RustConnection>, Window)>) {
        *self.icon.lock().unwrap_or_else(PoisonError::into_inner) = icon;
    }
}

pub struct Tray(Arc<Shared>);

impl Tray {
    pub fn show_busy(&self, busy: bool) {
        if self.0.busy.swap(busy, Ordering::Relaxed) == busy {
            return;
        }
        if let Some((x, icon)) = &*self.0.icon.lock().unwrap_or_else(PoisonError::into_inner) {
            // Asks for the icon to be drawn again. If it has gone, the next one is drawn right anyway.
            let _ = x.clear_area(true, *icon, 0, 0, 0, 0);
            let _ = x.flush();
        }
    }
}

/// `unsent` counts the edits that Exit would leave on this PC only.
pub fn start(events: Sender<Told>, unsent: impl Fn() -> usize + Send + Sync + 'static) -> Tray {
    let unsent: Unsent = Arc::new(unsent);
    let shared = Arc::new(Shared::default());
    let tray = Tray(shared.clone());
    thread::spawn(move || {
        let mut said = String::new();
        loop {
            // It only returns when something has gone wrong, which is often just X11 stopping.
            let ended = show(&shared, &events, &unsent);
            shared.set_icon(None);
            if let Err(e) = ended {
                let e = e.to_string();
                if e != said {
                    eprintln!("no top bar icon for now: {e}");
                    said = e;
                }
            }
            thread::sleep(AGAIN);
        }
    });
    tray
}

struct Picture {
    size: u16,
    /// Blue, green, red and an unused byte, as X11 wants them.
    bgrx: Vec<u8>,
}

fn show(shared: &Shared, events: &Sender<Told>, unsent: &Unsent) -> Result<(), Failure> {
    let all = |set: [&[u8]; 4]| set.into_iter().map(read).collect::<Result<Vec<_>, _>>();
    let (idle, uploading) = (all(IDLE)?, all(UPLOADING)?);
    let pictures = || if shared.busy.load(Ordering::Relaxed) { &uploading } else { &idle };
    let (x, screen) = x11rb::connect(None)?;
    let x = Arc::new(x);
    let root = x.setup().roots[screen].root;
    let atoms = Atoms::new(&x)?.reply()?;
    let tray = x.intern_atom(false, format!("_NET_SYSTEM_TRAY_S{screen}").as_bytes())?.reply()?.atom;
    // A tray that starts later says so to the root window.
    x.change_window_attributes(root, &x11rb::protocol::xproto::ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY))?;
    let mut icon = dock(&x, screen, &atoms, tray)?;
    loop {
        shared.set_icon(icon.map(|icon| (x.clone(), icon)));
        x.flush()?;
        match x.wait_for_event()? {
            // Not while a tray may still be taking the first one in.
            Event::ClientMessage(e) if e.type_ == atoms.MANAGER && e.data.as_data32()[1] == tray && icon.is_none() => {
                icon = dock(&x, screen, &atoms, tray)?;
            }
            // The tray has gone. Left alone, the icon would become a tiny window on the desktop.
            Event::ReparentNotify(e) if Some(e.window) == icon && e.parent == root => remove(&x, icon.take())?,
            Event::DestroyNotify(e) if Some(e.window) == icon => icon = None,
            Event::Expose(e) if Some(e.window) == icon && e.count == 0 => draw(&x, e.window, pictures())?,
            Event::ConfigureNotify(e) if Some(e.window) == icon => draw(&x, e.window, pictures())?,
            Event::ButtonRelease(e) if Some(e.event) == icon && matches!(e.detail, 1 | 3) => {
                let which = if e.detail == 1 { "panel" } else { "menu" };
                pop_up(which, [e.root_x.into(), e.root_y.into(), e.time.into()], events.clone(), unsent.clone());
            }
            Event::ButtonRelease(e) if Some(e.event) == icon && e.detail == 2 => window::open(),
            Event::KeyPress(e) if Some(e.event) == icon && OPEN_KEYS.contains(&e.detail) => window::open(),
            // The icon may go while it is being drawn.
            Event::Error(_) => {}
            _ => {}
        }
    }
}

fn remove(x: &RustConnection, icon: Option<Window>) -> Result<(), Failure> {
    if let Some(icon) = icon {
        x.destroy_window(icon)?;
    }
    Ok(())
}

/// Asks the tray to take in a new icon. `None` when there is no tray yet.
fn dock(x: &RustConnection, screen: usize, atoms: &Atoms, tray: u32) -> Result<Option<Window>, Failure> {
    let owner = x.get_selection_owner(tray)?.reply()?.owner;
    if owner == x11rb::NONE {
        return Ok(None);
    }
    let screen = &x.setup().roots[screen];
    let icon = x.generate_id()?;
    // Black, like the tray's own background and GNOME's top bar.
    let look = CreateWindowAux::new()
        .background_pixel(screen.black_pixel)
        .event_mask(EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY | EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::KEY_PRESS);
    x.create_window(screen.root_depth, icon, screen.root, 0, 0, SIZE, SIZE, 0, WindowClass::INPUT_OUTPUT, screen.root_visual, &look)?;
    x.change_property8(PropMode::REPLACE, icon, AtomEnum::WM_CLASS, AtomEnum::STRING, b"skdrive-background\0SKDrive\0")?;
    x.change_property8(PropMode::REPLACE, icon, AtomEnum::WM_NAME, AtomEnum::STRING, b"SKDrive")?;
    x.change_property8(PropMode::REPLACE, icon, atoms._NET_WM_NAME, atoms.UTF8_STRING, b"SKDrive")?;
    // Version 0, and "show me once I'm taken in".
    x.change_property32(PropMode::REPLACE, icon, atoms._XEMBED_INFO, atoms._XEMBED_INFO, &[0, 1])?;
    // Xfce takes an icon that names no smallest size to be 1 pixel wide, and hides it.
    WmSizeHints { min_size: Some((SIZE.into(), SIZE.into())), ..Default::default() }.set_normal_hints(x, icon)?;
    let ask = ClientMessageEvent::new(32, owner, atoms._NET_SYSTEM_TRAY_OPCODE, [x11rb::CURRENT_TIME, REQUEST_DOCK, icon, 0, 0]);
    x.send_event(false, owner, EventMask::NO_EVENT, ask)?;
    Ok(Some(icon))
}

fn draw(x: &RustConnection, icon: Window, pictures: &[Picture]) -> Result<(), Failure> {
    // It may have gone already, which is not worth reconnecting for.
    let Ok(at) = x.get_geometry(icon)?.reply() else { return Ok(()) };
    let room = at.width.min(at.height);
    let Some(best) = pictures.iter().rev().find(|p| p.size <= room).or(pictures.first()) else { return Ok(()) };
    let middle = |all: u16| (i32::from(all) - i32::from(best.size)) as i16 / 2;
    let gc = x.generate_id()?;
    x.create_gc(gc, icon, &CreateGCAux::new())?;
    x.clear_area(false, icon, 0, 0, 0, 0)?;
    x.put_image(ImageFormat::Z_PIXMAP, icon, gc, best.size, best.size, middle(at.width), middle(at.height), 0, at.depth, &best.bgrx)?;
    x.free_gc(gc)?;
    Ok(())
}

fn read(png: &[u8]) -> Result<Picture, Failure> {
    let mut reader = png::Decoder::new(io::Cursor::new(png)).read_info()?;
    let mut rgba = vec![0; reader.output_buffer_size().ok_or("the icon is too big")?];
    let info = reader.next_frame(&mut rgba)?;
    if (info.color_type, info.bit_depth) != (png::ColorType::Rgba, png::BitDepth::Eight) || info.width != info.height {
        return Err("the icon isn't a square RGBA picture".into());
    }
    // There is no transparency here, so the edges are blended into the black behind.
    let dim = |c: u8, a: u8| (u16::from(c) * u16::from(a) / 255) as u8;
    let bgrx = rgba.as_chunks::<4>().0.iter().flat_map(|p| [dim(p[2], p[3]), dim(p[1], p[3]), dim(p[0], p[3]), 0]).collect();
    Ok(Picture { size: info.width as u16, bgrx })
}

/// Shows the panel or the menu beside the middle of the icon, or closes the one that is open. They are
/// their own program because the toolkit that draws them would otherwise stay in memory all day.
fn pop_up(which: &'static str, place_and_time: [i64; 3], events: Sender<Told>, unsent: Unsent) {
    static OPEN: Mutex<Option<Child>> = Mutex::new(None);
    let shown_now = || OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(shown) = &mut *shown_now() {
        let _ = shown.kill();
        return;
    }
    let failed = move |why: &str| {
        eprintln!("can't show the icon's {which}: {why}");
        if which == "panel" {
            window::open();
        }
    };
    let numbers = place_and_time.into_iter().chain([unsent() as i64]);
    let started = env::current_exe().and_then(|me| {
        let mut program = Command::new(me.with_file_name("skdrive-menu"));
        program.arg(which).args(numbers.map(|n| n.to_string())).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
    });
    let mut shown = match started {
        Ok(shown) => shown,
        Err(e) => return failed(&e.to_string()),
    };
    let answer = shown.stdout.take();
    *shown_now() = Some(shown);
    thread::spawn(move || {
        let mut chosen = String::new();
        // Ends when the panel or menu does.
        let _ = answer.map(|mut a| a.read_to_string(&mut chosen));
        let ended = shown_now().take().and_then(|mut shown| shown.wait().ok());
        match chosen.as_str() {
            "open" => window::open(),
            "exit" => drop(events.send(Told::Exit)),
            // One closed by a second click has no code.
            _ => {
                if let Some(code) = ended.and_then(|e| e.code()).filter(|c| *c != 0) {
                    failed(&format!("it ended with code {code}"));
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_can_be_drawn() {
        for set in [IDLE, UPLOADING] {
            let sizes = set.map(|p| read(p).unwrap()).map(|p| (p.size, p.bgrx.len()));
            assert_eq!(sizes, [16, 22, 24, 32].map(|n: u16| (n, usize::from(n) * usize::from(n) * 4)));
        }
    }
}
