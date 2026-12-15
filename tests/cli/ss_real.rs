//! `.prd/16-sopen-ssh.md` §4, §8 SS-3 — SS-real: this sopen, installed on B, inside a `sopen B`
//! session. A stand-in A (a Unix socket server answering the protocol through `origin_proto`)
//! takes the opens; the fake ssh (`FAKE_SSH_EXIT=255`) records any ssh run. Every run lists a
//! folder (`SOPEN_LIST=1`), hands text to `VISUAL=true`, refuses or reaches the stand-ins: no
//! window opens, whichever way a run goes. `HOME`, `XDG_RUNTIME_DIR` and
//! `SOPEN_REMOTE_TEST_ROOT` are the test's own, so the scan never reaches a real session.

use super::*;
use origin_proto::session::{self, NO_SESSION, TMUX_HINT};
use origin_proto::{Answer, Flags, Request};
use std::io::{BufRead, BufReader, Write as _};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

/// One test's B: a short folder (a socket's path fits 104 bytes on macOS), canonical, so the
/// paths it builds are the ones `realpath` gives.
struct B {
    base: PathBuf,
    home: PathBuf,
    xdg: PathBuf,
    root: PathBuf,
    files: PathBuf,
    ssh: FakeSsh,
}

impl B {
    fn new() -> B {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let made = PathBuf::from(format!(
            "/tmp/ssr{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&made);
        std::fs::create_dir(&made).unwrap();
        let base = std::fs::canonicalize(&made).unwrap();
        let (home, xdg, root, files) = (
            base.join("h"),
            base.join("x"),
            base.join("r"),
            base.join("f"),
        );
        for dir in [&home, &xdg, &root, &files] {
            std::fs::create_dir(dir).unwrap();
        }
        let ssh = FakeSsh::new(&base);
        B {
            base,
            home,
            xdg,
            root,
            files,
            ssh,
        }
    }

    /// `$XDG_RUNTIME_DIR/sopen`, made 0700: the scan's first run folder.
    fn run_dir(&self) -> PathBuf {
        let dir = self.xdg.join("sopen");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }

    /// A socket the scan reads: `<run dir>/<16 hex>.sock`.
    fn scanned(&self, n: u64) -> PathBuf {
        self.run_dir().join(session::socket_name(n))
    }

    /// A socket outside every run folder: only `SOPEN_ORIGIN_SOCK` names it.
    fn env_sock(&self, name: &str) -> PathBuf {
        self.base.join(name)
    }

    /// A folder of B's, canonical.
    fn folder(&self, name: &str) -> PathBuf {
        let dir = self.files.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn file(&self, name: &str) -> PathBuf {
        let path = self.files.join(name);
        std::fs::write(&path, b"text\n").unwrap();
        path
    }

    /// `sopen args…` on B with the test's environment: no session unless `env` sets one, the fake
    /// ssh first on PATH (it fails any connection, recording it), folders listed, text to
    /// `VISUAL=true`.
    fn sopen(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        finished(self.command(args, env), &format!("sopen {args:?} {env:?}"))
    }

    /// The command [`B::sopen`] runs, for a run of another shape (on a terminal).
    fn command(&self, args: &[&str], env: &[(&str, &str)]) -> Command {
        let mut cmd = sopen_command(&self.base);
        cmd.args(args)
            .current_dir(&self.files)
            .env("HOME", &self.home)
            .env("XDG_RUNTIME_DIR", &self.xdg)
            .env("SOPEN_REMOTE_TEST_ROOT", &self.root)
            .env("PATH", &self.ssh.path)
            .env("FAKE_SSH_EXIT", "255")
            .env("SOPEN_LIST", "1")
            .env("SOPEN_ZED", "")
            .env("VISUAL", "true")
            .env_remove("EDITOR");
        for (k, v) in env {
            cmd.env(k, v);
        }
        cmd
    }

    /// `target = "origin"` (or any HOST) in the run's config file.
    fn config_target(&self, host: &str) {
        std::fs::write(
            self.base.join("config.toml"),
            format!("target = \"{host}\"\n"),
        )
        .unwrap();
    }

    /// No ssh was run since the last [`FakeSsh::forget`].
    fn ssh_ran(&self) -> bool {
        self.ssh.argv().is_some()
    }
}

impl Drop for B {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn s(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// What the stand-in A saw.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Event {
    Hello,
    Open(Vec<String>, Flags),
    /// An `address` (16 §6, owner message 40 item 9).
    Address(origin_proto::Address),
}

/// A stand-in A at `socket`: `hello` gets `label`, an `open` `started` then `ended` with `code`.
/// Each event is sent before its answer is written, so once a run that asked has ended, its
/// events are all in the channel.
fn stand_in(socket: &Path, label: &str, started: u64, code: i64) -> mpsc::Receiver<Event> {
    let listener = UnixListener::bind(socket).unwrap();
    let (tx, rx) = mpsc::channel();
    let label = label.to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let (tx, label) = (tx.clone(), label.clone());
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut out = stream;
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                let answer = match origin_proto::parse_request(line.trim_end().as_bytes()) {
                    Ok(Request::Hello) => {
                        let _ = tx.send(Event::Hello);
                        Answer::Hello { label, started }.to_line()
                    }
                    Ok(request @ (Request::Open { .. } | Request::Address(_))) => {
                        let _ = tx.send(match request {
                            Request::Open { paths, flags } => Event::Open(paths, flags),
                            Request::Address(address) => Event::Address(address),
                            Request::Hello => unreachable!(),
                        });
                        format!(
                            "{}{}",
                            Answer::Started.to_line(),
                            Answer::Ended(code).to_line()
                        )
                    }
                    Err(refusal) => Answer::Refused(refusal.to_string()).to_line(),
                };
                let _ = out.write_all(answer.as_bytes());
            });
        }
    });
    rx
}

