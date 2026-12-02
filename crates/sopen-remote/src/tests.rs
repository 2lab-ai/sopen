//! The client's pure parts: the command line, sopen's `host:path` rule, the launcher's marker and
//! the hop guard. The client as a process is `tests/client.rs`.

use crate::args::{classify, is_foreign, Command};
use crate::real::{is_client_build, is_launcher, may_exec, CLIENT_MARKER, CLIENT_MAX_BYTES, HEAD};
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

/// A copy of this client anywhere is not a real sopen (two copies on PATH would run each other):
/// known by the marker every build carries, in a file no larger than a client. The app embeds the
/// clients, so it carries the marker too, but it is far larger.
#[test]
fn a_copy_of_the_client_is_known_by_its_marker() {
    let dir = Scratch::new("copy");
    // (The built client itself, and copies of it, are `tests/client.rs`'s.)
    let small = dir.0.join("small");
    std::fs::write(&small, format!("\x7fELF..{CLIENT_MARKER}..")).unwrap();
    assert!(is_client_build(&small));
    // Over the size bound (sparse: nothing is written past the marker).
    let large = dir.0.join("large");
    let file = std::fs::File::create(&large).unwrap();
    std::io::Write::write_all(&mut &file, CLIENT_MARKER.as_bytes()).unwrap();
    file.set_len(CLIENT_MAX_BYTES + 1).unwrap();
    assert!(!is_client_build(&large));
    let other = dir.0.join("other");
    std::fs::write(&other, b"\x7fELF and nothing of ours").unwrap();
    assert!(!is_client_build(&other));
    assert!(!is_client_build(&dir.0.join("missing")));
}
