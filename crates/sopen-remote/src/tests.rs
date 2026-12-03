//! The client's pure parts: the command line, sopen's `host:path` rule, the launcher's marker and
//! the hop guard. The client as a process is `tests/client.rs`.

use crate::args::{classify, is_foreign, Command};
use crate::real::{
    is_client_build, is_launcher, markers, may_exec, CANDIDATE_MAX_BYTES, CLIENT_MARKER, HEAD,
};

/// [`CLIENT_MARKER`] as text.
fn client_marker() -> &'static str {
    std::str::from_utf8(&CLIENT_MARKER).unwrap()
}
use origin_proto::session::LAUNCHER_MARKER;
use origin_proto::Flags;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

fn opens(paths: &[&str], hex: bool, gui: bool, origin: bool) -> Command {
    Command::Open {
        paths: os(paths),
        flags: Flags { hex, gui },
        origin,
    }
}

#[test]
fn what_the_command_line_asks() {
    let cases: Vec<(&[&str], Command)> = vec![
        (&["a.txt"], opens(&["a.txt"], false, false, false)),
        (
            &["a", "b", "c"],
            opens(&["a", "b", "c"], false, false, false),
        ),
        (&["--hex", "a"], opens(&["a"], true, false, false)),
        (&["a", "--gui"], opens(&["a"], false, true, false)),
        (&["--gui", "--hex", "a"], opens(&["a"], true, true, false)),
        (&["--", "--here"], opens(&["--here"], false, false, false)),
        (
            &["--hex", "--", "-x", "cut"],
            opens(&["-x", "cut"], true, false, false),
        ),
        (&["-"], opens(&["-"], false, false, false)),
        // `host:path` and addresses are the client's to refuse, not a hand-off.
        (&["box:/x"], opens(&["box:/x"], false, false, false)),
        (&["https://x/"], opens(&["https://x/"], false, false, false)),
        // A file named like a subcommand, past the first place or after `--`.
        (&["a", "cut"], opens(&["a", "cut"], false, false, false)),
        (
            &["--target", "origin", "a"],
            opens(&["a"], false, false, true),
        ),
        (&["a", "--target=origin"], opens(&["a"], false, false, true)),
        (
            &["--hex", "--target", "origin", "--", "a"],
            opens(&["a"], true, false, true),
        ),
        // For B's real sopen.
        (&[], Command::HandOff),
        (&["--hex"], Command::HandOff),
        (&["--here", "a"], Command::HandOff),
        (&["--target", "box", "a"], Command::HandOff),
        (&["--target=box", "a"], Command::HandOff),
        (&["--target"], Command::HandOff),
        (&["--app", "code", "a"], Command::HandOff),
        (&["--tui", "a"], Command::HandOff),
        (&["--browser", "https://x/"], Command::HandOff),
        (&["-V"], Command::HandOff),
        (&["--version"], Command::HandOff),
        (&["--help"], Command::HandOff),
        (&["cut", "a.mp4", "0", "5"], Command::HandOff),
        (&["stems", "a.mp3"], Command::HandOff),
        (&["config"], Command::HandOff),
        (&["channel", "preview"], Command::HandOff),
        (&["update"], Command::HandOff),
        (&["help"], Command::HandOff),
        (&["ssh", "box"], Command::HandOff),
        (&["--gui", "update"], Command::HandOff),
    ];
    for (args, want) in cases {
        assert_eq!(classify(&os(args)), want, "{args:?}");
    }
    // `--target origin` is never handed on: what it cannot do is the client's usage error.
    for args in [
        &["--target", "origin"][..],
        &["--target", "origin", "--here", "a"],
        &["--target", "origin", "--app", "x", "a"],
        &["--target=origin", "cut", "a", "0", "1"],
        &["--target", "origin", "--target", "box", "a"],
    ] {
        assert!(
            matches!(classify(&os(args)), Command::Usage(_)),
            "{args:?}: {:?}",
            classify(&os(args))
        );
    }
}

#[test]
fn a_path_that_is_not_utf8_is_still_a_path() {
    use std::os::unix::ffi::OsStringExt as _;
    let odd = OsString::from_vec(b"a\xffb".to_vec());
    assert_eq!(
        classify(std::slice::from_ref(&odd)),
        Command::Open {
            paths: vec![odd],
            flags: Flags::default(),
            origin: false
        }
    );
}

