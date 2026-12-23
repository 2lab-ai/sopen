//! A's tunnel for an address from B (16 §6.1, owner message 40 item 9): a listener of the
//! address child's own on this machine's loopback, each connection to it relayed to the address
//! as B reaches it — `ssh -S <ctl> <MASTER_ONLY_OPTIONS> -W <host>:<port> <B>`, through the
//! session's master and nothing else (measured, OpenSSH 10.3: a page and its body through the
//! master; a closed port `Stdio forwarding request failed: Session open refused by peer`; the
//! master gone, no fresh connection). Never `-O forward -L`: a forward belongs to the master and
//! would outlive the window (as `forward.rs` says of `-R`).
//!
//! - **The port** ([`bind_free`]): a random dynamic one (`forward::tunnel_ports`' 49152–65535),
//!   never B's — a B that chose A's port could take a free one an A service starts on later
//!   (measured on macOS: such a service binds `0.0.0.0:P` fine, and its `127.0.0.1:P` clients reach
//!   the tunnel). Free means nothing
//!   listens on it on `127.0.0.1`, `0.0.0.0`, `::1` or `::`: the listener is bound without
//!   `SO_REUSEADDR` (measured on macOS: with it — std's `TcpListener::bind` sets it — a bind of
//!   `127.0.0.1:P` succeeds over another process's `0.0.0.0:P` or `[::]:P` listener and takes its
//!   loopback connections over; without it, it fails there), and `::1:P` is bound first as a probe
//!   (a listener there alone does not stop the `127.0.0.1` bind). The listener is on `127.0.0.1`
//!   only — open to every process on this machine while the window is up, as any `ssh -L` (16 §7).
//! - **A relay** ([`MAX_RELAYS`] at once; past them a connection waits in the backlog): the ssh's
//!   input and output are pipes of this process's, copied to and from the connection by two
//!   threads — never the connection itself, which the mux client would hand to the master
//!   (`SCM_RIGHTS`) and the master would keep. So when this process ends — the window closed, or
//!   killed — the master reads the end of the pipe, ends the channel's input towards B, and the
//!   page's server closes its connection (measured: at once; a mux client killed while its channel
//!   is open instead leaves B's end of the connection open, so a relay's ssh is killed only after
//!   its input has ended, as a last resort — [`Tunnel::close`]).
//! - **Its guard** ([`GUARD`]): each relay's ssh runs under an `sh` that watches a pipe of the
//!   tunnel's (its descriptor 3; the write end is this process's, close-on-exec): once this
//!   process is gone — killed included — and the ssh has not ended by itself [`GRACE_SECS`]
//!   seconds later (one `sleep`, time and not loop turns), it is killed. A page's server that
//!   keeps a half-closed connection and writes nothing would otherwise keep it (measured: until
//!   that server closed).
//! - **The session's end** ([`Tunnel::end_session`]): the `sopen B` process's, never the shared
//!   master's — the address child is handed a pipe whose write end only `sopen B` holds, and its
//!   end, however `sopen B` ended, ends the path to B: the window woken first ([`Tunnel::on_end`],
//!   it seals its view), every relay's connection shut down (a copy stuck writing to a page that
//!   stopped reading ends too), their ssh given the grace and then killed — however many relays
//!   are open: the accept loop's capacity wait looks at the end too. The listener stays until the
//!   window closes, refusing: each connection accepted and closed at once, nothing relayed,
//!   nothing started — the port is never free while the page is up, so nothing that binds it
//!   later is reached. [`Tunnel::ended`] says it (the window's line).
//!   The master is never asked anything for it: a connection to its control socket would restart
//!   its `ControlPersist` countdown and keep it up (a reviewer measured that).
//! - **What a relay's ssh said** ([`Tunnel::said`]): its last failure, for the window's line — a
//!   refused forwarding (nothing listens on B's port, or B's sshd forwards no TCP: measured, the
//!   same words either way through a mux client), or the session gone.