/// A socket nothing listens on: a connect is refused.
fn dead_socket(path: &Path) {
    drop(UnixListener::bind(path).unwrap());
}

/// Everything a stand-in saw, once the runs that talked to it have ended.
fn seen(rx: &mpsc::Receiver<Event>) -> Vec<Event> {
    rx.try_iter().collect()
}

fn opened(rx: &mpsc::Receiver<Event>) -> Vec<(Vec<String>, Flags)> {
    seen(rx)
        .into_iter()
        .filter_map(|event| match event {
            Event::Open(paths, flags) => Some((paths, flags)),
            Event::Address(address) => panic!("an address, not a file: {address:?}"),
            Event::Hello => None,
        })
        .collect()
}

const PLAIN: Flags = Flags {
    hex: false,
    gui: false,
};

/// The listing `SOPEN_LIST=1` prints for `dir` here: its first line is the folder.
fn listed_here(out: &Output, dir: &Path) -> bool {
    out.status.success() && text(&out.stdout).lines().next() == Some(s(dir))
}

/// 16 §4: inside the session every plain open goes to A — a folder, text, each flag carried —
/// whatever `SOPEN_TARGET` and the config say; A's code is the exit code.
#[test]
fn ss_real_in_a_session_a_plain_open_goes_to_a() {
    let b = B::new();
    let sock = b.env_sock("e.sock");
    let a = stand_in(&sock, "studio", 100, 0);
    let dir = b.folder("d");
    let txt = b.file("a.txt");
    let session = [("SOPEN_ORIGIN_SOCK", s(&sock))];
    for (args, flags) in [
        (vec!["d"], PLAIN),
        (vec!["a.txt"], PLAIN),
        (
            vec!["--gui", "d"],
            Flags {
                hex: false,
                gui: true,
            },
        ),
        (
            vec!["--hex", "d/../d"],
            Flags {
                hex: true,
                gui: false,
            },
        ),
    ] {
        let out = b.sopen(&args, &session);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{args:?}: {}",
            text(&out.stderr)
        );
        assert_eq!(text(&out.stdout), "opened on studio\n", "{args:?}");
        let want = if args.contains(&"a.txt") { &txt } else { &dir };
        assert_eq!(
            opened(&a),
            [(vec![s(want).to_string()], flags)],
            "{args:?}: B's own path, resolved"
        );
    }
    // The session comes before SOPEN_TARGET and the config's target, which are not read.
    b.config_target(HOST);
    let out = b.sopen(
        &["d"],
        &[("SOPEN_ORIGIN_SOCK", s(&sock)), ("SOPEN_TARGET", HOST)],
    );
    assert_eq!(
        text(&out.stdout),
        "opened on studio\n",
        "{}",
        text(&out.stderr)
    );
    assert_eq!(opened(&a), [(vec![s(&dir).to_string()], PLAIN)]);
    assert!(
        !b.ssh_ran(),
        "the session beats SOPEN_TARGET and the config"
    );
    // A's code is the exit code, with its sentence.
    let sock3 = b.env_sock("e3.sock");
    let a3 = stand_in(&sock3, "studio", 100, 3);
    let out = b.sopen(&["d"], &[("SOPEN_ORIGIN_SOCK", s(&sock3))]);
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stderr),
        "sopen: sopen on studio ended with status 3\n"
    );
    assert_eq!(opened(&a3).len(), 1);
}

