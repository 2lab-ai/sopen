//! Finding the session (16 §4): `$SOPEN_ORIGIN_SOCK` when it answers `hello`; else the run
//! folders' `<16 hex>.sock` sockets (the uid's, in a 0700 folder of the uid's), each given
//! [`SCAN_HELLO_TIMEOUT`] for its `hello`, connect included. Only a refused connect marks a
//! socket dead — removed then on an exact name, type and owner match; a timeout or a missing
//! answer never removes one.

use super::Context;
use crate::session::{self, NO_SESSION, TMUX_HINT};
use crate::{parse_hello, read_line, Line, Request, MAX_REQUEST, SCAN_HELLO_TIMEOUT};
use std::fs::Metadata;
use std::io::{self, BufReader, Write as _};
use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long `$SOPEN_ORIGIN_SOCK` gets for its `hello`: it crosses the ssh link to A, so more than
/// the scan's 200 ms (16 names no figure for it).
pub const ENV_HELLO_TIMEOUT: Duration = Duration::from_secs(2);

/// The most sockets asked at once (one thread each); a scan asks every socket, batch after batch,
/// each batch within [`SCAN_HELLO_TIMEOUT`].
pub const PROBE_BATCH: usize = 64;

/// The session found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub socket: PathBuf,
    pub label: String,
    pub started: u64,
    /// Found by the scan, not `$SOPEN_ORIGIN_SOCK`.
    pub by_scan: bool,
}

/// Why no session was found; [`std::fmt::Display`] is the sentence, exit 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missing {
    None,
    /// Sessions from more than one machine answer: their labels, sorted.
    Several(Vec<String>),
}

impl std::fmt::Display for Missing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Missing::None => f.write_str(NO_SESSION),
            Missing::Several(labels) => f.write_str(&session::several_origins(labels)),
        }
    }
}

/// The session the client — and `--target origin` — opens through: [`from_env`]'s when it is
/// live, else the scan (a gone or a silent variable alike: the scan may still find one).
pub fn discover(ctx: &Context) -> Result<Found, Missing> {
    match from_env(ctx) {
        EnvSession::Live(found) => Ok(found),
        EnvSession::Unset | EnvSession::Gone | EnvSession::Silent => scan(ctx),
    }
}

/// What `$SOPEN_ORIGIN_SOCK` says ([`from_env`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvSession {
    /// No variable (or an empty one): not in a session.
    Unset,
    /// It answered `hello`.
    Live(Found),
    /// Nothing is there — no file at the path, or a refused connect (16 §4: the only marks of a
    /// dead socket; a clean logout removes B's socket, so a stale variable names nothing).
    Gone,
    /// Something is there that did not answer `hello` in time, or answered something else, or
    /// any other error: never taken for a gone session.
    Silent,
}

/// `$SOPEN_ORIGIN_SOCK`'s session, asked once within [`ENV_HELLO_TIMEOUT`] — never the scan: all a
/// real sopen asks on a plain open (16 §4), so a sopen on B's own desktop is never pulled to A.
/// Nothing is removed, whatever the answer.
pub fn from_env(ctx: &Context) -> EnvSession {
    let Some(socket) = ctx.sock.as_ref() else {
        return EnvSession::Unset;
    };
    let probes = probe_all(std::slice::from_ref(socket), ENV_HELLO_TIMEOUT);
    match probes.into_iter().next() {
        Some(Probe::Live(label, started)) => EnvSession::Live(Found {
            socket: socket.clone(),
            label,
            started,
            by_scan: false,
        }),
        Some(Probe::Refused | Probe::Absent) => EnvSession::Gone,
        Some(Probe::Silent) | None => EnvSession::Silent,
    }
}

/// Says the tmux hint once per shell — the sopen's parent process — when `found` came from the
/// scan inside tmux. The shells it was said to are marked in the socket's own run folder.
pub fn hint(ctx: &Context, found: &Found) {
    if !found.by_scan || !ctx.tmux {
        return;
    }
    let Some(dir) = found.socket.parent() else {
        return;
    };
    let shell = std::os::unix::process::parent_id();
    let first = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(dir.join(format!("{HINT_MARKER}{shell}")))
        .is_ok();
    if first {
        super::say(TMUX_HINT);
        forget_gone_shells(dir, shell);
    }
}

/// The name of a tmux hint's marker, before the shell's process id.
const HINT_MARKER: &str = ".tmux-hint-";

/// Removes the markers of shells that are gone (no process has their id), so they do not pile up.
fn forget_gone_shells(dir: &Path, shell: u32) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name();
        let Some(pid) = name
            .to_str()
            .and_then(|name| name.strip_prefix(HINT_MARKER))
            .and_then(|pid| pid.parse::<u32>().ok())
        else {
            continue;
        };
        if pid != shell && super::sys::process_is_gone(pid) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// What one socket answered.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Probe {
    Live(String, u64),
    /// The connect was refused: nothing listens there.
    Refused,
    /// No file at the path.
    Absent,
    /// No answer in time, or not one this client reads.
    Silent,
}

