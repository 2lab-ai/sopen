//! The client as a process (`.prd/16-sopen-ssh.md` §8 SS-3's client half) against a stand-in A —
//! a Unix socket server in the test — and stand-in sopens that record their runs. No ssh, no
//! network, no window. Every child starts with a cleared environment: `HOME`,
//! `XDG_RUNTIME_DIR` and `PATH` of the test's own, and `SOPEN_REMOTE_TEST_ROOT`, so
//! `/tmp/sopen-<uid>` and the Homebrew folders are read under the test's folder — never the real
//! sopen or a real session of the machine the tests run on.

// A release build of the client does not read SOPEN_REMOTE_TEST_ROOT: these tests would reach the
// machine's own /tmp/sopen-<uid> and Homebrew sopen. They run against a debug build only.
#[cfg(not(debug_assertions))]
compile_error!("tests/client.rs needs a debug build of the client (SOPEN_REMOTE_TEST_ROOT)");

use origin_proto::session::{self, LAUNCHER_MARKER, NO_SESSION, TMUX_HINT};
use origin_proto::{Answer, Flags, Request};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

/// A ceiling for a hang only, never what a test checks: a run's end, a stand-in's event.
const HANG_GUARD: Duration = Duration::from_secs(60);

/// The installed client's folder name under `remote/` (any 12 hex digits).
const SHA12: &str = "0123456789ab";

const SIGINT: i32 = 2;
const SIGKILL: i32 = 9;

extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
    fn signal(signal: i32, handler: usize) -> usize;
}

/// One test's folder (short: a socket's path must fit 104 bytes on macOS), canonical, so the
/// paths it builds are the ones `realpath` gives.
struct Rig {
    base: PathBuf,
    home: PathBuf,
    xdg: PathBuf,
    root: PathBuf,
    files: PathBuf,
    log: PathBuf,
}

impl Rig {
    fn new() -> Rig {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let made = PathBuf::from(format!(
            "/tmp/sr{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&made);
        std::fs::create_dir(&made).unwrap();
        let base = std::fs::canonicalize(&made).unwrap();
        let rig = Rig {
            home: base.join("h"),
            xdg: base.join("x"),
            root: base.join("r"),
            files: base.join("f"),
            log: base.join("log"),
            base,
        };
        for dir in [&rig.home, &rig.xdg, &rig.root, &rig.files] {
            std::fs::create_dir(dir).unwrap();
        }
        rig
    }

    fn uid(&self) -> u32 {
        std::fs::metadata(&self.base).unwrap().uid()
    }

    /// `$XDG_RUNTIME_DIR/sopen`, made 0700.
    fn run_dir(&self) -> PathBuf {
        private_dir(&self.xdg.join("sopen"))
    }

    /// A socket's path in [`Rig::run_dir`].
    fn sock(&self, n: u64) -> PathBuf {
        self.run_dir().join(session::socket_name(n))
    }

    /// The installed client: `~/.local/share/sopen/remote/<sha12>/sopen`.
    fn client_path(&self) -> PathBuf {
        let path = self
            .home
            .join(session::REMOTE_DIR)
            .join(SHA12)
            .join("sopen");
        if !path.exists() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            install(Path::new(env!("CARGO_BIN_EXE_sopen-remote")), &path);
        }
        path
    }

    /// A launcher for the installed client at `path`; with `count`, it also writes its name to
    /// the log each time it runs.
    fn launcher(&self, path: &Path, count: Option<&str>) -> PathBuf {
        let script = session::launcher_script(self.client_path().to_str().unwrap());
        let script = match count {
            None => script,
            Some(name) => {
                let at = script.find(LAUNCHER_MARKER).unwrap() + LAUNCHER_MARKER.len() + 1;
                format!(
                    "{}printf '%s\\n' {name} >> '{}'\n{}",
                    &script[..at],
                    self.log.display(),
                    &script[at..]
                )
            }
        };
        write_exec(path, script.as_bytes());
        path.to_path_buf()
    }

    /// A stand-in real sopen at `path`: writes `<name> [arg]… hop=<SOPEN_REMOTE_HOP>` to the log,
    /// exits 7.
    fn real(&self, path: &Path, name: &str) -> PathBuf {
        let script = format!(
            "#!/bin/sh\nprintf '%s' {name} >> '{log}'\n\
             for a in \"$@\"; do printf ' [%s]' \"$a\" >> '{log}'; done\n\
             printf ' hop=%s\\n' \"${{SOPEN_REMOTE_HOP-unset}}\" >> '{log}'\nexit 7\n",
            log = self.log.display()
        );
        write_exec(path, script.as_bytes());
        path.to_path_buf()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    fn file(&self, name: &str) -> PathBuf {
        let path = self.files.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"x").unwrap();
        path
    }

    /// `program` (the installed client unless a launcher is given) with the test's environment
    /// only: no session, `PATH` = `path`, run in [`Rig::files`].
    fn command(&self, program: &Path, path: &[&Path]) -> Command {
        let mut cmd = Command::new(program);
        cmd.env_clear()
            .env("HOME", &self.home)
            .env("XDG_RUNTIME_DIR", &self.xdg)
            .env("SOPEN_REMOTE_TEST_ROOT", &self.root)
            .env("PATH", std::env::join_paths(path).unwrap())
            .current_dir(&self.files);
        cmd
    }

    fn client(&self, path: &[&Path]) -> Command {
        self.command(&self.client_path(), path)
    }

    /// A folder for one stand-in's `sopen`, made on first use.
    fn bin(&self, name: &str) -> PathBuf {
        let dir = self.base.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn private_dir(dir: &Path) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    dir.to_path_buf()
}

/// Copies `from` to `to` as a new 0755 file through `install`, so this process never holds a
/// write descriptor on a file a child is about to exec (ETXTBSY on Linux,
/// `src/testutil/stub.rs`).
fn install(from: &Path, to: &Path) {
    let status = Command::new("install")
        .arg("-m")
        .arg("755")
        .arg(from)
        .arg(to)
        .status()
        .unwrap();
    assert!(status.success(), "install {}", to.display());
}

fn write_exec(path: &Path, contents: &[u8]) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let staged = path
        .parent()
        .unwrap()
        .join(format!(".stage-{}", NEXT.fetch_add(1, Ordering::SeqCst)));
    std::fs::write(&staged, contents).unwrap();
    install(&staged, path);
    std::fs::remove_file(&staged).unwrap();
}

/// What the stand-in A saw.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Event {
    Hello,
    Open(Vec<String>, Flags),
    /// An `address` (16 §6), as A read it.
    Address(origin_proto::Address),
    /// B closed the connection of an open A still held.
    Closed,
}