use crate::spawn::{self, Stream, Streams};
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Relays alive at once (a page opens several connections; WebKit keeps six to one host, and
/// twelve `-W` through one master measured fine, 2 MB each).
pub const MAX_RELAYS: usize = 16;

/// Random dynamic ports tried (`forward::tunnel_ports`').
const TRIES: usize = 8;

/// How long a closing tunnel waits for its relays' ssh to end once their input has ended,
/// before it kills what is left.
const STOP_WAIT: Duration = Duration::from_secs(3);

/// How long a relay's guard lets its ssh end by itself once the tunnel is gone, in seconds: the
/// master first reads the end of the relay's pipes and ends the channel (a mux client killed
/// before that leaves B's end open, measured).
const GRACE_SECS: u32 = 3;

/// A relay's ssh runs under this `sh` guard, given the ssh command line as its arguments, the
/// relay's pipes as its input, output and error and the tunnel's hold as descriptor 3 ([`Hold`]).
/// The ssh gets the input through descriptor 4 (a shell without job control gives an
/// asynchronous command `/dev/null` as its input before the command's own redirections, as
/// `forward::GUARD` says); a watcher reads descriptor 3 — nothing is ever written to it, so it
/// returns only at its end, the tunnel gone — then sleeps `GRACE` seconds once and kills the
/// ssh. The guard leads a process group of its own (its session): once its ssh has ended it
/// ends the whole group but itself — the watcher and its `sleep` — and exits with the ssh's
/// status.
const GUARD: &str = r#"exec 4<&0; "$@" <&4 4<&- 3<&- & ssh=$!; exec 4<&-; (read -r _ <&3; sleep "$GRACE"; kill "$ssh" 2>/dev/null) 2>/dev/null & exec 3<&-; wait "$ssh"; code=$?; trap '' TERM; kill -TERM 0 2>/dev/null; exit "$code""#;

/// How often the accept loop looks at its stop.
const TICK: Duration = Duration::from_millis(100);

/// What a relay's ssh says of a forwarding B's sshd refused (measured: a port nothing listens
/// on and `AllowTcpForwarding no` alike, through a mux client).
const REFUSED: &str = "Stdio forwarding request failed";

/// What a master-only ssh says when the session's master is gone: it tries a connection of its
/// own through the proxy that fails (`ProxyCommand=false`), which closes at once (measured,
/// OpenSSH 10.3: `Connection closed by UNKNOWN port 65535`, exit 255); with more logging it
/// names the control socket first.
const NO_MASTER: [&str; 2] = ["Connection closed by UNKNOWN", "Control socket connect"];

/// How a relay reaches B.
#[derive(Clone, Debug)]
pub struct Spec {
    /// The ssh program (`ssh`, on PATH).
    pub ssh: OsString,
    /// The session's master: `-S <ctl>` and the master-only options.
    pub connection: Vec<OsString>,
    /// B, as the session names it.
    pub dest: String,
    /// `<host>:<port>` as B's sshd is asked for it (`Address::forward_target`).
    pub target: String,
}

/// The tunnel: its listener and its relays. Closed when dropped ([`Tunnel::close`]).
pub struct Tunnel {
    port: u16,
    shared: Arc<Shared>,
    accept: Option<JoinHandle<()>>,
}

struct Shared {
    spec: Spec,
    /// The relays' guards watch its read end; the write end goes last at the close.
    hold: Mutex<Option<Hold>>,
    stop: AtomicBool,
    relays: Mutex<Vec<Live>>,
    changed: Condvar,
    said: Mutex<Option<String>>,
    next: AtomicU64,
    /// The session ended ([`Tunnel::end_session`]): the relays end, the listener refuses.
    ended: AtomicBool,
    /// The listener refuses (the session's end, the window's close): no relay starts.
    refuse: AtomicBool,
    /// The relays' end ran (once).
    shut: Mutex<bool>,
    /// The window's wake at the session's end ([`Tunnel::on_end`]).
    wake: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

/// The pipe a relay's guard watches ([`GUARD`]): both ends close-on-exec, the write end never
/// written.
struct Hold {
    read: OwnedFd,
    _write: OwnedFd,
}

impl Hold {
    fn new() -> io::Result<Hold> {
        let (read, write) = spawn::pipe()?;
        Ok(Hold {
            read,
            _write: write,
        })
    }
}

/// A relay alive: the connection (shut down to end it) and its ssh.
struct Live {
    id: u64,
    connection: TcpStream,
    ssh: Arc<Mutex<spawn::Child>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Tunnel {
    /// A tunnel to `spec`'s target on a free random dynamic port ([`bind_free`]).
    pub fn open(spec: Spec) -> io::Result<Tunnel> {
        let (listener, port) = bind_free(|_| super::random_u64())?;
        listener.set_nonblocking(true)?;
        let shared = Arc::new(Shared {
            spec,
            hold: Mutex::new(Some(Hold::new()?)),
            stop: AtomicBool::new(false),
            relays: Mutex::new(Vec::new()),
            changed: Condvar::new(),
            said: Mutex::new(None),
            next: AtomicU64::new(0),
            ended: AtomicBool::new(false),
            refuse: AtomicBool::new(false),
            shut: Mutex::new(false),
            wake: Mutex::new(None),
        });
        let theirs = shared.clone();
        let accept = std::thread::Builder::new()
            .name("sopen-tunnel-accept".into())
            .spawn(move || accept(&theirs, &listener))?;
        Ok(Tunnel {
            port,
            shared,
            accept: Some(accept),
        })
    }

    /// The port of this machine's loopback the tunnel listens on.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The last relay's failure, as a line ending `cannot load <shown>: …`; `None` once a relay
    /// has brought bytes back since.
    pub fn said(&self) -> Option<String> {
        lock(&self.shared.said).clone()
    }

    /// A reader of [`Tunnel::said`] for the window, which outlives no tunnel's use.
    pub fn teller(&self) -> impl Fn() -> Option<String> + Send + Sync + 'static {
        let shared = self.shared.clone();
        move || lock(&shared.said).clone()
    }

    /// Whether the session ended, and the tunnel with it ([`Tunnel::end_session`]).
    pub fn ended(&self) -> bool {
        self.shared.ended.load(Ordering::SeqCst)
    }

    /// The session ended (`sopen B` is gone), from any thread: the window is told first
    /// ([`Tunnel::on_end`]), then every relay ends as [`Tunnel::close`] ends them, the hold goes —
    /// and the listener stays, refusing: it accepts each connection and closes it at once,
    /// relaying nothing and starting nothing, until the window closes. So the port is never free
    /// while the window is up (whatever bound it next would be reached by the page, not B's).
    /// Once.
    pub fn end_session(&self) {
        self.shared.end_session();
    }

    /// `wake` is called at the session's end, before the relays end — the window's wake, so it
    /// seals its view without waiting for a frame (a hidden window draws none).
    pub fn on_end(&self, wake: impl Fn() + Send + Sync + 'static) {
        *lock(&self.shared.wake) = Some(Box::new(wake));
    }

    /// A thread that reads `from` — the session's pipe, its first line already read — to its end,
    /// then [`Tunnel::end_session`]: `sopen B` gone, however it went.
    pub fn watch_session(&self, from: impl Read + Send + 'static) -> io::Result<()> {
        let shared = self.shared.clone();
        std::thread::Builder::new()
            .name("sopen-tunnel-session".into())
            .spawn(move || {
                let mut from = from;
                let _ = io::copy(&mut from, &mut io::sink());
                shared.end_session();
            })
            .map(drop)
    }

    /// The relays' ssh processes alive now (the tests').
    pub fn relays(&self) -> Vec<u32> {
        lock(&self.shared.relays)
            .iter()
            .map(|live| lock(&live.ssh).id())
            .collect()
    }

    /// The first half of [`Tunnel::close`]: the listener refuses at once and the relays end
    /// ([`Shared::end_relays`], if the session's end has not ended them already); the port stays
    /// the tunnel's until the close — while WebKit's processes of the closed window go
    /// (`gui::web::address::close_tunnel`).
    pub fn refuse(&self) {
        self.shared.refuse.store(true, Ordering::SeqCst);
        self.shared.changed.notify_all();
        self.shared.end_relays();
    }

    /// Closes the tunnel (the window's close; its view sealed first): it refuses
    /// ([`Tunnel::refuse`]) — the port still the tunnel's while its relays end — and the listener
    /// goes last: the accept loop sees the stop within [`TICK`], from its capacity wait too.
    pub fn close(&mut self) {
        self.refuse();
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.changed.notify_all();
        if let Some(accept) = self.accept.take() {
            let _ = accept.join();
        }
    }
}

impl Shared {
    /// [`Tunnel::end_session`].
    fn end_session(&self) {
        *lock(&self.said) = Some(crate::remote::session_ended(&self.spec.dest).to_string());
        // From here the accept loop refuses: no relay starts.
        self.refuse.store(true, Ordering::SeqCst);
        self.ended.store(true, Ordering::SeqCst);
        self.changed.notify_all();
        crate::debug!("tunnel: the session ended: relays end, the listener refuses");
        if let Some(wake) = lock(&self.wake).as_ref() {
            wake();
        }
        self.end_relays();
    }

    /// The relays' end, once whoever asks (the window's close, the session's end): every
    /// relay's connection shut down (a copy blocked writing to a page that stopped reading fails
    /// then), [`STOP_WAIT`] for their ssh to end by themselves, the rest killed with their
    /// guards' groups, and the hold let go last — no relay starts after it.
    fn end_relays(&self) {
        let mut shut = lock(&self.shut);
        if std::mem::replace(&mut *shut, true) {
            return;
        }
        for live in lock(&self.relays).iter() {
            let _ = live.connection.shutdown(Shutdown::Both);
        }
        let until = Instant::now() + STOP_WAIT;
        let mut relays = lock(&self.relays);
        while !relays.is_empty() && Instant::now() < until {
            let left = until.saturating_duration_since(Instant::now());
            relays = self
                .changed
                .wait_timeout(relays, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        let left: Vec<Arc<Mutex<spawn::Child>>> =
            relays.iter().map(|live| live.ssh.clone()).collect();
        drop(relays);
        for ssh in left {
            let mut ssh = lock(&ssh);
            crate::debug!("tunnel: the relay's ssh {} did not end: killed", ssh.id());
            kill_group(&mut ssh);
        }
        // Last: the guards still waiting see the tunnel gone.
        drop(lock(&self.hold).take());
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.close();
    }
}

/// The guard's whole process group killed — it leads one of its own: it, its ssh and its
/// watcher — and the guard reaped.
fn kill_group(guard: &mut spawn::Child) {
    if let Ok(group) = libc::pid_t::try_from(guard.id()) {
        // SAFETY: kill(2) of the group of a child of this process, not reaped yet.
        unsafe { libc::kill(-group, libc::SIGKILL) };
    }
    let _ = guard.kill();
    let _ = guard.wait();
}

/// Accepts until the stop (the window's close), a relay each connection, at most [`MAX_RELAYS`]
/// at once — the capacity wait looks at the stop and the session's end too; after the session's
/// end each connection is accepted and closed at once, nothing relayed. The listener is
/// nonblocking: a connection reset between the poll and the accept (Linux drops it from the
/// queue) is `WouldBlock`, never a wait.
fn accept(shared: &Arc<Shared>, listener: &TcpListener) {
    loop {
        {
            let mut relays = lock(&shared.relays);
            while relays.len() >= MAX_RELAYS
                && !shared.stop.load(Ordering::SeqCst)
                && !shared.refuse.load(Ordering::SeqCst)
            {
                relays = shared
                    .changed
                    .wait_timeout(relays, TICK)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
        }
        if shared.stop.load(Ordering::SeqCst) {
            return;
        }
        let mut poll = libc::pollfd {
            fd: listener.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one pollfd of a descriptor this function's caller holds open.
        let ready = unsafe { libc::poll(&mut poll, 1, TICK.as_millis() as libc::c_int) };
        if ready <= 0 {
            continue;
        }
        match listener.accept() {
            // The session ended, or the window is closing: refused — reset at once, nothing
            // read or relayed.
            Ok((connection, _)) if shared.refuse.load(Ordering::SeqCst) => refused(connection),
            Ok((connection, _)) => {
                // macOS hands the listener's O_NONBLOCK to the connection: the copies block.
                let started = connection
                    .set_nonblocking(false)
                    .and_then(|()| relay(shared, connection));
                if let Err(e) = started {
                    crate::debug!("tunnel: a relay did not start: {e}");
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => crate::debug!("tunnel: accept: {e}"),
        }
    }
}

/// A connection refused: reset at once (`SO_LINGER` 0), nothing read — never a close that leaves
/// a TIME_WAIT, which on Linux keeps any bind of the port refused for about a minute after the
/// listener has gone (measured on the laptop; macOS binds either way).
fn refused(connection: TcpStream) {
    let linger = libc::linger {
        l_onoff: 1,
        l_linger: 0,
    };
    // SAFETY: setsockopt(2) on the connection's own descriptor, with a `linger` of its size.
    unsafe {
        libc::setsockopt(
            connection.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_LINGER,
            (&linger as *const libc::linger).cast(),
            std::mem::size_of::<libc::linger>() as libc::socklen_t,
        )
    };
    drop(connection);
}

/// `from` copied to `to` until its end or an error, by plain reads and writes; the bytes copied.
/// Not `io::copy`: on Linux std copies a `TcpStream` to or from a pipe with splice(2), and through
/// the relay's pipes — which the ssh mux client hands to the master — that delivered nothing
/// (measured on OpenSSH 10.5p1: the request went into the pipe, nothing came back; plain reads
/// and writes deliver; why splice does not is not known).
fn pump(from: &mut impl Read, to: &mut impl Write) -> u64 {
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => return total,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return total,
        };
        if to.write_all(&buf[..n]).is_err() {
            return total;
        }
        total += n as u64;
    }
}

/// One connection relayed through the master: its ssh, the two copies, its end. Everything
/// that can fail without a process is done before the spawn; after it, a failure kills the
/// guard's whole group and reaps it, and nothing is counted ([`unstarted`]).
fn relay(shared: &Arc<Shared>, connection: TcpStream) -> io::Result<()> {
    let spec = &shared.spec;
    if shared.refuse.load(Ordering::SeqCst) {
        refused(connection);
        return Ok(());
    }
    let (mut from, mut to) = (connection.try_clone()?, connection.try_clone()?);
    let mut cmd = std::process::Command::new("/bin/sh");
    cmd.args(["-c", GUARD, "sh"])
        .arg(&spec.ssh)
        .args(&spec.connection)
        .arg("-W")
        .arg(&spec.target)
        .arg(&spec.dest)
        .env("GRACE", GRACE_SECS.to_string());
    let streams = Streams {
        stdin: Stream::Piped,
        stdout: Stream::Piped,
        stderr: Stream::Piped,
    };
    // A copy of the hold's read end, made under its lock: the relays' end may let the hold go
    // meanwhile, and its descriptor number could then be another's by the spawn.
    let hold = lock(&shared.hold)
        .as_ref()
        .map(|hold| hold.read.try_clone())
        .transpose()?
        .ok_or_else(|| io::Error::other("the tunnel is closed"))?;
    // A session of its own: a close kills the guard's whole group.
    let started = spawn::start_with(cmd, streams, true, Some(hold.as_raw_fd()));
    drop(hold);
    let mut ssh = started?;
    let (Some(mut input), Some(mut output), Some(errors)) =
        (ssh.stdin.take(), ssh.stdout.take(), ssh.stderr.take())
    else {
        kill_group(&mut ssh);
        return Err(io::Error::other("the relay's ssh has no pipes"));
    };
    let id = shared.next.fetch_add(1, Ordering::SeqCst);
    let ssh = Arc::new(Mutex::new(ssh));
    // Listed now, before its threads start, so a shutdown meanwhile reaches its connection and
    // its guard; a thread that does not start takes it off again ([`unstarted`]).
    {
        let mut relays = lock(&shared.relays);
        // An end of the relays that has gone over the list already does not see this one: shut
        // it here.
        if shared.stop.load(Ordering::SeqCst) || shared.refuse.load(Ordering::SeqCst) {
            let _ = connection.shutdown(Shutdown::Both);
        }
        relays.push(Live {
            id,
            connection,
            ssh: ssh.clone(),
        });
    }
    // What the ssh says, read to its end on a thread of its own.
    let said = std::thread::Builder::new()
        .name("sopen-tunnel-said".into())
        .spawn(move || {
            let mut text = Vec::new();
            let _ = errors.take(8192).read_to_end(&mut text);
            String::from_utf8_lossy(&text).into_owned()
        });
    let said = match said {
        Ok(said) => said,
        Err(e) => return Err(unstarted(shared, id, &ssh, e, None)),
    };
    // The page's bytes to B; their end ends the ssh's input, and the channel's.
    let up = std::thread::Builder::new()
        .name("sopen-tunnel-up".into())
        .spawn(move || {
            pump(&mut from, &mut input);
            drop(input);
        });
    let up = match up {
        Ok(up) => up,
        Err(e) => return Err(unstarted(shared, id, &ssh, e, Some(said))),
    };
    let theirs = shared.clone();
    let mine = ssh.clone();
    // The started threads go to the down thread, which joins them; a down thread that cannot
    // start hands them back to be ended here.
    let started = Arc::new(Mutex::new(Some((said, up))));
    let handed = started.clone();
    let down = std::thread::Builder::new()
        .name("sopen-tunnel-down".into())
        .spawn(move || {
            let back = pump(&mut output, &mut to);
            let _ = to.flush();
            let _ = to.shutdown(Shutdown::Both);
            let threads = lock(&handed).take();
            let words = match threads {
                Some((said, up)) => {
                    let _ = up.join();
                    said.join().unwrap_or_default()
                }
                None => String::new(),
            };
            let status = reap(&mine);
            ended(&theirs, id, back, &words, status);
        });
    match down {
        Ok(_) => Ok(()),
        Err(e) => {
            let threads = lock(&started).take();
            let (said, up) = threads.map_or((None, None), |(s, u)| (Some(s), Some(u)));
            let e = unstarted(shared, id, &ssh, e, said);
            if let Some(up) = up {
                // The connection is shut down and the ssh gone: its copy ends.
                let _ = up.join();
            }
            Err(e)
        }
    }
}

/// A relay whose thread did not start: its connection shut down (a started copy ends), its
/// guard's whole group killed and reaped (the ssh and the watcher with it), the `said` thread
/// joined, out of the list; `e` handed back.
fn unstarted(
    shared: &Shared,
    id: u64,
    ssh: &Mutex<spawn::Child>,
    e: io::Error,
    said: Option<JoinHandle<String>>,
) -> io::Error {
    let mut relays = lock(&shared.relays);
    for live in relays.iter().filter(|live| live.id == id) {
        let _ = live.connection.shutdown(Shutdown::Both);
    }
    relays.retain(|live| live.id != id);
    drop(relays);
    kill_group(&mut lock(ssh));
    if let Some(said) = said {
        let _ = said.join();
    }
    shared.changed.notify_all();
    e
}

/// Waits for `ssh` to end without holding its lock long (a close may kill it meanwhile).
fn reap(ssh: &Mutex<spawn::Child>) -> Option<std::process::ExitStatus> {
    loop {
        match lock(ssh).try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) => {}
            Err(_) => return None,
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A relay ended: out of the list, and what its ssh said kept for the window.
fn ended(
    shared: &Shared,
    id: u64,
    back: u64,
    words: &str,
    status: Option<std::process::ExitStatus>,
) {
    let line = failure(&shared.spec, back, words, status);
    // After the session's end that is what stays said; a relay it ended says nothing over it.
    if (line.is_some() || back > 0) && !shared.refuse.load(Ordering::SeqCst) {
        *lock(&shared.said) = line;
    }
    lock(&shared.relays).retain(|live| live.id != id);
    shared.changed.notify_all();
}

/// What a relay's end says for the window: `None` when it brought bytes back or ended well.
fn failure(
    spec: &Spec,
    back: u64,
    words: &str,
    status: Option<std::process::ExitStatus>,
) -> Option<String> {
    if back > 0 || status.is_some_and(|s| s.success()) {
        return None;
    }
    if words.contains(REFUSED) {
        return Some(format!(
            "{} did not forward {}: nothing listens there, or its sshd forwards no TCP",
            spec.dest, spec.target
        ));
    }
    if NO_MASTER.iter().any(|said| words.contains(said)) {
        return Some(crate::remote::session_ended(&spec.dest).to_string());
    }
    let said = words.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    Some(match status {
        Some(status) => format!(
            "the tunnel's ssh to {} ended with {status}: {}",
            spec.dest,
            super::printable(said)
        ),
        None => format!("the tunnel's ssh to {} could not be waited for", spec.dest),
    })
}

/// The first of `forward::tunnel_ports`' random dynamic ports (49152–65535) that is free here
/// ([`bind_private`]), with its listener — never B's port (16 §6.1).
pub fn bind_free(random: impl FnMut(usize) -> u64) -> io::Result<(TcpListener, u16)> {
    let mut last = None;
    // `tunnel_ports` puts its first argument first: 0 stands for none and is passed over.
    for port in crate::forward::tunnel_ports(0, TRIES, random)
        .into_iter()
        .skip(1)
    {
        match bind_private(port) {
            Ok(listener) => return Ok((listener, port)),
            Err(e) => last = Some(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AddrInUse,
        format!(
            "no free port on this machine's loopback for the tunnel ({})",
            last.map_or_else(|| "none tried".to_string(), |e| e.to_string())
        ),
    ))
}

/// A listener on `127.0.0.1:port` that takes nothing over: `::1:port` is bound first as a
/// probe (a listener there, or on `::`, is in the way: `EADDRINUSE`; no IPv6 loopback here is
/// no listener there), then `127.0.0.1:port` without `SO_REUSEADDR`, which fails over a
/// listener on `127.0.0.1` or `0.0.0.0` (and, dual-stack, `::`). Close-on-exec.
pub fn bind_private(port: u16) -> io::Result<TcpListener> {
    let probe = match bound(libc::AF_INET6, port) {
        Ok(probe) => Some(probe),
        Err(e) if e.raw_os_error() == Some(libc::EADDRINUSE) => return Err(e),
        Err(_) => None,
    };
    let fd = bound(libc::AF_INET, port)?;
    // SAFETY: a socket this function made and bound.
    if unsafe { libc::listen(fd.as_raw_fd(), 128) } != 0 {
        return Err(io::Error::last_os_error());
    }
    drop(probe);
    Ok(TcpListener::from(fd))
}

/// A TCP socket of `domain` bound to its loopback at `port`, without `SO_REUSEADDR`,
/// close-on-exec.
fn bound(domain: libc::c_int, port: u16) -> io::Result<OwnedFd> {
    #[cfg(target_os = "linux")]
    let kind = libc::SOCK_STREAM | libc::SOCK_CLOEXEC;
    #[cfg(not(target_os = "linux"))]
    let kind = libc::SOCK_STREAM;
    // SAFETY: socket(2) with constant arguments.
    let raw = unsafe { libc::socket(domain, kind, 0) };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a descriptor socket(2) just gave, owned from here.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    #[cfg(not(target_os = "linux"))]
    // SAFETY: fcntl(2) on the descriptor above.
    if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let ret = if domain == libc::AF_INET6 {
        // SAFETY: an all-zero sockaddr_in6 is valid; its fields are set below.
        let mut addr: libc::sockaddr_in6 = unsafe { std::mem::zeroed() };
        addr.sin6_family = libc::AF_INET6 as libc::sa_family_t;
        addr.sin6_port = port.to_be();
        addr.sin6_addr.s6_addr = std::net::Ipv6Addr::LOCALHOST.octets();
        #[cfg(target_os = "macos")]
        {
            addr.sin6_len = std::mem::size_of::<libc::sockaddr_in6>() as u8;
        }
        // SAFETY: the address and its length.
        unsafe {
            libc::bind(
                fd.as_raw_fd(),
                (&addr as *const libc::sockaddr_in6).cast(),
                std::mem::size_of::<libc::sockaddr_in6>() as libc::socklen_t,
            )
        }
    } else {
        // SAFETY: an all-zero sockaddr_in is valid; its fields are set below.
        let mut addr: libc::sockaddr_in = unsafe { std::mem::zeroed() };
        addr.sin_family = libc::AF_INET as libc::sa_family_t;
        addr.sin_port = port.to_be();
        addr.sin_addr.s_addr = u32::from(std::net::Ipv4Addr::LOCALHOST).to_be();
        #[cfg(target_os = "macos")]
        {
            addr.sin_len = std::mem::size_of::<libc::sockaddr_in>() as u8;
        }
        // SAFETY: the address and its length.
        unsafe {
            libc::bind(
                fd.as_raw_fd(),
                (&addr as *const libc::sockaddr_in).cast(),
                std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
            )
        }
    };
    if ret != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(fd)
}

#[cfg(test)]
mod tests;
