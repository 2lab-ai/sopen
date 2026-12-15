//! A's side of the protocol (16 §6, §7): the listener in A's private state folder, one thread a
//! connection. A request is read within `REQUEST_READ_TIMEOUT` (at most `MAX_REQUEST` bytes) and
//! parsed by `origin_proto` — the whitelist and the path rules are its one copy. `hello` gets the
//! label and the session's start; `open` gets each path stat'ed over the session's SFTP (a
//! missing one: the fixed `no such file on <B>`), then `started` within `OPEN_ANSWER_TIMEOUT`,
//! a child per path, and — once they have all ended — `ended` with a code and nothing else (the
//! children's own output stays in A's log: it can name A's paths).
//!
//! **The child**: `<sopen> --here --from-origin <B> [--gui] [--hex] -- B:/abs`, in a session of
//! its own (`setsid`), stdin `/dev/null`, stdout and stderr a 0600 file of its own in the state
//! folder — `origin-<unix ms>-<random>.log`, an exclusive create, never a pipe: the window
//! outlives `sopen ssh`, and a write to a closed pipe would end it mid-save. Each log is held by
//! a lock the child takes on it at its start and keeps until it ends (`origin::hold_log`), so at
//! each child's start the logs past the newest [`KEEP_LOGS`] that no live child holds — of this
//! session or another — are removed. The child goes to A's home itself (`--from-origin`):
//! `spawn` sets no working folder.
//!
//! **An address** (`address`, 16 §6, owner message 40 item 9) — B's own loopback, checked again
//! by `parse_request` — is one child: `<sopen> --here --from-origin <B> --address`
//! ([`address_child_args`]), started, logged and waited for as a file's; there is nothing to
//! stat. Its input is the session's pipe: the address `<scheme>://<host>:<port><path>` on its
//! first line (never its command line, which `ps` shows every user, nor its environment, which
//! what it starts inherits), and the write end this process keeps — so the pipe's end, `sopen B`
//! gone however it went, is the session's end to the child (its tunnel closes then). The child opens the tunnel and the window (`origin::tunnel`).
//!
//! **Limits** (16 §7): at most `MAX_CHILDREN` alive and `MAX_OPENS_PER_MINUTE` started in any
//! minute for this session, a request's paths counted one each and an address as one; B's Ctrl+C
//! closes the connection only, never A's window.

use crate::remote::RemoteFs;
use origin_proto::{
    ended_code, parse_request, read_line, Answer, Flags, Line, Refusal, Request, MAX_CHILDREN,
    MAX_OPENS_PER_MINUTE, MAX_REQUEST, OPEN_ANSWER_TIMEOUT, REQUEST_READ_TIMEOUT,
};
use std::collections::VecDeque;
use std::io::{self, BufReader, Read, Write as _};
use std::os::fd::{AsRawFd as _, OwnedFd};
use std::os::unix::fs::OpenOptionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// The child's logs kept (16 §6).
pub const KEEP_LOGS: usize = 20;

/// How long the stat of an open's paths may take: within `OPEN_ANSWER_TIMEOUT`, with room for
/// the connect and the answer on B's side.
const STAT_LIMIT: Duration = Duration::from_secs(8);

/// Connections handled at once; past it a connection is closed at once (B's root or B's uid
/// can connect as often as it likes, 16 §7's threat model).
const MAX_CONNECTIONS: usize = 32;

/// Stats left waiting on the session's connection at most (one an open): past them an open is
/// refused at once — an SFTP that stopped answering cannot pile up threads.
pub const MAX_STATS: usize = MAX_CHILDREN;

/// The variable that hands the child the session's control path (`--from-origin`, 16 §6).
pub const CONTROL_ENV: &str = "SOPEN_ORIGIN_CONTROL";

