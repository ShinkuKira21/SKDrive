//! The panel of uploads: see "The panel" in docs/feats/upload-status/design-notifications.md.
use crate::strip::{Ask, Strip};
use crate::list::{place, words, Is, Picture, Row, Shown, Tone};
use gtk::{gdk, gdk_pixbuf, gio, glib, pango, prelude::*};
use skdrive_engine::{
    ask::{self, Question},
    link::{follow, socket_in},
    mounts::{discover, Folders},
};
use std::{cell::Cell, collections::HashMap, io::Cursor, path::Path, rc::Rc, sync::mpsc, thread, time::Duration};

pub const WIDTH: i32 = 360;
const LIST_HEIGHT: i32 = 320;
const AGAIN: Duration = Duration::from_secs(1);
const REDRAW: Duration = Duration::from_millis(100);

/// The window's own colours, from styles/app.css.
const LIGHT: [&str; 9] = ["#fdfdfe", "#f6f8fb", "#ebeff5", "#dde2ea", "#1a202a", "#566072", "#1d5fd1", "#935200", "#17703f"];
const DARK: [&str; 9] = ["#10151d", "#171d28", "#1b2230", "#263041", "#e7ebf2", "#98a3b5", "#78adff", "#f5b850", "#62cf93"];

fn is_dark() -> bool {
    // Asking for a setting that isn't installed would end the program.
    let known = gio::SettingsSchemaSource::default()
        .and_then(|s| s.lookup("org.gnome.desktop.interface", true))
        .is_some_and(|s| s.has_key("color-scheme"));
    known && gio::Settings::new("org.gnome.desktop.interface").string("color-scheme") == "prefer-dark"
}

/// ui/logo.svg and ui/name-*.svg, drawn with `rsvg-convert -h 72` and `-h 30`: twice the size shown, for sharp screens.
const LOGO: &[u8] = include_bytes!("../../../icons/logo.png");
const NAME_DARK: &[u8] = include_bytes!("../../../icons/name-dark.png");
const NAME_LIGHT: &[u8] = include_bytes!("../../../icons/name-light.png");

