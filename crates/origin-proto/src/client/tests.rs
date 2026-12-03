//! B's side of an open, its pure parts: the connect's bound and a closed peer's last answer. The
//! client as a process is `crates/sopen-remote/tests/client.rs`; B's real sopen, the app's
//! `tests/cli/ss_real.rs`.

use super::open::{connect_by, Bounded, Spawn};
use crate::{read_line, Line, MAX_REQUEST};
use std::io::{BufReader, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::{Duration, Instant};

/// A connect whose thread cannot be started fails as a sentence's error, never by a connect
/// without the deadline: the listener here sees no connection.
#[test]
fn no_thread_for_the_connect_is_an_error_not_an_unbounded_connect() {
    let dir = std::env::temp_dir().join(format!("opc-{}-spawn", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let socket = dir.join("s.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let refuse: Spawn = |_| Err(std::io::Error::other("no thread"));
    let got = connect_by(&socket, Instant::now() + Duration::from_secs(10), refuse);
    let nothing = listener.accept().is_err();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(matches!(got, Some(Err(_))), "{got:?}");
    assert!(nothing, "nothing connected");
}

/// A's answer written just before it closed the connection is still read, with a deadline or
/// without: setting a socket's read timeout once its peer has closed fails on macOS (EINVAL), and
/// that must not lose what is already buffered (`the session ... closed before it answered`).
#[test]
fn an_answer_left_by_a_peer_that_closed_is_still_read() {
    let soon = Instant::now() + Duration::from_secs(10);
    for until in [Some(soon), None] {
        let (mut a, b) = UnixStream::pair().unwrap();
        a.write_all(b"{\"ok\":false,\"msg\":\"no such file on laptop\"}\n")
            .unwrap();
        drop(a);
        let mut reader = BufReader::new(Bounded { stream: &b, until });
        assert_eq!(
            read_line(&mut reader, MAX_REQUEST).unwrap(),
            Line::Line(b"{\"ok\":false,\"msg\":\"no such file on laptop\"}".to_vec()),
            "{until:?}"
        );
        assert_eq!(read_line(&mut reader, MAX_REQUEST).unwrap(), Line::End);
    }
}