/// One session's handler.
pub struct Handler {
    /// A's short host name (B prints it, and picks among sessions by it).
    pub label: String,
    /// When the session started, in Unix seconds.
    pub started: u64,
    /// B, as the owner typed it: the destination of every child's source.
    pub dest: String,
    /// A's state folder: the children's logs.
    pub state_dir: PathBuf,
    /// The session's master (handed to the child).
    pub control: PathBuf,
    /// A's sopen (tests: a stand-in).
    pub program: PathBuf,
    /// The session's SFTP, for the stats.
    pub fs: Arc<Mutex<Box<dyn RemoteFs + Send>>>,
    limits: Mutex<Limits>,
    /// How long an open's stats may take ([`STAT_LIMIT`]; tests: less).
    pub(crate) stat_limit: Duration,
    /// How a child's wait gets its thread (tests: one that fails).
    pub(crate) spawn_thread: Spawn,
    /// Stat workers under way or waiting on the session's connection ([`MAX_STATS`]).
    stats: Arc<AtomicUsize>,
}

/// One stat worker counted in [`Handler::stats`] until this goes — with the worker, or with its
/// thread's failed start.
struct Counted(Arc<AtomicUsize>);

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A thread for `work`, or the error; `work` is dropped then.
pub(crate) type Spawn = fn(Box<dyn FnOnce() + Send>) -> io::Result<()>;

/// A thread of its own for a child's wait.
fn spawn_thread(work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
    std::thread::Builder::new()
        .name("sopen-origin-child".into())
        .spawn(work)
        .map(drop)
}

#[derive(Default)]
struct Limits {
    alive: usize,
    opens: VecDeque<Instant>,
    connections: usize,
}

impl Handler {
    pub fn new(
        label: String,
        started: u64,
        dest: String,
        state_dir: PathBuf,
        control: PathBuf,
        program: PathBuf,
        fs: Arc<Mutex<Box<dyn RemoteFs + Send>>>,
    ) -> Handler {
        Handler {
            label,
            started,
            dest,
            state_dir,
            control,
            program,
            fs,
            limits: Mutex::default(),
            stat_limit: STAT_LIMIT,
            spawn_thread,
            stats: Arc::default(),
        }
    }

    fn limits(&self) -> std::sync::MutexGuard<'_, Limits> {
        self.limits.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// `n` children taken from the limits, or the refusal.
    fn take(&self, n: usize, now: Instant) -> Result<(), Refusal> {
        let mut limits = self.limits();
        while limits
            .opens
            .front()
            .is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(60))
        {
            limits.opens.pop_front();
        }
        if limits.alive + n > MAX_CHILDREN {
            return Err(Refusal::Busy);
        }
        if limits.opens.len() + n > MAX_OPENS_PER_MINUTE {
            return Err(Refusal::Rate);
        }
        limits.alive += n;
        limits.opens.extend(std::iter::repeat_n(now, n));
        Ok(())
    }

    fn release(&self, n: usize) {
        let mut limits = self.limits();
        limits.alive = limits.alive.saturating_sub(n);
    }

    /// The children of this session alive now.
    pub fn alive(&self) -> usize {
        self.limits().alive
    }

    /// The stats under way or waiting on the session's connection now.
    pub fn stats(&self) -> usize {
        self.stats.load(Ordering::SeqCst)
    }
}

/// Accepts on `listener` for as long as the process lives, a thread each connection.
pub fn serve(listener: UnixListener, handler: Arc<Handler>) -> io::Result<()> {
    std::thread::Builder::new()
        .name("sopen-origin-accept".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                {
                    let mut limits = handler.limits();
                    if limits.connections >= MAX_CONNECTIONS {
                        continue;
                    }
                    limits.connections += 1;
                }
                let handler = handler.clone();
                let spawned = std::thread::Builder::new()
                    .name("sopen-origin-conn".into())
                    .spawn({
                        let handler = handler.clone();
                        move || {
                            connection(&handler, &stream);
                            handler.limits().connections -= 1;
                        }
                    });
                if spawned.is_err() {
                    handler.limits().connections -= 1;
                }
            }
        })
        .map(drop)
}