/// 16 §4's order: `--here` keeps the open on B and `--target HOST` is the owner's own word — the
/// session is not even asked.
#[test]
fn ss_real_here_and_target_beat_the_session() {
    let b = B::new();
    let sock = b.env_sock("e.sock");
    let a = stand_in(&sock, "studio", 100, 0);
    let dir = b.folder("d");
    let session = [("SOPEN_ORIGIN_SOCK", s(&sock))];
    let out = b.sopen(&["--here", "d"], &session);
    assert!(listed_here(&out, &dir), "{}", text(&out.stderr));
    assert!(!b.ssh_ran());
    let out = b.sopen(&["--target", HOST, "d"], &session);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(b.ssh_ran(), "--target ran ssh");
    assert_eq!(seen(&a), [], "the session was never asked");
}

/// 16 §4: with the session's socket dead the run is B's own — SOPEN_TARGET, the config, else
/// here — and a real sopen never scans for a session on a plain open: a live one in the run
/// folder is never reached, with or without the variable.
#[test]
fn ss_real_a_dead_session_is_bs_own_behaviour_and_never_scanned() {
    let b = B::new();
    let a = stand_in(&b.scanned(1), "studio", 100, 0);
    let dead = b.env_sock("dead.sock");
    dead_socket(&dead);
    let dir = b.folder("d");
    let out = b.sopen(&["d"], &[("SOPEN_ORIGIN_SOCK", s(&dead))]);
    assert!(listed_here(&out, &dir), "{}", text(&out.stderr));
    let out = b.sopen(&["d"], &[]);
    assert!(listed_here(&out, &dir), "{}", text(&out.stderr));
    assert!(!b.ssh_ran());
    let out = b.sopen(
        &["d"],
        &[("SOPEN_ORIGIN_SOCK", s(&dead)), ("SOPEN_TARGET", HOST)],
    );
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(b.ssh_ran(), "SOPEN_TARGET came next");
    assert_eq!(seen(&a), [], "no scan on a plain open");
    assert!(dead.exists(), "the variable's socket is never removed");
}

