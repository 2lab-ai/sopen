//! The tunnel's port (16 §6.1, must-fix 5): a port something listens on — on `127.0.0.1`,
//! `0.0.0.0`, `::1` or `::` — is never taken over, and never one below 1024. The relays against
//! a real sshd through the session's master are `tests/cli.rs`'s (`m40_url_*`).

use super::*;

/// A free port on this machine's loopback (for a moment).
fn free() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// A listener of another program's on `addr`'s family and address, at a port of its own: std's
/// bind, as most servers make theirs. `None` where the address is not here (no IPv6).
fn other(addr: &str) -> Option<(std::net::TcpListener, u16)> {
    let listener = std::net::TcpListener::bind(addr).ok()?;
    let port = listener.local_addr().unwrap().port();
    Some((listener, port))
}

#[test]
fn a_port_something_listens_on_is_not_taken_over() {
    for addr in ["127.0.0.1:0", "0.0.0.0:0", "[::1]:0", "[::]:0"] {
        let Some((_theirs, port)) = other(addr) else {
            eprintln!("skipped {addr}: not on this machine");
            continue;
        };
        let got = bind_private(port);
        assert_eq!(
            got.as_ref().err().and_then(io::Error::raw_os_error),
            Some(libc::EADDRINUSE),
            "{addr}: {got:?}"
        );
    }
    // Why the listener is made by hand: on macOS std's bind (SO_REUSEADDR) takes 127.0.0.1:P
    // over from a 0.0.0.0:P listener (measured); Linux refuses it either way.
    let (_theirs, port) = other("0.0.0.0:0").unwrap();
    let std_bind = std::net::TcpListener::bind(("127.0.0.1", port));
    assert_eq!(std_bind.is_ok(), cfg!(target_os = "macos"), "{std_bind:?}");
}

#[test]
fn a_free_port_is_bound_on_loopback_only_and_closed_on_exec() {
    let port = free();
    let listener = bind_private(port).unwrap();
    assert_eq!(
        listener.local_addr().unwrap(),
        std::net::SocketAddr::from(([127, 0, 0, 1], port))
    );
    // SAFETY: fcntl(2) on a descriptor the listener holds.
    let flags = unsafe { libc::fcntl(listener.as_raw_fd(), libc::F_GETFD) };
    assert!(flags & libc::FD_CLOEXEC != 0, "close-on-exec");
    // It answers there; the probe on ::1 is gone.
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());
    assert!(std::net::TcpStream::connect(("::1", port)).is_err());
}

/// Always a random dynamic port (49152–65535), never B's (a B choosing A's port could take one
/// an A service starts on later); one that is taken, the next random one.
#[test]
fn always_a_random_dynamic_port() {
    for seed in [0u64, 7, 1000, u64::MAX] {
        let (_l, got) = bind_free(|i| seed.wrapping_add(i as u64)).unwrap();
        assert!(got >= 49152, "{got}");
    }
    // A dynamic port taken here — by explicit candidates, never a wait on the system's own pick
    // (on a Linux host every bind(0) of the test process gave a port below 49152, measured) —
    // and the first random pick: the next one.
    let span = 65535 - 49152 + 1;
    let (_theirs, taken) = (49152u16..=49152 + 512)
        .find_map(|port| {
            std::net::TcpListener::bind(("127.0.0.1", port))
                .ok()
                .map(|l| (l, port))
        })
        .expect("a free dynamic port among 513");
    let first = u64::from(taken - 49152);
    let (_l, got) = bind_free(|i| if i == 0 { first } else { first + 1 + i as u64 }).unwrap();
    assert_ne!(got, taken);
    assert!(got >= 49152 && u64::from(got - 49152) < span, "{got}");
}

/// The tunnel's `port` stays bound (nobody else can take it) and refuses: a connection is
/// accepted and reset at once, nothing sent back.
fn refuses(port: u16) {
    use std::io::Read as _;
    for _ in 0..3 {
        let mut refused = match TcpStream::connect(("127.0.0.1", port)) {
            // Accepted and reset before the connect returned (a loaded machine).
            Err(e) if e.kind() == io::ErrorKind::ConnectionReset => continue,
            connected => connected.unwrap(),
        };
        refused
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut got = Vec::new();
        match refused.read_to_end(&mut got) {
            Ok(_) => assert!(got.is_empty(), "nothing sent back: {got:?}"),
            Err(e) => assert!(
                matches!(
                    e.kind(),
                    io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted
                ),
                "{e:?}"
            ),
        }
    }
    assert!(
        std::net::TcpListener::bind(("127.0.0.1", port)).is_err(),
        "the port stays the tunnel's"
    );
}

/// The window closed, its page not gone yet (F-mac-close-race): the tunnel refuses and keeps its
/// port for as long as it is not dropped, the session still up.
#[test]
fn a_closing_tunnel_refuses_and_keeps_its_port() {
    let tunnel = Tunnel::open(Spec {
        ssh: "/nonexistent/ssh".into(),
        connection: vec![],
        dest: "b".into(),
        target: "127.0.0.1:9".into(),
    })
    .unwrap();
    let port = tunnel.port();
    tunnel.refuse();
    refuses(port);
    assert!(!tunnel.ended(), "the session is not over");
    drop(tunnel);
    let gone = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.kind());
    assert_eq!(gone.err(), Some(io::ErrorKind::ConnectionRefused));
}

/// The session's end through [`Tunnel::watch_session`] — a real pipe's end, as `sopen B`'s going
/// gives it: the window's wake is called, the tunnel says it ended, and its port stays bound
/// (nobody else can take it) and refuses — a connection accepted and reset at once, nothing
/// sent back — until the tunnel goes (the window's close), when a connect is refused.
#[test]
fn the_sessions_end_keeps_the_port_bound_and_refusing() {
    let spec = Spec {
        ssh: "/nonexistent/ssh".into(),
        connection: vec![],
        dest: "b".into(),
        target: "127.0.0.1:9".into(),
    };
    let tunnel = Tunnel::open(spec).unwrap();
    let port = tunnel.port();
    let woken = Arc::new(AtomicBool::new(false));
    let flag = woken.clone();
    tunnel.on_end(move || flag.store(true, Ordering::SeqCst));
    let (read, write) = spawn::pipe().unwrap();
    tunnel.watch_session(std::fs::File::from(read)).unwrap();
    assert!(!tunnel.ended());
    drop(write);
    let until = Instant::now() + Duration::from_secs(20);
    // The tunnel says it ended, then wakes the window: its thread may be between the two.
    while !tunnel.ended() || !woken.load(Ordering::SeqCst) {
        assert!(
            Instant::now() < until,
            "heard: the session's end {}, the window's wake {}",
            tunnel.ended(),
            woken.load(Ordering::SeqCst)
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(tunnel.said().as_deref(), Some("the session to b has ended"));
    refuses(port);
    drop(tunnel);
    // Gone with the window: a connect is refused (a bind is no proof on Linux, where a closed
    // connection's TIME_WAIT can keep the port unbindable a while with no listener on it).
    match TcpStream::connect(("127.0.0.1", port)) {
        Err(e) => assert_eq!(e.kind(), io::ErrorKind::ConnectionRefused, "{e:?}"),
        Ok(_) => panic!("the port still answers once the window closed"),
    }
}