/// One connection: its request, its answers.
pub fn connection(handler: &Handler, stream: &UnixStream) {
    let mut reader = BufReader::new(Bounded {
        stream,
        until: Instant::now() + REQUEST_READ_TIMEOUT,
    });
    let line = match read_line(&mut reader, MAX_REQUEST) {
        Ok(Line::Line(line)) => line,
        Ok(Line::TooLong) => return answer(stream, &Answer::Refused(Refusal::TooLong.to_string())),
        // Nothing in time, or nothing at all: nothing is said.
        Ok(Line::End) | Err(_) => return,
    };
    match parse_request(&line) {
        Err(refusal) => answer(stream, &Answer::Refused(refusal.to_string())),
        Ok(Request::Hello) => answer(
            stream,
            &Answer::Hello {
                label: handler.label.clone(),
                started: handler.started,
            },
        ),
        Ok(Request::Open { paths, flags }) => open(handler, stream, paths, flags),
        Ok(Request::Address(address)) => show(handler, stream, &address),
    }
}

/// One answer line; a peer gone is not an error (B's Ctrl+C).
fn answer(stream: &UnixStream, answer: &Answer) {
    let _ = (&mut &*stream).write_all(answer.to_line().as_bytes());
}

/// An `open` of `paths` (each already checked by `parse_request`).
fn open(handler: &Handler, stream: &UnixStream, paths: Vec<String>, flags: Flags) {
    let n = paths.len();
    if let Err(refusal) = handler.take(n, Instant::now()) {
        return answer(stream, &Answer::Refused(refusal.to_string()));
    }
    if let Err(refusal) = stat_all(handler, &paths) {
        handler.release(n);
        return answer(stream, &Answer::Refused(refusal));
    }
    answer(stream, &Answer::Started);
    let children = paths
        .iter()
        .map(|path| (child_args(&handler.dest, path, flags), None))
        .collect();
    run_children(handler, stream, children);
}

/// An `address` (checked by `parse_request`): one child, its window held to the tunnel's
/// origin; nothing to stat.
fn show(handler: &Handler, stream: &UnixStream, address: &origin_proto::Address) {
    if let Err(refusal) = handler.take(1, Instant::now()) {
        return answer(stream, &Answer::Refused(refusal.to_string()));
    }
    answer(stream, &Answer::Started);
    run_children(
        handler,
        stream,
        vec![(address_child_args(&handler.dest), Some(address.url()))],
    );
}

/// Starts a child for each of `children` (its words after the program, and an address child's
/// address; each taken from the limits already), waits for them all, and answers `ended` with
/// one code.
fn run_children(
    handler: &Handler,
    stream: &UnixStream,
    children: Vec<(Vec<String>, Option<String>)>,
) {
    let n = children.len();
    let (tx, rx) = mpsc::channel();
    // Children whose wait got no thread: waited for here, once the others are started.
    let mut here = Vec::new();
    for (i, (args, address)) in children.iter().enumerate() {
        match spawn_child(handler, args, address.as_deref()) {
            Ok((child, session)) => here.extend(wait_for(handler, child, session, i, tx.clone())),
            Err(e) => {
                let what = args.last().map_or("", String::as_str);
                crate::debug!("cannot start sopen for {}: {e}", crate::url::redacted(what));
                let _ = tx.send((i, 1));
            }
        }
    }
    for (i, mut child, session) in here {
        let _ = tx.send((i, child.wait().map_or(1, ended_code)));
        drop(session);
    }
    drop(tx);
    // Each child's end gives its place back, once, whether or not B is still there to hear; an
    // end not heard is a failure, never 0.
    let mut codes: Vec<Option<i64>> = vec![None; n];
    for _ in 0..n {
        let Ok((i, code)) = rx.recv() else { break };
        handler.release(1);
        codes[i] = Some(code);
    }
    let unheard = codes.iter().filter(|c| c.is_none()).count();
    handler.release(unheard);
    let code = codes
        .into_iter()
        .map(|c| c.unwrap_or(1))
        .find(|&c| c != 0)
        .unwrap_or(0);
    answer(stream, &Answer::Ended(code));
}

