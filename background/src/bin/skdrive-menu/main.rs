//! What SKDrive's top bar icon shows when clicked: a panel of uploads, or a menu. Given which one, the
//! middle of the icon, the time of the click and how many edits aren't on Google yet, it prints what
//! was chosen.
//!
//! It is a small window, not an X11 menu: under Wayland those get no keys and never learn of a click
//! in another app, so they stay open. A window has the focus, and closes when it loses it.
mod list;
mod panel;
mod strip;

use gtk::{gdk, glib, prelude::*};

/// From the middle of the icon to the edge of the bar, roughly. GNOME keeps the window off the bar.
const REACH: i32 = 16;
/// Between the window and the side of the screen.
const EDGE: i32 = 6;

/// Prints what was chosen, and closes.
fn answer(chosen: &str) {
    print!("{chosen}");
    gtk::main_quit();
}

fn menu(unsent: i64) -> gtk::Box {
    let exit = match unsent {
        0 => "Exit SKDrive".to_string(),
        1 => "Exit SKDrive (1 edit isn’t on Google yet)".into(),
        n => format!("Exit SKDrive ({n} edits aren’t on Google yet)"),
    };
    let items = gtk::Box::new(gtk::Orientation::Vertical, 0);
    items.set_border_width(6);
    for (label, chosen) in [("Open SKDrive", "open"), (&exit, "exit")] {
        let item = gtk::ModelButton::new();
        item.set_property("text", label);
        item.connect_clicked(move |_| answer(chosen));
        items.add(&item);
    }
    items
}

fn main() {
    // Only X11 lets a window choose its place.
    gdk::set_allowed_backends("x11");
    let which = std::env::args().nth(1).unwrap_or_default();
    let given: Vec<i64> = std::env::args().skip(2).filter_map(|a| a.parse().ok()).collect();
    let (&[x, y, time, unsent], Ok(())) = (&given[..], gtk::init()) else { std::process::exit(1) };
    let (x, y) = (x as i32, y as i32);

    let (title, inside) = match which.as_str() {
        "panel" => ("SKDrive uploads", panel::build()),
        "menu" => ("SKDrive menu", menu(unsent)),
        _ => std::process::exit(1),
    };
    let frame = gtk::Frame::new(None);
    frame.add(&inside);

    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_title(title);
    window.set_decorated(false);
    window.set_resizable(false);
    window.set_skip_taskbar_hint(true);
    window.set_skip_pager_hint(true);
    window.set_keep_above(true);
    window.add(&frame);
    window.connect_key_press_event(|_, key| {
        if key.keyval() == gdk::keys::constants::Escape {
            gtk::main_quit();
        }
        glib::Propagation::Proceed
    });
    window.connect_focus_out_event(|_, _| {
        gtk::main_quit();
        glib::Propagation::Proceed
    });
    frame.show_all();

    let (_, size) = window.preferred_size();
    let screen = gdk::Display::default().and_then(|d| d.monitor_at_point(x, y)).map(|m| m.geometry());
    let bar_below = screen.is_some_and(|s| y > s.y() + s.height() / 2);
    let left = x - size.width / 2;
    let left = screen.map_or(left, |s| left.min(s.x() + s.width() - size.width - EDGE).max(s.x() + EDGE));
    window.move_(left, if bar_below { y - REACH - size.height } else { y + REACH });
    // GNOME gives the focus only to a window that shows it was asked for.
    window.present_with_time(time as u32);
    gtk::main();
}