/// `src/target.rs`'s `parse_table`, kept here: remote there is foreign here.
#[test]
fn host_path_by_sopens_own_rule() {
    for foreign in [
        "box:/var/log/a.log",
        "box:rel/to/home",
        "box:~/project",
        "box:",
        "me@box:/x",
        "a@b@box:/x",
        "box:/a:b",
        "[::1]:/x",
        "[fe80::1%en0]:x",
        "me@[::1]:/x",
        "[::1]:",
        "me@:x",
        "@box:x",
        "origin:~/A.mp3",
        "http://127.0.0.1:1234/",
        "https://example.com/a",
        "HTTPS://x",
    ] {
        assert!(is_foreign(foreign), "{foreign}");
    }
    for local in [
        "./a:b",
        "/x:y",
        "dir/f:x",
        ":leading",
        "file.txt",
        "[::1]",
        "[::1]/x:y",
        "",
        "./http://x",
        "/tmp/http://x",
    ] {
        assert!(!is_foreign(local), "{local}");
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("sru-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_launcher_is_known_by_the_head_of_a_script() {
    let dir = Scratch::new("head");
    let file = |name: &str, bytes: &[u8]| {
        let path = dir.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    };
    let script = origin_proto::session::launcher_script("/c/sopen");
    assert!(is_launcher(&file("launcher", script.as_bytes())));
    let crlf = format!("#!/bin/sh\r\n{LAUNCHER_MARKER}\r\nexec x\r\n");
    assert!(is_launcher(&file("crlf", crlf.as_bytes())));
    // The marker in a binary (the app will carry the launcher's text), or past the head.
    let mut binary = b"\x7fELF\x02\x01\x01\0".to_vec();
    binary.extend_from_slice(format!("\n{LAUNCHER_MARKER}\n").as_bytes());
    assert!(!is_launcher(&file("binary", &binary)));
    let mut late = b"#!/bin/sh\n".to_vec();
    late.resize(HEAD + 10, b'#');
    late.extend_from_slice(format!("\n{LAUNCHER_MARKER}\n").as_bytes());
    assert!(!is_launcher(&file("late", &late)));
    // Not a script; the marker inside a longer line; a plain sopen script.
    assert!(!is_launcher(&file(
        "text",
        format!("{LAUNCHER_MARKER}\n").as_bytes()
    )));
    assert!(!is_launcher(&file(
        "quoted",
        format!("#!/bin/sh\necho '{LAUNCHER_MARKER}'\n").as_bytes()
    )));
    assert!(!is_launcher(&file(
        "wrapper",
        b"#!/bin/sh\nexec x \"$@\"\n"
    )));
    assert!(!is_launcher(&dir.0.join("missing")));
}

#[test]
fn a_client_a_launcher_started_never_execs_a_launcher() {
    let dir = Scratch::new("hop");
    let launcher = dir.0.join("launcher");
    std::fs::write(
        &launcher,
        origin_proto::session::launcher_script("/c/sopen"),
    )
    .unwrap();
    let real = dir.0.join("real");
    std::fs::write(&real, b"\x7fELF\x02\x01\x01\0").unwrap();
    assert!(may_exec(&launcher, true).is_err());
    assert_eq!(may_exec(&launcher, false), Ok(()));
    assert_eq!(may_exec(&real, true), Ok(()));
    assert_eq!(may_exec(&real, false), Ok(()));
}

#[test]
fn fixed_paths_move_under_the_test_root() {
    let mut ctx = crate::Context::from_env();
    ctx.root = PathBuf::from("/");
    assert_eq!(
        ctx.rooted(Path::new("/tmp/sopen-1")),
        Path::new("/tmp/sopen-1")
    );
    ctx.root = PathBuf::from("/r");
    assert_eq!(
        ctx.rooted(Path::new("/tmp/sopen-1")),
        Path::new("/r/tmp/sopen-1")
    );
}

/// Which markers a file holds, read in chunks: a marker split across two chunks is still found,
/// and the app's marker (which only the app carries) makes a file with the client's a real sopen.
#[test]
fn markers_are_found_across_chunks() {
    let client = &CLIENT_MARKER[..];
    let app = origin_proto::session::app_marker();
    for chunk in [1, 7, 64, 4096] {
        for pad in [0, 3, 63, 4095] {
            let mut file = vec![b'x'; pad];
            file.extend_from_slice(client);
            file.extend(vec![b'y'; pad]);
            assert_eq!(
                markers(&file[..], chunk).unwrap(),
                (true, false),
                "{chunk} {pad}"
            );
            file.extend_from_slice(&app);
            assert_eq!(
                markers(&file[..], chunk).unwrap(),
                (true, true),
                "{chunk} {pad}"
            );
        }
    }
    assert_eq!(markers(&b"nothing of ours"[..], 4).unwrap(), (false, false));
    assert_eq!(markers(&app[..], 5).unwrap(), (false, true));
}

/// A copy of this client is ours whatever its size (bytes appended to an ELF do not stop it
/// running); a file with both markers (the app, which embeds the clients) is a real sopen; what
/// cannot be read or is past the cap is never exec'd (ours).
#[test]
fn a_client_is_known_by_its_markers_not_its_size() {
    let dir = Scratch::new("copy");
    let write = |name: &str, bytes: &[u8]| {
        let path = dir.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    };
    let app = origin_proto::session::app_marker();
    // (The built client itself, and copies of it, are `tests/client.rs`'s.)
    assert!(is_client_build(&write(
        "small",
        format!("\x7fELF..{}..", client_marker()).as_bytes()
    )));
    let padded = write(
        "padded",
        format!("\x7fELF..{}..", client_marker()).as_bytes(),
    );
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&padded)
        .unwrap();
    file.set_len(64 << 20).unwrap();
    assert!(
        is_client_build(&padded),
        "a client padded far past its size"
    );
    let mut both = format!("\x7fELF..{}..", client_marker()).into_bytes();
    both.extend_from_slice(&app);
    assert!(
        !is_client_build(&write("app", &both)),
        "the app is a real sopen"
    );
    assert!(!is_client_build(&write(
        "other",
        b"\x7fELF and nothing of ours"
    )));
    // Past the cap (sparse): not read, never exec'd.
    let huge = write("huge", b"\x7fELF");
    let file = std::fs::OpenOptions::new().write(true).open(&huge).unwrap();
    file.set_len(CANDIDATE_MAX_BYTES + 1).unwrap();
    assert!(is_client_build(&huge), "too large to classify: ours");
    let locked = write("locked", b"\x7fELF and nothing of ours");
    std::fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(0o111)).unwrap();
    if std::fs::File::open(&locked).is_err() {
        assert!(is_client_build(&locked), "unreadable: ours");
    }
}