/// Waits for `child` on a thread of its own; its code goes to `tx` as `(i, code)`. Without a
/// thread the child comes back, to be waited for by the caller.
fn wait_for(
    handler: &Handler,
    child: crate::spawn::Child,
    session: Option<OwnedFd>,
    i: usize,
    tx: mpsc::Sender<(usize, i64)>,
) -> Option<(usize, crate::spawn::Child, Option<OwnedFd>)> {
    let slot = Arc::new(Mutex::new(Some((child, session))));
    let theirs = slot.clone();
    let spawned = (handler.spawn_thread)(Box::new(move || {
        let taken = theirs.lock().unwrap_or_else(|p| p.into_inner()).take();
        if let Some((mut child, session)) = taken {
            let code = child.wait().map_or(1, ended_code);
            // The session's pipe goes with the child (or with this process, `sopen B`).
            drop(session);
            let _ = tx.send((i, code));
        }
    }));
    match spawned {
        Ok(()) => None,
        Err(e) => {
            crate::debug!("cannot wait for a child on a thread: {e}");
            let taken = slot.lock().unwrap_or_else(|p| p.into_inner()).take();
            taken.map(|(child, session)| (i, child, session))
        }
    }
}

/// Every path is a file (or folder) on B, within the stat limit ([`STAT_LIMIT`]); else the
/// fixed sentence. The stat runs on a worker that may outlive the wait (an SFTP that stopped
/// answering): at most [`MAX_STATS`] of them, past which an open is refused at once.
fn stat_all(handler: &Handler, paths: &[String]) -> Result<(), String> {
    // A compare-and-swap loop: `fetch_update` is deprecated after the MSRV's toolchain, and its
    // successor is newer than it.
    let mut n = handler.stats.load(Ordering::SeqCst);
    let taken = loop {
        if n >= MAX_STATS {
            break false;
        }
        match handler
            .stats
            .compare_exchange(n, n + 1, Ordering::SeqCst, Ordering::SeqCst)
        {
            Ok(_) => break true,
            Err(now) => n = now,
        }
    };
    if !taken {
        return Err(format!(
            "{} is not answering sopen on {} — try again in a moment",
            handler.dest, handler.label
        ));
    }
    let done = Counted(handler.stats.clone());
    let (tx, rx) = mpsc::channel();
    let fs = handler.fs.clone();
    let paths = paths.to_vec();
    let spawned = std::thread::Builder::new()
        .name("sopen-origin-stat".into())
        .spawn(move || {
            let missing = {
                let mut fs = fs.lock().unwrap_or_else(|p| p.into_inner());
                paths.iter().any(|path| match fs.stat_opt(path) {
                    Ok(Some(_)) => false,
                    Ok(None) => true,
                    Err(e) => {
                        crate::debug!("stat {path}: {e:#}");
                        true
                    }
                })
            };
            drop(done);
            let _ = tx.send(missing);
        });
    let no_such = Refusal::NoSuchFile {
        on: handler.dest.clone(),
    };
    if spawned.is_err() {
        return Err(no_such.to_string());
    }
    match rx.recv_timeout(handler.stat_limit) {
        Ok(false) => Ok(()),
        Ok(true) => Err(no_such.to_string()),
        Err(_) => Err(format!(
            "{} did not answer sopen on {} in time",
            handler.dest, handler.label
        )),
    }
}

/// The child's words after the program (16 §6).
pub fn child_args(dest: &str, path: &str, flags: Flags) -> Vec<String> {
    let mut args = vec![
        "--here".to_string(),
        "--from-origin".to_string(),
        dest.to_string(),
    ];
    args.extend(flags.args().into_iter().map(str::to_string));
    args.extend(["--".to_string(), format!("{dest}:{path}")]);
    args
}

