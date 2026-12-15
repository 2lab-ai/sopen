//! A's tunnel for an address from B (16 §6.1, owner message 40 item 9): a listener of the
//! address child's own on this machine's loopback, each connection to it relayed to the address
//! as B reaches it — `ssh -S <ctl> <MASTER_ONLY_OPTIONS> -W <host>:<port> <B>`, through the
//! session's master and nothing else (measured, OpenSSH 10.3: a page and its body through the
//! master; a closed port `Stdio forwarding request failed: Session open refused by peer`; the
//! master gone, no fresh connection). Never `-O forward -L`: a forward belongs to the master and
//! would outlive the window (as `forward.rs` says of `-R`).
//!
//! - **The port** ([`bind_free`]): B's own when it is free here and at least 1024, else
//!   `forward::tunnel_ports`' random dynamic ports — never one below 1024. Free means nothing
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
//!   process is gone — killed included — and the ssh has not ended by itself within
//!   [`GRACE_TENTHS`] tenths of a second, it is killed. A page's server that keeps a half-closed
//!   connection and writes nothing would otherwise keep it (measured: until that server closed).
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

/// Ports tried after B's own (`forward::tunnel_ports`' random dynamic ones).
const TRIES: usize = 8;

/// How long a closing tunnel waits for its relays' ssh to end once their input has ended,
/// before it kills what is left.
const STOP_WAIT: Duration = Duration::from_secs(3);

/// How long a relay's guard lets its ssh end by itself once the tunnel is gone, in tenths of a
/// second: the master first reads the end of the relay's pipes and ends the channel (a mux
/// client killed before that leaves B's end open, measured).
const GRACE_TENTHS: u32 = 30;

/// A relay's ssh runs under this `sh` guard, given the ssh command line as its arguments, the
/// relay's pipes as its input, output and error and the tunnel's hold as descriptor 3 ([`Hold`]).
/// The ssh gets the input through descriptor 4 (a shell without job control gives an
/// asynchronous command `/dev/null` as its input before the command's own redirections, as
/// `forward::GUARD` says); a watcher reads descriptor 3 — nothing is ever written to it, so it
/// returns only at its end, the tunnel gone — then gives the ssh `GRACE` tenths of a second and
/// kills it. The guard exits with the ssh's status, the watcher reaped.
const GUARD: &str = r#"exec 4<&0; "$@" <&4 4<&- 3<&- & ssh=$!; exec 4<&-; (read -r _ <&3; n=0; while [ "$n" -lt "$GRACE" ] && kill -0 "$ssh" 2>/dev/null; do sleep 0.1; n=$((n+1)); done; kill "$ssh" 2>/dev/null) 2>/dev/null & watch=$!; exec 3<&-; wait "$ssh"; code=$?; kill "$watch" 2>/dev/null; wait "$watch" 2>/dev/null; exit "$code""#;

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
}

/// The pipe a relay's guard watches ([`GUARD`]): both ends close-on-exec, the write end never
/// written.
struct Hold {
    read: OwnedFd,
    _write: OwnedFd,
}