/// How the stand-in A answers an `open`.
#[derive(Debug, Clone)]
enum Reply {
    /// These bytes, in one write, then the connection closed.
    Write(String),
    /// `started`, then the connection held until B closes it.
    Hold,
    /// Nothing at all: the open is read and the connection held, unanswered.
    Withhold,
    /// `started`, then `ended` with this code once longer than the open's deadline has passed.
    Late(i64),
}

fn ended(code: i64) -> Reply {
    Reply::Write(format!(
        "{}{}",
        Answer::Started.to_line(),
        Answer::Ended(code).to_line()
    ))
}

/// A stand-in A listening at `socket`.
fn stand_in(socket: &Path, label: &str, started: u64, reply: Reply) -> mpsc::Receiver<Event> {
    let listener = UnixListener::bind(socket).unwrap();
    let (tx, rx) = mpsc::channel();
    let label = label.to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let (tx, label, reply) = (tx.clone(), label.clone(), reply.clone());
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut out = stream;
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                match origin_proto::parse_request(line.trim_end_matches('\n').as_bytes()) {
                    Ok(Request::Hello) => {
                        let _ = tx.send(Event::Hello);
                        let answer = Answer::Hello { label, started };
                        let _ = out.write_all(answer.to_line().as_bytes());
                    }
                    Ok(request @ (Request::Open { .. } | Request::Address(_))) => {
                        let _ = tx.send(match request {
                            Request::Open { paths, flags } => Event::Open(paths, flags),
                            Request::Address(address) => Event::Address(address),
                            Request::Hello => unreachable!(),
                        });
                        match reply {
                            Reply::Write(bytes) => {
                                let _ = out.write_all(bytes.as_bytes());
                            }
                            Reply::Hold => {
                                let _ = out.write_all(Answer::Started.to_line().as_bytes());
                                let mut rest = Vec::new();
                                let _ = reader.read_to_end(&mut rest);
                                let _ = tx.send(Event::Closed);
                            }
                            Reply::Late(code) => {
                                let _ = out.write_all(Answer::Started.to_line().as_bytes());
                                std::thread::sleep(
                                    origin_proto::OPEN_ANSWER_TIMEOUT + Duration::from_secs(1),
                                );
                                let _ = out.write_all(Answer::Ended(code).to_line().as_bytes());
                            }
                            Reply::Withhold => {
                                let mut rest = Vec::new();
                                let _ = reader.read_to_end(&mut rest);
                                let _ = tx.send(Event::Closed);
                            }
                        }
                    }
                    Err(refusal) => {
                        let answer = Answer::Refused(refusal.to_string());
                        let _ = out.write_all(answer.to_line().as_bytes());
                    }
                }
            });
        }
    });
    rx
}

/// A socket nothing listens on: connect is refused.
fn dead_socket(path: &Path) {
    drop(UnixListener::bind(path).unwrap());
}

/// Everything a stand-in saw, once the run that talked to it has ended.
fn seen(rx: &mpsc::Receiver<Event>) -> Vec<Event> {
    rx.try_iter().collect()
}

/// The addresses a stand-in was asked, once the run that asked has ended; `None` once anything
/// was opened as a file (the channel read as [`opened`] reads it).
fn addressed(rx: &mpsc::Receiver<Event>) -> Vec<origin_proto::Address> {
    seen(rx)
        .into_iter()
        .filter_map(|event| match event {
            Event::Address(address) => Some(address),
            Event::Open(..) => panic!("a file was opened"),
            _ => None,
        })
        .collect()
}

fn opened(rx: &mpsc::Receiver<Event>) -> Vec<(Vec<String>, Flags)> {
    seen(rx)
        .into_iter()
        .filter_map(|event| match event {
            Event::Open(paths, flags) => Some((paths, flags)),
            _ => None,
        })
        .collect()
}

struct Run {
    status: ExitStatus,
    stdout: String,
    stderr: String,
}

impl Run {
    fn code(&self) -> Option<i32> {
        self.status.code()
    }
}

fn run<S: AsRef<std::ffi::OsStr>>(mut cmd: Command, args: &[S]) -> Run {
    let child = cmd
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    finish(child)
}

/// The run's end and its output; past [`HANG_GUARD`] it is killed and the test fails.
fn finish(mut child: Child) -> Run {
    let pid = child.id() as i32;
    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    let stdout = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = out.read_to_string(&mut text);
        text
    });
    let stderr = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = err.read_to_string(&mut text);
        text
    });
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait());
    });
    let status = match rx.recv_timeout(HANG_GUARD) {
        Ok(status) => status.unwrap(),
        Err(_) => {
            // SAFETY: a plain kill of the child this test started.
            unsafe { kill(pid, SIGKILL) };
            panic!("the run did not end within {HANG_GUARD:?}");
        }
    };
    Run {
        status,
        stdout: stdout.join().unwrap(),
        stderr: stderr.join().unwrap(),
    }
}

fn abs(path: &Path) -> String {
    path.to_str().unwrap().to_string()
}

#[test]
fn in_a_session_a_plain_open_goes_to_a_as_bs_own_paths() {
    let rig = Rig::new();
    let a = stand_in(&rig.base.join("e.sock"), "studio", 100, ended(0));
    let text = rig.file("a b.txt");
    let image = rig.file("img.png");
    std::fs::create_dir(rig.files.join("sub")).unwrap();
    // B has a real sopen too: inside the session the client answers anyway.
    let bin = rig.bin("b");
    rig.real(&bin.join("sopen"), "real");
    let mut cmd = rig.client(&[&bin]);
    cmd.env("SOPEN_ORIGIN_SOCK", rig.base.join("e.sock"));
    let out = run(cmd, &["--hex", "a b.txt", "sub/../img.png"]);
    assert_eq!(out.code(), Some(0), "{}", out.stderr);
    assert_eq!(out.stdout, "opened on studio\n");
    assert_eq!(
        opened(&a),
        [(
            vec![abs(&text), abs(&image)],
            Flags {
                hex: true,
                gui: false
            }
        )]
    );
    assert_eq!(rig.log(), "", "the real sopen never ran");
}

