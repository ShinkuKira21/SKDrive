//! Live upload progress, asked over rclone's private socket.
//!
//! It is an extra. It never decides whether a file is on Google: only the buffer records do.
//! Rule numbers here refer to docs/feats/upload-status/design-live-progress.md.
use crate::buffer::{Scan, State};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use socket2::{Domain, SockAddr, Socket, Type};
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    path::Path,
    time::{Duration, Instant},
};

/// Rule 8.
const LIMIT: Duration = Duration::from_secs(1);
const MAX_REPLY: u64 = 4 << 20;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Progress {
    Uploading {
        /// 0 to 99 (rule 3). It can go down (rule 5). `None` until rclone gives figures.
        percent: Option<u8>,
        sent: u64,
        /// Bytes a second. `None` until rclone knows (rule 4).
        speed: Option<f64>,
        seconds_left: Option<u64>,
    },
    /// The upload failed this many times and rclone will try again (rule 6).
    Retrying { tries: u32 },
}

#[derive(Deserialize)]
struct Queue {
    queue: Vec<Queued>,
}

#[derive(Deserialize)]
struct Queued {
    name: String,
    uploading: bool,
    #[serde(default)]
    tries: u32,
}

#[derive(Default, Deserialize)]
struct Stats {
    /// Left out when nothing is moving.
    #[serde(default)]
    transferring: Vec<Transfer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Transfer {
    name: String,
    #[serde(default)]
    size: i64,
    #[serde(default)]
    bytes: i64,
    #[serde(default)]
    speed_avg: Option<f64>,
    /// Downloads into the buffer have none.
    #[serde(default)]
    dst_fs: Option<String>,
}

/// Progress for the files in `files` that are waiting (rule 2), keyed by path. Files with
/// nothing to add are left out, and so is everything when rclone can't be asked (rule 7).
pub fn of(files: &Scan, socket: &Path) -> BTreeMap<String, Progress> {
    if !files.values().any(|f| f.state == State::Waiting) {
        return BTreeMap::new();
    }
    let ask = || Ok::<_, io::Error>((call::<Queue>(socket, "vfs/queue")?, call::<Stats>(socket, "core/stats")?));
    ask().map(|(q, s)| combine(files, q, &s)).unwrap_or_default()
}

fn combine(files: &Scan, queue: Queue, stats: &Stats) -> BTreeMap<String, Progress> {
    let mut transfers = BTreeMap::new();
    for t in &stats.transferring {
        // If a name is there twice, the upload is the one with a destination.
        if t.dst_fs.is_some() || !transfers.contains_key(t.name.as_str()) {
            transfers.insert(t.name.as_str(), t);
        }
    }
    let waiting = |q: &Queued| files.get(&q.name).is_some_and(|f| f.state == State::Waiting);
    queue
        .queue
        .into_iter()
        .filter(waiting)
        .filter_map(|q| {
            let progress = match (q.uploading, q.tries) {
                (true, _) => uploading(transfers.get(q.name.as_str()).copied()),
                (false, 0) => return None,
                (false, tries) => Progress::Retrying { tries },
            };
            Some((q.name, progress))
        })
        .collect()
}

fn uploading(t: Option<&Transfer>) -> Progress {
    let Some(t) = t else {
        return Progress::Uploading { percent: None, sent: 0, speed: None, seconds_left: None };
    };
    let (size, sent) = (t.size.max(0) as u64, t.bytes.max(0) as u64);
    let speed = t.speed_avg.filter(|s| s.is_finite() && *s > 0.0);
    Progress::Uploading {
        percent: (size > 0).then(|| (u128::from(sent) * 100 / u128::from(size)).min(99) as u8),
        sent,
        speed,
        seconds_left: speed.filter(|_| size > 0).map(|s| (size.saturating_sub(sent) as f64 / s).ceil() as u64),
    }
}

/// Rule 9: only ever called with the two read-only questions above.
fn call<T: DeserializeOwned>(socket: &Path, question: &str) -> io::Result<T> {
    let end = Instant::now() + LIMIT;
    let left = || {
        let left = end.saturating_duration_since(Instant::now());
        // A timeout of zero would mean no limit at all.
        if left.is_zero() { Err(io::Error::from(io::ErrorKind::TimedOut)) } else { Ok(Some(left)) }
    };
    let mut s = Socket::new(Domain::UNIX, Type::STREAM, None)?;
    // On Linux this limits connecting too, which can block when rclone is stuck.
    s.set_write_timeout(left()?)?;
    s.connect(&SockAddr::unix(socket)?)?;
    s.write_all(
        format!("POST /{question} HTTP/1.0\r\nHost: skdrive\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}")
            .as_bytes(),
    )?;
    let (mut reply, mut part) = (vec![], [0; 16 << 10]);
    loop {
        s.set_read_timeout(left()?)?;
        match s.read(&mut part) {
            Ok(0) => break,
            Ok(n) => reply.extend_from_slice(&part[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
        if reply.len() as u64 > MAX_REPLY {
            return Err(io::Error::other("the reply is too long"));
        }
    }
    let split = reply.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| io::Error::other("the reply isn't HTTP"))?;
    if reply.split(|b| *b == b' ').nth(1) != Some(b"200") {
        return Err(io::Error::other(format!("rclone refused {question}")));
    }
    Ok(serde_json::from_slice(&reply[split + 4..])?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::Entry;
    use std::{os::unix::net::UnixListener, thread};

    fn files(state: State) -> Scan {
        Scan::from([("f".to_string(), Entry { size: 60, state, modified: String::new() })])
    }
    fn show(state: State, queue: &str, stats: &str) -> Option<Progress> {
        let q = serde_json::from_str(&format!(r#"{{"queue":[{queue}]}}"#)).unwrap();
        let s = serde_json::from_str(&format!(r#"{{"transferring":[{stats}]}}"#)).unwrap();
        combine(&files(state), q, &s).remove("f")
    }
    const UP: &str = r#"{"name":"f","uploading":true,"tries":1}"#;

    #[test]
    fn worked_examples() {
        let up = |percent, sent, speed, seconds_left| Some(Progress::Uploading { percent, sent, speed, seconds_left });
        use State::Waiting as W;
        assert_eq!(show(W, r#"{"name":"f","uploading":false,"tries":0}"#, ""), None);
        assert_eq!(show(W, UP, r#"{"name":"f","size":60,"bytes":30,"speedAvg":6}"#), up(Some(50), 30, Some(6.0), Some(5)));
        assert_eq!(show(W, UP, r#"{"name":"f","size":60,"bytes":1,"speedAvg":0,"eta":null}"#), up(Some(1), 1, None, None));
        assert_eq!(show(W, UP, r#"{"name":"f","size":60,"bytes":60,"speedAvg":6}"#), up(Some(99), 60, Some(6.0), Some(0)));
        assert_eq!(show(W, r#"{"name":"f","uploading":false,"tries":3}"#, ""), Some(Progress::Retrying { tries: 3 }));
        assert_eq!(show(W, "", r#"{"name":"f","size":60,"bytes":30}"#), None);
        assert_eq!(show(State::OnGoogle, UP, r#"{"name":"f","size":60,"bytes":60}"#), None);
    }

    #[test]
    fn rule_2_an_unknown_file_has_no_progress() {
        assert_eq!(show(State::Unknown, UP, r#"{"name":"f","size":60,"bytes":30}"#), None);
    }

    #[test]
    fn a_download_of_the_same_name_is_not_mistaken_for_the_upload() {
        let (up, down) = (r#"{"name":"f","size":60,"bytes":30,"dstFs":"g:"}"#, r#"{"name":"f","size":60,"bytes":6}"#);
        for both in [format!("{up},{down}"), format!("{down},{up}")] {
            assert!(matches!(show(State::Waiting, UP, &both), Some(Progress::Uploading { percent: Some(50), .. })));
        }
    }

    #[test]
    fn odd_figures_are_left_out() {
        let none = Some(Progress::Uploading { percent: None, sent: 0, speed: None, seconds_left: None });
        assert_eq!(show(State::Waiting, UP, ""), none);
        assert_eq!(show(State::Waiting, UP, r#"{"name":"f","size":-1,"bytes":-1,"speedAvg":-5}"#), none);
        assert!(matches!(
            show(State::Waiting, UP, r#"{"name":"f","size":60,"bytes":90,"speedAvg":1}"#),
            Some(Progress::Uploading { percent: Some(99), seconds_left: Some(0), .. })
        ));
    }

    /// Answers every question with `reply`, a piece at a time.
    fn server(reply: Vec<Vec<u8>>, pause: Duration) -> (tempfile::TempDir, std::path::PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let at = d.path().join("s");
        let l = UnixListener::bind(&at).unwrap();
        thread::spawn(move || {
            for c in l.incoming() {
                let (mut c, reply) = (c.unwrap(), reply.clone());
                thread::spawn(move || {
                    let _ = c.read(&mut [0; 4096]);
                    for part in reply {
                        if c.write_all(&part).is_err() {
                            return;
                        }
                        thread::sleep(pause);
                    }
                });
            }
        });
        (d, at)
    }

    #[test]
    fn a_good_reply_in_pieces_is_read() {
        let body = r#"{"queue":[{"name":"f","uploading":false,"tries":2}]}"#;
        let parts = vec![b"HTTP/1.0 200 OK\r\n\r".to_vec(), b"\n".to_vec(), body.into()];
        let (_d, at) = server(parts, Duration::from_millis(20));
        assert_eq!(of(&files(State::Waiting), &at)["f"], Progress::Retrying { tries: 2 });
    }

    #[test]
    fn rule_7_no_clear_answer_means_no_progress() {
        let d = tempfile::tempdir().unwrap();
        let leftover = d.path().join("leftover");
        drop(UnixListener::bind(&leftover).unwrap());
        for at in [d.path().join("missing"), leftover, d.path().join("x".repeat(300))] {
            assert!(of(&files(State::Waiting), &at).is_empty());
        }
        for reply in ["", "nonsense", "HTTP/1.0 403 Forbidden\r\n\r\n{\"queue\":[]}", "HTTP/1.0 200 OK\r\n\r\n{\"other\":1}", "HTTP/1.0 200 OK\r\n\r\n{\"que"] {
            let (_d, at) = server(vec![reply.into()], Duration::ZERO);
            assert!(call::<Queue>(&at, "vfs/queue").is_err(), "{reply}");
            assert!(of(&files(State::Waiting), &at).is_empty());
        }
    }

    #[test]
    fn rule_8_slow_stuck_and_endless_replies_are_given_up() {
        let timed = |at: &Path| {
            let begun = Instant::now();
            assert!(call::<Queue>(at, "vfs/queue").is_err());
            begun.elapsed()
        };
        let slow = Duration::from_millis(1500);
        // A byte at a time never trips a limit on single reads, only one on the whole question.
        let (_a, drip) = server(vec![b"x".to_vec(); 100], Duration::from_millis(50));
        assert!(timed(&drip) < slow);
        let (_b, endless) = server(vec![vec![b'x'; 1 << 20]; 6], Duration::ZERO);
        assert!(timed(&endless) < slow);
        // Nobody accepts, and the line is full, so connecting itself blocks.
        let d = tempfile::tempdir().unwrap();
        let at = d.path().join("s");
        let l = Socket::new(Domain::UNIX, Type::STREAM, None).unwrap();
        l.bind(&SockAddr::unix(&at).unwrap()).unwrap();
        l.listen(0).unwrap();
        let _held = std::os::unix::net::UnixStream::connect(&at).unwrap();
        let took = timed(&at);
        assert!(took >= Duration::from_millis(900) && took < slow, "{took:?}");
    }
}