impl Hold {
    fn new() -> io::Result<Hold> {
        let mut fds = [0 as libc::c_int; 2];
        // SAFETY: pipe(2) into a two-element array.
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the two descriptors pipe(2) just made, owned from here.
        let (read, write) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        for fd in [&read, &write] {
            // SAFETY: fcntl(2) on a descriptor owned here.
            if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
                return Err(io::Error::last_os_error());
            }
        }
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
    /// A tunnel to `spec`'s target on the first free port of [`bind_free`]'s, starting at `first`
    /// (B's port).
    pub fn open(spec: Spec, first: u16) -> io::Result<Tunnel> {
        let (listener, port) = bind_free(first, |_| super::random_u64())?;
        let shared = Arc::new(Shared {
            spec,
            hold: Mutex::new(Some(Hold::new()?)),
            stop: AtomicBool::new(false),
            relays: Mutex::new(Vec::new()),
            changed: Condvar::new(),
            said: Mutex::new(None),
            next: AtomicU64::new(0),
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

    /// The relays' ssh processes alive now (the tests').
    pub fn relays(&self) -> Vec<u32> {
        lock(&self.shared.relays)
            .iter()
            .map(|live| lock(&live.ssh).id())
            .collect()
    }

    /// Closes the tunnel: no new connection (the listener closed), every relay's connection shut
    /// down — its ssh's input ends, and the channel's with it — then up to [`STOP_WAIT`] for the
    /// ssh processes to end by themselves; what is left is killed and reaped.
    pub fn close(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.changed.notify_all();
        if let Some(accept) = self.accept.take() {
            let _ = accept.join();
        }
        for live in lock(&self.shared.relays).iter() {
            let _ = live.connection.shutdown(Shutdown::Both);
        }
        let until = Instant::now() + STOP_WAIT;
        let mut relays = lock(&self.shared.relays);
        while !relays.is_empty() && Instant::now() < until {
            let left = until.saturating_duration_since(Instant::now());
            relays = self
                .shared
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
            // The guard leads a process group of its own: it, its ssh and its watcher.
            if let Ok(group) = libc::pid_t::try_from(ssh.id()) {
                // SAFETY: kill(2) of the group of a child of this process, not reaped yet.
                unsafe { libc::kill(-group, libc::SIGKILL) };
            }
            let _ = ssh.kill();
            let _ = ssh.wait();
        }
        // Last: the guards still waiting see the tunnel gone.
        drop(lock(&self.shared.hold).take());
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.close();
    }
}

/// Accepts until the stop, a relay each connection, at most [`MAX_RELAYS`] at once.
fn accept(shared: &Arc<Shared>, listener: &TcpListener) {
    loop {
        {
            let mut relays = lock(&shared.relays);
            while relays.len() >= MAX_RELAYS && !shared.stop.load(Ordering::SeqCst) {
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
            Ok((connection, _)) => {
                if let Err(e) = relay(shared, connection) {
                    crate::debug!("tunnel: a relay did not start: {e}");
                }
            }
            Err(e) => crate::debug!("tunnel: accept: {e}"),
        }
    }
}

/// One connection relayed through the master: its ssh, the two copies, its end.
fn relay(shared: &Arc<Shared>, connection: TcpStream) -> io::Result<()> {
    let spec = &shared.spec;
    let mut cmd = std::process::Command::new("/bin/sh");
    cmd.args(["-c", GUARD, "sh"])
        .arg(&spec.ssh)
        .args(&spec.connection)
        .arg("-W")
        .arg(&spec.target)
        .arg(&spec.dest)
        .env("GRACE", GRACE_TENTHS.to_string());
    let streams = Streams {
        stdin: Stream::Piped,
        stdout: Stream::Piped,
        stderr: Stream::Piped,
    };
    let hold = lock(&shared.hold)
        .as_ref()
        .map(|hold| hold.read.as_raw_fd())
        .ok_or_else(|| io::Error::other("the tunnel is closed"))?;
    // A session of its own: a close kills the guard's whole group.
    let mut ssh = spawn::start_with(cmd, streams, true, Some(hold))?;
    let (Some(mut input), Some(mut output), Some(errors)) =
        (ssh.stdin.take(), ssh.stdout.take(), ssh.stderr.take())
    else {
        let _ = ssh.kill();
        let _ = ssh.wait();
        return Err(io::Error::other("the relay's ssh has no pipes"));
    };
    let id = shared.next.fetch_add(1, Ordering::SeqCst);
    let ssh = Arc::new(Mutex::new(ssh));
    let (mut from, mut to) = (connection.try_clone()?, connection.try_clone()?);
    lock(&shared.relays).push(Live {
        id,
        connection,
        ssh: ssh.clone(),
    });
    // The page's bytes to B; their end ends the ssh's input, and the channel's.
    let up = std::thread::Builder::new()
        .name("sopen-tunnel-up".into())
        .spawn(move || {
            let _ = io::copy(&mut from, &mut input);
            drop(input);
        });
    if let Err(e) = up {
        return Err(unstarted(shared, id, &ssh, e));
    }
    let theirs = shared.clone();
    let mine = ssh.clone();
    let down = std::thread::Builder::new()
        .name("sopen-tunnel-down".into())
        .spawn(move || {
            let said = std::thread::spawn(move || {
                let mut text = Vec::new();
                let _ = errors.take(8192).read_to_end(&mut text);
                String::from_utf8_lossy(&text).into_owned()
            });
            let back = io::copy(&mut output, &mut to).unwrap_or(0);
            let _ = to.flush();
            let _ = to.shutdown(Shutdown::Both);
            let words = said.join().unwrap_or_default();
            let status = reap(&mine);
            ended(&theirs, id, back, &words, status);
        });
    match down {
        Ok(_) => Ok(()),
        Err(e) => Err(unstarted(shared, id, &ssh, e)),
    }
}

/// A relay whose thread did not start: its connection shut down (the other thread ends), its
/// ssh killed and reaped, out of the list; `e` handed back.
fn unstarted(shared: &Shared, id: u64, ssh: &Mutex<spawn::Child>, e: io::Error) -> io::Error {
    let mut relays = lock(&shared.relays);
    for live in relays.iter().filter(|live| live.id == id) {
        let _ = live.connection.shutdown(Shutdown::Both);
    }
    relays.retain(|live| live.id != id);
    drop(relays);
    let mut ssh = lock(ssh);
    let _ = ssh.kill();
    let _ = ssh.wait();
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
    if line.is_some() || back > 0 {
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

/// The first port of `forward::tunnel_ports(first, …)` at or above 1024 that is free here
/// ([`bind_private`]), with its listener.
pub fn bind_free(first: u16, random: impl FnMut(usize) -> u64) -> io::Result<(TcpListener, u16)> {
    let mut last = None;
    for port in crate::forward::tunnel_ports(first, TRIES, random)
        .into_iter()
        .filter(|&p| p >= 1024)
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