#[test]
fn the_exit_code_is_as_and_its_sentence() {
    let cases: [(Reply, i32, &str, &str); 7] = [
        (ended(0), 0, "opened on studio\n", ""),
        (
            ended(1),
            1,
            "",
            "sopen: sopen on studio ended with status 1\n",
        ),
        (
            ended(2),
            2,
            "",
            "sopen: sopen on studio ended with status 2\n",
        ),
        (
            ended(3),
            3,
            "",
            "sopen: sopen on studio ended with status 3\n",
        ),
        (
            ended(143),
            1,
            "",
            "sopen: sopen on studio ended with status 143 (signal 15?)\n",
        ),
        (
            Reply::Write(Answer::Refused("no such file on laptop".to_string()).to_line()),
            1,
            "",
            "sopen: no such file on laptop\n",
        ),
        // A gone before its `ended`.
        (
            Reply::Write(Answer::Started.to_line()),
            1,
            "",
            "sopen: the session to studio ended before sopen there did\n",
        ),
    ];
    for (reply, code, stdout, stderr) in cases {
        let rig = Rig::new();
        let socket = rig.base.join("e.sock");
        let a = stand_in(&socket, "studio", 100, reply.clone());
        rig.file("a.txt");
        let mut cmd = rig.client(&[]);
        cmd.env("SOPEN_ORIGIN_SOCK", &socket);
        let out = run(cmd, &["a.txt"]);
        assert_eq!(out.code(), Some(code), "{reply:?}: {}", out.stderr);
        assert_eq!(out.stdout, stdout, "{reply:?}");
        assert_eq!(out.stderr, stderr, "{reply:?}");
        assert_eq!(opened(&a).len(), 1);
    }
}

#[test]
fn ctrl_c_closes_the_connection_only() {
    let rig = Rig::new();
    let socket = rig.base.join("e.sock");
    let a = stand_in(&socket, "studio", 100, Reply::Hold);
    rig.file("a.txt");
    let mut cmd = rig.client(&[]);
    cmd.env("SOPEN_ORIGIN_SOCK", &socket)
        .arg("a.txt")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // The default disposition of SIGINT, whatever the test runner was started with.
    // SAFETY: only `signal`, async-signal-safe, between fork and exec.
    unsafe {
        cmd.pre_exec(|| {
            signal(SIGINT, 0);
            Ok(())
        });
    }
    let child = cmd.spawn().unwrap();
    // Wait for what the Ctrl+C is about: the client holding its open on A.
    loop {
        match a.recv_timeout(HANG_GUARD).expect("the open reached A") {
            Event::Open(..) => break,
            Event::Hello => continue,
            Event::Address(_) => panic!("an address, not the open"),
            Event::Closed => panic!("closed before the open"),
        }
    }
    // SAFETY: a plain kill of the child this test started.
    assert_eq!(unsafe { kill(child.id() as i32, SIGINT) }, 0);
    assert_eq!(
        a.recv_timeout(HANG_GUARD)
            .expect("A saw the connection close"),
        Event::Closed
    );
    let out = finish(child);
    assert_eq!(out.status.signal(), Some(SIGINT), "{}", out.stderr);
    assert_eq!(out.stdout, "");
}

#[test]
fn host_path_and_addresses_are_refused_with_the_label() {
    let only = "sopen: this sopen opens only this machine's files and addresses on its own \
                loopback (on studio)\n";
    let user = "sopen: an address with a user or password does not go through the session to \
                studio\n";
    let alone = format!("sopen: {}\n", session::ADDRESS_ALONE);
    let cases: [(&[&str], &str); 9] = [
        (&["box:/x"], only),
        (&["a.txt", "https://example.com/"], only),
        (&["https://example.com/"], only),
        (&["http://example.com:8000/"], only),
        (&["origin:~/A.mp3"], only),
        (&["http://me:secret@127.0.0.1:8000/"], user),
        (&["a.txt", "http://127.0.0.1:8000/"], &alone),
        (&["http://127.0.0.1:8000/", "http://localhost:9/"], &alone),
        (&["--hex", "http://127.0.0.1:8000/"], &alone),
    ];
    for (args, want) in cases {
        let rig = Rig::new();
        let socket = rig.base.join("e.sock");
        let a = stand_in(&socket, "studio", 100, ended(0));
        rig.file("a.txt");
        let mut cmd = rig.client(&[]);
        cmd.env("SOPEN_ORIGIN_SOCK", &socket);
        let out = run(cmd, args);
        assert_eq!(out.code(), Some(2), "{args:?}: {}", out.stderr);
        assert_eq!(out.stderr, want, "{args:?}");
        assert!(!out.stderr.contains("secret"), "{args:?}");
        let asked = seen(&a);
        assert!(
            asked.iter().all(|e| *e == Event::Hello),
            "A was asked nothing: {args:?} {asked:?}"
        );
    }
}