/// A connect whose thread cannot be started fails as a sentence's error, never by a connect
/// without the deadline: the listener here sees no connection.
#[test]
fn no_thread_for_the_connect_is_an_error_not_an_unbounded_connect() {
    let dir = Scratch::new("spawn");
    let socket = dir.0.join("s.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let refuse: crate::open::Spawn = |_| Err(std::io::Error::other("no thread"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let got = crate::open::connect_by(&socket, deadline, refuse);
    assert!(matches!(got, Some(Err(_))), "{got:?}");
    assert!(listener.accept().is_err(), "nothing connected");
}

/// The app's copy of the client's marker, put together at run time, is the client's.
#[test]
fn the_apps_client_marker_is_the_clients() {
    assert_eq!(
        origin_proto::session::client_marker(),
        crate::real::CLIENT_MARKER.to_vec()
    );
}

/// CI checks the release clients and the app for the markers by their text: the workflows hold
/// exactly the code's.
#[test]
fn the_workflows_check_the_markers_the_code_carries() {
    let client = format!("'{}'", client_marker());
    let app = format!(
        "'{}'",
        String::from_utf8(origin_proto::session::app_marker()).unwrap()
    );
    for (name, yaml) in [
        (
            "clients.yml",
            include_str!("../../../.github/workflows/clients.yml"),
        ),
        ("ci.yml", include_str!("../../../.github/workflows/ci.yml")),
        (
            "preview.yml",
            include_str!("../../../.github/workflows/preview.yml"),
        ),
        (
            "release.yml",
            include_str!("../../../.github/workflows/release.yml"),
        ),
    ] {
        assert!(yaml.contains(&client), "{name}");
        assert!(yaml.contains(&app), "{name}");
    }
}

/// A's answer written just before it closed the connection is still read, with a deadline or
/// without: setting a socket's read timeout once its peer has closed fails on macOS (EINVAL), and
/// that must not lose what is already buffered (`the session ... closed before it answered`).
#[test]
fn an_answer_left_by_a_peer_that_closed_is_still_read() {
    use crate::open::Bounded;
    use origin_proto::{read_line, Line, MAX_REQUEST};
    use std::io::{BufReader, Write as _};
    use std::os::unix::net::UnixStream;
    let soon = std::time::Instant::now() + std::time::Duration::from_secs(10);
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