fn dress(dark: bool) {
    if let Some(s) = gtk::Settings::default() {
        s.set_gtk_application_prefer_dark_theme(dark);
    }
    let [bg, raised, hover, line, ink, mute, accent, warn, good] = if dark { DARK } else { LIGHT };
    let css = format!(
        "window {{ background: {bg}; color: {ink}; }}
        frame > border {{ border: 1px solid {line}; }}
        scrolledwindow, viewport {{ background: {bg}; }}
        .line {{ background: {line}; min-height: 1px; }}
        .small {{ font-size: smaller; }}
        .mute {{ color: {mute}; }} .accent {{ color: {accent}; }} .warn {{ color: {warn}; }} .good {{ color: {good}; }}
        progressbar trough, progressbar progress {{ min-height: 4px; border: none; border-radius: 2px; }}
        progressbar trough {{ background: {line}; }}
        progressbar progress {{ background: {accent}; }}
        .open {{ background: {raised}; color: {ink}; border: 1px solid {line}; border-radius: 6px; padding: 6px; box-shadow: none; text-shadow: none; }}
        .open:hover, .open:active {{ background: {hover}; }}
        .open:focus {{ outline: 1px solid {accent}; outline-offset: -3px; }}
        .clear {{ font-size: smaller; padding: 3px 10px; }}
        .strip {{ background: {raised}; padding: 8px 12px; }}
        .cancel {{ background: none; color: {mute}; border: none; border-radius: 6px; padding: 4px; min-width: 16px; min-height: 16px; box-shadow: none; text-shadow: none; }}
        .cancel:hover, .cancel:active {{ background: {hover}; color: {ink}; }}
        .cancel:focus {{ outline: 1px solid {accent}; outline-offset: -2px; }}"
    );
    let look = gtk::CssProvider::new();
    if let (Ok(()), Some(screen)) = (look.load_from_data(css.as_bytes()), gdk::Screen::default()) {
        gtk::StyleContext::add_provider_for_screen(&screen, &look, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
}

/// Read here, because the toolkit starts another program to read a picture.
fn pixels(png: &[u8]) -> Option<gdk_pixbuf::Pixbuf> {
    let mut reader = png::Decoder::new(Cursor::new(png)).read_info().ok()?;
    let mut rgba = vec![0; reader.output_buffer_size()?];
    let i = reader.next_frame(&mut rgba).ok()?;
    if (i.color_type, i.bit_depth) != (png::ColorType::Rgba, png::BitDepth::Eight) {
        return None;
    }
    let (w, h, row) = (i.width as i32, i.height as i32, i.line_size as i32);
    Some(gdk_pixbuf::Pixbuf::from_bytes(&glib::Bytes::from_owned(rgba), gdk_pixbuf::Colorspace::Rgb, true, 8, w, h, row))
}

fn picture(png: &[u8]) -> gtk::Image {
    let shown = gtk::Image::from_surface(pixels(png).and_then(|p| p.create_surface(2, None::<&gdk::Window>)).as_ref());
    shown.set_halign(gtk::Align::Start);
    shown
}

fn text(says: &str, classes: &[&str]) -> gtk::Label {
    let l = gtk::Label::new(Some(says));
    l.set_xalign(0.0);
    l.set_ellipsize(pango::EllipsizeMode::End);
    classes.iter().for_each(|c| l.style_context().add_class(c));
    l
}

/// The time today, or else the date.
fn when(at: u64) -> String {
    let said = glib::DateTime::from_unix_local(at as i64).and_then(|t| {
        let today = glib::DateTime::now_local()?.ymd() == t.ymd();
        t.format(if today { "%H:%M" } else { "%-d %b" })
    });
    said.map(Into::into).unwrap_or_default()
}

/// What each drive is called, by its id.
type Labels = HashMap<String, String>;

fn draw_row(row: &Row, labels: &Labels, strip: &Strip) -> gtk::Box {
    let name = row.path.rsplit('/').next().unwrap_or(&row.path);
    let kind = gio::content_type_get_icon(&gio::content_type_guess(Some(name), None::<&[u8]>).0);
    let picture = gtk::Image::from_gicon(&kind, gtk::IconSize::LargeToolbar);

    let middle = gtk::Box::new(gtk::Orientation::Vertical, 3);
    let title = text(name, &[]);
    // The end tells two similar names apart, and holds the type.
    title.set_ellipsize(pango::EllipsizeMode::Middle);
    middle.add(&title);
    let whole = place(labels.get(&row.drive).unwrap_or(&row.drive), &row.path);
    let folder = text(&whole, &["small", "mute"]);
    // The folder the file is in matters most, and comes last.
    folder.set_ellipsize(pango::EllipsizeMode::Start);
    middle.add(&folder);
    let percent = match row.is {
        Is::Uploading { percent, .. } | Is::Downloading { percent, .. } => percent,
        Is::Finishing => Some(100),
        _ => None,
    };
    if let Some(percent) = percent {
        let bar = gtk::ProgressBar::new();
        bar.set_fraction(f64::from(percent) / 100.0);
        middle.add(&bar);
    }
    let (sign, colour) = match row.is {
        Is::Uploading { .. } | Is::Finishing => ("go-up-symbolic", "accent"),
        Is::Downloading { .. } => ("go-down-symbolic", "accent"),
        Is::Downloaded(_) => ("folder-download-symbolic", "mute"),
        Is::Waiting => ("document-open-recent-symbolic", "mute"),
        Is::OnGoogle(_) => ("object-select-symbolic", "good"),
        Is::NotChecked(_) => ("dialog-question-symbolic", "mute"),
        Is::Gone => ("action-unavailable-symbolic", "mute"),
        Is::Retrying(_) | Is::Unknown | Is::NotConfirmed(_) => ("dialog-warning-symbolic", "warn"),
    };
    let quiet = if colour == "warn" { "warn" } else { "mute" };
    middle.add(&text(&words(&row.is, when), &["small", quiet]));
    let sign = gtk::Image::from_icon_name(Some(sign), gtk::IconSize::Menu);
    sign.style_context().add_class(colour);

    let all = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    all.set_tooltip_text(Some(&format!("{whole} / {name}")));
    all.add(&picture);
    all.pack_start(&middle, true, true, 0);
    all.add(&sign);
    if row.cancel {
        let coming = matches!(row.is, Is::Downloading { .. });
        let says = if coming { "Cancel download" } else { "Cancel upload" };
        let x = gtk::Button::from_icon_name(Some("window-close-symbolic"), gtk::IconSize::Menu);
        x.set_valign(gtk::Align::Center);
        x.set_tooltip_text(Some(if coming { says } else { "Cancel upload. A copy is saved on this PC first." }));
        if let Some(a) = x.accessible() {
            a.set_name(&format!("{says}: {name}"));
        }
        x.style_context().add_class("cancel");
        let (strip, file) = (strip.clone(), (row.drive.clone(), row.path.clone()));
        x.connect_clicked(move |_| strip.ask(if coming { Ask::Downloads(vec![file.clone()]) } else { Ask::Upload(file.clone()) }));
        all.add(&x);
    }
    all
}

/// Everything in the panel. It keeps itself up to date.
pub fn build() -> gtk::Box {
    let dark = is_dark();
    dress(dark);
    let all = gtk::Box::new(gtk::Orientation::Vertical, 0);
    all.set_size_request(WIDTH, -1);

    let head = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    head.set_border_width(12);
    head.add(&picture(LOGO));
    let beside = gtk::Box::new(gtk::Orientation::Vertical, 5);
    beside.set_valign(gtk::Align::Center);
    let name = picture(if dark { NAME_DARK } else { NAME_LIGHT });
    if let Some(a) = name.accessible() {
        a.set_name("SKDrive");
    }
    beside.add(&name);
    let top = text("", &["small"]);
    beside.add(&top);
    head.pack_start(&beside, true, true, 0);
    let clear = gtk::Button::with_label("Clear");
    clear.set_valign(gtk::Align::Center);
    clear.set_tooltip_text(Some("Clear what has ended from the list. Your files stay where they are."));
    clear.style_context().add_class("open");
    clear.style_context().add_class("clear");
    // Shown only while there is something to clear.
    clear.set_no_show_all(true);
    head.add(&clear);
    all.add(&head);
    let line = || {
        let l = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        l.style_context().add_class("line");
        l
    };
    all.add(&line());

    let list = gtk::Box::new(gtk::Orientation::Vertical, 12);
    list.set_border_width(12);
    let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.add(&list);
    let folders = Folders::from_env();
    let strip = Strip::new(ask::socket_in(Path::new(&folders.runtime)));
    // The strip takes its room from the list, so the panel never changes size.
    let middle = gtk::Box::new(gtk::Orientation::Vertical, 0);
    middle.set_size_request(-1, LIST_HEIGHT);
    middle.add(strip.widget());
    middle.pack_start(&scroll, true, true, 0);
    all.add(&middle);
    all.add(&line());

    let open = gtk::Button::with_label("Open in SKDrive");
    open.set_margin(10);
    open.style_context().add_class("open");
    open.connect_clicked(|_| crate::answer("open"));
    all.add(&open);
    // Space or Enter opens it, and no other control takes the focus first.
    open.grab_focus();

    let (tell, inbox) = mpsc::channel();
    let units = Path::new(&folders.home).join(".config/systemd/user");
    let labels: Labels = discover(&units, &folders).unwrap_or_default().mounts.into_iter().map(|m| (m.id, m.label)).collect();
    let socket = socket_in(Path::new(&folders.runtime));
    thread::spawn(move || loop {
        let lost = follow(&socket, || true, |m| drop(tell.send(Ok(m))));
        let _ = tell.send(Err(lost));
        thread::sleep(AGAIN);
    });
    let ended = Rc::new(Cell::new(None));
    let (upto, asked) = (ended.clone(), ask::socket_in(Path::new(&folders.runtime)));
    clear.connect_clicked(move |_| {
        if let Some(until) = upto.get() {
            let at = asked.clone();
            // The emptier list comes over the link. If nobody answers, the list stays as it is.
            thread::spawn(move || ask::ask(&at, &Question::ClearEnded { until }));
        }
    });
    let mut picture = Picture::default();
    let mut last = picture.shown();
    draw(&last, &labels, &top, &list, &strip);
    glib::timeout_add_local(REDRAW, move || {
        for m in inbox.try_iter() {
            match m {
                Ok(m) => picture.apply(m),
                Err(lost) => picture.lost(lost),
            }
        }
        let now = picture.shown();
        if now != last {
            draw(&now, &labels, &top, &list, &strip);
            strip.coming(&now.downloading);
            ended.set(now.ended);
            clear.set_visible(now.ended.is_some());
            last = now;
        }
        strip.hear();
        glib::ControlFlow::Continue
    });
    all
}

fn draw(shown: &Shown, labels: &Labels, top: &gtk::Label, list: &gtk::Box, strip: &Strip) {
    top.set_text(&shown.top);
    let look = top.style_context();
    let (on, off) = if shown.tone == Tone::Warn { ("warn", "mute") } else { ("mute", "warn") };
    look.remove_class(off);
    look.add_class(on);

    list.foreach(|old| list.remove(old));
    for row in &shown.rows {
        list.add(&draw_row(row, labels, strip));
    }
    if shown.rows.is_empty() && shown.tone == Tone::Quiet {
        let none = text("Uploads and downloads show here.", &["mute"]);
        none.set_xalign(0.5);
        list.pack_start(&none, true, true, 0);
    }
    if shown.more > 0 {
        let more = text(&format!("and {} more", shown.more), &["small", "mute"]);
        more.set_xalign(0.5);
        list.add(&more);
    }
    list.show_all();
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_logo_and_name_can_be_drawn() {
        for png in [super::LOGO, super::NAME_DARK, super::NAME_LIGHT] {
            assert!(super::pixels(png).is_some());
        }
    }
}