/// 16 §4, owner message 40 item 9: an address on B's own loopback is sent to A as one `address`
/// — the host's word, the port, the path with its query, never the fragment — and the run ends
/// with A's code, `opened <address> on <label>` for 0 (the query shown as `?…`).
#[test]
fn an_address_on_this_machines_loopback_goes_to_a() {
    let cases = [
        (
            "http://127.0.0.1:18437/app?token=secret#frag",
            ("127.0.0.1", 18437, "/app?token=secret"),
            "opened http://127.0.0.1:18437/app?… on studio\n",
        ),
        (
            "HTTPS://LocalHost",
            ("localhost", 443, "/"),
            "opened https://localhost:443/ on studio\n",
        ),
        (
            "http://[::1]:3000",
            ("[::1]", 3000, "/"),
            "opened http://[::1]:3000/ on studio\n",
        ),
    ];
    for (arg, (host, port, path), stdout) in cases {
        let rig = Rig::new();
        let socket = rig.base.join("e.sock");
        let a = stand_in(&socket, "studio", 100, ended(0));
        let mut cmd = rig.client(&[]);
        cmd.env("SOPEN_ORIGIN_SOCK", &socket);
        let out = run(cmd, &["--gui", arg]);
        assert_eq!(out.code(), Some(0), "{arg}: {}", out.stderr);
        assert_eq!(out.stdout, stdout, "{arg}");
        let got = addressed(&a);
        assert_eq!(got.len(), 1, "{arg}: one address, no open");
        assert_eq!(
            (got[0].host.as_str(), got[0].port, got[0].path.as_str()),
            (host, port, path)
        );
    }
    // A's code and its sentence, as for a file.
    let rig = Rig::new();
    let socket = rig.base.join("e.sock");
    let _a = stand_in(&socket, "studio", 100, ended(1));
    let mut cmd = rig.client(&[]);
    cmd.env("SOPEN_ORIGIN_SOCK", &socket);
    let out = run(cmd, &["http://127.0.0.1:9/"]);
    assert_eq!(out.code(), Some(1));
    assert_eq!(out.stderr, "sopen: sopen on studio ended with status 1\n");
}

/// 16 §6, version skew: an A older than the `address` op refuses it with the sentence every
/// such A gives a request with keys it does not take (or, an A that read them, an unknown op's);
/// the client says A is older, exit 1 — any other refusal is A's own sentence.
#[test]
fn an_older_a_is_said_as_such() {
    let older = "sopen: studio's sopen is older than this one: update it there to open an \
                 address from here\n";
    for (msg, stderr) in [
        (session::OLDER_FIELD, older.to_string()),
        (session::OLDER_OP, older.to_string()),
        (
            "more than 30 opens in a minute — wait a moment",
            "sopen: more than 30 opens in a minute — wait a moment\n".to_string(),
        ),
    ] {
        let rig = Rig::new();
        let socket = rig.base.join("e.sock");
        let _a = stand_in(
            &socket,
            "studio",
            100,
            Reply::Write(Answer::Refused(msg.to_string()).to_line()),
        );
        let mut cmd = rig.client(&[]);
        cmd.env("SOPEN_ORIGIN_SOCK", &socket);
        let out = run(cmd, &["http://127.0.0.1:18437/"]);
        assert_eq!(out.code(), Some(1), "{msg}: {}", out.stderr);
        assert_eq!(out.stderr, stderr, "{msg}");
        assert_eq!(out.stdout, "");
    }
}

#[test]
fn paths_the_protocol_cannot_carry_are_refused_on_b() {
    let rig = Rig::new();
    let socket = rig.base.join("e.sock");
    let a = stand_in(&socket, "studio", 100, ended(0));
    rig.file("ok.txt");
    rig.file("a\u{202e}b.txt");
    rig.file("a\nb.txt");
    let names: Vec<String> = (0..17).map(|i| format!("{i}.txt")).collect();
    for name in &names {
        rig.file(name);
    }
    let cases: [(Vec<&str>, i32, &str); 4] = [
        (
            vec!["ok.txt", "a\u{202e}b.txt"],
            1,
            "sopen: file 2 holds a bidi control\n",
        ),
        (
            vec!["a\nb.txt"],
            1,
            "sopen: file 1 holds a control character\n",
        ),
        (
            names.iter().map(String::as_str).collect(),
            1,
            "sopen: more than 16 files in one request\n",
        ),
        (vec!["ok.txt", "missing.txt"], 1, "sopen: missing.txt: "),
    ];
    for (args, code, stderr) in cases {
        let mut cmd = rig.client(&[]);
        cmd.env("SOPEN_ORIGIN_SOCK", &socket);
        let out = run(cmd, &args);
        assert_eq!(out.code(), Some(code), "{args:?}: {}", out.stderr);
        assert!(out.stderr.starts_with(stderr), "{args:?}: {}", out.stderr);
    }
    assert_eq!(seen(&a), [], "A was never asked anything");
}

#[test]
fn outside_a_session_everything_goes_to_bs_real_sopen() {
    let rig = Rig::new();
    // A live session in the run folder: a plain open on a real sopen never scans for it.
    let a = stand_in(&rig.sock(1), "studio", 100, ended(0));
    rig.file("x.png");
    let local_bin = rig.home.join(".local/bin");
    let launcher = rig.launcher(&local_bin.join("sopen"), None);
    let bin = rig.bin("b");
    rig.real(&bin.join("sopen"), "real");
    // Through the launcher (`SOPEN_REMOTE_HOP=1` on the way) and the client started directly.
    let out = run(rig.command(&launcher, &[&local_bin, &bin]), &["x.png"]);
    assert_eq!(out.code(), Some(7), "{}", out.stderr);
    let out = run(rig.client(&[&local_bin, &bin]), &["--gui", "x.png"]);
    assert_eq!(out.code(), Some(7), "{}", out.stderr);
    assert_eq!(
        rig.log(),
        "real [x.png] hop=unset\nreal [--gui] [x.png] hop=unset\n",
        "handed on as typed, SOPEN_REMOTE_HOP removed"
    );
    assert_eq!(seen(&a), []);
}

#[test]
fn outside_a_session_without_a_real_sopen_the_scan_finds_the_session() {
    let rig = Rig::new();
    let a = stand_in(&rig.sock(1), "studio", 100, ended(0));
    let file = rig.file("x.png");
    let out = run(rig.client(&[]), &["x.png"]);
    assert_eq!(out.code(), Some(0), "{}", out.stderr);
    assert_eq!(out.stdout, "opened on studio\n");
    assert_eq!(opened(&a), [(vec![abs(&file)], Flags::default())]);
}