/// 16 §4: `origin` as a target — `--target origin`, `SOPEN_TARGET=origin`, `target = "origin"` —
/// is the session: `SOPEN_ORIGIN_SOCK` when it answers, else the scan; never ssh.
#[test]
fn ss_real_origin_as_a_target_is_the_session() {
    let b = B::new();
    let a = stand_in(&b.scanned(1), "studio", 100, 0);
    let dir = b.folder("d");
    let want = [(vec![s(&dir).to_string()], PLAIN)];
    let out = b.sopen(&["--target", "origin", "d"], &[]);
    assert_eq!(
        text(&out.stdout),
        "opened on studio\n",
        "{}",
        text(&out.stderr)
    );
    assert_eq!(opened(&a), want, "--target origin");
    let out = b.sopen(&["d"], &[("SOPEN_TARGET", "origin")]);
    assert_eq!(
        text(&out.stdout),
        "opened on studio\n",
        "{}",
        text(&out.stderr)
    );
    assert_eq!(opened(&a), want, "SOPEN_TARGET=origin");
    b.config_target("origin");
    let out = b.sopen(&["d"], &[]);
    assert_eq!(
        text(&out.stdout),
        "opened on studio\n",
        "{}",
        text(&out.stderr)
    );
    assert_eq!(opened(&a), want, "target = origin");
    // A dead variable falls back to the scan; a live one is used.
    let dead = b.env_sock("dead.sock");
    dead_socket(&dead);
    let out = b.sopen(
        &["--target", "origin", "d"],
        &[("SOPEN_ORIGIN_SOCK", s(&dead))],
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(opened(&a), want, "the scan, past a dead variable");
    let sock = b.env_sock("e.sock");
    let e = stand_in(&sock, "studio", 200, 0);
    let out = b.sopen(
        &["--target", "origin", "d"],
        &[("SOPEN_ORIGIN_SOCK", s(&sock))],
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(opened(&e), want, "the variable's session");
    assert_eq!(seen(&a), [], "no scan when the variable answers");
    assert!(!b.ssh_ran(), "origin is never a host");
}

/// 16 §4 "Finding the session" for `origin`: none → the sentence, exit 1; two labels → refused
/// with the list, `SOPEN_ORIGIN` picks; in tmux, the hint once per shell.
#[test]
fn ss_real_origin_finds_one_session_or_says_why() {
    let b = B::new();
    let dir = b.folder("d");
    let out = b.sopen(&["--target", "origin", "d"], &[]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stderr), format!("sopen: {NO_SESSION}\n"));
    let studio = stand_in(&b.scanned(1), "studio", 100, 0);
    let laptop = stand_in(&b.scanned(2), "laptop", 100, 0);
    let out = b.sopen(&["--target", "origin", "d"], &[]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        text(&out.stderr),
        format!(
            "sopen: {}\n",
            session::several_origins(&["laptop".into(), "studio".into()])
        )
    );
    let out = b.sopen(&["--target", "origin", "d"], &[("SOPEN_ORIGIN", "laptop")]);
    assert_eq!(
        text(&out.stdout),
        "opened on laptop\n",
        "{}",
        text(&out.stderr)
    );
    assert_eq!(opened(&laptop), [(vec![s(&dir).to_string()], PLAIN)]);
    assert_eq!(opened(&studio), []);
    // In tmux the hint is said to this shell (the test process) once.
    let tmux = [("SOPEN_ORIGIN", "studio"), ("TMUX", "/t,1,0")];
    let first = b.sopen(&["--target", "origin", "d"], &tmux);
    assert_eq!(text(&first.stderr), format!("sopen: {TMUX_HINT}\n"));
    let again = b.sopen(&["--target", "origin", "d"], &tmux);
    assert_eq!(text(&again.stderr), "", "once per shell");
    assert_eq!(opened(&studio).len(), 2);
    assert!(!b.ssh_ran());
}

/// 16 §4: what the protocol cannot carry is refused as the client refuses it, `--here` named as
/// the way to do it on B — an address, `host:path`, `--app` — in the session and through
/// `origin`; A is never asked to open, nothing else runs.
#[test]
fn ss_real_what_the_session_cannot_carry_is_refused_naming_here() {
    let b = B::new();
    let sock = b.env_sock("e.sock");
    let a = stand_in(&sock, "studio", 100, 0);
    // `origin` without the variable finds this one by the scan.
    let scanned = stand_in(&b.scanned(1), "studio", 100, 0);
    let browsed = b.base.join("browser-ran");
    let browser = b.base.join("browser");
    write_stub(
        &browser,
        format!("#!/bin/sh\n: > '{}'\n", browsed.display()),
    );
    b.file("a.txt");
    let address = [
        ("SOPEN_BROWSER", s(&browser)),
        ("SOPEN_WEB", "off"),
        ("DISPLAY", ":99"),
    ];
    let only = format!("sopen: {}\n", session::only_this_machine_here("studio"));
    let app = format!("sopen: {}\n", session::no_app_through("studio"));
    let browser = format!("sopen: {}\n", session::no_browser_through("studio"));
    let user = format!(
        "sopen: {} — {}\n",
        session::address_with_user("studio"),
        session::HERE
    );
    // An address on this machine's loopback goes through (owner message 40 item 9:
    // `ss_real_an_address_on_this_machines_loopback_goes_to_a`); any other is refused.
    let cases: [(&[&str], &str); 7] = [
        (&["box:/x"], &only),
        (&["localhost:/etc/hosts"], &only),
        (&["https://example.com/"], &only),
        (&["http://example.com:9/"], &only),
        (&["http://me:pw@127.0.0.1:9/"], &user),
        (&["--browser", "http://127.0.0.1:9/"], &browser),
        (&["--app", "sopen-test-no-such-app", "a.txt"], &app),
    ];
    for (via, extra) in [("SOPEN_ORIGIN_SOCK", s(&sock)), ("SOPEN_TARGET", "origin")] {
        let mut env = vec![(via, extra)];
        env.extend(address);
        for (args, want) in cases {
            let out = b.sopen(args, &env);
            assert_eq!(
                out.status.code(),
                Some(2),
                "{via} {args:?}: {}",
                text(&out.stderr)
            );
            assert_eq!(text(&out.stderr), want, "{via} {args:?}");
            assert_eq!(text(&out.stdout), "", "{via} {args:?}");
            assert!(!text(&out.stderr).contains("pw@"), "{via} {args:?}");
        }
    }
    assert_eq!(opened(&a), [], "A was never asked to open");
    assert_eq!(opened(&scanned), [], "A was never asked to open");
    assert!(!browsed.exists(), "the browser never ran");
    assert!(!b.ssh_ran(), "ssh never ran");
}

/// A stand-in A at `socket` that answers `hello` and refuses every other request with `msg`.
fn refusing(socket: &Path, msg: &'static str) {
    let listener = UnixListener::bind(socket).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut out = stream;
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                let answer = match origin_proto::parse_request(line.trim_end().as_bytes()) {
                    Ok(Request::Hello) => Answer::Hello {
                        label: "studio".into(),
                        started: 100,
                    },
                    _ => Answer::Refused(msg.to_string()),
                };
                let _ = out.write_all(answer.to_line().as_bytes());
            });
        }
    });
}