/// The address child's words after the program (16 §6.1): `--address` holds the run to an
/// address on B's loopback, which comes on the first line of its input whole, as
/// [`origin_proto::Address::url`] writes it — the child reads it back and checks it again.
pub fn address_child_args(dest: &str) -> Vec<String> {
    ["--here", "--from-origin", dest, crate::origin::ADDRESS_FLAG]
        .map(str::to_string)
        .to_vec()
}

/// Starts a child with `args` (after the program) and its log; an address child with the
/// session's pipe as its input — `address` and a newline written into it first — and the pipe's
/// write end handed back, to be kept while the child runs: its end is the session's to the child.
fn spawn_child(
    handler: &Handler,
    args: &[String],
    address: Option<&str>,
) -> io::Result<(crate::spawn::Child, Option<OwnedFd>)> {
    use crate::spawn::{Stream, Streams};
    let log = new_log(&handler.state_dir)?;
    sweep_logs(&handler.state_dir, KEEP_LOGS);
    let mut cmd = std::process::Command::new(&handler.program);
    cmd.args(args).env(CONTROL_ENV, &handler.control);
    let session = match address {
        Some(address) => {
            let (read, write) = crate::spawn::pipe()?;
            // Far under a pipe's buffer (an address is at most a few KiB): never a wait.
            std::fs::File::from(write.try_clone()?).write_all(format!("{address}\n").as_bytes())?;
            Some((read, write))
        }
        None => None,
    };
    let fd = log.as_raw_fd();
    let streams = Streams {
        stdin: session
            .as_ref()
            .map_or(Stream::Null, |(read, _)| Stream::Fd(read.as_raw_fd())),
        stdout: Stream::Fd(fd),
        stderr: Stream::Fd(fd),
    };
    let child = crate::spawn::start(cmd, streams, true);
    drop(log);
    Ok((child?, session.map(|(_, write)| write)))
}

/// A new log, `origin-<unix ms>-<random>.log` (exclusive create, 0600). The child holds it
/// locked for as long as it lives (`origin::hold_log`).
fn new_log(dir: &Path) -> io::Result<std::fs::File> {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let path = dir.join(format!("origin-{ms}-{:016x}.log", super::random_u64()));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

/// The logs past the newest `keep` that no live child holds (its lock) are removed.
pub fn sweep_logs(dir: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    // Regular files only: a link (to a file elsewhere) or a FIFO (whose open would wait for a
    // writer) of the same name is passed over, never opened.
    let mut logs: Vec<(u128, String)> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|name| {
            let ms = name.strip_prefix("origin-")?.strip_suffix(".log")?;
            let ms = ms.split('-').next()?.parse().ok()?;
            Some((ms, name))
        })
        .collect();
    logs.sort();
    let old = logs.len().saturating_sub(keep);
    for (_, name) in logs.into_iter().take(old) {
        let path = dir.join(&name);
        // Swapped since the listing: a link fails the open (O_NOFOLLOW), a FIFO does not wait
        // (O_NONBLOCK) and fails the check after it.
        let opened = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path);
        let Ok(file) = opened else { continue };
        if !file.metadata().is_ok_and(|m| m.is_file()) {
            continue;
        }
        if let Ok(Some(_free)) = crate::cache::Locked::try_take(file) {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// The stream, every read bounded by what is left until `until`.
struct Bounded<'a> {
    stream: &'a UnixStream,
    until: Instant,
}

impl Read for Bounded<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match self.stream.set_read_timeout(Some(left)) {
            // macOS refuses the option on a socket whose peer has closed (EINVAL); what the
            // peer left is read all the same, and the read never blocks.
            Err(e) if cfg!(target_os = "macos") && e.raw_os_error() == Some(libc::EINVAL) => {}
            Err(e) => return Err(e),
            Ok(()) => {}
        }
        (&mut &*self.stream).read(buf)
    }
}

/// Answers `OPEN_ANSWER_TIMEOUT` holds for the stat (16 §6).
const _: () = assert!(STAT_LIMIT.as_secs() < OPEN_ANSWER_TIMEOUT.as_secs());

#[cfg(test)]
mod tests;
