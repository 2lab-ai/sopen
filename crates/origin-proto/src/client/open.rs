//! An open sent to A (16 §4): each path resolved on B, one `open`, connected until A's `ended`.
//! What the protocol cannot carry is refused here before A is asked anything — A checks again
//! whatever B sent. [`open`] is the client's whole run; a real sopen, which finds its session by
//! its own order (`forward::choose`), uses [`request`] and [`ask`] — the same steps.

use super::discover::{self, Found};
use super::is_foreign;
use super::{print, say, Context};
use crate::session;
use crate::{
    ended_line, exit_code, parse_open_answer, read_line, Answer, Flags, Line, PathProblem, Refusal,
    Request, MAX_PATHS, MAX_REQUEST, OPEN_ANSWER_TIMEOUT,
};
use std::ffi::OsString;
use std::io::{self, BufReader, Read, Write as _};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc;
use std::time::Instant;

/// Opens `paths` on A; the exit code.
pub fn open(ctx: &Context, paths: &[OsString], flags: Flags) -> u8 {
    // `host:path` or an address: this sopen opens only this machine's files, said with the label.
    if paths
        .iter()
        .any(|path| path.to_str().is_some_and(is_foreign))
    {
        return match discover::discover(ctx) {
            Ok(found) => {
                discover::hint(ctx, &found);
                say(&session::only_this_machine(&found.label));
                2
            }
            Err(missing) => {
                say(&missing.to_string());
                1
            }
        };
    }
    let line = match request(paths, flags) {
        Ok(line) => line,
        Err(code) => return code,
    };
    let found = match discover::discover(ctx) {
        Ok(found) => found,
        Err(missing) => {
            say(&missing.to_string());
            return 1;
        }
    };
    discover::hint(ctx, &found);
    ask(&found, &line)
}

/// The `open` request's line for `paths` (local paths of B's, not `host:path` — the caller has
/// refused those), each resolved on B (`realpath`); else what is wrong, said, and the exit code.
pub fn request(paths: &[OsString], flags: Flags) -> Result<String, u8> {
    if paths.len() > MAX_PATHS {
        say(&Refusal::TooManyPaths.to_string());
        return Err(1);
    }
    let mut resolved = Vec::with_capacity(paths.len());
    for (i, path) in paths.iter().enumerate() {
        let real = match std::fs::canonicalize(path) {
            Ok(real) => real,
            Err(e) => {
                say(&format!("{}: {e}", Path::new(path).display()));
                return Err(1);
            }
        };
        match real.into_os_string().into_string() {
            Ok(real) => resolved.push(real),
            Err(_) => {
                say(&Refusal::Path(i, PathProblem::NotUtf8).to_string());
                return Err(1);
            }
        }
    }
    let request = Request::Open {
        paths: resolved,
        flags,
    };
    request.to_line().map_err(|refusal| {
        say(&refusal.to_string());
        1
    })
}