#[test]
fn target_origin_is_the_clients_in_a_session_or_not() {
    let rig = Rig::new();
    let a = stand_in(&rig.sock(1), "studio", 100, ended(0));
    let file = rig.file("x.png");
    let bin = rig.bin("b");
    rig.real(&bin.join("sopen"), "real");
    for args in [
        &["--target", "origin", "x.png"][..],
        &["--target=origin", "--hex", "x.png"],
    ] {
        let out = run(rig.client(&[&bin]), args);
        assert_eq!(out.code(), Some(0), "{args:?}: {}", out.stderr);
    }
    let session = rig.base.join("e.sock");
    let b = stand_in(&session, "studio", 100, ended(0));
    let mut cmd = rig.client(&[&bin]);
    cmd.env("SOPEN_ORIGIN_SOCK", &session);
    assert_eq!(run(cmd, &["--target", "origin", "x.png"]).code(), Some(0));
    let hex = Flags {
        hex: true,
        gui: false,
    };
    assert_eq!(
        opened(&a),
        [
            (vec![abs(&file)], Flags::default()),
            (vec![abs(&file)], hex)
        ]
    );
    assert_eq!(opened(&b), [(vec![abs(&file)], Flags::default())]);
    assert_eq!(rig.log(), "", "the real sopen never ran");
    // What `--target origin` cannot do is refused here, never handed on.
    let out = run(
        rig.client(&[&bin]),
        &["--target", "origin", "--here", "x.png"],
    );
    assert_eq!(out.code(), Some(2), "{}", out.stderr);
    assert_eq!(rig.log(), "");
}

#[test]
fn what_the_client_does_not_do_goes_to_the_real_sopen() {
    let rig = Rig::new();
    let socket = rig.base.join("e.sock");
    let a = stand_in(&socket, "studio", 100, ended(0));
    let bin = rig.bin("b");
    rig.real(&bin.join("sopen"), "real");
    let cases: [&[&str]; 6] = [
        &["--here", "a"],
        &["channel"],
        &["cut", "a.mp4", "0", "5"],
        &["--target", "box", "a"],
        &["--version"],
        &[],
    ];
    let mut want = String::new();
    for args in cases {
        let mut cmd = rig.client(&[&bin]);
        cmd.env("SOPEN_ORIGIN_SOCK", &socket);
        let out = run(cmd, args);
        assert_eq!(out.code(), Some(7), "{args:?}: {}", out.stderr);
        want.push_str("real");
        for arg in args {
            want.push_str(&format!(" [{arg}]"));
        }
        want.push_str(" hop=unset\n");
    }
    assert_eq!(rig.log(), want);
    // No real sopen: the client says what it does.
    let mut cmd = rig.client(&[]);
    cmd.env("SOPEN_ORIGIN_SOCK", &socket);
    let out = run(cmd, &["--here", "a"]);
    assert_eq!(out.code(), Some(2));
    assert_eq!(
        out.stderr,
        "sopen: this sopen only opens files and addresses on this machine's loopback: sopen \
         [--hex|--gui] PATH…, sopen http://127.0.0.1:PORT/…\n"
    );
    assert_eq!(seen(&a), []);
}

/// 16 §4 (SS-real): `SOPEN_REMOTE_HOP` never reaches B's real sopen. In a session, through the
/// launcher (which sets it) and with the client started holding it, every hand-off — `--here`,
/// another `--target`, a subcommand — runs the real sopen without it.
#[test]
fn in_a_session_the_hop_never_reaches_the_real_sopen() {
    let rig = Rig::new();
    let socket = rig.base.join("e.sock");
    let a = stand_in(&socket, "studio", 100, ended(0));
    let local_bin = rig.home.join(".local/bin");
    let launcher = rig.launcher(&local_bin.join("sopen"), None);
    let bin = rig.bin("b");
    rig.real(&bin.join("sopen"), "real");
    let cases: [&[&str]; 3] = [&["--here", "a"], &["--target", "box", "a"], &["config"]];
    let mut want = String::new();
    for args in cases {
        let mut through = rig.command(&launcher, &[&local_bin, &bin]);
        through.env("SOPEN_ORIGIN_SOCK", &socket);
        let mut holding = rig.client(&[&local_bin, &bin]);
        holding
            .env("SOPEN_ORIGIN_SOCK", &socket)
            .env("SOPEN_REMOTE_HOP", "1");
        for cmd in [through, holding] {
            let out = run(cmd, args);
            assert_eq!(out.code(), Some(7), "{args:?}: {}", out.stderr);
            want.push_str("real");
            for arg in args {
                want.push_str(&format!(" [{arg}]"));
            }
            want.push_str(" hop=unset\n");
        }
    }
    assert_eq!(rig.log(), want);
    assert_eq!(seen(&a), []);
}

#[test]
fn the_real_sopen_rule() {
    let rig = Rig::new();
    rig.file("a.txt");
    let client_dir = rig.client_path().parent().unwrap().to_path_buf();
    let local_bin = rig.home.join(".local/bin");
    rig.launcher(&local_bin.join("sopen"), None);
    let remote_bin = rig.home.join(session::REMOTE_DIR).join("bin");
    rig.launcher(&remote_bin.join("sopen"), None);
    // A file of this feature's folder without the marker is still never a real sopen.
    let other = rig.home.join(session::REMOTE_DIR).join("other");
    rig.real(&other.join("sopen"), "other");
    // A real sopen through a link (Homebrew's `bin/sopen` is one).
    let cellar = rig.bin("cellar");
    rig.real(&cellar.join("sopen"), "linked");
    let linked = rig.bin("linked");
    std::os::unix::fs::symlink(cellar.join("sopen"), linked.join("sopen")).unwrap();
    let path: [&Path; 5] = [&client_dir, &local_bin, &remote_bin, &other, &linked];
    let out = run(rig.client(&path), &["a.txt"]);
    assert_eq!(out.code(), Some(7), "{}", out.stderr);
    assert_eq!(rig.log(), "linked [a.txt] hop=unset\n");
    // Not on PATH: the Homebrew and cargo folders `--target` looks in, in its order.
    std::fs::remove_file(&rig.log).unwrap();
    let cargo = rig.home.join(".cargo/bin/sopen");
    rig.real(&cargo, "cargo");
    let out = run(rig.client(&path[..4]), &["a.txt"]);
    assert_eq!(out.code(), Some(7), "{}", out.stderr);
    let brew = rig.root.join("home/linuxbrew/.linuxbrew/bin/sopen");
    rig.real(&brew, "brew");
    let out = run(rig.client(&path[..4]), &["b.txt"]);
    assert_eq!(out.code(), Some(7), "{}", out.stderr);
    assert_eq!(
        rig.log(),
        "cargo [a.txt] hop=unset\nbrew [b.txt] hop=unset\n"
    );
}

