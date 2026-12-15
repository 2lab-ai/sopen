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
    // The first random pick taken here: the next one.
    let span = 65535 - 49152 + 1;
    let (_theirs, taken) = loop {
        let (l, port) = other("127.0.0.1:0").unwrap();
        if port >= 49152 {
            break (l, port);
        }
    };
    let first = u64::from(taken - 49152);
    let (_l, got) = bind_free(|i| if i == 0 { first } else { first + 1 + i as u64 }).unwrap();
    assert_ne!(got, taken);
    assert!(got >= 49152 && u64::from(got - 49152) < span, "{got}");
}

/// The session's master: there while its control socket answers; gone once nothing is at the
/// path, or nothing listens on the socket there.
#[test]
fn the_master_is_there_while_its_socket_answers() {
    let dir = tempfile::Builder::new()
        .prefix("tm")
        .tempdir_in("/tmp")
        .unwrap();
    let path = dir.path().join("ctl");
    assert!(!master_alive(&path), "no socket");
    let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    assert!(master_alive(&path), "a listening socket");
    drop(listener);
    assert!(!master_alive(&path), "a socket nothing listens on");
}
