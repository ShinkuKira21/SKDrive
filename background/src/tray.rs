//! SKDrive's icon in the top bar. A click opens the window.
//!
//! GNOME's Status Icons extension shows only the older X11 kind of icon: a tiny window that asks
//! the tray to take it in. Everything here is optional, so a failure only means there is no icon.
//!
//! Never give the icon real transparency. GNOME Shell 51 crashes, and ends the session, when it takes
//! in an icon whose colours aren't the screen's own kind (a 32-bit visual).
use std::{
    env, io,
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::Duration,
};
use x11rb::{
    connection::Connection,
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

const PICTURES: [&[u8]; 4] = [
    include_bytes!("../../src-tauri/icons/small-16.png"),
    include_bytes!("../../src-tauri/icons/small-22.png"),
    include_bytes!("../../src-tauri/icons/small-24.png"),
    include_bytes!("../../src-tauri/icons/small-32.png"),
];

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_SYSTEM_TRAY_OPCODE,
        _NET_WM_NAME,
        _XEMBED_INFO,
        MANAGER,
        UTF8_STRING,
    }
}

type Failure = Box<dyn std::error::Error>;

pub fn start() {
    thread::spawn(|| {
        let mut said = String::new();
        loop {
            // It only returns when something has gone wrong, which is often just X11 stopping.
            if let Err(e) = show() {
                let e = e.to_string();
                if e != said {
                    eprintln!("no top bar icon for now: {e}");
                    said = e;
                }
            }
            thread::sleep(AGAIN);
        }
    });
}

struct Picture {
    size: u16,
    /// Blue, green, red and an unused byte, as X11 wants them.
    bgrx: Vec<u8>,
}

fn show() -> Result<(), Failure> {
    let pictures = PICTURES.iter().map(|p| read(p)).collect::<Result<Vec<_>, _>>()?;
    let (x, screen) = x11rb::connect(None)?;
    let root = x.setup().roots[screen].root;
    let atoms = Atoms::new(&x)?.reply()?;
    let tray = x.intern_atom(false, format!("_NET_SYSTEM_TRAY_S{screen}").as_bytes())?.reply()?.atom;
    // A tray that starts later says so to the root window.
    x.change_window_attributes(root, &x11rb::protocol::xproto::ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY))?;
    let mut icon = dock(&x, screen, &atoms, tray)?;
    loop {
        x.flush()?;
        match x.wait_for_event()? {
            // Not while a tray may still be taking the first one in.
            Event::ClientMessage(e) if e.type_ == atoms.MANAGER && e.data.as_data32()[1] == tray && icon.is_none() => {
                icon = dock(&x, screen, &atoms, tray)?;
            }
            // The tray has gone. Left alone, the icon would become a tiny window on the desktop.
            Event::ReparentNotify(e) if Some(e.window) == icon && e.parent == root => remove(&x, icon.take())?,
            Event::DestroyNotify(e) if Some(e.window) == icon => icon = None,
            Event::Expose(e) if Some(e.window) == icon && e.count == 0 => draw(&x, e.window, &pictures)?,
            Event::ConfigureNotify(e) if Some(e.window) == icon => draw(&x, e.window, &pictures)?,
            Event::ButtonRelease(e) if Some(e.event) == icon && matches!(e.detail, 1..=3) => open(),
            Event::KeyPress(e) if Some(e.event) == icon && OPEN_KEYS.contains(&e.detail) => open(),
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

/// Opens the window, which is installed beside this program. If one is open, it shows that instead.
fn open() {
    let Ok(window) = env::current_exe().map(|me| me.with_file_name("skdrive")) else { return };
    if !window.is_file() {
        return eprintln!("SKDrive's window isn't installed beside this program. Run src-tauri/install.sh");
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_can_be_drawn() {
        let sizes: Vec<_> = PICTURES.iter().map(|p| read(p).unwrap()).map(|p| (p.size, p.bgrx.len())).collect();
        assert_eq!(sizes, [16, 22, 24, 32].map(|n: u16| (n, usize::from(n) * usize::from(n) * 4)));
    }
}