/// 16 §8 SS-3: launcher → client → launcher ends after one hand-off. Two launchers on PATH, no
/// real sopen, no session: the first starts the client, which takes neither for a real sopen.
#[test]
fn no_loop_from_launcher_to_client_to_launcher() {
    let rig = Rig::new();
    rig.file("a.txt");
    let first = rig.bin("l1");
    let second = rig.bin("l2");
    let launcher = rig.launcher(&first.join("sopen"), Some("l1"));
    rig.launcher(&second.join("sopen"), Some("l2"));
    let out = run(rig.command(&launcher, &[&first, &second]), &["a.txt"]);
    assert_eq!(out.code(), Some(1), "{}", out.stderr);
    assert_eq!(out.stderr, format!("sopen: {NO_SESSION}\n"));
    assert_eq!(rig.log(), "l1\n", "one hand-off");
}

#[test]
fn a_dead_session_variable_falls_back_to_the_scan() {
    let rig = Rig::new();
    let dead = rig.base.join("e.sock");
    dead_socket(&dead);
    let a = stand_in(&rig.sock(1), "studio", 100, ended(0));
    rig.file("a.txt");
    let mut cmd = rig.client(&[]);
    cmd.env("SOPEN_ORIGIN_SOCK", &dead);
    let out = run(cmd, &["a.txt"]);
    assert_eq!(out.code(), Some(0), "{}", out.stderr);
    assert_eq!(opened(&a).len(), 1);
    assert!(dead.exists(), "the variable's socket is never removed");
}

#[test]
fn only_a_refused_socket_is_removed() {
    let rig = Rig::new();
    let a = stand_in(&rig.sock(1), "studio", 100, ended(0));
    let refused = rig.sock(2);
    dead_socket(&refused);
    // Listening, never accepting: the connect may go through, no answer comes.
    let silent = rig.sock(3);
    let _listening = UnixListener::bind(&silent).unwrap();
    // Accepting, never answering.
    let mute = rig.sock(4);
    let mute_listener = UnixListener::bind(&mute).unwrap();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for stream in mute_listener.incoming() {
            held.push(stream);
        }
    });
    // Named as a socket, not one; a dead socket by another name.
    let plain = rig.sock(5);
    std::fs::write(&plain, b"").unwrap();
    let other = rig.run_dir().join("rev-0000000000000006.sock");
    dead_socket(&other);
    rig.file("a.txt");
    let out = run(rig.client(&[]), &["a.txt"]);
    assert_eq!(out.code(), Some(0), "{}", out.stderr);
    assert_eq!(opened(&a).len(), 1);
    assert!(!refused.exists(), "a refused socket is removed");
    for kept in [&silent, &mute, &plain, &other] {
        assert!(kept.exists(), "{} is kept", kept.display());
    }
}

#[test]
fn a_run_folder_that_is_not_private_is_not_scanned() {
    let rig = Rig::new();
    rig.file("a.txt");
    let dir = rig.run_dir();
    let a = stand_in(&rig.sock(1), "studio", 100, ended(0));
    let dead = rig.sock(2);
    dead_socket(&dead);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let out = run(rig.client(&[]), &["a.txt"]);
    assert_eq!(out.code(), Some(1));
    assert_eq!(out.stderr, format!("sopen: {NO_SESSION}\n"));
    assert!(dead.exists(), "nothing in it is removed");
    // A link to a private folder is not the folder.
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::rename(&dir, rig.xdg.join("elsewhere")).unwrap();
    std::os::unix::fs::symlink(rig.xdg.join("elsewhere"), &dir).unwrap();
    let out = run(rig.client(&[]), &["a.txt"]);
    assert_eq!(out.code(), Some(1));
    assert_eq!(seen(&a), []);
}

#[test]
fn every_run_folder_is_scanned() {
    for place in ["home", "tmp"] {
        let rig = Rig::new();
        let dir = match place {
            "home" => private_dir(&rig.home.join(".sopen/run")),
            _ => private_dir(&rig.root.join(format!("tmp/sopen-{}", rig.uid()))),
        };
        let a = stand_in(&dir.join(session::socket_name(7)), "studio", 100, ended(0));
        rig.file("a.txt");
        let out = run(rig.client(&[]), &["a.txt"]);
        assert_eq!(out.code(), Some(0), "{place}: {}", out.stderr);
        assert_eq!(opened(&a).len(), 1, "{place}");
    }
}

#[test]
fn one_label_takes_the_newest_session() {
    let rig = Rig::new();
    let older = stand_in(&rig.sock(1), "studio", 100, ended(0));
    let newer = stand_in(&rig.sock(2), "studio", 200, ended(0));
    rig.file("a.txt");
    let out = run(rig.client(&[]), &["a.txt"]);
    assert_eq!(out.code(), Some(0), "{}", out.stderr);
    assert_eq!(opened(&newer).len(), 1);
    assert_eq!(opened(&older), []);
}

#[test]
fn two_labels_are_refused_and_sopen_origin_picks() {
    let rig = Rig::new();
    let studio = stand_in(&rig.sock(1), "studio", 300, ended(0));
    let laptop = stand_in(&rig.sock(2), "laptop", 100, ended(0));
    rig.file("a.txt");
    let out = run(rig.client(&[]), &["a.txt"]);
    assert_eq!(out.code(), Some(1));
    assert_eq!(
        out.stderr,
        "sopen: sopen ssh sessions from several machines reach this host (laptop, studio) — \
         SOPEN_ORIGIN=<label> picks one\n"
    );
    assert_eq!(opened(&studio), []);
    assert_eq!(opened(&laptop), []);
    let mut cmd = rig.client(&[]);
    cmd.env("SOPEN_ORIGIN", "laptop");
    let out = run(cmd, &["a.txt"]);
    assert_eq!(out.code(), Some(0), "{}", out.stderr);
    assert_eq!(out.stdout, "opened on laptop\n");
    assert_eq!(opened(&laptop).len(), 1);
    assert_eq!(opened(&studio), []);
}