/// 16 §4, owner message 40 item 9: inside the session `sopen <address on this machine's
/// loopback>` goes to A as one `address` — the session by `SOPEN_ORIGIN_SOCK` or `origin` — the
/// fragment kept here, the query shown as `?…`; A's code is the exit code. An A older than the
/// op (its refusal of the op's keys) is said as such, exit 1.
#[test]
fn ss_real_an_address_on_this_machines_loopback_goes_to_a() {
    let b = B::new();
    let sock = b.env_sock("e.sock");
    let a = stand_in(&sock, "studio", 100, 0);
    let scanned = stand_in(&b.scanned(1), "studio", 100, 0);
    let browsed = b.base.join("browser-ran");
    let browser = b.base.join("browser");
    write_stub(
        &browser,
        format!("#!/bin/sh\n: > '{}'\n", browsed.display()),
    );
    let quiet = [
        ("SOPEN_BROWSER", s(&browser)),
        ("SOPEN_WEB", "off"),
        ("DISPLAY", ":99"),
    ];
    for (via, value, seen_by) in [
        ("SOPEN_ORIGIN_SOCK", s(&sock), &a),
        ("SOPEN_TARGET", "origin", &scanned),
    ] {
        let mut env = vec![(via, value)];
        env.extend(quiet);
        let out = b.sopen(&["http://127.0.0.1:18437/app?token=secret#frag"], &env);
        assert_eq!(out.status.code(), Some(0), "{via}: {}", text(&out.stderr));
        assert_eq!(
            text(&out.stdout),
            "opened http://127.0.0.1:18437/app?… on studio\n",
            "{via}"
        );
        let asked: Vec<Event> = seen(seen_by)
            .into_iter()
            .filter(|e| *e != Event::Hello)
            .collect();
        assert_eq!(
            asked,
            [Event::Address(origin_proto::Address {
                scheme: origin_proto::Scheme::Http,
                host: "127.0.0.1".into(),
                port: 18437,
                path: "/app?token=secret".into(),
            })],
            "{via}"
        );
    }
    assert!(!browsed.exists(), "the browser never ran");
    assert!(!b.ssh_ran(), "ssh never ran");

    let old = b.env_sock("o.sock");
    refusing(&old, session::OLDER_FIELD);
    let mut env = vec![("SOPEN_ORIGIN_SOCK", s(&old))];
    env.extend(quiet);
    let out = b.sopen(&["http://localhost:3000/"], &env);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stderr),
        "sopen: studio's sopen is older than this one: update it there to open an address from \
         here\n"
    );
}

