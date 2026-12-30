//! The strip above the panel's list: how many files are downloading, Cancel all, and what is asked and
//! said about cancelling. See docs/feats/upload-status/design-cancel.md.
use crate::list::question;
use gtk::{pango, prelude::*};
use skdrive_engine::{
    ask::{self, Answer, Question},
    cancel::Program,
};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::mpsc, thread};

/// A drive and a path.
type File = (String, String);

pub enum Ask {
    Downloads(Vec<File>),
    Upload(File),
}

enum Now {
    /// How many are downloading, if any.
    Count,
    Busy(&'static str),
    Sure { files: Vec<File>, programs: Vec<Program>, question: String },
    Says(String),
}

enum Heard {
    Readers(Vec<File>, Vec<Program>),
    Stopped(Vec<Program>),
    TakingBack,
    Failed(String),
}

struct Inside {
    all: gtk::Box,
    text: gtk::Label,
    no: gtk::Button,
    yes: gtk::Button,
    now: RefCell<Now>,
    coming: RefCell<Vec<File>>,
    at: PathBuf,
    tell: mpsc::Sender<Heard>,
    heard: mpsc::Receiver<Heard>,
}

#[derive(Clone)]
pub struct Strip(Rc<Inside>);

fn button() -> gtk::Button {
    let b = gtk::Button::with_label("");
    b.set_valign(gtk::Align::Center);
    ["open", "clear"].iter().for_each(|c| b.style_context().add_class(c));
    b
}

impl Strip {
    pub fn new(at: PathBuf) -> Self {
        let all = gtk::Box::new(gtk::Orientation::Vertical, 8);
        all.style_context().add_class("strip");
        all.set_no_show_all(true);
        let text = gtk::Label::new(None);
        text.set_xalign(0.0);
        text.set_line_wrap(true);
        text.set_line_wrap_mode(pango::WrapMode::WordChar);
        // Without it a long sentence would widen the panel.
        text.set_max_width_chars(1);
        text.style_context().add_class("small");
        let (no, yes) = (button(), button());
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.pack_start(&text, true, true, 0);
        row.add(&no);
        row.add(&yes);
        all.add(&row);
        row.show();
        text.show();
        let (tell, heard) = mpsc::channel();
        let me = Self(Rc::new(Inside { all, text, no, yes, now: RefCell::new(Now::Count), coming: RefCell::default(), at, tell, heard }));
        let (a, b) = (me.clone(), me.clone());
        me.0.no.connect_clicked(move |_| a.set(Now::Count));
        me.0.yes.connect_clicked(move |_| b.pressed());
        me
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.0.all
    }

    pub fn coming(&self, files: &[File]) {
        *self.0.coming.borrow_mut() = files.to_vec();
        self.draw();
    }

    pub fn ask(&self, what: Ask) {
        // One at a time, so an answer always belongs to the question on show.
        if matches!(*self.0.now.borrow(), Now::Busy(_)) {
            return;
        }
        match what {
            Ask::Downloads(files) => {
                self.set(Now::Busy("Looking for what is reading it…"));
                self.send(Question::Readers { files: files.clone() }, move |programs| Heard::Readers(files, programs));
            }
            Ask::Upload((drive, path)) => {
                self.set(Now::Busy("Cancelling the upload…"));
                self.send(Question::CancelUpload { drive, path }, |_| Heard::Failed("SKDrive gave an unclear answer.".into()));
            }
        }
    }

    fn stop(&self, files: Vec<File>, programs: Vec<Program>) {
        self.set(Now::Busy("Stopping…"));
        self.send(Question::StopReading { files, programs }, Heard::Stopped);
    }

    /// Asked on a thread of its own, because the answer can take seconds.
    fn send(&self, question: Question, readers: impl FnOnce(Vec<Program>) -> Heard + Send + 'static) {
        let (at, tell) = (self.0.at.clone(), self.0.tell.clone());
        thread::spawn(move || {
            let _ = tell.send(match ask::ask(&at, &question) {
                Ok(Answer::Readers { programs }) => readers(programs),
                Ok(Answer::Done { .. }) => Heard::TakingBack,
                Ok(Answer::Failed { why }) => Heard::Failed(format!("Not cancelled. {why}")),
                Ok(Answer::Open { .. }) | Err(_) => Heard::Failed("SKDrive didn’t answer, so it may not be cancelled.".into()),
            });
        });
    }

    /// Takes in the answers. Call it often.
    pub fn hear(&self) {
        while let Ok(heard) = self.0.heard.try_recv() {
            match heard {
                Heard::Readers(_, programs) if programs.is_empty() => {
                    self.set(Now::Says("No program that SKDrive can stop is reading it. If one has just closed, the download ends shortly.".into()));
                }
                Heard::Readers(files, programs) => match question(&programs) {
                    Some(question) => self.set(Now::Sure { files, programs, question }),
                    None => self.stop(files, programs),
                },
                Heard::Stopped(left) if left.is_empty() => self.set(Now::Says("Cancelled. The last few MB of each file can still arrive.".into())),
                Heard::Stopped(left) => {
                    let names: Vec<_> = left.iter().map(|p| p.name.as_str()).collect();
                    self.set(Now::Says(format!("Still downloading: {} didn’t stop. Close it yourself.", names.join(", "))));
                }
                Heard::TakingBack => self.set(Now::Says("Saving a copy on this PC first. A notification will say when the upload is cancelled.".into())),
                Heard::Failed(why) => self.set(Now::Says(why)),
            }
        }
    }

    fn pressed(&self) {
        let now = self.0.now.replace(Now::Count);
        match now {
            Now::Count => self.ask(Ask::Downloads(self.0.coming.borrow().clone())),
            Now::Sure { files, programs, .. } => self.stop(files, programs),
            Now::Busy(_) | Now::Says(_) => self.draw(),
        }
    }

    fn set(&self, now: Now) {
        *self.0.now.borrow_mut() = now;
        self.draw();
    }

    fn draw(&self) {
        let i = &self.0;
        let count = i.coming.borrow().len();
        let (says, no, yes) = match &*i.now.borrow() {
            Now::Count => (format!("Downloading cloud-only files  |  {count} total"), None, Some("Cancel all")),
            Now::Busy(what) => (what.to_string(), None, None),
            Now::Sure { question, .. } => (question.clone(), Some("Keep"), Some("Stop")),
            Now::Says(what) => (what.clone(), None, Some("OK")),
        };
        i.text.set_text(&says);
        for (button, label) in [(&i.no, no), (&i.yes, yes)] {
            button.set_visible(label.is_some());
            button.set_label(label.unwrap_or_default());
        }
        i.all.set_visible(count > 0 || !matches!(*i.now.borrow(), Now::Count));
    }
}