#[test]
fn no_session_is_said() {
    let rig = Rig::new();
    rig.file("a.txt");
    rig.run_dir();
    let out = run(rig.client(&[]), &["a.txt"]);
    assert_eq!(out.code(), Some(1));
    assert_eq!(out.stderr, format!("sopen: {NO_SESSION}\n"));
}

#[test]
fn the_tmux_hint_is_said_once_per_shell() {
    let rig = Rig::new();
    let a = stand_in(&rig.sock(1), "studio", 100, ended(0));
    rig.file("a.txt");
    let hint = format!("sopen: {TMUX_HINT}\n");
    let tmux = |cmd: &mut Command| {
        cmd.env("TMUX", "/tmp/tmux-1/default,1,0");
    };
    let mut first = rig.client(&[]);
    tmux(&mut first);
    let out = run(first, &["a.txt"]);
    assert_eq!(out.code(), Some(0), "{}", out.stderr);
    assert_eq!(out.stderr, hint);
    // The same shell (this test's process is the parent of both).
    let mut second = rig.client(&[]);
    tmux(&mut second);
    let out = run(second, &["a.txt"]);
    assert_eq!(out.code(), Some(0));
    assert_eq!(out.stderr, "");
    // Found through the variable: no hint.
    let session = rig.base.join("e.sock");
    let _b = stand_in(&session, "studio", 100, ended(0));
    let other = Rig::new();
    let mut third = rig.client(&[]);
    tmux(&mut third);
    third.env("SOPEN_ORIGIN_SOCK", &session);
    // (another rig's run folder, so no marker from the runs above is in play)
    third.env("XDG_RUNTIME_DIR", &other.xdg);
    let out = run(third, &["a.txt"]);
    assert_eq!(out.code(), Some(0));
    assert_eq!(out.stderr, "");
    assert_eq!(opened(&a).len(), 2);
}

/// Two copies of the client on PATH, outside `remote/` and not this run's file: neither is a real
/// sopen to the other, so a hand-off ends at once — and a real sopen after them still gets it.
#[test]
fn two_copies_of_the_client_never_run_each_other() {
    let rig = Rig::new();
    rig.file("a.txt");
    let first = rig.bin("c1");
    let second = rig.bin("c2");
    for dir in [&first, &second] {
        install(
            Path::new(env!("CARGO_BIN_EXE_sopen-remote")),
            &dir.join("sopen"),
        );
    }
    let copy = first.join("sopen");
    let out = run(rig.command(&copy, &[&first, &second]), &["--here", "a.txt"]);
    assert_eq!(out.code(), Some(2), "{}", out.stderr);
    assert_eq!(
        out.stderr,
        "sopen: this sopen only opens files and addresses on this machine's loopback: sopen \
         [--hex|--gui] PATH…, sopen http://127.0.0.1:PORT/…\n"
    );
    let out = run(rig.command(&copy, &[&first, &second]), &["a.txt"]);
    assert_eq!(out.code(), Some(1), "{}", out.stderr);
    assert_eq!(out.stderr, format!("sopen: {NO_SESSION}\n"));
    let bin = rig.bin("b");
    rig.real(&bin.join("sopen"), "real");
    let out = run(
        rig.command(&copy, &[&first, &second, &bin]),
        &["--here", "a.txt"],
    );
    assert_eq!(out.code(), Some(7), "{}", out.stderr);
    assert_eq!(rig.log(), "real [--here] [a.txt] hop=unset\n");
}

/// More sockets than one batch of probes: every one is asked, so a second label past the first
/// batch is still seen (and refused with the first), never cut off.
#[test]
fn every_socket_is_asked_however_many() {
    let rig = Rig::new();
    let batch = sopen_remote::discover::PROBE_BATCH as u64;
    let studio = stand_in(&rig.sock(0), "studio", 100, ended(0));
    for n in 1..=batch + 1 {
        dead_socket(&rig.sock(n));
    }
    let laptop = stand_in(&rig.sock(batch + 2), "laptop", 100, ended(0));
    rig.file("a.txt");
    let out = run(rig.client(&[]), &["a.txt"]);
    assert_eq!(out.code(), Some(1), "{}", out.stderr);
    assert_eq!(
        out.stderr,
        "sopen: sopen ssh sessions from several machines reach this host (laptop, studio) — \
         SOPEN_ORIGIN=<label> picks one\n"
    );
    assert_eq!(opened(&studio), []);
    assert_eq!(opened(&laptop), []);
}