/// `hello` to every socket at once, each given `budget` from now, connect included.
fn probe_all(sockets: &[PathBuf], budget: Duration) -> Vec<Probe> {
    let deadline = Instant::now() + budget;
    let (tx, rx) = mpsc::channel();
    for (i, socket) in sockets.iter().enumerate() {
        let (tx, socket) = (tx.clone(), socket.clone());
        // A connect can block (a listener whose backlog is full) and std gives it no timeout: each
        // probe has a thread of its own, and one still out at the deadline is left behind.
        let _ = std::thread::Builder::new().spawn(move || {
            let _ = tx.send((i, hello(&socket, deadline)));
        });
    }
    drop(tx);
    let mut probes = vec![Probe::Silent; sockets.len()];
    while let Ok((i, probe)) = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        probes[i] = probe;
    }
    probes
}

fn hello(socket: &Path, deadline: Instant) -> Probe {
    let stream = match UnixStream::connect(socket) {
        Ok(stream) => stream,
        Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => return Probe::Refused,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Probe::Absent,
        Err(_) => return Probe::Silent,
    };
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero()
        || stream.set_read_timeout(Some(left)).is_err()
        || stream.set_write_timeout(Some(left)).is_err()
    {
        return Probe::Silent;
    }
    let Ok(request) = Request::Hello.to_line() else {
        return Probe::Silent;
    };
    if (&stream).write_all(request.as_bytes()).is_err() {
        return Probe::Silent;
    }
    match read_line(&mut BufReader::new(&stream), MAX_REQUEST) {
        Ok(Line::Line(answer)) => parse_hello(&answer).map_or(Probe::Silent, |(label, started)| {
            Probe::Live(label, started)
        }),
        _ => Probe::Silent,
    }
}

/// The run folders' sessions: one live, or the newest of one label; refused with the labels
/// when several machines answer. `SOPEN_ORIGIN` keeps only its label's.
fn scan(ctx: &Context) -> Result<Found, Missing> {
    let mut candidates: Vec<(PathBuf, u64, u64)> = Vec::new();
    let fixed = session::run_dirs(None, None, ctx.uid);
    for dir in session::run_dirs(ctx.xdg_runtime_dir.as_deref(), ctx.home.as_deref(), ctx.uid) {
        let dir = ctx.rooted_if_fixed(dir, &fixed);
        if !is_private_dir(&dir, ctx.uid) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| session::is_socket_name(name))
            .collect();
        names.sort();
        for name in names {
            let path = dir.join(name);
            if let Some(meta) = own_socket(&path, ctx.uid) {
                candidates.push((path, meta.dev(), meta.ino()));
            }
        }
    }
    let mut probes = Vec::with_capacity(candidates.len());
    for batch in candidates.chunks(PROBE_BATCH) {
        let sockets: Vec<PathBuf> = batch.iter().map(|(path, ..)| path.clone()).collect();
        probes.extend(probe_all(&sockets, SCAN_HELLO_TIMEOUT));
    }
    let mut live = Vec::new();
    for ((path, dev, ino), probe) in candidates.into_iter().zip(probes) {
        match probe {
            Probe::Live(label, started) => live.push(Found {
                socket: path,
                label,
                started,
                by_scan: true,
            }),
            Probe::Refused => remove_dead(&path, dev, ino, ctx.uid),
            // Gone since the listing: nothing to remove.
            Probe::Absent | Probe::Silent => {}
        }
    }
    if let Some(pick) = &ctx.pick {
        live.retain(|found| found.label == *pick);
    }
    let mut labels: Vec<String> = live.iter().map(|found| found.label.clone()).collect();
    labels.sort();
    labels.dedup();
    if labels.len() > 1 {
        return Err(Missing::Several(labels));
    }
    live.into_iter()
        .max_by(|a, b| {
            a.started
                .cmp(&b.started)
                .then_with(|| a.socket.cmp(&b.socket))
        })
        .ok_or(Missing::None)
}

/// A folder (not a link) of the uid's that no one else may enter: `mode & 077 == 0`.
fn is_private_dir(dir: &Path, uid: u32) -> bool {
    std::fs::symlink_metadata(dir).is_ok_and(|meta| {
        meta.file_type().is_dir() && meta.uid() == uid && meta.mode() & 0o077 == 0
    })
}

/// `path` itself (not through a link) is a socket of the uid's.
fn own_socket(path: &Path, uid: u32) -> Option<Metadata> {
    std::fs::symlink_metadata(path)
        .ok()
        .filter(|meta| meta.file_type().is_socket() && meta.uid() == uid)
}

/// A refused socket, removed when it is still the very socket the scan listed: its name was
/// matched by the listing, its type and owner are checked again, and its device and inode are the
/// ones the scan saw.
fn remove_dead(path: &Path, dev: u64, ino: u64, uid: u32) {
    if own_socket(path, uid).is_some_and(|meta| meta.dev() == dev && meta.ino() == ino) {
        let _ = std::fs::remove_file(path);
    }
}
