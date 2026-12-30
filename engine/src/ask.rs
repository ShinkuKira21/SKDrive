//! How the window asks the background program to change a storage choice: one JSON question and one
//! answer over a private socket. Only the background program writes the choices, so two programs can
//! never save over each other. The panel's Clear and its cancel buttons use it too. The upload states use a different socket, which stays one-way.
use crate::{cancel::Program, policy::Policy};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{
        fs::{DirBuilderExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::Duration,
};

const LIMIT: Duration = Duration::from_secs(10);
const LONGEST: u64 = 16 << 20;

/// `None` means no choice of its own, which the menu calls Automatic.
pub type Item = (String, Option<Policy>);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "ask")]
pub enum Question {
    Choose { drive: String, items: Vec<Item> },
    ForNewFiles { policy: Policy },
    /// SKDrive renamed something, so its choice and kept copy go with it.
    Renamed { drive: String, from: String, to: String },
    /// SKDrive deleted something, so its choice and kept copy go too.
    Deleted { drive: String, path: String },
    /// Empty the list of uploads and downloads that ended, up to this time in seconds since 1970.
    ClearEnded { until: u64 },
    /// Which programs are reading these files? Each is a drive and a path.
    Readers { files: Vec<(String, String)> },
    /// Stop these downloads by ending the programs the person agreed to.
    StopReading { files: Vec<(String, String)>, programs: Vec<Program> },
    /// Save a copy of a new upload on this PC, and take it off the drive. A notification says how it ended.
    CancelUpload { drive: String, path: String },
    /// May the kept copy be opened, or has Google something newer?
    Open { drive: String, path: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "is")]
pub enum Answer {
    /// Saved. `before` puts things back as they were.
    Done { before: Vec<Item> },
    Open { kept: Option<PathBuf> },
    /// The programs that have the files open now.
    Readers { programs: Vec<Program> },
    Failed { why: String },
}

/// `$XDG_RUNTIME_DIR/skdrive/choices.sock`
pub fn socket_in(runtime: &Path) -> PathBuf {
    runtime.join("skdrive/choices.sock")
}

/// Answers until the program ends. Only call this while holding the background program's lock.
pub fn serve(at: &Path, answer: impl Fn(Question) -> Answer + Send + Sync + 'static) -> io::Result<()> {
    let dir = at.parent().ok_or_else(|| io::Error::other("the socket needs a folder"))?;
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    match fs::remove_file(at) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = UnixListener::bind(at)?;
    fs::set_permissions(at, fs::Permissions::from_mode(0o600))?;
    let answer = Arc::new(answer);
    thread::spawn(move || {
        for asker in listener.incoming() {
            let Ok(asker) = asker else {
                thread::sleep(Duration::from_secs(1));
                continue;
            };
            let answer = answer.clone();
            thread::spawn(move || {
                let question = read(&asker).map_err(|e| e.to_string());
                let said = question.map_or_else(|why| Answer::Failed { why }, |q| answer(q));
                let _ = write(&asker, &said);
            });
        }
    });
    Ok(())
}

/// Asks the background program. An error means it isn't running or didn't answer.
pub fn ask(at: &Path, question: &Question) -> io::Result<Answer> {
    let socket = UnixStream::connect(at)?;
    write(&socket, question)?;
    read(&socket)
}

fn write<T: Serialize>(mut to: &UnixStream, what: &T) -> io::Result<()> {
    to.set_write_timeout(Some(LIMIT))?;
    let mut line = serde_json::to_vec(what)?;
    line.push(b'\n');
    to.write_all(&line)
}

fn read<T: for<'a> Deserialize<'a>>(from: &UnixStream) -> io::Result<T> {
    from.set_read_timeout(Some(LIMIT))?;
    let mut line = String::new();
    BufReader::new(from.take(LONGEST)).read_line(&mut line)?;
    Ok(serde_json::from_str(&line)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_gets_its_answer() {
        let d = tempfile::tempdir().unwrap();
        let at = socket_in(d.path());
        let q = Question::Choose { drive: "p".into(), items: vec![("a ü/b".into(), Some(Policy::Keep)), ("c".into(), None)] };
        assert!(ask(&at, &q).is_err());
        let expected = q.clone();
        serve(&at, move |asked| {
            assert_eq!(asked, expected);
            Answer::Done { before: vec![("c".into(), None)] }
        })
        .unwrap();
        assert_eq!(ask(&at, &q).unwrap(), Answer::Done { before: vec![("c".into(), None)] });
        assert_eq!(fs::metadata(&at).unwrap().permissions().mode() & 0o777, 0o600);
        // Nonsense is refused, and the next question still works.
        let s = UnixStream::connect(&at).unwrap();
        (&s).write_all(b"{}\n").unwrap();
        assert!(matches!(read(&s).unwrap(), Answer::Failed { .. }));
        assert!(ask(&at, &q).is_ok());
    }
}