/// 16 §4, §7: `origin` is never a source — `origin:path` is refused, nothing run; a host really
/// named `origin` is `user@origin`.
#[test]
fn ss_real_origin_is_never_a_source() {
    let b = B::new();
    let out = b.sopen(&["origin:/x"], &[]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stderr),
        format!("sopen: {}\n", session::ORIGIN_NOT_A_SOURCE)
    );
    assert!(!b.ssh_ran());
    // `cut` and `stems` take a SOURCE too.
    for args in [
        &["cut", "origin:/x.mp4", "0", "5"][..],
        &["stems", "origin:/x.mp3"],
    ] {
        let out = b.sopen(args, &[]);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?}: {}",
            text(&out.stderr)
        );
        assert_eq!(
            text(&out.stderr),
            format!("sopen: {}\n", session::ORIGIN_NOT_A_SOURCE),
            "{args:?}"
        );
    }
    assert!(!b.ssh_ran());
    let out = b.sopen(&["me@origin:/x"], &[]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(b.ssh_ran(), "user@origin is a host");
}

/// A socket that takes connections and never answers.
fn mute(socket: &Path) {
    let listener = UnixListener::bind(socket).unwrap();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for stream in listener.incoming() {
            held.push(stream);
        }
    });
}

/// A socket that answers anything with a line that is not a `hello` answer.
fn garbled(socket: &Path) {
    let listener = UnixListener::bind(socket).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut line = String::new();
            let _ = BufReader::new(&stream).read_line(&mut line);
            let _ = stream.write_all(b"{\"lable\":7}\n");
        }
    });
}

/// 16 §4 (review round 1): only a socket that is gone — no file there, or a refused connect —
/// leaves the run to B's own order. One that is there but silent or garbled refuses the open,
/// naming `--here`: nothing is listed, no ssh runs (`SOPEN_TARGET` is set), the socket is kept.
#[test]
fn ss_real_a_session_that_does_not_answer_refuses_the_open() {
    let b = B::new();
    let dir = b.folder("d");
    let nothing = b.env_sock("none.sock");
    let out = b.sopen(&["d"], &[("SOPEN_ORIGIN_SOCK", s(&nothing))]);
    assert!(listed_here(&out, &dir), "no socket: {}", text(&out.stderr));
    let silent = b.env_sock("mute.sock");
    mute(&silent);
    let odd = b.env_sock("odd.sock");
    garbled(&odd);
    for (sock, label) in [(&silent, None), (&odd, Some("studio"))] {
        let mut env = vec![("SOPEN_ORIGIN_SOCK", s(sock)), ("SOPEN_TARGET", HOST)];
        if let Some(label) = label {
            env.push(("SOPEN_ORIGIN", label));
        }
        let out = b.sopen(&["d"], &env);
        assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
        assert_eq!(
            text(&out.stderr),
            format!("sopen: {}\n", session::not_answering(label))
        );
        assert_eq!(text(&out.stdout), "", "nothing listed");
        assert!(sock.exists(), "the socket is kept");
    }
    assert!(!b.ssh_ran(), "SOPEN_TARGET was never reached");
    // `--here` still opens on B.
    let out = b.sopen(&["--here", "d"], &[("SOPEN_ORIGIN_SOCK", s(&silent))]);
    assert!(listed_here(&out, &dir), "{}", text(&out.stderr));
}