/// A that answered `hello` but never answers the open — it holds the open unanswered, or it no
/// longer accepts at all (the connect only queued) — ends the run at the open's deadline.
#[test]
fn an_open_a_never_answers_ends_at_its_deadline() {
    let rig = Rig::new();
    rig.file("a.txt");
    let silent = rig.base.join("s.sock");
    let a = stand_in(&silent, "studio", 100, Reply::Withhold);
    let deaf = rig.base.join("d.sock");
    let listener = UnixListener::bind(&deaf).unwrap();
    std::thread::spawn(move || {
        // `hello` once, then no connection is ever accepted again.
        let (stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        let _ = BufReader::new(&stream).read_line(&mut line);
        let answer = Answer::Hello {
            label: "studio".to_string(),
            started: 100,
        };
        let _ = (&stream).write_all(answer.to_line().as_bytes());
        loop {
            std::thread::park();
        }
    });
    for socket in [&silent, &deaf] {
        let mut cmd = rig.client(&[]);
        cmd.env("SOPEN_ORIGIN_SOCK", socket);
        let out = run(cmd, &["a.txt"]);
        assert_eq!(out.code(), Some(1), "{}: {}", socket.display(), out.stderr);
        assert_eq!(
            out.stderr,
            "sopen: the session to studio did not answer the open within 10 s\n"
        );
    }
    assert_eq!(opened(&a).len(), 1);
}

/// A file name's control bytes (ESC, an OSC title sequence, BEL) never reach the terminal from an
/// error about it: they print as U+FFFD.
#[test]
fn a_file_names_control_bytes_never_reach_the_terminal() {
    let rig = Rig::new();
    let socket = rig.base.join("e.sock");
    let a = stand_in(&socket, "studio", 100, ended(0));
    let dangling = "\u{1b}]0;owned\u{7}.txt";
    std::os::unix::fs::symlink(rig.files.join("nowhere"), rig.files.join(dangling)).unwrap();
    let looping = "loop\u{1b}[2J";
    std::os::unix::fs::symlink(rig.files.join(looping), rig.files.join(looping)).unwrap();
    for name in [dangling, looping] {
        let mut cmd = rig.client(&[]);
        cmd.env("SOPEN_ORIGIN_SOCK", &socket);
        let out = run(cmd, &[name]);
        assert_eq!(out.code(), Some(1), "{:?}", out.stderr);
        assert!(
            !out.stderr.contains(['\u{1b}', '\u{7}']),
            "{:?}",
            out.stderr
        );
        assert!(out.stderr.contains('\u{fffd}'), "{:?}", out.stderr);
    }
    assert_eq!(seen(&a), []);
}

/// A tmux hint's marker of a shell that is gone is removed when the next one is written.
#[test]
fn a_gone_shells_tmux_marker_is_removed() {
    let rig = Rig::new();
    let _a = stand_in(&rig.sock(1), "studio", 100, ended(0));
    rig.file("a.txt");
    let mut gone = Command::new("true").spawn().unwrap();
    gone.wait().unwrap();
    let stale = rig.run_dir().join(format!(".tmux-hint-{}", gone.id()));
    std::fs::write(&stale, b"").unwrap();
    // The client's parent is this test's process: its marker is the one written.
    let mine = rig
        .run_dir()
        .join(format!(".tmux-hint-{}", std::process::id()));
    let mut cmd = rig.client(&[]);
    cmd.env("TMUX", "/tmp/tmux-1/default,1,0");
    let out = run(cmd, &["a.txt"]);
    assert_eq!(out.code(), Some(0), "{}", out.stderr);
    assert!(!stale.exists(), "the gone shell's marker is removed");
    assert!(mine.exists(), "this shell's marker is written");
}

/// The client with `extra` bytes appended (an ELF or Mach-O still runs with them), installed at
/// `path` as a new file.
fn padded_client(rig: &Rig, path: &Path, extra: usize) {
    let mut bytes = std::fs::read(env!("CARGO_BIN_EXE_sopen-remote")).unwrap();
    bytes.extend(std::iter::repeat_n(0u8, extra));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let staged = rig.base.join("padded.stage");
    std::fs::write(&staged, &bytes).unwrap();
    install(&staged, path);
    std::fs::remove_file(&staged).unwrap();
}

/// Size is not identity: copies padded far past any client's size are still the client — one
/// copy never finds and execs itself, two never run each other.
#[test]
fn padded_copies_of_the_client_never_run_themselves_or_each_other() {
    let rig = Rig::new();
    rig.file("a.txt");
    let first = rig.bin("p1");
    let second = rig.bin("p2");
    padded_client(&rig, &first.join("sopen"), 24 << 20);
    padded_client(&rig, &second.join("sopen"), 24 << 20);
    let copy = first.join("sopen");
    let (one, two): (&[&Path], &[&Path]) = (&[&first], &[&first, &second]);
    for path in [one, two] {
        let out = run(rig.command(&copy, path), &["--here", "a.txt"]);
        assert_eq!(out.code(), Some(2), "{}", out.stderr);
        assert_eq!(
            out.stderr,
            "sopen: this sopen only opens files and addresses on this machine's loopback: sopen \
         [--hex|--gui] PATH…, sopen http://127.0.0.1:PORT/…\n"
        );
    }
}

/// The app carries both markers (it embeds the clients): it stays a real sopen and gets the
/// hand-off.
#[test]
fn a_real_sopen_that_carries_the_clients_still_gets_the_hand_off() {
    let rig = Rig::new();
    let bin = rig.bin("b");
    let real = rig.real(&bin.join("sopen"), "app");
    let mut script = std::fs::read(&real).unwrap();
    script.extend_from_slice(b"# ");
    script.extend_from_slice(&sopen_remote::real::CLIENT_MARKER);
    script.extend_from_slice(b" ");
    script.extend_from_slice(&origin_proto::session::app_marker());
    script.push(b'\n');
    write_exec(&real, &script);
    let out = run(rig.client(&[&bin]), &["--here", "a.txt"]);
    assert_eq!(out.code(), Some(7), "{}", out.stderr);
    assert_eq!(rig.log(), "app [--here] [a.txt] hop=unset\n");
}

/// The built client holds its own marker and never the app's in one piece (it puts that one
/// together at run time), so no client is ever taken for the app.
#[test]
fn the_built_client_holds_its_marker_and_not_the_apps() {
    let binary = std::fs::read(env!("CARGO_BIN_EXE_sopen-remote")).unwrap();
    let text = String::from_utf8_lossy(&binary);
    assert!(text.contains(std::str::from_utf8(&sopen_remote::real::CLIENT_MARKER).unwrap()));
    let app = String::from_utf8(origin_proto::session::app_marker()).unwrap();
    assert!(!text.contains(&app));
}

/// The deadline is the open's first answer only: once A has said `started`, B waits for `ended`
/// however long A's window stays open (16 §4) — here past the deadline.
#[test]
fn after_started_the_wait_has_no_bound() {
    let rig = Rig::new();
    rig.file("a.txt");
    let socket = rig.base.join("e.sock");
    let a = stand_in(&socket, "studio", 100, Reply::Late(0));
    let mut cmd = rig.client(&[]);
    cmd.env("SOPEN_ORIGIN_SOCK", &socket);
    let out = run(cmd, &["a.txt"]);
    assert_eq!(out.code(), Some(0), "{}", out.stderr);
    assert_eq!(out.stdout, "opened on studio\n");
    assert_eq!(opened(&a).len(), 1);
}
