//! An open sent to A (16 §4): each path resolved on B, one `open`, connected until A's `ended`;
//! or an address on B's own loopback, one `address` ([`crate::address`]), the same way. What the
//! protocol cannot carry is refused here before A is asked anything — A checks again whatever B
//! sent. [`open`] is the client's whole run; a real sopen, which finds its session by its own
//! order (`forward::choose`), uses [`request`], [`address_request`] and [`ask`] — the same steps.

use super::discover::{self, Found};
use super::is_foreign;
use super::{print, say, Context};
use crate::session;
use crate::{
    address, ended_line, exit_code, parse_open_answer, read_line, Address, AddressProblem, Answer,
    Flags, Line, PathProblem, Refusal, Request, MAX_PATHS, MAX_REQUEST, OPEN_ANSWER_TIMEOUT,
};
use std::ffi::OsString;
use std::io::{self, BufReader, Read, Write as _};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc;
use std::time::Instant;

/// Opens `paths` on A; the exit code.
pub fn open(ctx: &Context, paths: &[OsString], flags: Flags) -> u8 {
    // An `http(s)://` address: on B's loopback it goes to A alone (16 §4); else refused below.
    if paths
        .iter()
        .any(|path| path.to_str().and_then(address::parse).is_some())
    {
        return open_address(ctx, paths, flags);
    }
    // `host:path`: this sopen opens only this machine's files, said with the label.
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

/// An address among `paths` (16 §4): on B's loopback, alone and without `--hex`, it is sent as
/// one `address`; A's window closing ends the run with A's code. Anything else is refused with
/// its sentence (exit 2), the session's label in it, A asked nothing: an address that does not
/// go through first ([`address_request`]), then one beside anything else ([`session::ADDRESS_ALONE`]).
fn open_address(ctx: &Context, paths: &[OsString], flags: Flags) -> u8 {
    let found = match discover::discover(ctx) {
        Ok(found) => found,
        Err(missing) => {
            say(&missing.to_string());
            return 1;
        }
    };
    discover::hint(ctx, &found);
    let mut asked = None;
    for parsed in paths
        .iter()
        .filter_map(|path| path.to_str().and_then(address::parse))
    {
        match address_request(parsed, &found.label) {
            Ok(request) => asked = asked.or(Some(request)),
            Err(sentence) => {
                say(&sentence);
                return 2;
            }
        }
    }
    match asked {
        Some((line, shown)) if paths.len() == 1 && !flags.hex => ask_address(&found, &line, &shown),
        _ => {
            say(session::ADDRESS_ALONE);
            2
        }
    }
}

/// The `address` request's line for `parsed` ([`address::parse`]'s reading of B's argument) and
/// the address as it is shown; else the sentence it is refused with (exit 2) — another host or
/// scheme: [`session::only_this_machine`]; a user or password: [`session::address_with_user`];
/// any other rule of the session's: [`session::address_refused`].
pub fn address_request(
    parsed: Result<Address, AddressProblem>,
    label: &str,
) -> Result<(String, String), String> {
    let refused = |problem| match problem {
        AddressProblem::Host | AddressProblem::Scheme => session::only_this_machine(label),
        AddressProblem::UserInfo => session::address_with_user(label),
        problem => session::address_refused(problem),
    };
    let address = parsed.map_err(refused)?;
    let shown = address.shown();
    match Request::Address(address).to_line() {
        Ok(line) => Ok((line, shown)),
        Err(Refusal::Address(problem)) => Err(refused(problem)),
        Err(refusal) => Err(refusal.to_string()),
    }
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
    ask_for(found, line, None)
}

/// [`ask`] for an `address` request ([`address_request`]): `opened <shown> on <label>` for 0;
/// an A older than the op — which refuses it with [`session::OLDER_FIELD`] or
/// [`session::OLDER_OP`] — is said as such ([`session::older_origin`]), exit 1.
pub fn ask_address(found: &Found, line: &str, shown: &str) -> u8 {
    ask_for(found, line, Some(shown))
}

/// What B says for A's refusal of a request: an address's `shown` with an older A's sentence is
/// [`session::older_origin`]; anything else A's own sentence.
pub fn refused_line(label: &str, msg: &str, address: Option<&str>) -> String {
    match address {
        Some(_) if msg == session::OLDER_FIELD || msg == session::OLDER_OP => {
            session::older_origin(label)
        }
        _ => msg.to_string(),
    }
}

fn ask_for(found: &Found, line: &str, address: Option<&str>) -> u8 {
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
                say(&refused_line(label, &msg, address));
                return 1;
            }
            Some(Answer::Ended(code)) => {
                let text = match address {
                    Some(shown) if code == 0 => session::opened_address(shown, label),
                    _ => ended_line(label, code),
                };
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