/// 16 §4 (review round 1): inside the session a file that is not there yet is refused as the
/// client refuses it, `--here` named as the way to make one on B — only where `--here` would make
/// it (ED-new's own rule, `new_text_run`: a text name, no `--hex`, input and output terminals, no
/// hook keeping the run from xtools's editor); A is never asked to open, and the name's control
/// bytes never reach the terminal.
#[test]
fn ss_real_a_file_not_there_yet_is_refused_naming_here() {
    let b = B::new();
    let sock = b.env_sock("e.sock");
    let a = stand_in(&sock, "studio", 100, 0);
    for name in ["new.txt", "new\u{1b}[2J.txt"] {
        let mut cmd = b.command(&[name], &[("SOPEN_ORIGIN_SOCK", s(&sock))]);
        // A plain run on terminals: no hook keeps `--here` from xtools's editor. The refusal comes
        // before anything opens.
        cmd.env_remove("SOPEN_LIST");
        let (status, shown) = on_a_terminal(cmd, true, &format!("sopen {name:?} on a terminal"));
        assert_eq!(status.code(), Some(1), "{shown:?}");
        assert!(shown.starts_with("sopen: new"), "{shown:?}");
        assert!(
            shown.contains(&format!(" — {}", session::NEW_FILE_HERE)),
            "{shown:?}"
        );
        assert!(!shown.contains('\u{1b}'), "{shown:?}");
        assert!(!b.files.join(name).exists(), "nothing made on B");
    }
    // Where `--here` would make no new file either — a run whose input and output are pipes (01
    // A2's route to an editor, which takes no missing file), `--hex` (ED-new takes neither `--hex`
    // nor `--app`), a name that is not text — the refusal names no `--here`.
    for (args, name) in [
        (&["new.txt"][..], "new.txt"),
        (&["--hex", "new.txt"][..], "new.txt"),
        (&["new.png"][..], "new.png"),
    ] {
        let out = b.sopen(args, &[("SOPEN_ORIGIN_SOCK", s(&sock))]);
        let err = text(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {err}");
        assert!(
            err.starts_with(&format!("sopen: {name}: ")),
            "{args:?}: {err}"
        );
        assert!(!err.contains(session::NEW_FILE_HERE), "{args:?}: {err}");
        assert!(!b.files.join(name).exists(), "nothing made on B");
    }
    assert_eq!(opened(&a), [], "A was never asked to open");
}

/// A stand-in A at `socket` that holds an open: it says `started` and keeps the connection (A's
/// window open) until B closes it. `opened` gets the open's paths, then `()` once B closed it.
fn holding(socket: &Path, opened: mpsc::Sender<Vec<String>>, closed: mpsc::Sender<()>) {
    let listener = UnixListener::bind(socket).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let (opened, closed) = (opened.clone(), closed.clone());
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut out = stream;
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                match origin_proto::parse_request(line.trim_end().as_bytes()) {
                    Ok(Request::Hello) => {
                        let hello = Answer::Hello {
                            label: "studio".into(),
                            started: 100,
                        };
                        let _ = out.write_all(hello.to_line().as_bytes());
                    }
                    Ok(Request::Open { paths, .. }) => {
                        let _ = out.write_all(Answer::Started.to_line().as_bytes());
                        let _ = opened.send(paths);
                        let mut rest = Vec::new();
                        let _ = std::io::Read::read_to_end(&mut reader, &mut rest);
                        let _ = closed.send(());
                    }
                    Ok(Request::Address(_)) | Err(_) => {}
                }
            });
        }
    });
}

/// 16 §4: B's sopen stays connected while A's window is open (after `started` it waits for
/// `ended`, with no bound), and Ctrl+C ends it by the signal, closing the connection only — A
/// sees the close; nothing is said on its output.
#[test]
fn ss_real_ctrl_c_closes_the_connection_only() {
    let b = B::new();
    let sock = b.env_sock("e.sock");
    let (opened_tx, opened_rx) = mpsc::channel();
    let (closed_tx, closed_rx) = mpsc::channel();
    holding(&sock, opened_tx, closed_tx);
    let dir = b.folder("d");
    let mut cmd = sopen_command(&b.base);
    cmd.arg("d")
        .current_dir(&b.files)
        .env("HOME", &b.home)
        .env("XDG_RUNTIME_DIR", &b.xdg)
        .env("SOPEN_REMOTE_TEST_ROOT", &b.root)
        .env("PATH", &b.ssh.path)
        .env("FAKE_SSH_EXIT", "255")
        .env("SOPEN_ORIGIN_SOCK", &sock)
        // A run that missed the session lists the folder and ends: never a window.
        .env("SOPEN_LIST", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    let mut guard = Reaped(Some(cmd.spawn().unwrap()));
    let child = guard.0.as_mut().unwrap();
    let stdout = collected(child.stdout.take());
    let paths = opened_rx
        .recv_timeout(HANG_GUARD)
        .expect("the open reached A");
    assert_eq!(paths, [s(&dir).to_string()]);
    // SAFETY: a plain signal to the child this test started and still holds unreaped.
    unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGINT) };
    closed_rx
        .recv_timeout(HANG_GUARD)
        .expect("Ctrl+C closed the connection");
    let deadline = std::time::Instant::now() + HANG_GUARD;
    let status = loop {
        if let Some(status) = guard.0.as_mut().unwrap().try_wait().unwrap() {
            break status;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "sopen outlived its Ctrl+C"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    guard.0 = None;
    use std::os::unix::process::ExitStatusExt as _;
    assert_eq!(status.signal(), Some(libc::SIGINT));
    assert_eq!(
        text(&stdout.recv_timeout(HANG_GUARD).unwrap()),
        "",
        "no `opened on`: A never said `ended`"
    );
}