/// Sends `line` ([`request`]) to `found` and stays until A's `ended`; `opened on <label>` or the
/// fixed sentence, A's code as the exit code. Ctrl+C here ends this process with the default
/// signal disposition: the connection closes, and A's window stays (16 §6.1 "The end").
pub fn ask(found: &Found, line: &str) -> u8 {
    let label = &found.label;
    let deadline = Instant::now() + OPEN_ANSWER_TIMEOUT;
    let late = || {
        say(&format!(
            "the session to {label} did not answer the open within {} s",
            OPEN_ANSWER_TIMEOUT.as_secs()
        ));
        1
    };
    let stream = match connect_by(&found.socket, deadline, spawn_thread) {
        Some(Ok(stream)) => stream,
        Some(Err(e)) => {
            say(&format!("cannot reach the session to {label}: {e}"));
            return 1;
        }
        None => return late(),
    };
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() || timeout_set(stream.set_write_timeout(Some(left))).is_err() {
        return late();
    }
    if let Err(e) = (&stream).write_all(line.as_bytes()) {
        if timed_out(&e) {
            return late();
        }
        say(&format!("cannot reach the session to {label}: {e}"));
        return 1;
    }
    let mut reader = BufReader::new(Bounded {
        stream: &stream,
        until: Some(deadline),
    });
    let mut started = false;
    loop {
        let answer = match read_line(&mut reader, MAX_REQUEST) {
            Ok(Line::Line(answer)) => parse_open_answer(&answer),
            Ok(Line::TooLong) => None,
            Err(e) if !started && timed_out(&e) => return late(),
            Ok(Line::End) | Err(_) => {
                say(&if started {
                    format!("the session to {label} ended before sopen there did")
                } else {
                    format!("the session to {label} closed before it answered")
                });
                return 1;
            }
        };
        match answer {
            Some(Answer::Started) => {
                started = true;
                reader.get_mut().until = None;
            }
            Some(Answer::Refused(msg)) => {
                say(&msg);
                return 1;
            }
            Some(Answer::Ended(code)) => {
                let text = ended_line(label, code);
                if code == 0 {
                    print(&text);
                } else {
                    say(&text);
                }
                return exit_code(code);
            }
            Some(Answer::Hello { .. }) | None => {
                say(&format!("{label} answered what this sopen does not read"));
                return 1;
            }
        }
    }
}

/// A connect to `socket` by `deadline`, or `None` past it: std gives a connect no timeout (it can
/// wait on a listener whose backlog is full), so it runs on a thread of its own, left behind
/// when late.
pub(crate) fn connect_by(
    socket: &Path,
    deadline: Instant,
    spawn: Spawn,
) -> Option<io::Result<UnixStream>> {
    let (tx, rx) = mpsc::channel();
    let target = socket.to_path_buf();
    // No thread, no connect: one without the deadline could wait forever.
    if let Err(e) = spawn(Box::new(move || {
        let _ = tx.send(UnixStream::connect(target));
    })) {
        return Some(Err(e));
    }
    rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .ok()
}

/// How [`connect_by`] starts its thread (the tests pass one that fails).
pub(crate) type Spawn = fn(Box<dyn FnOnce() + Send>) -> io::Result<()>;

/// A thread of its own.
fn spawn_thread(work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
    std::thread::Builder::new().spawn(work).map(drop)
}

/// A socket timeout's setting, where a peer that has closed is no error on macOS: its kernel
/// refuses the option then (EINVAL), and a read of what the peer left before closing — A's answer
/// — or a write that meets the close never blocks, so they go ahead without it. Any other error,
/// std's own `InvalidInput` (no OS code) and EINVAL elsewhere included, is still one.
fn timeout_set(set: io::Result<()>) -> io::Result<()> {
    match set {
        Err(e) if peer_closed(&e) => Ok(()),
        other => other,
    }
}

/// Measured: the socket-pair test gets EINVAL (22; std only, no libc crate) from a closed peer's
/// socket on macOS.
#[cfg(target_os = "macos")]
fn peer_closed(e: &io::Error) -> bool {
    e.raw_os_error() == Some(22)
}

/// Elsewhere every error of the setting is one.
#[cfg(not(target_os = "macos"))]
fn peer_closed(_: &io::Error) -> bool {
    false
}

/// A socket timeout, as a read or write with `SO_RCVTIMEO` / `SO_SNDTIMEO` reports it.
fn timed_out(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

/// The stream, every read bounded by what is left until `until` (none once it is `None`), so a
/// line that trickles in cannot outlast the deadline.
pub(crate) struct Bounded<'a> {
    pub(crate) stream: &'a UnixStream,
    pub(crate) until: Option<Instant>,
}

impl Read for Bounded<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let timeout = match self.until {
            None => None,
            Some(until) => {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                Some(left)
            }
        };
        timeout_set(self.stream.set_read_timeout(timeout))?;
        (&mut &*self.stream).read(buf)
    }
}
